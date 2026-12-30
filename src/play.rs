//! Running a game in a sandbox of its own, inside Frogspawn's.
//!
//! The game can use the graphics card, the internet and its installation's
//! `game` folder, and read the shared game files. It can't see the account, the other
//! installations, the desktop or its windows. Its one way to a display is the
//! connection it's given, to Frogspawn's own, and its one way to be heard is
//! `sound`, in the folder it unpacks its libraries to.

use crate::links::Links;
use frogspawn_core::Error;
use frogspawn_core::fetch::Progress;
use frogspawn_core::installation::Installation;
use frogspawn_core::launch::{Place, Player, command};
use frogspawn_core::loader::Step;
use frogspawn_core::prepare::Ready;
use frogspawn_core::store::Store;
use frogspawn_sound::{Line, May, Sense};
use std::io::Write as _;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

const BOX: &str = "/app/libexec/frogspawn-box";
const WINDOW_LIBRARY: &str = "/app/lib/frogspawn/libglfw-frogspawn.so";
/// Has a camera seem to be there, for mods that look for one.
const CAMERA: &str = "/app/lib/frogspawn/libcamera-frogspawn.so";
const SOUND_DEVICES: &str = "/app/lib/frogspawn/sound.conf";
/// The socket its sound goes through.
const SOUND: &str = "sound";
/// The one it sends links to (`links.rs`).
const LINKS: &str = "links";

/// What a game may use of the microphone and the camera, which can change as
/// it's played, and what's to be done when it wants one it may not have.
pub type Uses = (May, Box<dyn Fn(Sense) + Send + Sync>);
/// Told each link the game would open.
pub type Opens = Box<dyn Fn(String) + Send>;

/// Runs it to its end. Whether that went well.
#[allow(clippy::too_many_arguments)]
pub fn run(
    store: &Store,
    one: &Installation,
    ready: &Ready,
    player: &Player,
    place: &Place,
    (display, (wide, high)): (OwnedFd, (i32, i32)),
    uses: Uses,
    opens: Opens,
    progress: &Progress,
) -> Result<bool, Box<dyn std::error::Error>> {
    let game = command(store, one, ready, player, place, Path::new(WINDOW_LIBRARY))?;
    std::fs::create_dir_all(&game.folder)?;
    // What it left the last time: libraries it unpacks again as it starts.
    let _ = std::fs::remove_dir_all(&game.natives);
    for part in ["java", "jna", "lwjgl", "netty"] {
        std::fs::create_dir_all(game.natives.join(part))?;
    }
    // Older versions write the player's pass in it.
    let log = one.folder(store).join("log.txt");
    let _ = std::fs::remove_file(&log);
    let mut make = std::fs::OpenOptions::new();
    let log = make.write(true).create_new(true).mode(0o600).open(log)?;
    let (may, asks) = uses;
    let line = Line::open(&game.natives, SOUND, &one.name, may, asks, camera);
    if let Err(error) = &line {
        log::warn!("It’ll be silent: {error}");
    }

    let links = Links::open(&game.natives, LINKS, opens);
    if let Err(error) = &links {
        log::warn!("Its links won’t open: {error}");
    }

    let args = game.natives.join("arguments");
    let mut make = std::fs::OpenOptions::new();
    let mut file = make.write(true).create_new(true).mode(0o600).open(&args)?;
    file.write_all(&game.hidden.words)?;
    drop(file);

    let path = |option: &str, path: &Path| {
        let mut words = std::ffi::OsString::from(option);
        words.push(path);
        words
    };
    let mut boxed = Command::new("flatpak-spawn");
    boxed
        .args(["--sandbox", "--watch-bus"])
        .args(left_out())
        .arg("--sandbox-flag=share-gpu")
        .arg(path("--sandbox-expose-path=", &game.folder))
        .arg(path("--sandbox-expose-path=", &game.natives))
        .arg(path("--sandbox-expose-path-ro=", &game.reads))
        .arg(path("--directory=", &game.folder))
        .arg("--env=XDG_SESSION_TYPE=wayland")
        .arg(format!("--env=FROGSPAWN_SIZE={wide}x{high}"))
        .arg(path("--env=FROGSPAWN_SOUND=", &game.natives.join(SOUND)))
        .arg(path("--env=FROGSPAWN_LINKS=", &game.natives.join(LINKS)))
        .arg(format!("--env=ALSA_CONFIG_PATH={SOUND_DEVICES}"))
        .arg(format!("--env=LD_PRELOAD={CAMERA}"))
        // OpenAL would look for others first.
        .arg("--env=ALSOFT_DRIVERS=alsa");
    for (name, value) in &game.env {
        boxed.arg(path(&format!("--env={name}="), Path::new(value)));
    }
    boxed.arg(BOX).arg(&game.program);
    boxed.args(&game.args).arg(path(game.hidden.mark, &args));
    // The portal forwards standard descriptors into the nested sandbox.
    // Keep our end out of every subprocess (UnixStream::pair is CLOEXEC).
    // The box redirects Java's stdout to the same log as stderr.
    let (control, remote) = UnixStream::pair()?;
    boxed
        // It goes to the game, and to nothing else that starts meanwhile.
        .stdin(display)
        .stdout(OwnedFd::from(remote))
        .stderr(log);
    let _owners = frogspawn_core::worlds::owner::prepare(store, one, place, &player.id)?;
    let mut captures = crate::screenshots::watch(store, one);
    let child = boxed.spawn()?;
    // Only the game has the connection from here on.
    drop(boxed);
    let ended = watch(child, progress, Some(control), || {
        if let Some(watch) = &mut captures {
            watch();
        }
    });
    let _ = std::fs::remove_file(&args);
    Ok(ended? || progress.check().is_err())
}

/// Has a sandbox start without what a game may not see. What the desktop has
/// that Frogspawn hasn't is left out inside, by `frogspawn-box`.
fn left_out() -> impl Iterator<Item = std::ffi::OsString> {
    let all = std::env::vars_os().filter(|(name, _)| !frogspawn_box::may_see(name));
    let display = ["DISPLAY", "WAYLAND_DISPLAY"].map(std::ffi::OsString::from);
    let names = all.map(|(name, _)| name).chain(display);
    names.map(|name| {
        let mut word = std::ffi::OsString::from("--unset-env=");
        word.push(name);
        word
    })
}

/// A way to the camera from the desktop, which asks whoever plays the first
/// time Frogspawn wants one.
fn camera() -> std::io::Result<OwnedFd> {
    use skaera::portal;
    portal::wait(portal::camera()).map_err(std::io::Error::other)
}

/// Runs a program that comes with a mod loader, in a sandbox with nothing
/// but the files it's for: no internet, no graphics card, no sound.
pub fn step(step: &Step, progress: &Progress) -> frogspawn_core::Result<()> {
    let path = |option: &str, path: &Path| {
        let mut words = std::ffi::OsString::from(option);
        words.push(path);
        words
    };
    let done = Command::new("flatpak-spawn")
        .args(["--sandbox", "--watch-bus", "--no-network"])
        .args(left_out())
        .arg(path("--sandbox-expose-path=", &step.writes))
        .arg(path("--sandbox-expose-path-ro=", &step.reads))
        .arg(path("--directory=", &step.writes))
        .arg(&step.program)
        .args(&step.args)
        .stdin(Stdio::null())
        .spawn()
        .and_then(|child| watch(child, progress, None, || {}));
    progress.check()?;
    match done? {
        true => Ok(()),
        false => Err(Error::Unknown(
            "the mod loader’s own setup failed".to_owned(),
        )),
    }
}

/// The game closes normally through its display. Only startup cancellation
/// and an explicit force stop set the game's stop flag. Wait for the box
/// to reap Java before restoring world metadata or starting another game.
fn watch(
    mut child: Child,
    progress: &Progress,
    mut control: Option<UnixStream>,
    mut tick: impl FnMut(),
) -> std::io::Result<bool> {
    let mut stopping = None;
    loop {
        tick();
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if progress.check().is_err() {
            if let Some(mut socket) = control.take() {
                let _ = socket.write_all(b"!");
                stopping = Some(std::time::Instant::now());
            } else if stopping.is_none_or(|since| since.elapsed() > Duration::from_secs(10)) {
                // Loader setup has no box. Also handle a stuck portal.
                child.kill()?;
                child.wait()?;
                return Ok(false);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
