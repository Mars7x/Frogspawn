//! One camera a program has open, and what it can be told.

use crate::video::*;
use frogspawn_line::camera::{COUNT, EACH, FULL, GAMES, NUMBER, PICTURES, RUNNING, WAITING, room};
use libc::{EAGAIN, EFAULT, EINVAL, EIO, ENOTTY, c_int, c_void};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU32, Ordering};

/// What a program is told went wrong: one of the C library's numbers.
pub type Result<T> = std::result::Result<T, c_int>;

const SIZES: [[u32; 2]; 6] = [
    [640, 480],
    [320, 240],
    [640, 360],
    [800, 600],
    [1280, 720],
    [1920, 1080],
];

pub struct Camera {
    /// The bell that's rung for each picture. The program has it open as its
    /// camera, so waiting for a picture works by itself.
    file: RawFd,
    width: u32,
    height: u32,
    rate: u32,
    pictures: Option<Pictures>,
}

/// The pictures it shares with Frogspawn, till it's dropped.
struct Pictures {
    /// The first page, with the numbers.
    at: NonNull<u8>,
    memory: OwnedFd,
    /// Open as long as it's wanted.
    _line: UnixStream,
}

// SAFETY: its page is only used through atomics.
unsafe impl Send for Pictures {}

impl Pictures {
    fn number(&self, at: usize) -> &AtomicU32 {
        // SAFETY: inside the first page, aligned, and mapped as long as `self`.
        unsafe { AtomicU32::from_ptr(self.at.add(at).as_ptr().cast()) }
    }

    fn state(&self, one: usize) -> &AtomicU32 {
        self.number(one * EACH)
    }

    fn full(&self) -> impl Iterator<Item = usize> {
        (0..COUNT).filter(|one| self.state(*one).load(Ordering::Acquire) == FULL)
    }
}

impl Drop for Pictures {
    fn drop(&mut self) {
        self.number(RUNNING).store(0, Ordering::Release);
        // SAFETY: mapped in `prepare`, and used by nothing any more.
        unsafe {
            libc::munmap(self.at.as_ptr().cast(), PICTURES);
        }
    }
}

/// What a program gave, which it means to be a `T`.
fn read<T: Plain>(with: *mut c_void) -> Result<T> {
    // SAFETY: as much as the kernel would read. Any bytes are fine.
    NonNull::new(with)
        .map(|with| unsafe { with.cast().read_unaligned() })
        .ok_or(EFAULT)
}

fn answer<T: Plain>(with: *mut c_void, what: T) -> Result<()> {
    // SAFETY: as much as the kernel would write.
    NonNull::new(with)
        .map(|with| unsafe { with.cast().write_unaligned(what) })
        .ok_or(EFAULT)
}

/// Goes on only if that's so.
fn only(so: bool) -> Result<()> {
    so.then_some(()).ok_or(EINVAL)
}

impl Camera {
    pub fn new(file: RawFd) -> Camera {
        Camera {
            file,
            width: 640,
            height: 480,
            rate: 30,
            pictures: None,
        }
    }

    /// What one picture takes in the memory.
    fn room(&self) -> usize {
        room(self.width as usize, self.height as usize)
    }

    /// Gets the memory for pictures of the size that's set.
    fn prepare(&mut self) -> Result<()> {
        let get = || {
            let line = frogspawn_line::call()?;
            let words = [
                frogspawn_line::CAMERA,
                self.width,
                self.height,
                self.rate,
                0,
                0,
            ];
            let (_, [memory, bell]) = frogspawn_line::ask(&line, words)?;
            let at = frogspawn_line::map(&memory, PICTURES)?;
            Ok((
                Pictures {
                    at,
                    memory,
                    _line: line,
                },
                bell,
            ))
        };
        let (pictures, bell) = get().map_err(|_: std::io::Error| EIO)?;
        // SAFETY: only numbers. The program's file becomes the bell.
        let put = unsafe {
            let closes = libc::fcntl(self.file, libc::F_GETFD) & libc::FD_CLOEXEC != 0;
            let keeps = if closes { libc::O_CLOEXEC } else { 0 };
            libc::dup3(bell.as_raw_fd(), self.file, keeps)
        };
        if put < 0 {
            return Err(EIO);
        }
        self.pictures = Some(pictures);
        Ok(())
    }

    /// Whether the bell had been rung.
    fn rung(&self) -> bool {
        let mut rung = 0_u64;
        // SAFETY: eight bytes, for which there's room.
        unsafe { libc::read(self.file, (&raw mut rung).cast(), 8) == 8 }
    }

    fn ring(&self) {
        let one = 1_u64;
        // SAFETY: eight bytes that are there. Full is as good as rung.
        unsafe { libc::write(self.file, (&raw const one).cast(), 8) };
    }

    fn stop(&self) {
        let Some(pictures) = &self.pictures else {
            return;
        };
        pictures.number(RUNNING).store(0, Ordering::Release);
        for one in 0..COUNT {
            pictures.state(one).store(GAMES, Ordering::Release);
        }
        while self.rung() {}
    }

    fn describe(&self, pictures: &Pictures, one: usize) -> Buffer {
        // SAFETY: only fills in the time.
        let now = unsafe {
            let mut now = std::mem::zeroed::<libc::timespec>();
            libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut now);
            now
        };
        let state = match pictures.state(one).load(Ordering::Acquire) {
            WAITING => QUEUED,
            FULL => DONE,
            _ => 0,
        };
        Buffer {
            index: one as u32,
            kind: CAPTURE,
            used: self.width * self.height * 2,
            flags: MAPPED | MONOTONIC | state,
            fields: NO_FIELDS,
            time: libc::timeval {
                tv_sec: now.tv_sec,
                tv_usec: now.tv_nsec / 1000,
            },
            number: pictures.number(one * EACH + NUMBER).load(Ordering::Relaxed),
            memory: SHARED,
            from: (one * self.room()) as _,
            length: self.room() as u32,
            ..Buffer::empty()
        }
    }

    /// The oldest picture that's full, or `EAGAIN`.
    pub fn take(&self, with: *mut c_void) -> Result<()> {
        let pictures = self.pictures.as_ref().ok_or(EINVAL)?;
        only(pictures.number(RUNNING).load(Ordering::Acquire) != 0)?;
        while self.rung() {
            let number = |one: usize| pictures.number(one * EACH + NUMBER).load(Ordering::Relaxed);
            // The numbers go round.
            let older = |a: &usize, b: &usize| (number(*a).wrapping_sub(number(*b)) as i32).cmp(&0);
            let Some(oldest) = pictures.full().min_by(older) else {
                continue;
            };
            pictures.state(oldest).store(GAMES, Ordering::Release);
            // It rang once for all that came: again, or the rest would each
            // wait for the next to come.
            if pictures.full().next().is_some() {
                self.ring();
            }
            return answer(with, self.describe(pictures, oldest));
        }
        Err(EAGAIN)
    }

    /// Where in the memory a program's own mapping of the pictures begins.
    pub fn mapped(&self, size: usize, from: i64) -> Result<(RawFd, i64)> {
        let pictures = self.pictures.as_ref().ok_or(EINVAL)?;
        // Past the numbers, and no further than its pictures.
        let end = usize::try_from(from)
            .ok()
            .and_then(|from| from.checked_add(size));
        only(end.is_some_and(|end| end <= self.room() * COUNT))?;
        Ok((pictures.memory.as_raw_fd(), from + PICTURES as i64))
    }

    /// A picture's size as it can be.
    fn fits(wanted: Pixels) -> (u32, u32) {
        (
            wanted.width.clamp(160, 1920) & !1,
            wanted.height.clamp(120, 1080) & !1,
        )
    }

    /// Everything a program can tell a camera or ask it, but for `take`.
    pub fn control(&mut self, what: u32, with: *mut c_void) -> Result<()> {
        match what {
            QUERYCAP => {
                let can = CAN_CAPTURE | CAN_STREAM;
                answer(
                    with,
                    Capability {
                        driver: text("frogspawn"),
                        card: text("Camera"),
                        bus: text("platform:frogspawn"),
                        version: 6 << 16,
                        can: can | CAN_SAY_FOR_DEVICE,
                        device_can: can,
                        ..Capability::empty()
                    },
                )
            }
            ENUMINPUT => {
                only(read::<Input>(with)?.index == 0)?;
                let one = Input {
                    name: text("Camera"),
                    kind: INPUT_IS_CAMERA,
                    ..Input::empty()
                };
                answer(with, one)
            }
            G_INPUT => answer(with, 0_i32),
            S_INPUT => only(read::<i32>(with)? == 0),
            ENUM_FMT => {
                let one: FormatDescription = read(with)?;
                only(one.index == 0 && one.kind == CAPTURE)?;
                answer(
                    with,
                    FormatDescription {
                        kind: CAPTURE,
                        description: text("YUYV 4:2:2"),
                        pixels: YUYV,
                        ..FormatDescription::empty()
                    },
                )
            }
            ENUM_FRAMESIZES => {
                let one: FrameSize = read(with)?;
                only(one.pixels == YUYV)?;
                let size = *SIZES.get(one.index as usize).ok_or(EINVAL)?;
                answer(
                    with,
                    FrameSize {
                        kind: DISCRETE,
                        size,
                        ..one
                    },
                )
            }
            ENUM_FRAMEINTERVALS => {
                let one: FrameInterval = read(with)?;
                only(one.index == 0 && one.pixels == YUYV)?;
                answer(
                    with,
                    FrameInterval {
                        kind: DISCRETE,
                        each: [1, 30],
                        ..one
                    },
                )
            }
            G_FMT | TRY_FMT | S_FMT => {
                let format: Format = read(with)?;
                only(format.kind == CAPTURE)?;
                let (width, height) = match what {
                    G_FMT => (self.width, self.height),
                    _ => Self::fits(format.picture),
                };
                if what == S_FMT {
                    if self.pictures.is_some() {
                        return Err(libc::EBUSY);
                    }
                    (self.width, self.height) = (width, height);
                }
                let picture = Pixels {
                    width,
                    height,
                    pixels: YUYV,
                    fields: NO_FIELDS,
                    row: width * 2,
                    size: width * height * 2,
                    colours: SRGB,
                    ..Pixels::empty()
                };
                answer(with, Format { picture, ..format })
            }
            G_PARM | S_PARM => {
                let some: StreamParameters = read(with)?;
                only(some.kind == CAPTURE)?;
                let [seconds, pictures] = some.each;
                if what == S_PARM
                    && pictures > 0
                    && let Some(rate) = pictures.checked_div(seconds)
                {
                    self.rate = rate.clamp(1, 60);
                }
                answer(
                    with,
                    StreamParameters {
                        can: CAN_SET_RATE,
                        mode: 0,
                        each: [1, self.rate],
                        extended: 0,
                        buffers: COUNT as u32,
                        reserved: [0; 4],
                        ..some
                    },
                )
            }
            REQBUFS => {
                let mut some: RequestBuffers = read(with)?;
                only(some.kind == CAPTURE && some.memory == SHARED)?;
                self.stop();
                self.pictures = None;
                if some.count > 0 {
                    self.prepare()?;
                    some.count = COUNT as u32;
                }
                answer(
                    with,
                    RequestBuffers {
                        can: CAN_SHARE,
                        ..some
                    },
                )
            }
            QUERYBUF | QBUF => {
                let buffer: Buffer = read(with)?;
                let pictures = self.pictures.as_ref().ok_or(EINVAL)?;
                let one = buffer.index as usize;
                only(buffer.kind == CAPTURE && one < COUNT)?;
                if what == QBUF {
                    let state = pictures.state(one);
                    only(state.load(Ordering::Acquire) == GAMES)?;
                    state.store(WAITING, Ordering::Release);
                }
                answer(with, self.describe(pictures, one))
            }
            STREAMON => {
                let pictures = self.pictures.as_ref().ok_or(EINVAL)?;
                pictures.number(RUNNING).store(1, Ordering::Release);
                Ok(())
            }
            STREAMOFF => {
                self.stop();
                Ok(())
            }
            QUERYCTRL | G_CTRL | S_CTRL => Err(EINVAL),
            _ => Err(ENOTTY),
        }
    }
}
