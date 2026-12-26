//! The memory a game and Frogspawn share for one camera: a few pictures, each
//! either the game's, waiting to be filled, or full. As with sound, the game
//! can write anything there at any time, and nothing it says is relied on.

use crate::shared;
use std::io::Result;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

/// Where things are. As in `native/camera.c`.
pub const COUNT: usize = 4;
const EACH: usize = 64;
const NUMBER: usize = 4;
const RUNNING: usize = 512;
const PICTURES: usize = 4096;
const WAITING: u32 = 1;
const FULL: u32 = 2;

pub struct Frames {
    pub width: usize,
    pub height: usize,
    /// The number of the last one that was filled.
    last: Mutex<u32>,
    at: NonNull<u8>,
    size: usize,
    memory: OwnedFd,
    bell: OwnedFd,
}

// SAFETY: its numbers are atomics. A picture is only written to by whoever
// holds `last`, as raw memory and never as `&mut [u8]`, and it all stays
// mapped till this is dropped.
unsafe impl Send for Frames {}
unsafe impl Sync for Frames {}

impl Frames {
    pub fn new(width: usize, height: usize) -> Result<Frames> {
        let size = PICTURES + COUNT * Self::room(width, height);
        let (memory, bell) = shared::make(c"camera", size, 0, libc::EFD_SEMAPHORE)?;
        Ok(Frames {
            width,
            height,
            last: Mutex::new(0),
            at: shared::map(&memory, size)?,
            size,
            memory,
            bell,
        })
    }

    /// What each picture takes: two bytes a pixel, in whole pages.
    fn room(width: usize, height: usize) -> usize {
        (width * height * 2).next_multiple_of(4096)
    }

    pub fn give(&self, game: &UnixStream) -> Result<()> {
        shared::give(game, COUNT as u32, [&self.memory, &self.bell])
    }

    fn number(&self, at: usize) -> &AtomicU32 {
        // SAFETY: inside the first page, aligned, and mapped as long as `self`.
        unsafe { AtomicU32::from_ptr(self.at.add(at).as_ptr().cast()) }
    }

    pub fn is_running(&self) -> bool {
        self.number(RUNNING).load(Ordering::Acquire) != 0
    }

    /// The next one that waits to be filled.
    fn waiting(&self) -> Option<usize> {
        let waits = |at: &usize| self.number(at * EACH).load(Ordering::Acquire) == WAITING;
        (0..COUNT).find(waits)
    }

    /// Whether a picture would be used.
    pub fn wants(&self) -> bool {
        self.is_running() && self.waiting().is_some()
    }

    /// Fills the next one that waits, if any does: each of its rows by `row`,
    /// as YUYV.
    pub fn put(&self, mut row: impl FnMut(usize, &mut [u8])) {
        let mut last = self.last.lock().unwrap_or_else(|held| held.into_inner());
        if !self.is_running() {
            return;
        }
        let Some(at) = self.waiting() else {
            return;
        };
        let start = PICTURES + at * Self::room(self.width, self.height);
        let mut one = vec![0; self.width * 2];
        for y in 0..self.height {
            row(y, &mut one);
            // SAFETY: a row that's inside the memory, whatever the game does.
            unsafe {
                let to = self.at.add(start + y * one.len());
                std::ptr::copy_nonoverlapping(one.as_ptr(), to.as_ptr(), one.len());
            }
        }
        *last = last.wrapping_add(1);
        self.number(at * EACH + NUMBER)
            .store(*last, Ordering::Relaxed);
        self.number(at * EACH).store(FULL, Ordering::Release);
        shared::ring(&self.bell);
    }

    pub fn put_black(&self) {
        self.put(|_, row| {
            for pixel in row.as_chunks_mut::<2>().0 {
                *pixel = [16, 128];
            }
        });
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        // SAFETY: mapped in `new`, and used by nothing any more.
        unsafe {
            libc::munmap(self.at.as_ptr().cast(), self.size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_those_that_wait_are_filled() {
        let frames = Frames::new(160, 120).unwrap();
        let state = |at: usize| frames.number(at * EACH).load(Ordering::Relaxed);
        frames.number(EACH).store(WAITING, Ordering::Relaxed);
        frames.put_black();
        assert_eq!(state(1), WAITING);
        assert!(!frames.wants());
        frames.number(RUNNING).store(1, Ordering::Relaxed);
        assert!(frames.wants());
        frames.put_black();
        assert!(!frames.wants());
        frames.put_black();
        assert_eq!([0, 1, 2, 3].map(state), [0, FULL, 0, 0]);
        // Nonsense from the game is left alone.
        frames.number(0).store(77, Ordering::Relaxed);
        frames.put_black();
        assert_eq!(state(0), 77);
    }
}
