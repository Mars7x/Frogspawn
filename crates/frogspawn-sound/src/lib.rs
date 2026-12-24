//! What a game is heard through, and hears with.
//!
//! PipeWire's own socket would let a game hear and see everything: other
//! programs, the camera, the screen. So a game never gets that. It gets a
//! line to here, which carries its own sound and nothing else, and this plays
//! it through PipeWire. A game that wants the microphone is only given silence
//! till whoever plays says it may listen.
//!
//! The game's end is `native/sound.c`, which every program that knows ALSA
//! finds by itself. Each sound it opens is a connection: a [`Request`], then
//! memory both sides see ([`ring`]) and a bell that's rung as it's used.

mod pipewire;
mod ring;

use pipewire::Stream;
use ring::{Format, Ring};
use std::fs::File;
use std::io::{Error, ErrorKind, Read, Result};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// How many sounds one game may have open at once.
const MOST: usize = 16;
/// How often a line looks whether anything's changed, and how often it moves
/// along with nothing to play it.
const LOOK: Duration = Duration::from_millis(200);
const STEP: Duration = Duration::from_millis(10);
/// How long till PipeWire is tried again.
const AGAIN: Duration = Duration::from_secs(1);

/// The line one game has, till it's dropped.
pub struct Line {
    over: Arc<AtomicBool>,
}

/// What all of a game's sounds go by.
struct Rules {
    /// What it's called in the desktop's sound settings.
    name: String,
    /// Whether it may hear the microphone.
    hears: Arc<AtomicBool>,
    /// Called when it first wants to, and may not.
    asks: Box<dyn Fn() + Send + Sync>,
    asked: AtomicBool,
    over: Arc<AtomicBool>,
    open: AtomicUsize,
}

impl Line {
    /// Opens it as the socket `name` in `folder`.
    pub fn open(
        folder: &Path,
        socket: &str,
        name: &str,
        hears: Arc<AtomicBool>,
        asks: impl Fn() + Send + Sync + 'static,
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
            hears,
            asks: Box::new(asks),
            asked: AtomicBool::new(false),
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
                                log::warn!("A sound couldn’t be opened: {error}");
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

/// One sound, from its game opening it till that closes it.
fn serve(rules: &Rules, mut game: UnixStream) -> Result<()> {
    game.set_read_timeout(Some(AGAIN))?;
    let mut words = [0; 24];
    game.read_exact(&mut words)?;
    let (words, _) = words.as_chunks::<4>();
    let words = std::array::from_fn(|at| u32::from_le_bytes(words[at]));
    let request = Request::read(words).ok_or_else(|| Error::from(ErrorKind::InvalidData))?;
    let ring = Arc::new(Ring::new(request.hears, request.format, request.buffer)?);
    ring.give(&game)?;

    let mut stream: Option<Stream> = None;
    let mut tried: Option<Instant> = None;
    let mut last = Instant::now();
    while !rules.over.load(Ordering::Relaxed) {
        // It says nothing more: this is it closing the sound.
        if ready(game.as_raw_fd(), if stream.is_some() { LOOK } else { STEP }) {
            break;
        }
        let may = !request.hears || rules.hears.load(Ordering::Relaxed);
        if !may && ring.is_running() && !rules.asked.swap(true, Ordering::Relaxed) {
            (rules.asks)();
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
    }

    #[test]
    fn the_microphone_is_asked_for_and_silent_till_then() {
        let folder = tempfile::tempdir().unwrap();
        let (told, asked) = std::sync::mpsc::channel();
        let hears = Arc::new(AtomicBool::new(false));
        let line = Line::open(folder.path(), "sound", "Test", hears, move || {
            told.send(()).unwrap();
        });
        let line = line.unwrap();
        let mut game = UnixStream::connect(folder.path().join("sound")).unwrap();
        game.write_all(&numbers([HELLO, 1, 0, 1, 48_000, 960]))
            .unwrap();
        let ring = Ring::taken(&game, true, 1).unwrap();
        // Opening it isn't listening yet.
        assert!(asked.recv_timeout(Duration::from_millis(100)).is_err());
        ring.run(true);
        asked.recv_timeout(Duration::from_secs(5)).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let heard = ring.waiting();
        assert!(heard > 0);
        assert!(ring.all().iter().all(|byte| *byte == 0));
        drop(line);
    }
}
