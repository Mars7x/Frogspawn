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
    let _owners = frogspawn_core::worlds::owner::prepare(store, one, place, &player.id)?;
    let ended = supervise(store, one, boxed, display, log, progress);
    let _ = std::fs::remove_file(&args);
    Ok(ended? || progress.check().is_err())
}

fn path(option: &str, path: &Path) -> std::ffi::OsString {
    let mut words = std::ffi::OsString::from(option);
    words.push(path);
    words
}

/// Horizon uses the same private display and child supervisor as Java.
/// Its prepared resources are read-only and its own game folder is writable.
pub fn horizon(
    store: &Store,
    one: &Installation,
    display: OwnedFd,
    args: Vec<std::ffi::OsString>,
    player: &Player,
    progress: &Progress,
) -> Result<bool, Box<dyn std::error::Error>> {
    let folder = one.game_folder(store);
    std::fs::create_dir_all(&folder)?;
    // The display already occupies stdin. Use Horizon's single-use file
    // protocol outside the writable game directory. The temporary directory
    // also cleans up if the client exits before reading its session.
    let session = tempfile::tempdir_in(one.folder(store))?;
    let credentials = session.path().join("session.json");
    write_session(&credentials, player)?;
    // Only the playback path is used. Keep the desktop audio server outside
    // the game's sandbox, just as for Java.
    let line = Line::open(
        session.path(),
        SOUND,
        &one.name,
        May::default(),
        |_| {},
        camera,
    );
    if let Err(error) = &line {
        log::warn!("Rust Edition audio is unavailable: {error}");
    }
    let log = one.folder(store).join("log.txt");
    let _ = std::fs::remove_file(&log);
    let log = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(log)?;
    let mut boxed = Command::new("flatpak-spawn");
    boxed
        .args(["--sandbox", "--watch-bus"])
        .args(left_out())
        .arg("--sandbox-flag=share-gpu")
        .arg(path("--sandbox-expose-path=", &folder))
        .arg(path("--sandbox-expose-path=", session.path()))
        .arg(path(
            "--sandbox-expose-path-ro=",
            &crate::horizon::resources(store),
        ))
        .arg(path("--directory=", &folder))
        .arg("--env=XDG_SESSION_TYPE=wayland")
        .arg(path("--env=FROGSPAWN_SOUND=", &session.path().join(SOUND)))
        .arg(format!("--env=ALSA_CONFIG_PATH={SOUND_DEVICES}"))
        .arg(BOX)
        .arg(crate::horizon::CLIENT)
        .args(args)
        .arg("--session-file")
        .arg(&credentials);
    Ok(supervise(store, one, boxed, display, log, progress)? || progress.check().is_err())
}

fn write_session(path: &Path, player: &Player) -> std::io::Result<()> {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    serde_json::to_writer(
        file,
        &serde_json::json!({
            "name": player.name,
            "uuid": player.id,
            "access_token": player.token,
            "user_type": "msa"
        }),
    )?;
    Ok(())
}

fn supervise(
    store: &Store,
    one: &Installation,
    mut boxed: Command,
    display: OwnedFd,
    log: std::fs::File,
    progress: &Progress,
) -> std::io::Result<bool> {
    // The portal forwards standard descriptors into the nested sandbox.
    // Keep our end out of every subprocess (UnixStream::pair is CLOEXEC).
    // The box redirects the game's stdout to the same log as stderr.
    let (control, remote) = UnixStream::pair()?;
    boxed
        // It goes to the game, and to nothing else that starts meanwhile.
        .stdin(display)
        .stdout(OwnedFd::from(remote))
        .stderr(log);
    let mut captures = crate::screenshots::watch(store, one);
    let child = boxed.spawn()?;
    // Only the game has the connection from here on.
    drop(boxed);
    watch(child, progress, Some(control), || {
        if let Some(watch) = &mut captures {
            watch();
        }
    })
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

#[cfg(test)]
mod horizon_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn the_session_is_private_and_never_replaces_an_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("session.json");
        let player = Player {
            name: "Alex".into(),
            id: "0123456789abcdef0123456789abcdef".into(),
            token: "test-only".into(),
        };
        write_session(&file, &player).unwrap();
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert!(write_session(&file, &player).is_err());
        let data: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        assert_eq!(data["uuid"], player.id);
        assert_eq!(data["name"], player.name);
        assert_eq!(data["access_token"], "test-only");
        assert_eq!(data["user_type"], "msa");
        drop(dir);
        assert!(!file.exists());
    }
}
