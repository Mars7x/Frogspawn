//! The camera, by the way to it that the desktop gives (its camera portal): a
//! connection to PipeWire that has cameras and nothing else.

use crate::frames::Frames;
use crate::picture::{KINDS, Kind, Picture};
use crate::pipewire::{Buffer, Events, Item, Items, Library, aligned, library};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::io::{Error, Result};
use std::os::fd::{IntoRawFd, OwnedFd};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

static EVENTS: Events = Events {
    version: 0,
    destroy: None,
    state: Some(state),
    control: None,
    io: None,
    param: Some(param),
    add: None,
    remove: None,
    process: Some(process),
    drained: None,
    command: None,
    trigger: None,
};

/// How its pictures come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    kind: Kind,
    width: usize,
    height: usize,
}

struct Inner {
    library: &'static Library,
    frames: Arc<Frames>,
    stream: *mut c_void,
    /// PipeWire's own, for calling back: `struct spa_hook`, and some.
    hook: [usize; 8],
    shape: Mutex<Option<Shape>>,
    /// When the last one came.
    last: Mutex<Option<Instant>>,
    failed: AtomicBool,
}

pub struct Camera {
    each: *mut c_void,
    context: *mut c_void,
    core: *mut c_void,
    inner: Box<Inner>,
}

impl Camera {
    /// Watches through `way`, which the desktop gave, for `frames`. `rate` is
    /// how many a second would be good.
    pub fn open(way: OwnedFd, frames: Arc<Frames>, rate: u32) -> Result<Camera> {
        let library = library()?;
        let offers = offers(frames.width as u32, frames.height as u32, rate);
        let words: [(&CStr, &CStr); 6] = [
            (c"media.type", c"Video"),
            (c"media.category", c"Capture"),
            (c"media.role", c"Camera"),
            (c"application.name", c"Frogspawn"),
            (c"application.id", c"io.github.Mars7x.Frogspawn"),
            (c"application.icon-name", c"io.github.Mars7x.Frogspawn"),
        ];
        let items = words.map(|(key, value)| Item {
            key: key.as_ptr(),
            value: value.as_ptr(),
        });
        let items = Items {
            flags: 0,
            count: items.len() as u32,
            items: items.as_ptr(),
        };
        let made = |made: *mut c_void| match made.is_null() {
            true => Err(Error::last_os_error()),
            false => Ok(made),
        };
        // SAFETY: as PipeWire's own examples have it. What's made is in
        // `camera` as soon as it is, which takes it apart in the right order.
        // `inner` stays where it is till the stream, which calls back with
        // it, is gone. The connection takes `way` whether it's made or not.
        unsafe {
            let each = made((library.pw_thread_loop_new)(c"camera".as_ptr(), null()))?;
            let mut camera = Camera {
                each,
                context: null_mut(),
                core: null_mut(),
                inner: Box::new(Inner {
                    library,
                    frames,
                    stream: null_mut(),
                    hook: [0; 8],
                    shape: Mutex::new(None),
                    last: Mutex::new(None),
                    failed: AtomicBool::new(false),
                }),
            };
            let on = (library.pw_thread_loop_get_loop)(each);
            camera.context = made((library.pw_context_new)(on, null_mut(), 0))?;
            let way = way.into_raw_fd();
            camera.core = made((library.pw_context_connect_fd)(
                camera.context,
                way,
                null_mut(),
                0,
            ))?;
            let its = (library.pw_properties_new_dict)(&raw const items);
            let stream = (library.pw_stream_new)(camera.core, c"Camera".as_ptr(), its);
            let stream = made(stream)?;
            camera.inner.stream = stream;
            let inner = &raw mut *camera.inner;
            let hook = (&raw mut (*inner).hook).cast();
            (library.pw_stream_add_listener)(stream, hook, &raw const EVENTS, inner.cast());
            let offers = offers.each_ref().map(|one| one.as_ptr().cast::<c_void>());
            // Connected by itself, with its memory in reach.
            let flags = 1 | 1 << 2;
            let count = offers.len() as u32;
            let done =
                (library.pw_stream_connect)(stream, 0, u32::MAX, flags, offers.as_ptr(), count);
            if done < 0 || (library.pw_thread_loop_start)(each) < 0 {
                return Err(Error::from_raw_os_error(-done.min(-1)));
            }
            Ok(camera)
        }
    }

    /// Whether it has gone away.
    pub fn failed(&self) -> bool {
        self.inner.failed.load(Ordering::Relaxed)
    }

    /// When its last picture came.
    pub fn last(&self) -> Option<Instant> {
        let last = self.inner.last.lock();
        *last.unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        let library = self.inner.library;
        // SAFETY: stopped first, so nothing calls back any more. Then each
        // before what it was made with.
        unsafe {
            (library.pw_thread_loop_stop)(self.each);
            if !self.inner.stream.is_null() {
                (library.pw_stream_destroy)(self.inner.stream);
            }
            if !self.core.is_null() {
                (library.pw_core_disconnect)(self.core);
            }
            if !self.context.is_null() {
                (library.pw_context_destroy)(self.context);
            }
            (library.pw_thread_loop_destroy)(self.each);
        }
    }
}

// Kinds of values in PipeWire's messages.
const ID: u32 = 3;
const INT: u32 = 4;
const SIZE: u32 = 10;
const RATE: u32 = 11;
const OBJECT: u32 = 15;
const CHOICE: u32 = 19;
// The keys of a format.
const MEDIA: u32 = 1;
const WAY: u32 = 2;
const FORMAT: u32 = 0x2_0001;
const PICTURE: u32 = 0x2_0003;
const PACE: u32 = 0x2_0004;
const RAW: u32 = 1;
const JPEG: u32 = 0x2_0002;

/// One value of an object. More than one `choice` is what's best, then what
/// else is fine, as `how` says: 1 for the least and the most, 3 for a list, 4
/// for flags.
fn value(key: u32, how: u32, kind: u32, choice: &[u32]) -> Vec<u32> {
    let size = if matches!(kind, SIZE | RATE) { 8 } else { 4 };
    let bytes = choice.len() as u32 * 4;
    let mut words = match how {
        0 => vec![key, 0, bytes, kind],
        how => vec![key, 0, bytes + 16, CHOICE, how, 0, size, kind],
    };
    words.extend(choice);
    words.resize(words.len().next_multiple_of(2), 0);
    words
}

fn object(kind: u32, id: u32, values: &[Vec<u32>]) -> Vec<u64> {
    let values = values.concat();
    let size = values.len() as u32 * 4 + 8;
    aligned(&[vec![size, OBJECT, kind, id], values].concat())
}

/// What's asked of the camera: anything `picture` can read, near that size.
fn offers(width: u32, height: u32, rate: u32) -> [Vec<u64>; 2] {
    let kinds = KINDS.map(|(number, _)| number);
    let list = [&kinds[..1], &kinds[..]].concat();
    let offer = |way: u32, format: Option<Vec<u32>>| {
        let size = [width, height, 1, 1, 8192, 8192];
        let mut values = vec![value(MEDIA, 0, ID, &[2]), value(WAY, 0, ID, &[way])];
        values.extend(format);
        values.push(value(PICTURE, 1, SIZE, &size));
        values.push(value(PACE, 1, RATE, &[rate, 1, 0, 1, 1000, 1]));
        object(0x4_0003, 3, &values)
    };
    let raw = offer(RAW, Some(value(FORMAT, 3, ID, &list)));
    let jpeg = offer(JPEG, None);
    // A camera on USB has only a few large pictures a second that aren't
    // JPEGs.
    match width > 640 {
        true => [jpeg, raw],
        false => [raw, jpeg],
    }
}

/// What was settled on, from the words of a format.
fn read(words: &[u32]) -> Option<Shape> {
    let mut rest = words.get(4..)?;
    let (mut way, mut format, mut size) = (None, None, None);
    while let [key, _, bytes, kind, after @ ..] = rest {
        let long = (*bytes as usize).div_ceil(8) * 2;
        let whole = after.get(..long)?;
        let value = if *kind == CHOICE {
            whole.get(4..)?
        } else {
            whole
        };
        match *key {
            WAY => way = value.first().copied(),
            FORMAT => format = value.first().copied(),
            PICTURE => size = value.first().copied().zip(value.get(1).copied()),
            _ => {}
        }
        rest = &after[long..];
    }
    let kind = match way? {
        JPEG => Kind::Jpeg,
        RAW => KINDS.iter().find(|(number, _)| Some(*number) == format)?.1,
        _ => return None,
    };
    let (width, height) = size.filter(|(width, height)| *width <= 8192 && *height <= 8192)?;
    Some(Shape {
        kind,
        width: width as usize,
        height: height as usize,
    })
}

unsafe extern "C" fn state(data: *mut c_void, _: c_int, now: c_int, why: *const c_char) {
    // SAFETY: `data` is the `Inner` it was given, and `why` a text or nothing.
    unsafe {
        let inner = &*data.cast::<Inner>();
        if now <= 0 {
            if !why.is_null() {
                let why = CStr::from_ptr(why).to_string_lossy();
                log::warn!("PipeWire says of the camera: {why}");
            }
            inner.failed.store(true, Ordering::Relaxed);
        }
    }
}

/// The format is settled, or gone.
unsafe extern "C" fn param(data: *mut c_void, id: u32, format: *const u32) {
    const SETTLED: u32 = 4;
    if id != SETTLED {
        return;
    }
    // SAFETY: `data` is the `Inner` it was given, and `format` nothing or as
    // long as its first word says, after that and the second.
    unsafe {
        let inner = &*data.cast::<Inner>();
        let shape = (!format.is_null())
            .then(|| std::slice::from_raw_parts(format, 2 + *format as usize / 4))
            .and_then(read);
        *inner.shape.lock().unwrap_or_else(PoisonError::into_inner) = shape;
        if shape.is_none() {
            return;
        }
        // Any memory that can be read here.
        let memory = 1 << 1 | 1 << 2 | 1 << 3;
        let buffers = [value(1, 1, INT, &[4, 2, 16]), value(6, 4, INT, &[memory])];
        let buffers = object(0x4_0004, 5, &buffers);
        let buffers = buffers.as_ptr().cast::<c_void>();
        (inner.library.pw_stream_update_params)(inner.stream, &raw const buffers, 1);
    }
}

/// A picture is there.
unsafe extern "C" fn process(data: *mut c_void) {
    // SAFETY: `data` is the `Inner` it was given. A buffer that's dequeued is
    // this one's till it's queued.
    unsafe {
        let inner = &*data.cast::<Inner>();
        // Only the last, if there are more.
        let mut newest: *mut Buffer = null_mut();
        loop {
            let next = (inner.library.pw_stream_dequeue_buffer)(inner.stream);
            if next.is_null() {
                break;
            }
            if !newest.is_null() {
                (inner.library.pw_stream_queue_buffer)(inner.stream, newest);
            }
            newest = next;
        }
        if newest.is_null() {
            return;
        }
        let shape = *inner.shape.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shape) = shape
            && let Some((stride, parts)) = parts(newest)
        {
            let picture = Picture {
                kind: shape.kind,
                width: shape.width,
                height: shape.height,
                stride,
                parts: &parts,
            };
            picture.put(&inner.frames);
            *inner.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        }
        (inner.library.pw_stream_queue_buffer)(inner.stream, newest);
    }
}

/// Where a buffer's picture is, if there's one in it, and what a row takes.
///
/// # Safety
/// It has been dequeued, and isn't queued while what this returns is used.
unsafe fn parts<'a>(buffer: *mut Buffer) -> Option<(usize, Vec<&'a [u8]>)> {
    // SAFETY: as PipeWire has it: each part is as large as it says.
    unsafe {
        let inside = &*(*buffer).buffer;
        let all = std::slice::from_raw_parts(inside.data, inside.datas as usize);
        let mut stride = None;
        let mut parts = Vec::new();
        for part in all {
            if part.data.is_null() || part.chunk.is_null() {
                return None;
            }
            let chunk = &*part.chunk;
            // It says so when it's spoiled.
            if chunk.flags & 1 != 0 {
                return None;
            }
            stride = stride.or(usize::try_from(chunk.stride).ok());
            let offset = chunk.offset.min(part.size);
            let size = chunk.size.min(part.size - offset);
            let from = part.data.add(offset as usize).cast_const();
            parts.push(std::slice::from_raw_parts(from, size as usize));
        }
        parts
            .first()
            .is_some_and(|part| !part.is_empty())
            .then_some((stride?, parts))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(of: &[u64]) -> Vec<u32> {
        of.iter()
            .flat_map(|two| {
                let [a, b, c, d, e, f, g, h] = two.to_ne_bytes();
                [[a, b, c, d], [e, f, g, h]].map(u32::from_ne_bytes)
            })
            .collect()
    }

    #[test]
    fn offers_are_whole_and_read_back() {
        for (width, first) in [(640, Kind::Mixed([0, 1, 3])), (1280, Kind::Jpeg)] {
            let [offer, _] = offers(width, 480, 30);
            let words = words(&offer);
            assert_eq!(words[0] as usize, words.len() * 4 - 8);
            let shape = Shape {
                kind: first,
                width: width as usize,
                height: 480,
            };
            assert_eq!(read(&words), Some(shape));
        }
        assert_eq!(read(&[8, OBJECT, 0x4_0003, 4]), None);
        assert_eq!(read(&[99, OBJECT, 0x4_0003, 4, WAY, 0, 4000, ID, 1]), None);
    }
}
