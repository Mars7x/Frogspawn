//! Memory that a game and Frogspawn both see, and a bell to ring about it.

use std::ffi::CStr;
use std::io::{Error, IoSlice, Result};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;

fn succeeded(result: i32) -> Result<i32> {
    match result {
        -1 => Err(Error::last_os_error()),
        result => Ok(result),
    }
}

/// `size` bytes of it, and its bell, which has been rung `rung` times.
pub fn make(name: &CStr, size: usize, rung: u32, kind: i32) -> Result<(OwnedFd, OwnedFd)> {
    // SAFETY: each call makes a file that nothing else owns yet. Sealed, so
    // that the game can't make it shorter while it's read here.
    unsafe {
        let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
        let memory = succeeded(libc::memfd_create(name.as_ptr(), flags))?;
        let memory = OwnedFd::from_raw_fd(memory);
        succeeded(libc::ftruncate(memory.as_raw_fd(), size as libc::off_t))?;
        let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
        succeeded(libc::fcntl(memory.as_raw_fd(), libc::F_ADD_SEALS, seals))?;
        let bell = libc::eventfd(rung, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK | kind);
        Ok((memory, OwnedFd::from_raw_fd(succeeded(bell)?)))
    }
}

pub fn map(memory: &OwnedFd, size: usize) -> Result<NonNull<u8>> {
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

pub fn ring(bell: &OwnedFd) {
    let one = 1_u64;
    // SAFETY: eight bytes from a number that's there. Full is as good as rung,
    // so what it returns doesn't matter.
    unsafe {
        libc::write(bell.as_raw_fd(), (&raw const one).cast(), 8);
    }
}

/// Hands `files` to the game, with `number`.
pub fn give(game: &UnixStream, number: u32, files: [&OwnedFd; 2]) -> Result<()> {
    let number = number.to_le_bytes();
    let words = [IoSlice::new(&number)];
    let files = files.map(AsRawFd::as_raw_fd);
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
        match libc::sendmsg(game.as_raw_fd(), &raw const message, libc::MSG_NOSIGNAL) {
            4 => Ok(()),
            _ => Err(Error::last_os_error()),
        }
    }
}
