//! The game's end of the line its sound goes through: a device of ALSA's, which
//! everything that plays or records in Java ends up at. ALSA finds it by
//! `sound.conf`. The other end is `frogspawn-sound`.

#![allow(clippy::missing_safety_doc)]

mod alsa;

use alsa::*;
use frogspawn_line::sound::{BASE, FRAMES, READ, RUNNING, WRITTEN};
use libc::{EBADFD, EIO, ENODEV, EPIPE, POLLIN, POLLOUT};
use libc::{c_char, c_int, c_long, c_uint, c_ulong, c_ushort, pollfd};
use std::io::{Error, ErrorKind};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};

/// What's kept for one device.
struct Sound {
    hears: bool,
    line: Option<Memory>,
    /// How far the other end is, and all it's done since this was prepared.
    seen: u32,
    gone: u64,
    /// Where what's heard began then, in the shared memory's count.
    origin: u32,
    /// Where ALSA starts counting again.
    boundary: c_ulong,
    /// How much there has to be for the program to be woken.
    wakes: c_ulong,
}

/// The memory it shares with Frogspawn, till it's dropped.
struct Memory {
    line: UnixStream,
    bell: OwnedFd,
    at: NonNull<u8>,
    size: usize,
    /// How many frames it holds, a power of two, and the bytes of each.
    frames: u32,
    stride: usize,
}

impl Memory {
    /// Asks Frogspawn for it.
    fn open(words: [u32; 6], stride: usize) -> Result<Memory, c_int> {
        let line = frogspawn_line::call().map_err(|error| match error.kind() {
            ErrorKind::NotFound => ENODEV,
            _ => error.raw_os_error().unwrap_or(EIO),
        })?;
        let get = || {
            let (frames, [memory, bell]) = frogspawn_line::ask(&line, words)?;
            if !frames.is_power_of_two() {
                return Err(Error::from(ErrorKind::InvalidData));
            }
            let size = FRAMES + frames as usize * stride;
            Ok((frames, bell, frogspawn_line::map(&memory, size)?, size))
        };
        let (frames, bell, at, size) = get().map_err(|_| EIO)?;
        Ok(Memory {
            line,
            bell,
            at,
            size,
            frames,
            stride,
        })
    }

    fn number(&self, at: usize) -> &AtomicU32 {
        // SAFETY: inside the first page, aligned, and mapped as long as `self`.
        unsafe { AtomicU32::from_ptr(self.at.add(at).as_ptr().cast()) }
    }

    fn get(&self, at: usize) -> u32 {
        self.number(at).load(Ordering::Acquire)
    }

    fn set(&self, at: usize, value: u32) {
        self.number(at).store(value, Ordering::Release);
    }

    fn ring(&self) {
        frogspawn_line::ring(&self.bell);
    }

    /// Whether the other end is gone: the game's being closed.
    fn is_over(&self) -> bool {
        let mut line = pollfd {
            fd: self.line.as_raw_fd(),
            events: POLLIN,
            revents: 0,
        };
        // SAFETY: one entry, which outlives the call.
        unsafe { libc::poll(&raw mut line, 1, 0) > 0 }
    }

    /// Copies `count` frames between `theirs` and here, from frame `from` on,
    /// round and round.
    ///
    /// # Safety
    /// `theirs` has to have that many frames.
    unsafe fn copy(&self, theirs: *mut u8, from: u32, count: usize, hears: bool) {
        let mut done = 0;
        while done < count {
            let start = (from.wrapping_add(done as u32) & (self.frames - 1)) as usize;
            let part = (count - done).min(self.frames as usize - start);
            let bytes = part * self.stride;
            // SAFETY: `start` and `part` stay inside the memory.
            unsafe {
                let theirs = theirs.add(done * self.stride);
                let ours = self.at.add(FRAMES + start * self.stride).as_ptr();
                if hears {
                    std::ptr::copy_nonoverlapping(ours, theirs, bytes);
                } else {
                    std::ptr::copy_nonoverlapping(theirs, ours, bytes);
                }
            }
            done += part;
        }
    }
}

impl Drop for Memory {
    fn drop(&mut self) {
        // SAFETY: mapped in `open`, this long, and used by nothing any more.
        unsafe {
            libc::munmap(self.at.as_ptr().cast(), self.size);
        }
    }
}

impl Sound {
    fn prepare(&mut self) -> Result<(), c_int> {
        let line = self.line.as_ref().ok_or(EBADFD)?;
        line.set(RUNNING, 0);
        self.seen = line.get(WRITTEN);
        if self.hears {
            self.origin = self.seen;
            line.set(READ, self.seen);
        } else {
            line.set(BASE, self.seen);
        }
        self.gone = 0;
        line.ring();
        Ok(())
    }

    /// How much of what was heard has been taken, once the program is at
    /// `program`. ALSA can be given the same part more than once before it's
    /// done with it, so only ALSA knows.
    fn taken(&self, line: &Memory, program: c_ulong) -> u32 {
        let taken = self.origin.wrapping_add(program as u32);
        line.set(READ, taken);
        taken
    }

    /// How far the other end has come since this was prepared.
    fn gone(&mut self) -> u64 {
        if let Some(line) = &self.line {
            let now = line.get(if self.hears { WRITTEN } else { READ });
            let further = now.wrapping_sub(self.seen) as i32;
            if further > 0 {
                self.seen = now;
                self.gone += further as u64;
            }
        }
        self.gone
    }

    fn pointer(&mut self, program: c_ulong, buffer: c_ulong) -> Result<c_long, c_int> {
        if self.line.as_ref().ok_or(EBADFD)?.is_over() {
            return Err(ENODEV);
        }
        let at = self.gone();
        // More was heard than there's room for.
        if let Some(line) = &self.line
            && self.hears
            && c_ulong::from(line.get(WRITTEN).wrapping_sub(self.taken(line, program))) > buffer
        {
            return Err(EPIPE);
        }
        Ok((at % self.boundary) as c_long)
    }

    /// Whether the program can go on.
    fn ready(&mut self, program: c_ulong, buffer: c_ulong) -> Result<bool, c_int> {
        let line = self.line.as_ref().ok_or(EBADFD)?;
        let mut rung = 0_u64;
        // SAFETY: eight bytes, for which there's room.
        let read = unsafe { libc::read(line.bell.as_raw_fd(), (&raw mut rung).cast(), 8) };
        if read < 0 {
            let error = Error::last_os_error();
            if error.kind() != ErrorKind::WouldBlock {
                return Err(error.raw_os_error().unwrap_or(EIO));
            }
        }
        self.gone();
        let line = self.line.as_ref().ok_or(EBADFD)?;
        let written = line.get(WRITTEN);
        let ready = if self.hears {
            i64::from(written.wrapping_sub(self.taken(line, program)) as i32)
        } else {
            buffer as i64 - i64::from(written.wrapping_sub(self.seen) as i32)
        };
        let ready = ready >= self.wakes as i64;
        if ready {
            // Still so the next time it's asked.
            line.ring();
        }
        Ok(ready)
    }
}

/// What ALSA is told.
fn said(result: Result<(), c_int>) -> c_int {
    result.map_or_else(|why| -why, |()| 0)
}

/// What's kept for a device.
///
/// # Safety
/// It's one that was made here and isn't closed. ALSA only calls it from one
/// thread at a time.
unsafe fn of<'a>(device: *mut Device) -> &'a mut Sound {
    unsafe { &mut *(*device).private_data.cast() }
}

/// How far the program is.
unsafe fn program(device: *mut Device) -> c_ulong {
    unsafe { (&raw const (*device).appl_ptr).read_volatile() }
}

unsafe extern "C" fn hw_params(device: *mut Device, _: *mut Its) -> c_int {
    let sound = unsafe { of(device) };
    sound.line = None;
    let (float, channels, rate, buffer) = unsafe {
        (
            (*device).format == FLOAT,
            (*device).channels,
            (*device).rate,
            (*device).buffer_size,
        )
    };
    let words = [
        frogspawn_line::SOUND,
        sound.hears.into(),
        float.into(),
        channels,
        rate,
        buffer as u32,
    ];
    let line = match Memory::open(words, channels as usize * if float { 4 } else { 2 }) {
        Ok(line) => line,
        Err(why) => return -why,
    };
    unsafe {
        (*device).poll_fd = line.bell.as_raw_fd();
        (*device).poll_events = POLLIN as c_uint;
        sound.line = Some(line);
        snd_pcm_ioplug_reinit_status(device)
    }
}

unsafe extern "C" fn hw_free(device: *mut Device) -> c_int {
    unsafe { of(device) }.line = None;
    0
}

unsafe extern "C" fn sw_params(device: *mut Device, params: *mut Its) -> c_int {
    let sound = unsafe { of(device) };
    unsafe {
        snd_pcm_sw_params_get_boundary(params, &raw mut sound.boundary);
        snd_pcm_sw_params_get_avail_min(params, &raw mut sound.wakes);
    }
    0
}

unsafe extern "C" fn prepare(device: *mut Device) -> c_int {
    said(unsafe { of(device) }.prepare())
}

unsafe extern "C" fn start(device: *mut Device) -> c_int {
    let line = unsafe { of(device) }.line.as_ref().ok_or(EBADFD);
    said(line.map(|line| line.set(RUNNING, 1)))
}

unsafe extern "C" fn stop(device: *mut Device) -> c_int {
    if let Some(line) = &unsafe { of(device) }.line {
        line.set(RUNNING, 0);
    }
    0
}

unsafe extern "C" fn pointer(device: *mut Device) -> c_long {
    let at = unsafe { of(device).pointer(program(device), (*device).buffer_size) };
    at.unwrap_or_else(|why| -c_long::from(why))
}

unsafe extern "C" fn transfer(
    device: *mut Device,
    area: *const Area,
    offset: c_ulong,
    size: c_ulong,
) -> c_long {
    let sound = unsafe { of(device) };
    let Some(line) = &sound.line else {
        return -c_long::from(EBADFD);
    };
    let from = match sound.hears {
        true => sound.taken(line, unsafe { program(device) }),
        false => line.get(WRITTEN),
    };
    // SAFETY: ALSA has `size` frames there, side by side.
    unsafe {
        let bits = u64::from((*area).first) + u64::from((*area).step) * offset;
        line.copy(
            (*area).at.add(bits as usize / 8),
            from,
            size as usize,
            sound.hears,
        );
    }
    if !sound.hears {
        line.set(WRITTEN, from.wrapping_add(size as u32));
    }
    size as c_long
}

unsafe extern "C" fn poll_revents(
    device: *mut Device,
    _: *mut pollfd,
    _: c_uint,
    events: *mut c_ushort,
) -> c_int {
    let sound = unsafe { of(device) };
    let ready = unsafe { sound.ready(program(device), (*device).buffer_size) };
    let event = if sound.hears { POLLIN } else { POLLOUT };
    unsafe {
        *events = if ready == Ok(true) {
            event as c_ushort
        } else {
            0
        }
    };
    said(ready.map(drop))
}

unsafe extern "C" fn close(device: *mut Device) -> c_int {
    // SAFETY: made in `_snd_pcm_frogspawn_open`, and ALSA is done with both.
    unsafe {
        drop(Box::from_raw((*device).private_data.cast::<Sound>()));
        drop(Box::from_raw(device));
    }
    0
}

static CALLBACKS: Callbacks = Callbacks {
    start,
    stop,
    pointer,
    transfer,
    close,
    hw_params,
    hw_free,
    sw_params,
    prepare,
    left: [None; 5],
    poll_revents,
    left_too: [None; 5],
};

/// What it can be opened as.
unsafe fn limits(device: *mut Device) -> Result<(), c_int> {
    let accesses = [SHARED as c_uint, HANDED as c_uint];
    let formats = [SIXTEEN_BITS as c_uint, FLOAT as c_uint];
    let fine = |result: c_int| if result < 0 { Err(-result) } else { Ok(()) };
    for (which, list) in [(limit::ACCESS, &accesses), (limit::FORMAT, &formats)] {
        fine(unsafe { snd_pcm_ioplug_set_param_list(device, which, 2, list.as_ptr()) })?;
    }
    for (which, least, most) in [
        (limit::CHANNELS, 1, 8),
        (limit::RATE, 4_000, 384_000),
        (limit::PERIOD_BYTES, 64, 1 << 18),
        (limit::BUFFER_BYTES, 512, 1 << 19),
        (limit::PERIODS, 2, 1024),
    ] {
        fine(unsafe { snd_pcm_ioplug_set_param_minmax(device, which, least, most) })?;
    }
    Ok(())
}

/// What ALSA opens it with.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn _snd_pcm_frogspawn_open(
    made: *mut *mut Its,
    name: *const c_char,
    _: *mut Its,
    _: *mut Its,
    stream: c_int,
    mode: c_int,
) -> c_int {
    if std::env::var_os("FROGSPAWN_SOUND").is_none() {
        return -ENODEV;
    }
    let sound = Box::into_raw(Box::new(Sound {
        hears: stream == HEARS,
        line: None,
        seen: 0,
        gone: 0,
        origin: 0,
        boundary: 1 << 30,
        wakes: 1,
    }));
    // SAFETY: numbers and pointers, all of which may be zero.
    let mut device = Box::new(unsafe { std::mem::zeroed::<Device>() });
    device.version = VERSION;
    device.name = c"Frogspawn".as_ptr();
    device.flags = TO_BOUNDARY | MONOTONIC;
    // There's nothing to wait on till it's opened.
    device.poll_fd = -1;
    device.poll_events = POLLIN as c_uint;
    device.callback = &raw const CALLBACKS;
    device.private_data = sound.cast();
    let device = Box::into_raw(device);
    // SAFETY: both stay where they are till `close`, which ALSA calls once,
    // also when it's deleted here.
    unsafe {
        let result = snd_pcm_ioplug_create(device, name, stream, mode);
        if result < 0 {
            close(device);
            return result;
        }
        if let Err(why) = limits(device) {
            snd_pcm_ioplug_delete(device);
            return -why;
        }
        *made = (*device).pcm;
    }
    0
}

/// ALSA looks for this too, to know that the two fit.
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static __snd_pcm_frogspawn_open_dlsym_pcm_001: c_char = 0;
