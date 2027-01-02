//! Rust Edition via Horizon’s launcher API. The executable belongs to the app,
//! never to an installation, a downloaded pack or an imported game folder.
use frogspawn_core::{
    fetch::{Fetcher, Progress},
    installation::{self, Installation},
    java,
    launch::Place,
    plan::from_mojang,
    prepare,
    store::{Store, inside},
    version::allowed,
};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const CLIENT: &str = "/app/libexec/horizon-client";
pub const VERSION: &str = include_str!("../data/horizon-version.txt").trim_ascii();

pub fn installation(
    store: &Store,
    name: &str,
    all: &[Installation],
) -> frogspawn_core::Result<Installation> {
    let mut one = installation::make(store, name, crate::blocks::for_rust(all), VERSION)?;
    one.horizon = true;
    Ok(one)
}

/// Horizon's Microsoft session format. The refresh token stays in Frogspawn.
pub fn session(player: &frogspawn_core::launch::Player) -> serde_json::Value {
    serde_json::json!({
        "name": player.name,
        "uuid": player.id,
        "access_token": player.token,
        "user_type": "msa"
    })
}

pub fn resources(store: &Store) -> PathBuf {
    store
        .shared()
        .join("horizon")
        .join(VERSION)
        .join("resources")
}

const PREPARE: &str = "/app/libexec/horizon-prepare";
const BUNDLE: &str = "/app/share/frogspawn/horizon";

pub fn available() -> bool {
    bundled(Path::new(BUNDLE))
        && [CLIENT, PREPARE]
            .iter()
            .all(|path| Path::new(path).is_file())
}

fn bundled(root: &Path) -> bool {
    root.join("research-lock.json").is_file()
        && root
            .join("mods/horizon/src/test/java/dev/horizonlab/parity/PrepareWorker.java")
            .is_file()
}

type Failure = Box<dyn std::error::Error>;

/// Resources are shared by instances, never included in the application.
pub fn ensure_resources(
    store: &Store,
    progress: &Progress,
    report: impl Fn(f32) + Send,
) -> Result<(), Failure> {
    progress.check()?;
    if !available() {
        return Err("This build of Frogspawn doesn’t include Rust Edition.".into());
    }
    let output = resources(store);
    if output.is_dir()
        && Command::new(PREPARE)
            .arg("--check")
            .arg("--root")
            .arg(BUNDLE)
            .arg("--output")
            .arg(&output)
            .stdout(Stdio::null())
            .status()?
            .success()
    {
        return Ok(());
    }

    let fetcher = Fetcher::default();
    let ready = prepare::prepare(&fetcher, store, VERSION, None, progress, &|step| {
        crate::play::step(step, progress)
    })?;
    let version = &ready.version;
    let folder = store.version(VERSION);
    let server = folder.join("server.jar");
    let mut additional = vec![from_mojang(
        version
            .downloads
            .get("server")
            .ok_or("Missing Minecraft server download.")?,
        server.clone(),
    )];
    // The Java launcher substitutes native libraries on ARM. Horizon
    // verifies the original Mojang artifacts against its own manifest.
    for lib in &version.libraries {
        if allowed(&lib.rules)
            && let Some(file) = &lib.downloads.artifact
        {
            additional.push(from_mojang(
                file,
                store.libraries().join(inside(&file.path)?),
            ));
        }
    }
    fetcher.all(&additional, progress)?;
    progress.check()?;
    let scratch = tempfile::tempdir_in(store.shared())?;
    let root = scratch.path();
    for item in ["research-lock.json", "mods"] {
        std::os::unix::fs::symlink(Path::new(BUNDLE).join(item), root.join(item))?;
    }
    // The standard bundle ships sources. Horizon compiles them against
    // the player's verified files in scratch. Prepared worlds need no JDK.
    let exporters = Path::new(BUNDLE).join("exporters");
    let home = if exporters.join("manifest.json").is_file() {
        std::os::unix::fs::symlink(exporters, root.join("exporters"))?;
        store.java(version.java())
    } else {
        java::compiler(&fetcher, version.java(), root, progress)?
    };
    progress.check()?;
    let mut prepare = Command::new(PREPARE);
    prepare
        .current_dir(root)
        .args(["--prepare", "--complete", "--progress", "json", "--root"])
        .arg(root)
        .arg("--output")
        .arg(&output)
        .arg("--version-json")
        .arg(folder.join("version.json"))
        .arg("--client-jar")
        .arg(folder.join("client.jar"))
        .arg("--libraries-dir")
        .arg(store.libraries())
        .arg("--assets-dir")
        .arg(store.assets())
        .arg("--java-home")
        .arg(home)
        .arg("--server-jar")
        .arg(server);
    run_preparer(prepare, progress, report)
}

fn run_preparer(
    mut command: Command,
    progress: &Progress,
    report: impl Fn(f32) + Send,
) -> Result<(), Failure> {
    use rustix::process::{Pid, Signal, kill_process_group};
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::CommandExt;
    progress.check()?;
    let mut child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("piped output");
    std::thread::scope(|scope| {
        let output = scope.spawn(move || {
            let mut error = None;
            report(0.);
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(event) = serde_json::from_str::<serde_json::Value>(&line) else {
                    continue;
                };
                if let Some(fraction) = event["fraction"].as_f64() {
                    report(fraction.clamp(0., 1.) as f32);
                }
                if let Some(message) = event["error"].as_str() {
                    error = Some(message.to_owned());
                }
            }
            error
        });
        loop {
            if let Some(status) = child.try_wait()? {
                return if status.success() {
                    Ok(())
                } else {
                    let why = output
                        .join()
                        .ok()
                        .flatten()
                        .unwrap_or_else(|| status.to_string());
                    Err(format!("Couldn’t prepare Rust Edition. {why}").into())
                };
            }
            if let Err(cancelled) = progress.check() {
                // Exporters launch Java children. Stop the whole private group
                // before removing scratch space or retrying preparation.
                if let Some(pid) = Pid::from_raw(child.id() as i32) {
                    let _ = kill_process_group(pid, Signal::KILL);
                }
                child.wait()?;
                return Err(cancelled.into());
            }
            std::thread::sleep(std::time::Duration::from_millis(80));
        }
    })
}

/// Account data travels separately via Horizon’s private session file.
pub fn arguments(
    store: &Store,
    one: &Installation,
    place: &Place,
    (width, height): (i32, i32),
) -> Result<Vec<OsString>, &'static str> {
    if !one.horizon || one.version != VERSION || one.loader.is_some() || one.pack.is_some() {
        return Err("Horizon needs a compatible Rust Edition installation without Java mods.");
    }
    let game = one.game_folder(store);
    let mut args: Vec<OsString> = vec![
        "--resources".into(),
        resources(store).into_os_string(),
        "--game-dir".into(),
        game.as_os_str().into(),
        "--home".into(),
        game.join(".horizon").into(),
        "--width".into(),
        width.to_string().into(),
        "--height".into(),
        height.to_string().into(),
    ];
    match place {
        Place::Title => {}
        Place::World(folder) if Path::new(folder).file_name() == Some(folder.as_ref()) => {
            args.extend(["--quickPlaySingleplayer".into(), folder.into()]);
        }
        Place::World(_) => return Err("The world must be in this installation."),
        Place::Server(address) => args.extend(["--quickPlayMultiplayer".into(), address.into()]),
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_stays_the_default_and_the_preview_has_its_own_worlds() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::new(root.path());
        let java = installation::create(&store, "Java", "hill", VERSION).unwrap();
        assert!(!java.horizon);
        assert!(arguments(&store, &java, &Place::Title, (800, 600)).is_err());
        let mut preview = installation::make(&store, "Rust", "hill", VERSION).unwrap();
        preview.horizon = true;
        installation::save(&store, &preview).unwrap();
        let saved = installation::read(&store, &preview.id).unwrap();
        assert!(saved.horizon);
        assert_ne!(java.game_folder(&store), saved.game_folder(&store));
        let launch = |place| arguments(&store, &saved, &place, (800, 600));
        let args = launch(Place::World("First World".into())).unwrap();
        assert_eq!(args.last().unwrap(), "First World");
        assert!(args.contains(&saved.game_folder(&store).into_os_string()));
        assert!(launch(Place::World("../Java".into())).is_err());
        assert!(!args.iter().any(|arg| arg == "--developer-single-player"));
        assert_eq!(&args[6..10], ["--width", "800", "--height", "600"]);
        let join = launch(Place::Server("localhost".into())).unwrap();
        assert!(join.ends_with(&["--quickPlayMultiplayer".into(), "localhost".into()]));
        let mut wrong = saved;
        wrong.version = "other".into();
        assert!(arguments(&store, &wrong, &Place::Title, (800, 600)).is_err());
    }

    #[test]
    fn preparation_reports_progress_and_surfaces_failures() {
        let mut child = Command::new("sh");
        child.args([
            "-c",
            r#"echo '{"fraction":0.4}'; echo '{"error":"No space"}'; exit 1"#,
        ]);
        let mut seen = vec![];
        let seen_by_child = std::sync::Mutex::new(&mut seen);
        let error = run_preparer(child, &Progress::default(), |fraction| {
            seen_by_child.lock().unwrap().push(fraction);
        })
        .unwrap_err();
        assert_eq!(seen, [0., 0.4]);
        assert!(error.to_string().contains("No space"));
    }

    #[test]
    fn cancelling_an_active_preparation_reaps_the_exporter() {
        let mut child = Command::new("sh");
        child.args(["-c", r#"echo '{"fraction":0.2}'; sleep 10"#]);
        let progress = Progress::default();
        let result = run_preparer(child, &progress, |fraction| {
            if fraction > 0. {
                progress
                    .stop
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
        });
        assert!(matches!(
            result.unwrap_err().downcast_ref(),
            Some(frogspawn_core::Error::Stopped)
        ));
    }

    #[test]
    fn source_bundle_does_not_need_precompiled_exporters() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("research-lock.json"), "{}").unwrap();
        assert!(!bundled(root));
        let sources = root.join("mods/horizon/src/test/java/dev/horizonlab/parity");
        std::fs::create_dir_all(&sources).unwrap();
        std::fs::write(sources.join("PrepareWorker.java"), "").unwrap();
        assert!(bundled(root));
    }

    #[test]
    fn cancellation_stops_preparation_before_launch() {
        let progress = Progress::default();
        progress
            .stop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let error = run_preparer(Command::new("unused-preparer"), &progress, |_| {}).unwrap_err();
        assert!(matches!(
            error.downcast_ref(),
            Some(frogspawn_core::Error::Stopped)
        ));
    }
}
