//! The line a game has to Frogspawn for its sound and camera, as both ends know
//! it: how it's asked for, and the memory they share, with a bell to ring
//! about it. Frogspawn's end is `frogspawn-sound`. The game's are
//! `frogspawn-alsa` and `frogspawn-camera`.

use std::ffi::CStr;
use std::fs::OpenOptions;
use std::io::{Error, ErrorKind, IoSlice, IoSliceMut, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::ptr::NonNull;
use std::time::Duration;

/// The first of the six numbers a game asks with: for a sound or a camera.
pub const SOUND: u32 = u32::from_le_bytes(*b"FRG1");
pub const CAMERA: u32 = u32::from_le_bytes(*b"FRG2");

/// Where things are in the memory of a sound: how many frames were written and
/// read, where it began, whether it runs, and the frames.
pub mod sound {
    pub const WRITTEN: usize = 0;
    pub const READ: usize = 64;
    pub const BASE: usize = 128;
    pub const RUNNING: usize = 132;
    pub const FRAMES: usize = 4096;
}

/// Where things are in the memory of a camera: a state and a number for each
/// picture, whether it runs, and the pictures.
pub mod camera {
    pub const COUNT: usize = 4;
    pub const EACH: usize = 64;
    pub const NUMBER: usize = 4;
    pub const RUNNING: usize = 512;
    pub const PICTURES: usize = 4096;
    /// The states: the game's, waiting to be filled, and full.
    pub const GAMES: u32 = 0;
    pub const WAITING: u32 = 1;
    pub const FULL: u32 = 2;

    /// What each picture takes: two bytes a pixel, in whole pages.
    pub fn room(width: usize, height: usize) -> usize {
        (width * height * 2).next_multiple_of(4096)
    }
}

/// Calls Frogspawn, from a game.
pub fn call() -> Result<UnixStream> {
    let path = std::env::var_os("FROGSPAWN_SOUND").ok_or(ErrorKind::NotFound)?;
    let path = Path::new(&path);
    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(ErrorKind::NotFound.into());
    };
    // It may be longer than a socket's path has room for, so it's found by its
    // folder.
    let flags = libc::O_PATH | libc::O_DIRECTORY;
    let folder = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(folder)?;
    let by = format!("/proc/self/fd/{}", folder.as_raw_fd());
    let line = UnixStream::connect(Path::new(&by).join(name))?;
    line.set_read_timeout(Some(Duration::from_secs(5)))?;
    Ok(line)
}

/// Asks for a sound or a camera. What comes back is `give`'s: a number, the
/// memory and its bell.
pub fn ask(mut line: &UnixStream, words: [u32; 6]) -> Result<(u32, [OwnedFd; 2])> {
    let words: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
    line.write_all(&words)?;
    take(line)
}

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

/// What `give` sent.
pub fn take(line: &UnixStream) -> Result<(u32, [OwnedFd; 2])> {
    let mut number = [0; 4];
    let mut words = [IoSliceMut::new(&mut number)];
    let mut room = [0_u64; 8];
    // SAFETY: a message with one part and room for one header, all of which
    // outlive the call. The files are new, so nothing else owns them.
    unsafe {
        let mut message: libc::msghdr = std::mem::zeroed();
        message.msg_iov = words.as_mut_ptr().cast();
        message.msg_iovlen = 1;
        message.msg_control = room.as_mut_ptr().cast();
        message.msg_controllen = libc::CMSG_SPACE(size_of::<[i32; 2]>() as u32) as _;
        let flags = libc::MSG_CMSG_CLOEXEC;
        let came = libc::recvmsg(line.as_raw_fd(), &raw mut message, flags);
        if came < 0 {
            return Err(Error::last_os_error());
        }
        let header = libc::CMSG_FIRSTHDR(&raw const message);
        if came != 4
            || header.is_null()
            || (*header).cmsg_type != libc::SCM_RIGHTS
            || (*header).cmsg_len as usize != libc::CMSG_LEN(size_of::<[i32; 2]>() as u32) as usize
        {
            return Err(ErrorKind::InvalidData.into());
        }
        let files = libc::CMSG_DATA(header).cast::<[i32; 2]>().read_unaligned();
        Ok((
            u32::from_le_bytes(number),
            files.map(|file| OwnedFd::from_raw_fd(file)),
        ))
    }
}
