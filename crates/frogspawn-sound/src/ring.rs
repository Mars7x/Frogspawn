//! The memory a game and Frogspawn share for one sound. One side writes frames
//! in it, round and round, and the other reads them. The game can write
//! anything there at any time, so nothing it says is relied on: what this side
//! has done is kept here, and what the game says only ever picks a place
//! inside the memory.

use std::io::{Error, IoSlice, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};

/// Where each number is, and where the sound starts. As in `native/sound.c`.
const WRITTEN: usize = 0;
const READ: usize = 64;
const BASE: usize = 128;
const RUNNING: usize = 132;
const SOUND: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// 32-bit floating point, or 16-bit whole numbers.
    pub float: bool,
    pub channels: u32,
    pub rate: u32,
}

impl Format {
    /// Bytes a frame.
    pub fn stride(self) -> usize {
        self.channels as usize * if self.float { 4 } else { 2 }
    }
}

pub struct Ring {
    pub format: Format,
    /// Whether the game hears, and doesn't play.
    pub hears: bool,
    /// How many frames it holds: a power of two.
    frames: u32,
    /// What this side has read, or written.
    done: AtomicU32,
    at: NonNull<u8>,
    size: usize,
    memory: OwnedFd,
    bell: OwnedFd,
}

// SAFETY: the memory is used through atomics and raw copies, never as `&[u8]`,
// and stays mapped till this is dropped.
unsafe impl Send for Ring {}
unsafe impl Sync for Ring {}

fn succeeded(result: i32) -> Result<i32> {
    match result {
        -1 => Err(Error::last_os_error()),
        result => Ok(result),
    }
}

fn map(memory: &OwnedFd, size: usize) -> Result<NonNull<u8>> {
    // SAFETY: a new mapping of a file that's `size` long, and stays that long.
    let at = unsafe {
        libc::mmap(
            std::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            memory.as_raw_fd(),
            0,
        )
    };
    match at {
        libc::MAP_FAILED => Err(Error::last_os_error()),
        at => NonNull::new(at.cast()).ok_or_else(Error::last_os_error),
    }
}

impl Ring {
    /// Memory for twice `buffer` frames at least.
    pub fn new(hears: bool, format: Format, buffer: u32) -> Result<Ring> {
        let frames = (buffer * 2).next_power_of_two();
        let size = SOUND + frames as usize * format.stride();
        // SAFETY: each call makes a file that nothing else owns yet. Sealed, so
        // that the game can't make it shorter while it's read here.
        let (memory, bell) = unsafe {
            let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
            let memory = succeeded(libc::memfd_create(c"sound".as_ptr(), flags))?;
            let memory = OwnedFd::from_raw_fd(memory);
            succeeded(libc::ftruncate(memory.as_raw_fd(), size as libc::off_t))?;
            let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
            succeeded(libc::fcntl(memory.as_raw_fd(), libc::F_ADD_SEALS, seals))?;
            let bell = succeeded(libc::eventfd(1, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK))?;
            (memory, OwnedFd::from_raw_fd(bell))
        };
        Ok(Ring {
            format,
            hears,
            frames,
            done: AtomicU32::new(0),
            at: map(&memory, size)?,
            size,
            memory,
            bell,
        })
    }

    /// Hands the game its end.
    pub fn give(&self, game: &UnixStream) -> Result<()> {
        let frames = self.frames.to_le_bytes();
        let words = [IoSlice::new(&frames)];
        let files = [self.memory.as_raw_fd(), self.bell.as_raw_fd()];
        let mut room = [0_u64; 8];
        // SAFETY: a message with one part and one header, all of which outlive
        // the call. `room` is aligned for the header and has space for both.
        unsafe {
            let mut message: libc::msghdr = std::mem::zeroed();
            message.msg_iov = words.as_ptr().cast_mut().cast();
            message.msg_iovlen = 1;
            message.msg_control = room.as_mut_ptr().cast();
            message.msg_controllen = libc::CMSG_SPACE(size_of_val(&files) as u32) as _;
            let header = libc::CMSG_FIRSTHDR(&raw const message);
            (*header).cmsg_level = libc::SOL_SOCKET;
            (*header).cmsg_type = libc::SCM_RIGHTS;
            (*header).cmsg_len = libc::CMSG_LEN(size_of_val(&files) as u32) as _;
            std::ptr::copy_nonoverlapping(
                files.as_ptr().cast::<u8>(),
                libc::CMSG_DATA(header),
                size_of_val(&files),
            );
            let flags = libc::MSG_NOSIGNAL;
            match libc::sendmsg(game.as_raw_fd(), &raw const message, flags) {
                4 => Ok(()),
                _ => Err(Error::last_os_error()),
            }
        }
    }

    fn number(&self, at: usize) -> &AtomicU32 {
        // SAFETY: inside the first page, aligned, and mapped as long as `self`.
        unsafe { AtomicU32::from_ptr(self.at.add(at).as_ptr().cast()) }
    }

    pub fn is_running(&self) -> bool {
        self.number(RUNNING).load(Ordering::Acquire) != 0
    }

    /// How many frames can be read or written now, and from which on.
    fn room(&self) -> (u32, u32) {
        let done = self.done.load(Ordering::Relaxed);
        if self.hears {
            let read = self.number(READ).load(Ordering::Acquire);
            let full = done.wrapping_sub(read).min(self.frames);
            return (done, self.frames - full);
        }
        // What was there before it last started isn't played.
        let base = self.number(BASE).load(Ordering::Acquire);
        let skips = base.wrapping_sub(done) as i32 > 0;
        let done = if skips { base } else { done };
        let written = self.number(WRITTEN).load(Ordering::Acquire);
        let ahead = written.wrapping_sub(done);
        // More than there's room for is nonsense.
        (done, if ahead > self.frames { 0 } else { ahead })
    }

    fn finish(&self, done: u32) {
        self.done.store(done, Ordering::Relaxed);
        let at = if self.hears { WRITTEN } else { READ };
        self.number(at).store(done, Ordering::Release);
        let one = 1_u64;
        // SAFETY: eight bytes from a number that's there. Full is as good as
        // rung, so what it returns doesn't matter.
        unsafe {
            libc::write(self.bell.as_raw_fd(), (&raw const one).cast(), 8);
        }
    }

    /// The parts of the memory that `count` frames from `from` on are in:
    /// where each starts, and how many bytes it has.
    fn parts(&self, from: u32, count: u32) -> [(usize, usize); 2] {
        let stride = self.format.stride();
        let start = from & (self.frames - 1);
        let first = count.min(self.frames - start);
        [
            (SOUND + start as usize * stride, first as usize * stride),
            (SOUND, (count - first) as usize * stride),
        ]
    }

    /// Puts up to `count` of the game's frames at `to`: how many there were.
    ///
    /// # Safety
    /// There's room for `count` frames at `to`.
    pub unsafe fn take(&self, to: *mut u8, count: u32) -> u32 {
        if !self.is_running() {
            return 0;
        }
        let (from, there) = self.room();
        let count = count.min(there);
        let mut to = to;
        for (at, bytes) in self.parts(from, count) {
            // SAFETY: `parts` stays inside the memory, and the caller has room.
            unsafe {
                std::ptr::copy_nonoverlapping(self.at.add(at).as_ptr(), to, bytes);
                to = to.add(bytes);
            }
        }
        self.finish(from.wrapping_add(count));
        count
    }

    /// Lets the game hear up to `count` frames from `from`, or silence.
    ///
    /// # Safety
    /// There are `count` frames at `from`, where it's given.
    pub unsafe fn put(&self, from: Option<*const u8>, count: u32) {
        if !self.is_running() {
            return;
        }
        let (start, room) = self.room();
        let count = count.min(room);
        let mut from = from;
        for (at, bytes) in self.parts(start, count) {
            // SAFETY: `parts` stays inside the memory, and the caller's frames
            // are there.
            unsafe {
                let to = self.at.add(at).as_ptr();
                match &mut from {
                    Some(from) => {
                        std::ptr::copy_nonoverlapping(*from, to, bytes);
                        *from = from.add(bytes);
                    }
                    None => std::ptr::write_bytes(to, 0, bytes),
                }
            }
        }
        self.finish(start.wrapping_add(count));
    }

    /// Goes on by `count` frames that nobody hears.
    pub fn pass(&self, count: u32) {
        if self.hears {
            // SAFETY: there are no frames to be there.
            unsafe { self.put(None, count) };
        } else if self.is_running() {
            let (from, there) = self.room();
            self.finish(from.wrapping_add(count.min(there)));
        }
    }
}

impl Drop for Ring {
    fn drop(&mut self) {
        // SAFETY: mapped by `map`, this long, and used by nothing any more.
        unsafe {
            libc::munmap(self.at.as_ptr().cast(), self.size);
        }
    }
}

/// The game's end, as `native/sound.c` has it.
#[cfg(test)]
impl Ring {
    pub fn taken(line: &UnixStream, hears: bool, channels: u32) -> Result<Ring> {
        let mut frames = [0_u8; 4];
        let mut room = [0_u64; 8];
        let mut part = libc::iovec {
            iov_base: frames.as_mut_ptr().cast(),
            iov_len: 4,
        };
        // SAFETY: as in `give`.
        let files = unsafe {
            let mut message: libc::msghdr = std::mem::zeroed();
            message.msg_iov = &raw mut part;
            message.msg_iovlen = 1;
            message.msg_control = room.as_mut_ptr().cast();
            message.msg_controllen = size_of_val(&room) as _;
            assert_eq!(libc::recvmsg(line.as_raw_fd(), &raw mut message, 0), 4);
            let header = libc::CMSG_FIRSTHDR(&raw const message);
            libc::CMSG_DATA(header).cast::<[i32; 2]>().read_unaligned()
        };
        // SAFETY: just received, so nothing else owns them.
        let [memory, bell] = files.map(|file| unsafe { OwnedFd::from_raw_fd(file) });
        let format = Format {
            float: false,
            channels,
            rate: 48_000,
        };
        let frames = u32::from_le_bytes(frames);
        let size = SOUND + frames as usize * format.stride();
        Ok(Ring {
            format,
            hears,
            frames,
            done: AtomicU32::new(0),
            at: map(&memory, size)?,
            size,
            memory,
            bell,
        })
    }

    pub fn run(&self, on: bool) {
        self.number(RUNNING).store(on.into(), Ordering::Release);
    }

    pub fn waiting(&self) -> u32 {
        let written = self.number(WRITTEN).load(Ordering::Acquire);
        written.wrapping_sub(self.number(READ).load(Ordering::Acquire))
    }

    pub fn all(&self) -> Vec<u8> {
        let size = self.size - SOUND;
        let mut all = vec![0; size];
        // SAFETY: both are `size` long.
        unsafe {
            std::ptr::copy_nonoverlapping(self.at.add(SOUND).as_ptr(), all.as_mut_ptr(), size);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONO: Format = Format {
        float: false,
        channels: 1,
        rate: 48_000,
    };

    /// What the game does: writes `samples`, and says so.
    fn write(ring: &Ring, samples: &[i16]) {
        let written = ring.number(WRITTEN).load(Ordering::Relaxed);
        for (sample, at) in samples.iter().zip(0..) {
            let place = written.wrapping_add(at) & (ring.frames - 1);
            // SAFETY: inside the memory.
            unsafe {
                let to = ring.at.add(SOUND + place as usize * 2);
                to.as_ptr().cast::<i16>().write(*sample);
            }
        }
        let written = written.wrapping_add(samples.len() as u32);
        ring.number(WRITTEN).store(written, Ordering::Release);
    }

    fn take(ring: &Ring, most: usize) -> Vec<i16> {
        let mut out = vec![0_i16; most];
        // SAFETY: `out` has room for them.
        let count = unsafe { ring.take(out.as_mut_ptr().cast(), most as u32) };
        out.truncate(count as usize);
        out
    }

    #[test]
    fn sound_goes_round() {
        let ring = Ring::new(false, MONO, 16).unwrap();
        assert_eq!(ring.frames, 32);
        write(&ring, &[1, 2, 3]);
        // Not before it's started.
        assert!(take(&ring, 8).is_empty());
        ring.run(true);
        assert_eq!(take(&ring, 2), [1, 2]);
        assert_eq!(take(&ring, 8), [3]);
        let mut next = 0;
        for _ in 0..20 {
            let some: Vec<i16> = (next..next + 13).collect();
            next += 13;
            write(&ring, &some);
            assert_eq!(take(&ring, 32), some);
        }
        // Started afresh, what was left isn't heard.
        write(&ring, &[7, 7]);
        let written = ring.number(WRITTEN).load(Ordering::Relaxed);
        ring.number(BASE).store(written, Ordering::Release);
        write(&ring, &[8]);
        assert_eq!(take(&ring, 32), [8]);
        // With nobody to play it, it goes on.
        write(&ring, &[1, 2, 3, 4]);
        ring.pass(3);
        assert_eq!(take(&ring, 32), [4]);
    }

    #[test]
    fn nonsense_stays_inside() {
        for hears in [false, true] {
            let ring = Ring::new(hears, MONO, 16).unwrap();
            ring.run(true);
            for wrong in [0, 31, 33, 5000, u32::MAX, 1 << 31] {
                for at in [WRITTEN, READ, BASE] {
                    ring.number(at).store(wrong, Ordering::Release);
                }
                let mut out = [0_i16; 64];
                // SAFETY: there's room for all it could be.
                unsafe {
                    assert!(ring.take(out.as_mut_ptr().cast(), 64) <= 32);
                    ring.put(Some(out.as_ptr().cast()), 64);
                }
                ring.pass(u32::MAX);
            }
        }
    }
}
