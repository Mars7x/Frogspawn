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
use frogspawn_core::launch::{Place, Player, command, in_a_file};
use frogspawn_core::loader::Step;
use frogspawn_core::prepare::Ready;
use frogspawn_core::store::Store;
use frogspawn_sound::{Line, May, Sense};
use std::io::Write as _;
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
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

/// What a game may use of the microphone and the camera, which can change as
/// it's played, and what's to be done when it wants one it may not have.
pub type Uses = (May, Box<dyn Fn(Sense) + Send + Sync>);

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

    let args = game.natives.join("arguments");
    if game.reads_args {
        let mut make = std::fs::OpenOptions::new();
        let mut file = make.write(true).create_new(true).mode(0o600).open(&args)?;
        file.write_all(&in_a_file(&game.args))?;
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
        .args(["--sandbox", "--watch-bus", "--clear-env"])
        .args(passed_on())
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
        .arg(format!("--env=LD_PRELOAD={CAMERA}"))
        // OpenAL would look for others first.
        .arg("--env=ALSOFT_DRIVERS=alsa");
    for (name, value) in &game.env {
        boxed.arg(path(&format!("--env={name}="), Path::new(value)));
    }
    boxed.arg(BOX).arg(number.to_string()).arg(&game.program);
    match game.reads_args {
        true => boxed.arg(path("@", &args)),
        false => boxed.args(&game.args),
    };
    boxed
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    let child = boxed.spawn()?;
    drop(display);
    let ended = watch(child, progress);
    let _ = std::fs::remove_file(&args);
    Ok(ended? || progress.check().is_err())
}

/// What a game is told of the desktop it's on: its language, the time where it
/// is, and which graphics card to use. The rest could be anything, such as keys
/// to other places, and a mod could read it.
fn passed_on() -> Vec<std::ffi::OsString> {
    const WHOLE: [&str; 4] = ["LANG", "LANGUAGE", "TZ", "DRI_PRIME"];
    const STARTS: [&str; 5] = ["LC_", "MESA_", "__NV_", "__GLX_", "__EGL_"];
    let known =
        |name: &str| WHOLE.contains(&name) || STARTS.iter().any(|start| name.starts_with(start));
    let all = std::env::vars_os().filter(|(name, _)| name.to_str().is_some_and(known));
    let each = all.map(|(name, value)| {
        let mut word = std::ffi::OsString::from("--env=");
        word.push(name);
        word.push("=");
        word.push(value);
        word
    });
    each.collect()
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
        .args(["--sandbox", "--watch-bus", "--no-network", "--clear-env"])
        .args(passed_on())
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
