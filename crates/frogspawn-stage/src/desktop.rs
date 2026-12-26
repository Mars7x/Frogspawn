//! What the real desktop offers, to pass on to the game.

use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_keyboard, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_dmabuf_feedback_v1 as feedback, zwp_linux_dmabuf_v1 as dmabuf,
};

/// A picture's kind: its four letters, and how it lies in memory.
pub type Format = (u32, u64);

/// The desktop's keyboard layout, and the pictures its graphics take.
#[derive(Default)]
pub struct Desktop {
    /// An XKB keymap and its length.
    pub(crate) keymap: Option<(OwnedFd, u32)>,
    /// The kinds of picture it takes.
    pub formats: Vec<Format>,
    pub(crate) device: Vec<u8>,
    table: Vec<Format>,
    keyboard: bool,
    done: bool,
}

impl Desktop {
    /// Asks the desktop. Takes a few milliseconds.
    pub fn read() -> Result<Desktop, Box<dyn std::error::Error>> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Desktop>(&connection)?;
        let handle = queue.handle();
        let mut found = Desktop::default();
        let _seat: wl_seat::WlSeat = globals.bind(&handle, 1..=5, ())?;
        let dmabuf: dmabuf::ZwpLinuxDmabufV1 = globals.bind(&handle, 4..=4, ())?;
        dmabuf.get_default_feedback(&handle, ());
        // The seat says it has a keyboard, which is then asked for its keys:
        // each answer takes a turn.
        for _ in 0..4 {
            queue.roundtrip(&mut found)?;
        }
        if !found.done || found.formats.is_empty() {
            return Err("The desktop didn’t say which pictures it takes".into());
        }
        // The two the game draws: with and without a use for its fourth byte.
        found
            .formats
            .retain(|(code, _)| [*b"AR24", *b"XR24"].contains(&code.to_le_bytes()));
        // Only a picture that's in one piece is taken.
        if found.formats.iter().any(|(_, modifier)| in_one(*modifier)) {
            found.formats.retain(|(_, modifier)| in_one(*modifier));
        }
        Ok(found)
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Desktop {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Desktop {
    fn event(
        found: &mut Self,
        seat: &wl_seat::WlSeat,
        event: wl_seat::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
            && has.contains(wl_seat::Capability::Keyboard)
            && !found.keyboard
        {
            found.keyboard = true;
            seat.get_keyboard(queue, ());
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Desktop {
    fn event(
        found: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_keyboard::Event::Keymap { fd, size, .. } = event {
            found.keymap = Some((fd, size));
        }
    }
}

impl Dispatch<dmabuf::ZwpLinuxDmabufV1, ()> for Desktop {
    fn event(
        _: &mut Self,
        _: &dmabuf::ZwpLinuxDmabufV1,
        _: dmabuf::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<feedback::ZwpLinuxDmabufFeedbackV1, ()> for Desktop {
    fn event(
        found: &mut Self,
        _: &feedback::ZwpLinuxDmabufFeedbackV1,
        event: feedback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            feedback::Event::FormatTable { fd, size } => {
                let mut bytes = vec![0; size as usize];
                if std::fs::File::from(fd).read_exact_at(&mut bytes, 0).is_ok() {
                    found.table = table(&bytes);
                }
            }
            feedback::Event::MainDevice { device } => found.device = device,
            feedback::Event::TrancheFormats { indices } => {
                for index in indices.as_chunks().0 {
                    let index = u16::from_ne_bytes(*index);
                    if let Some(format) = found.table.get(usize::from(index))
                        && !found.formats.contains(format)
                    {
                        found.formats.push(*format);
                    }
                }
            }
            feedback::Event::Done => found.done = true,
            _ => {}
        }
    }
}

/// Whether a picture that lies in memory like this is in one piece. Some of
/// Intel's and AMD's ways keep what they saved by packing it in another. The
/// numbers are those of Linux's `drm_fourcc.h`.
fn in_one(modifier: u64) -> bool {
    let kind = modifier & ((1 << 56) - 1);
    match modifier >> 56 {
        // Intel: all that pack, but for DG2's, Lunar Lake's and Battlemage's.
        1 => !matches!(kind, 4..=8 | 12..=15),
        // AMD: all that pack (DCC), till GFX12.
        2 => kind & 0xff >= 5 || kind & (1 << 13) == 0,
        _ => true,
    }
}

/// A format table's rows: four letters, four bytes of nothing, a modifier.
fn table(bytes: &[u8]) -> Vec<Format> {
    bytes
        .as_chunks::<16>()
        .0
        .iter()
        .map(|row| {
            let mut code = [0; 4];
            let mut modifier = [0; 8];
            code.copy_from_slice(&row[..4]);
            modifier.copy_from_slice(&row[8..]);
            (u32::from_ne_bytes(code), u64::from_ne_bytes(modifier))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pictures_in_one_piece_are_offered() {
        let intel = [1, 2, 9, 10, 16, 17].map(|kind| 1 << 56 | kind);
        let amd = [0x1b04, 0x2005].map(|kind| 2 << 56 | kind);
        let plain = [0, 0x00ff_ffff_ffff_ffff, 8 << 56 | 1 << 52, 3 << 56 | 0x10];
        assert!(intel.into_iter().chain(amd).chain(plain).all(in_one));
        let more = [1 << 56 | 4, 1 << 56 | 6, 1 << 56 | 13, 2 << 56 | 0x2b04];
        assert!(!more.into_iter().any(in_one));
    }
}
