//! The game's end of the line its camera comes through: a `/dev/video0` that
//! isn't there, for mods that show whoever plays. Loaded before the C library,
//! whose few functions that a camera is used with are looked at here first.
//! The other end is `frogspawn-sound`.
//!
//! Every program in the game's sandbox opens and closes its files through
//! here, some of them between two processes. So whatever isn't our camera goes
//! straight to the kernel: nothing is locked for it, and no memory is needed.

#![allow(clippy::missing_safety_doc)]

mod camera;
mod video;

use camera::{Camera, Result};
use libc::{
    AT_FDCWD, EAGAIN, EBADF, EBUSY, ENOENT, MAP_FAILED, O_CLOEXEC, O_CREAT, O_DIRECTORY,
    O_NONBLOCK, O_TMPFILE, POLLIN, c_char, c_int, c_long, c_uint, c_ulong, c_void, off_t, syscall,
};
use std::ffi::CStr;
use std::os::fd::RawFd;
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

const NAME: &CStr = c"/dev/video0";
const MOST: usize = 8;

/// Which file is which camera. Known without the lock.
struct Open {
    /// Its file, or 0. Nothing here is ever the first one a program has.
    file: AtomicI32,
    /// Whose it is. A program that's being started has it too for a moment.
    owner: AtomicI32,
    waits: AtomicI32,
}

static OPEN: [Open; MOST] = [const {
    Open {
        file: AtomicI32::new(0),
        owner: AtomicI32::new(0),
        waits: AtomicI32::new(0),
    }
}; MOST];
static CAMERAS: Mutex<[Option<Camera>; MOST]> = Mutex::new([const { None }; MOST]);

fn find(file: RawFd) -> Option<usize> {
    if file <= 0 {
        return None;
    }
    OPEN.iter()
        .position(|one| one.file.load(Ordering::Acquire) == file)
}

fn cameras() -> MutexGuard<'static, [Option<Camera>; MOST]> {
    CAMERAS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Does something with an open camera.
fn with<T>(file: RawFd, what: impl FnOnce(&mut Camera) -> Result<T>) -> Result<T> {
    let mut cameras = cameras();
    let camera = find(file).and_then(|at| cameras[at].as_mut());
    what(camera.ok_or(EBADF)?)
}

/// As the C library says that something went wrong.
fn said(result: Result<c_int>) -> c_int {
    result.unwrap_or_else(|why| {
        // SAFETY: each thread has its own.
        unsafe { *libc::__errno_location() = why };
        -1
    })
}

fn open_camera(flags: c_int) -> Result<c_int> {
    if std::env::var_os("FROGSPAWN_SOUND").is_none() {
        return Err(ENOENT);
    }
    let mut cameras = cameras();
    let free = cameras.iter().position(Option::is_none).ok_or(EBUSY)?;
    let closes = if flags & O_CLOEXEC != 0 {
        libc::EFD_CLOEXEC
    } else {
        0
    };
    // SAFETY: only numbers.
    let file = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | closes) };
    if file <= 0 {
        return Err(EBUSY);
    }
    cameras[free] = Some(Camera::new(file));
    let one = &OPEN[free];
    one.owner
        .store(std::process::id() as i32, Ordering::Relaxed);
    one.waits
        .store((flags & O_NONBLOCK == 0).into(), Ordering::Relaxed);
    one.file.store(file, Ordering::Release);
    Ok(file)
}

/// The oldest picture. Waits for it without the lock, so that another thread
/// can stop it.
fn take(file: RawFd, into: *mut c_void) -> Result<c_int> {
    loop {
        match with(file, |camera| camera.take(into)) {
            Err(EAGAIN)
                if find(file).is_some_and(|at| OPEN[at].waits.load(Ordering::Relaxed) != 0) =>
            {
                let mut one = libc::pollfd {
                    fd: file,
                    events: POLLIN,
                    revents: 0,
                };
                // SAFETY: one entry, which outlives the call.
                unsafe { libc::poll(&raw mut one, 1, 100) };
            }
            done => return done.map(|()| 0),
        }
    }
}

unsafe fn opens(folder: c_int, path: *const c_char, flags: c_int, mode: c_uint) -> c_int {
    // SAFETY: as the C library's own.
    unsafe {
        if !path.is_null() && CStr::from_ptr(path) == NAME {
            return said(open_camera(flags));
        }
        syscall(libc::SYS_openat, folder, path, flags, mode) as c_int
    }
}

/// Whether a file's mode comes after the flags.
fn makes(flags: c_int) -> bool {
    flags & (O_CREAT | (O_TMPFILE & !O_DIRECTORY)) != 0
}

// What the C library has, but for our camera.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn open(path: *const c_char, flags: c_int, mut rest: ...) -> c_int {
    unsafe {
        let mode = if makes(flags) { rest.next_arg() } else { 0 };
        opens(AT_FDCWD, path, flags, mode)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn open64(path: *const c_char, flags: c_int, mut rest: ...) -> c_int {
    unsafe {
        let mode = if makes(flags) { rest.next_arg() } else { 0 };
        opens(AT_FDCWD, path, flags, mode)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openat(
    folder: c_int,
    path: *const c_char,
    flags: c_int,
    mut rest: ...
) -> c_int {
    unsafe {
        let mode = if makes(flags) { rest.next_arg() } else { 0 };
        opens(folder, path, flags, mode)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openat64(
    folder: c_int,
    path: *const c_char,
    flags: c_int,
    mut rest: ...
) -> c_int {
    unsafe {
        let mode = if makes(flags) { rest.next_arg() } else { 0 };
        opens(folder, path, flags, mode)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __open_2(path: *const c_char, flags: c_int) -> c_int {
    unsafe { opens(AT_FDCWD, path, flags, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn __open64_2(path: *const c_char, flags: c_int) -> c_int {
    unsafe { opens(AT_FDCWD, path, flags, 0) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn close(file: c_int) -> c_int {
    // Closing its own copy of the file is all another process does: this memory
    // may still be ours.
    if let Some(at) = find(file)
        && OPEN[at].owner.load(Ordering::Relaxed) == std::process::id() as i32
    {
        let mut cameras = cameras();
        if let Some(at) = find(file) {
            OPEN[at].file.store(0, Ordering::Release);
            cameras[at] = None;
        }
    }
    unsafe { syscall(libc::SYS_close, file) as c_int }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn ioctl(file: c_int, what: c_ulong, mut rest: ...) -> c_int {
    let given: *mut c_void = unsafe { rest.next_arg() };
    if find(file).is_none() {
        return unsafe { syscall(libc::SYS_ioctl, file, what, given) as c_int };
    }
    // Some have it as a number with a sign.
    said(match what as u32 {
        video::DQBUF => take(file, given),
        what => with(file, |camera| camera.control(what, given)).map(|()| 0),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap(
    at: *mut c_void,
    size: usize,
    may: c_int,
    flags: c_int,
    file: c_int,
    from: off_t,
) -> *mut c_void {
    let map = |file: c_int, from: off_t| -> c_long {
        unsafe { syscall(libc::SYS_mmap, at, size, may, flags, file, from) }
    };
    if find(file).is_none() {
        return map(file, from) as *mut c_void;
    }
    // While it's locked, or the memory could go in between.
    let mapped = with(file, |camera| {
        let (memory, from) = camera.mapped(size, from)?;
        Ok(map(memory, from))
    });
    match mapped {
        Ok(mapped) => mapped as *mut c_void,
        Err(why) => {
            said(Err(why));
            MAP_FAILED
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn mmap64(
    at: *mut c_void,
    size: usize,
    may: c_int,
    flags: c_int,
    file: c_int,
    from: off_t,
) -> *mut c_void {
    unsafe { mmap(at, size, may, flags, file, from) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frogspawn_sound::{Line, May};
    use std::io::Error;
    use video::*;

    /// As a program that shows a camera does it. The functions above are this
    /// test's own as well, for every file it opens.
    #[test]
    fn a_program_sees_black_till_its_allowed() {
        let folder = tempfile::tempdir().unwrap();
        let wrong = || Error::last_os_error().raw_os_error().unwrap();
        unsafe {
            assert_eq!(open(NAME.as_ptr(), 0), -1);
            assert_eq!(wrong(), ENOENT);
            // SAFETY: the only test here that has to do with it.
            std::env::set_var("FROGSPAWN_SOUND", folder.path().join("sound"));
        }
        let refuse = || Err(std::io::ErrorKind::NotFound.into());
        let line = Line::open(
            folder.path(),
            "sound",
            "Test",
            May::default(),
            |_| {},
            refuse,
        );
        let line = line.unwrap();
        let ask = |file, what: u32, with: *mut c_void| unsafe { ioctl(file, what.into(), with) };

        for _ in 0..20 {
            let file = unsafe { open(NAME.as_ptr(), O_CLOEXEC) };
            assert!(file > 0);
            let mut format = Format {
                kind: CAPTURE,
                ..Format::empty()
            };
            (format.picture.width, format.picture.height) = (321, 9000);
            assert_eq!(ask(file, S_FMT, (&raw mut format).cast()), 0);
            assert_eq!((format.picture.width, format.picture.height), (320, 1080));
            let mut on = 1_i32;
            assert_eq!(ask(file, STREAMON, (&raw mut on).cast()), -1);
            let mut some = RequestBuffers {
                count: 2,
                kind: CAPTURE,
                memory: SHARED,
                ..RequestBuffers::empty()
            };
            assert_eq!(ask(file, REQBUFS, (&raw mut some).cast()), 0);
            assert_eq!(some.count, 4);
            let mut at = Vec::new();
            for index in 0..some.count {
                let mut one = Buffer {
                    index,
                    kind: CAPTURE,
                    memory: SHARED,
                    ..Buffer::empty()
                };
                assert_eq!(ask(file, QUERYBUF, (&raw mut one).cast()), 0);
                let (may, length) = (libc::PROT_READ, one.length as usize);
                let from = one.from as off_t;
                let map = |length, from| unsafe {
                    mmap(
                        std::ptr::null_mut(),
                        length,
                        may,
                        libc::MAP_SHARED,
                        file,
                        from,
                    )
                };
                // Nothing but the pictures.
                assert_eq!(map(length * 5, 0), MAP_FAILED);
                assert_eq!(map(length, -4096), MAP_FAILED);
                at.push((map(length, from), length));
                assert_ne!(at.last().unwrap().0, MAP_FAILED);
                assert_eq!(ask(file, QBUF, (&raw mut one).cast()), 0);
                assert_eq!(ask(file, QBUF, (&raw mut one).cast()), -1);
            }
            assert_eq!(ask(file, STREAMON, (&raw mut on).cast()), 0);
            let mut one = Buffer::empty();
            assert_eq!(ask(file, DQBUF, (&raw mut one).cast()), 0);
            assert_eq!((one.used, one.number), (320 * 1080 * 2, 1));
            let first = unsafe { at[one.index as usize].0.cast::<[u8; 4]>().read() };
            assert_eq!(first, [16, 128, 16, 128]);
            assert_eq!(ask(file, 0x1234, (&raw mut one).cast()), -1);
            assert_eq!(wrong(), libc::ENOTTY);
            unsafe {
                for (at, length) in at {
                    libc::munmap(at, length);
                }
                assert_eq!(close(file), 0);
                assert_eq!(close(file), -1);
            }
            assert!(find(file).is_none());
        }
        drop(line);
    }
}
