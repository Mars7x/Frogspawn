//! Running a game in a sandbox of its own, inside Frogspawn's.
//!
//! The game can use the graphics card, the internet and its installation's
//! `game` folder, and read the shared game files. It can't see the account, the other
//! installations, the desktop or its windows. Its one way to a display is the
//! connection it's given, to Frogspawn's own, and its one way to be heard is
//! `sound`, in the folder it unpacks its libraries to.

use frogspawn_core::Error;
use frogspawn_core::fetch::Progress;
use frogspawn_core::installation::Installation;
use frogspawn_core::launch::{Place, Player, command};
use frogspawn_core::loader::Step;
use frogspawn_core::prepare::Ready;
use frogspawn_core::store::Store;
use frogspawn_sound::Line;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

const BOX: &str = "/app/libexec/frogspawn-box";
const WINDOW_LIBRARY: &str = "/app/lib/frogspawn/libglfw-frogspawn.so";
const SOUND_DEVICES: &str = "/app/lib/frogspawn/sound.conf";
/// The socket its sound goes through.
const SOUND: &str = "sound";

/// Whether a game may listen to the microphone, which can change as it's
/// played, and what's to be done when it wants to and may not.
pub type Hears = (Arc<AtomicBool>, Box<dyn Fn() + Send + Sync>);

/// Runs it to its end. Whether that went well.
#[allow(clippy::too_many_arguments)]
pub fn run(
    store: &Store,
    one: &Installation,
    ready: &Ready,
    player: &Player,
    place: &Place,
    (display, (wide, high)): (OwnedFd, (i32, i32)),
    hears: Hears,
    progress: &Progress,
) -> Result<bool, Box<dyn std::error::Error>> {
    let game = command(store, one, ready, player, place, Path::new(WINDOW_LIBRARY))?;
    std::fs::create_dir_all(&game.folder)?;
    // What it left the last time: libraries it unpacks again as it starts.
    let _ = std::fs::remove_dir_all(&game.natives);
    for part in ["java", "jna", "lwjgl", "netty"] {
        std::fs::create_dir_all(game.natives.join(part))?;
    }
    let log = std::fs::File::create(one.folder(store).join("log.txt"))?;
    let (may, asks) = hears;
    let line = Line::open(&game.natives, SOUND, &one.name, may, asks);
    if let Err(error) = &line {
        log::warn!("It’ll be silent: {error}");
    }

    // The connection goes to the game, and to nothing else started here.
    rustix::io::fcntl_setfd(&display, rustix::io::FdFlags::empty())?;
    let number = display.as_raw_fd();
    let path = |option: &str, path: &Path| {
        let mut words = std::ffi::OsString::from(option);
        words.push(path);
        words
    };
    let mut boxed = Command::new("flatpak-spawn");
    boxed
        .args(["--sandbox", "--watch-bus"])
        .arg("--sandbox-flag=share-gpu")
        .arg(path("--sandbox-expose-path=", &game.folder))
        .arg(path("--sandbox-expose-path=", &game.natives))
        .arg(path("--sandbox-expose-path-ro=", &game.reads))
        .arg(path("--directory=", &game.folder))
        .arg(format!("--forward-fd={number}"))
        .args(["--unset-env=DISPLAY", "--unset-env=WAYLAND_DISPLAY"])
        .arg("--env=XDG_SESSION_TYPE=wayland")
        .arg(format!("--env=FROGSPAWN_SIZE={wide}x{high}"))
        .arg(path("--env=FROGSPAWN_SOUND=", &game.natives.join(SOUND)))
        .arg(format!("--env=ALSA_CONFIG_PATH={SOUND_DEVICES}"))
        // OpenAL would look for others first.
        .arg("--env=ALSOFT_DRIVERS=alsa");
    for (name, value) in &game.env {
        boxed.arg(path(&format!("--env={name}="), Path::new(value)));
    }
    boxed
        .arg(BOX)
        .arg(number.to_string())
        .arg(&game.program)
        .args(&game.args)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    let child = boxed.spawn()?;
    drop(display);
    Ok(watch(child, progress)? || progress.check().is_err())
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
        .arg(path("--sandbox-expose-path=", &step.writes))
        .arg(path("--sandbox-expose-path-ro=", &step.reads))
        .arg(path("--directory=", &step.writes))
        .args(["--unset-env=DISPLAY", "--unset-env=WAYLAND_DISPLAY"])
        .arg(&step.program)
        .args(&step.args)
        .stdin(Stdio::null())
        .spawn()
        .and_then(|child| watch(child, progress));
    progress.check()?;
    match done? {
        true => Ok(()),
        false => Err(Error::Unknown(
            "the mod loader’s own setup failed".to_owned(),
        )),
    }
}

/// Waits for `child` to end, and whether it went well. Stops it if asked to:
/// its sandbox goes with it (`--watch-bus`).
fn watch(mut child: Child, progress: &Progress) -> std::io::Result<bool> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.success());
        }
        if progress.check().is_err() {
            child.kill()?;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
