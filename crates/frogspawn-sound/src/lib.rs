//! What a game is heard through, and hears and sees with.
//!
//! PipeWire's own socket would let a game hear and see everything: other
//! programs, the camera, the screen. So a game never gets that. It gets a
//! line to here, which carries its own sound and nothing else, and this plays
//! it through PipeWire. A game that wants the microphone or the camera is only
//! given silence, or black, till whoever plays says it may have it.
//!
//! The game's end is `native/sound.c`, which every program that knows ALSA
//! finds by itself, and `native/camera.c`, which has `/dev/video0` seem to be
//! there. Each sound or camera it opens is a connection: a [`Request`], then
//! memory both sides see ([`ring`], [`frames`]) and a bell that's rung as it's
//! used.

mod camera;
mod frames;
mod picture;
mod pipewire;
mod ring;
mod shared;

use camera::Camera;
use frames::Frames;
use pipewire::Stream;
use ring::{Format, Ring};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsRawFd, OwnedFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// How many sounds one game may have open at once.
const MOST: usize = 16;
/// How often a line looks whether anything's changed, and how often it moves
/// along with nothing to play it.
const LOOK: Duration = Duration::from_millis(200);
const STEP: Duration = Duration::from_millis(10);
/// How long till PipeWire is tried again.
const AGAIN: Duration = Duration::from_secs(1);

/// What a game may only have once it's allowed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sense {
    Microphone,
    Camera,
}

/// Whether it may, which can change as it's played.
#[derive(Clone, Debug, Default)]
pub struct May([Arc<AtomicBool>; 2]);

impl May {
    pub fn have(&self, sense: Sense) -> bool {
        self.0[sense as usize].load(Ordering::Relaxed)
    }

    pub fn set(&self, sense: Sense, on: bool) {
        self.0[sense as usize].store(on, Ordering::Relaxed);
    }
}

/// The line one game has, till it's dropped.
pub struct Line {
    over: Arc<AtomicBool>,
}

/// What all of a game's sounds go by.
struct Rules {
    /// What it's called in the desktop's sound settings.
    name: String,
    may: May,
    /// Called when it first wants something it may not have.
    asks: Box<dyn Fn(Sense) + Send + Sync>,
    asked: May,
    /// Gets a way to the camera from the desktop, which may ask first.
    camera: Box<dyn Fn() -> Result<OwnedFd> + Send + Sync>,
    over: Arc<AtomicBool>,
    open: AtomicUsize,
}

impl Line {
    /// Opens it as the socket `name` in `folder`.
    pub fn open(
        folder: &Path,
        socket: &str,
        name: &str,
        may: May,
        asks: impl Fn(Sense) + Send + Sync + 'static,
        camera: impl Fn() -> Result<OwnedFd> + Send + Sync + 'static,
    ) -> Result<Line> {
        // A socket's path may only be short, so it's found by its folder.
        let folder = File::open(folder)?;
        let path = format!("/proc/self/fd/{}/{socket}", folder.as_raw_fd());
        let _ = std::fs::remove_file(&path);
        let door = UnixListener::bind(&path)?;
        door.set_nonblocking(true)?;
        let over = Arc::new(AtomicBool::new(false));
        let rules = Arc::new(Rules {
            name: name.to_owned(),
            may,
            asks: Box::new(asks),
            asked: May::default(),
            camera: Box::new(camera),
            over: over.clone(),
            open: AtomicUsize::new(0),
        });
        std::thread::Builder::new()
            .name("sound".to_owned())
            .spawn(move || {
                while !rules.over.load(Ordering::Relaxed) {
                    if !ready(door.as_raw_fd(), LOOK) {
                        continue;
                    }
                    let Ok((game, _)) = door.accept() else {
                        // It's tried again, but not without a rest.
                        std::thread::sleep(STEP);
                        continue;
                    };
                    if rules.open.fetch_add(1, Ordering::Relaxed) >= MOST {
                        rules.open.fetch_sub(1, Ordering::Relaxed);
                        continue;
                    }
                    let its = rules.clone();
                    let started = std::thread::Builder::new()
                        .name("one sound".to_owned())
                        .spawn(move || {
                            if let Err(error) = serve(&its, game) {
                                log::warn!("A sound or a camera couldn’t be opened: {error}");
                            }
                            its.open.fetch_sub(1, Ordering::Relaxed);
                        });
                    if started.is_err() {
                        rules.open.fetch_sub(1, Ordering::Relaxed);
                    }
                }
            })?;
        Ok(Line { over })
    }
}

impl Rules {
    /// Whether it may have `sense`. If not, that's asked for the first time
    /// it wants it.
    fn allows(&self, sense: Sense, wants: bool) -> bool {
        let may = self.may.have(sense);
        if !may && wants && !self.asked.0[sense as usize].swap(true, Ordering::Relaxed) {
            (self.asks)(sense);
        }
        may
    }
}

impl Drop for Line {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Relaxed);
    }
}

/// What the game's end says first, as six numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Request {
    /// Whether it wants to hear, not play.
    hears: bool,
    format: Format,
    /// How many frames it keeps at a time.
    buffer: u32,
}

const HELLO: u32 = u32::from_le_bytes(*b"FRG1");
const LOOKS: u32 = u32::from_le_bytes(*b"FRG2");

impl Request {
    fn read(words: [u32; 6]) -> Option<Request> {
        let [hello, hears, float, channels, rate, buffer] = words;
        let fits = hello == HELLO
            && hears <= 1
            && float <= 1
            && (1..=8).contains(&channels)
            && (4_000..=384_000).contains(&rate)
            && (16..=1 << 18).contains(&buffer);
        fits.then_some(Request {
            hears: hears == 1,
            format: Format {
                float: float == 1,
                channels,
                rate,
            },
            buffer,
        })
    }
}

/// Whether there's something to read there within `wait`, or it's closed.
fn ready(fd: RawFd, wait: Duration) -> bool {
    let mut one = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one entry, which outlives the call.
    unsafe { libc::poll(&raw mut one, 1, wait.as_millis() as i32) > 0 }
}

/// One sound or camera, from its game opening it till that closes it.
fn serve(rules: &Arc<Rules>, mut game: UnixStream) -> Result<()> {
    game.set_read_timeout(Some(AGAIN))?;
    let mut words = [0; 24];
    game.read_exact(&mut words)?;
    let (words, _) = words.as_chunks::<4>();
    let words = std::array::from_fn(|at| u32::from_le_bytes(words[at]));
    let wrong = || Error::from(ErrorKind::InvalidData);
    if words[0] == LOOKS {
        return show(rules, &game, View::read(words).ok_or_else(wrong)?);
    }
    let request = Request::read(words).ok_or_else(wrong)?;
    let ring = Arc::new(Ring::new(request.hears, request.format, request.buffer)?);
    ring.give(&game)?;

    let mut stream: Option<Stream> = None;
    let mut tried: Option<Instant> = None;
    let mut last = Instant::now();
    while !rules.over.load(Ordering::Relaxed) {
        // It says nothing more: this is it closing the sound.
        let rests = stream.is_some() || !ring.is_running();
        if ready(game.as_raw_fd(), if rests { LOOK } else { STEP }) {
            break;
        }
        // The microphone is only open while the game records.
        let running = ring.is_running();
        let may = !request.hears || rules.allows(Sense::Microphone, running) && running;
        if !may {
            tried = None;
        }
        if stream
            .as_ref()
            .is_some_and(|stream| !may || stream.failed())
        {
            stream = None;
            last = Instant::now();
        }
        if may && stream.is_none() && tried.is_none_or(|tried| tried.elapsed() > AGAIN) {
            tried = Some(Instant::now());
            match Stream::open(&rules.name, ring.clone(), request.buffer) {
                Ok(opened) => stream = Some(opened),
                Err(error) => log::warn!("PipeWire can’t be reached: {error}"),
            }
        }
        // With nobody to play it or to hear, time still passes.
        if stream.is_none() {
            let passed = last.elapsed().as_secs_f64() * f64::from(request.format.rate);
            let frames = passed as u32;
            last += Duration::from_secs_f64(f64::from(frames) / f64::from(request.format.rate));
            ring.pass(frames);
        }
    }
    Ok(())
}

/// A camera as the game's end asks for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct View {
    width: usize,
    height: usize,
    /// Pictures a second.
    rate: u32,
}

impl View {
    fn read(words: [u32; 6]) -> Option<View> {
        let [hello, width, height, rate, ..] = words;
        let fits = hello == LOOKS
            && (16..=1920).contains(&width)
            && (16..=1920).contains(&height)
            && width % 2 == 0
            && height % 2 == 0
            && (1..=120).contains(&rate);
        fits.then_some(View {
            width: width as usize,
            height: height as usize,
            rate,
        })
    }
}

/// One camera, from its game opening it till that closes it.
fn show(rules: &Arc<Rules>, game: &UnixStream, view: View) -> Result<()> {
    let frames = Arc::new(Frames::new(view.width, view.height)?);
    frames.give(game)?;
    let each = Duration::from_secs(1) / view.rate;
    let mut camera: Option<Camera> = None;
    let mut way: Option<Receiver<Result<OwnedFd>>> = None;
    // Told no by the desktop. That isn't asked again and again.
    let mut refused = false;
    let mut tried: Option<Instant> = None;
    while !rules.over.load(Ordering::Relaxed) {
        let running = frames.is_running();
        if ready(game.as_raw_fd(), if running { each } else { LOOK }) {
            break;
        }
        let may = rules.allows(Sense::Camera, running) && running;
        // The desktop may still be asking: its answer is waited for, so it
        // never asks twice at once.
        if !may {
            camera = None;
        }
        if camera.as_ref().is_some_and(Camera::failed) {
            camera = None;
        }
        let waited = tried.is_none_or(|tried| tried.elapsed() > AGAIN);
        if may && camera.is_none() && way.is_none() && !refused && waited {
            tried = Some(Instant::now());
            // Whoever plays may have to answer the desktop first.
            let (tell, told) = channel();
            let rules = rules.clone();
            std::thread::Builder::new()
                .name("camera".to_owned())
                .spawn(move || {
                    let _ = tell.send((rules.camera)());
                })?;
            way = Some(told);
        }
        if let Some(answer) = way.as_ref().and_then(|way| way.try_recv().ok()) {
            way = None;
            if !may {
                refused |= answer.is_err();
                continue;
            }
            match answer.map(|way| Camera::open(way, frames.clone(), view.rate)) {
                Ok(Ok(opened)) => camera = Some(opened),
                Ok(Err(error)) => log::warn!("The camera can’t be opened: {error}"),
                Err(error) => {
                    log::warn!("The desktop won’t give the camera: {error}");
                    refused = true;
                }
            }
        }
        // Black till there's a picture, and if they stop.
        let last = camera.as_ref().and_then(Camera::last);
        if last.is_none_or(|last| last.elapsed() > AGAIN) {
            frames.put_black();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn numbers(words: [u32; 6]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    #[test]
    fn only_sound_is_opened() {
        let fine = [HELLO, 0, 1, 2, 48_000, 1024];
        assert!(Request::read(fine).is_some());
        for (at, wrong) in [(0, 1), (1, 2), (2, 7), (3, 0), (3, 9), (4, 1), (5, 1 << 30)] {
            let mut words = fine;
            words[at] = wrong;
            assert_eq!(Request::read(words), None);
        }
        let fine = [LOOKS, 640, 480, 30, 0, 0];
        assert!(View::read(fine).is_some());
        for (at, wrong) in [(0, 1), (1, 641), (1, 0), (2, 9000), (3, 0)] {
            let mut words = fine;
            words[at] = wrong;
            assert_eq!(View::read(words), None);
        }
    }

    #[test]
    fn the_microphone_is_asked_for_and_silent_till_then() {
        let folder = tempfile::tempdir().unwrap();
        let (told, asked) = std::sync::mpsc::channel();
        let asks = move |sense| told.send(sense).unwrap();
        let line = Line::open(
            folder.path(),
            "sound",
            "Test",
            May::default(),
            asks,
            || unreachable!(),
        );
        let line = line.unwrap();
        let mut game = UnixStream::connect(folder.path().join("sound")).unwrap();
        game.write_all(&numbers([HELLO, 1, 0, 1, 48_000, 960]))
            .unwrap();
        let ring = Ring::taken(&game, true, 1).unwrap();
        // Opening it isn't listening yet.
        assert!(asked.recv_timeout(Duration::from_millis(100)).is_err());
        ring.run(true);
        let sense = asked.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(sense, Sense::Microphone);
        std::thread::sleep(Duration::from_millis(100));
        let heard = ring.waiting();
        assert!(heard > 0);
        assert!(ring.all().iter().all(|byte| *byte == 0));
        drop(line);
    }
}
