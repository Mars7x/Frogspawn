//! The pictures taken with F2 in each installation, and small copies of them.

use frogspawn_core::guard;
use frogspawn_core::installation;
use frogspawn_core::store::Store;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngDecoder;
use image::{DynamicImage, ImageDecoder};
use rustix::fs::{FlockOperation, fcntl_lock};
use std::collections::BTreeSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

/// How wide a small copy is: twice the widest it's shown on the page.
const SMALL: u32 = 720;
/// And how tall one can be.
const TALL: u32 = 2880;
/// Longer than any side of a picture the game takes.
const LARGEST: u32 = 16_384;
/// And more than it takes unpacked, even eight times as wide as a screen.
const UNPACKED: u64 = 640 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screenshot {
    pub path: PathBuf,
    pub small: PathBuf,
    /// The installation it was taken in, by its id.
    pub of: String,
    pub taken: SystemTime,
    pub world: Option<String>,
    pub inode: u64,
    pub dimensions: Option<(u32, u32)>,
}

/// All of them, the newest first, each with its small copy made.
pub fn list(store: &Store) -> Vec<Screenshot> {
    let mut all: Vec<Screenshot> = installation::list(store)
        .unwrap_or_default()
        .iter()
        .flat_map(|one| {
            let small = store.previews().join(&one.id);
            let mut shots = within(&one.game_folder(store).join("screenshots"), &small, &one.id);
            for shot in &mut shots {
                // Read the original aspect on the listing worker, even for cached previews.
                shot.dimensions = guard::open(shot.path.parent().unwrap_or(&shot.path), &shot.path)
                    .ok()
                    .and_then(|file| {
                        image::ImageReader::with_format(
                            std::io::BufReader::new(file),
                            image::ImageFormat::Png,
                        )
                        .into_dimensions()
                        .ok()
                    })
                    .filter(|&(w, h)| w > 0 && h > 0 && w.max(h) <= LARGEST);
                shot.world = std::fs::read_to_string(shot.small.with_extension("world")).ok();
            }
            forget_others(&small, &shots);
            shots
        })
        .collect();
    all.sort_by(|a, b| b.taken.cmp(&a.taken).then_with(|| b.path.cmp(&a.path)));
    let mut broken = BROKEN.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|shot| {
        if shot.small.exists() {
            return true;
        }
        let which = (shot.path.clone(), shot.taken);
        if broken.contains(&which) {
            return false;
        }
        let made = shrink(&shot.path, &shot.small);
        if let Err(error) = &made {
            log::warn!("{} isn’t shown: {error}", shot.path.display());
            broken.insert(which);
        }
        made.is_ok()
    });
    all
}

/// Those that can't be shown, which trying again wouldn't change.
static BROKEN: Mutex<BTreeSet<(PathBuf, SystemTime)>> = Mutex::new(BTreeSet::new());

/// The pictures in `folder`. The game can put anything there, so links out of
/// it are passed over.
fn within(folder: &Path, small: &Path, of: &str) -> Vec<Screenshot> {
    let real = std::fs::symlink_metadata(folder).is_ok_and(|found| found.is_dir());
    let files = real.then(|| std::fs::read_dir(folder).ok()).flatten();
    let shots = files.into_iter().flatten().flatten().filter_map(|file| {
        let path = file.path();
        let about = std::fs::symlink_metadata(&path).ok()?;
        let picture = about.is_file() && path.extension()? == "png";
        let taken = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        // Another in its place, by the same name, is drawn anew.
        let since = taken.duration_since(SystemTime::UNIX_EPOCH);
        let since = since.unwrap_or_default().as_nanos();
        let name = path.file_stem()?.to_string_lossy();
        let name: String = name.chars().take(50).collect();
        picture.then(|| Screenshot {
            small: small.join(format!(
                "{name} {since:x} {:x} {:x}.jpg",
                about.len(),
                about.ino()
            )),
            path,
            of: of.to_owned(),
            taken,
            world: None,
            inode: about.ino(),
            dimensions: None,
        })
    });
    shots.collect()
}

/// Deletes the small copies in `small` of those that are gone.
fn forget_others(small: &Path, shots: &[Screenshot]) {
    let kept: BTreeSet<&Path> = shots.iter().map(|shot| &*shot.small).collect();
    for file in std::fs::read_dir(small).into_iter().flatten().flatten() {
        let path = file.path();
        if path
            .extension()
            .is_some_and(|end| end == "jpg" || end == "world")
            && !kept.contains(&*path.with_extension("jpg"))
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// How many there are of `one`.
pub fn count(store: &Store, one: &installation::Installation) -> usize {
    let folder = one.game_folder(store).join("screenshots");
    within(&folder, Path::new(""), &one.id).len()
}

fn shrink(from: &Path, to: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let file = guard::open(from.parent().unwrap_or(from), from)?;
    let picture = PngDecoder::new(std::io::BufReader::new(file))?;
    let (width, height) = picture.dimensions();
    if width.max(height) > LARGEST || picture.total_bytes() > UNPACKED {
        return Err("it’s too large".into());
    }
    let mut picture = DynamicImage::from_decoder(picture)?;
    if width > SMALL || height > TALL {
        picture = picture.thumbnail(SMALL, TALL);
    }
    let small = picture.into_rgb8();
    let mut bytes = Vec::new();
    small.write_with_encoder(JpegEncoder::new_with_quality(&mut bytes, 88))?;
    frogspawn_core::store::write(to, &bytes)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_pictures_and_no_links_out() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "1.20.1").unwrap();
        let shots = one.game_folder(&store).join("screenshots");
        std::fs::create_dir_all(&shots).unwrap();
        let picture = image::RgbImage::from_pixel(1000, 500, image::Rgb([9, 90, 200]));
        picture.save(shots.join("a.png")).unwrap();
        std::fs::write(shots.join("broken.png"), "no").unwrap();
        // As wide as a dot, and so tall that one as wide as the rest would
        // fill the memory.
        let line = image::RgbImage::new(1, 100_000);
        line.save(shots.join("line.png")).unwrap();
        picture.save(folder.path().join("secret.png")).unwrap();
        std::os::unix::fs::symlink(folder.path().join("secret.png"), shots.join("b.png")).unwrap();

        let found = list(&store);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, shots.join("a.png"));
        // With the broken ones, which only opening them would tell.
        assert_eq!(count(&store, &one), 3);
        assert_eq!(
            image::image_dimensions(&found[0].small).unwrap(),
            (720, 360)
        );
        // Another by the same name is shown as it is.
        let picture = image::RgbImage::from_pixel(300, 200, image::Rgb([200, 90, 9]));
        picture.save(shots.join("a.png")).unwrap();
        let again = list(&store);
        assert_eq!(
            image::image_dimensions(&again[0].small).unwrap(),
            (300, 200)
        );
        assert!(!found[0].small.exists());
    }
}

/// Observe completed PNG writes while the Java process is alive. No history
/// lookup: opening another world in the same process must not relabel a shot.
#[cfg(target_os = "linux")]
pub fn watch<'a>(
    store: &'a Store,
    one: &'a installation::Installation,
) -> Option<impl FnMut() + 'a> {
    use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
    let game = one.game_folder(store);
    let folder = game.join("screenshots");
    let _ = std::fs::create_dir(&folder);
    let held = guard::hold(&game, &folder).ok()?;
    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC).ok()?;
    inotify::add_watch(&fd, held.as_ref(), WatchFlags::CLOSE_WRITE).ok()?;
    let small = store.previews().join(&one.id);
    Some(move || {
        use std::os::unix::ffi::OsStrExt;
        let mut buf = [std::mem::MaybeUninit::uninit(); 4096];
        let mut events = inotify::Reader::new(&fd, &mut buf);
        let mut names = BTreeSet::new();
        while let Ok(event) = events.next() {
            if let Some(name) = event.file_name() {
                let name = std::ffi::OsStr::from_bytes(name.to_bytes());
                if Path::new(name).extension().is_some_and(|e| e == "png") {
                    names.insert(folder.join(name));
                }
            }
        }
        if names.is_empty() || !guard::is_folder(&game, &folder) {
            return;
        }
        let Some(world) = active(store, one) else {
            return;
        };
        for shot in within(&folder, &small, &one.id) {
            if names.contains(&shot.path) {
                if let Err(error) = guard::write(
                    &small,
                    &shot.small.with_extension("world"),
                    world.as_bytes(),
                ) {
                    log::warn!("Could not save the screenshot source: {error}");
                }
            }
        }
    })
}

/// Java holds an exclusive session lock while playing a local world.
/// Missing, ambiguous or unsupported locks leave only the installation.
fn active(store: &Store, one: &installation::Installation) -> Option<String> {
    let game = one.game_folder(store);
    let saves = game.join("saves");
    let held = guard::hold(&game, &saves).ok()?;
    let mut found = None;
    for entry in std::fs::read_dir(held.as_ref()).ok()? {
        let entry = entry.ok()?;
        if !entry.file_type().ok()?.is_dir() {
            continue;
        }
        let path = saves.join(entry.file_name()).join("session.lock");
        let Ok(file) = guard::open(&game, &path) else {
            continue;
        };
        if let Err(error) = fcntl_lock(&file, FlockOperation::NonBlockingLockShared) {
            if !matches!(error, rustix::io::Errno::AGAIN | rustix::io::Errno::ACCESS)
                || found.is_some()
            {
                return None;
            }
            found = Some(entry.file_name());
        }
    }
    let folder = found?;
    frogspawn_core::worlds::list(store, one)
        .into_iter()
        .find(|w| folder == w.folder.as_str())
        .map(|w| w.name)
}

pub fn delete(
    store: &Store,
    one: &installation::Installation,
    shot: &Screenshot,
) -> frogspawn_core::Result<()> {
    let game = one.game_folder(store);
    let folder = game.join("screenshots");
    let bad = || frogspawn_core::Error::Damaged("The screenshot has changed".into());
    if one.id != shot.of
        || shot.path.parent() != Some(&folder)
        || shot.path.extension().is_none_or(|e| e != "png")
    {
        return Err(bad());
    }
    let held = guard::there(&game, &shot.path)?;
    let meta = std::fs::symlink_metadata(held.as_ref())?;
    if !meta.is_file() || meta.ino() != shot.inode || meta.modified()? != shot.taken {
        return Err(bad());
    }
    std::fs::remove_file(held.as_ref())?;
    if shot.small.parent() == Some(&store.previews().join(&one.id)) {
        for file in [shot.small.clone(), shot.small.with_extension("world")] {
            if let Err(error) = std::fs::remove_file(file)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                log::warn!("Could not remove screenshot metadata: {error}");
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod capture_tests {
    use super::*;
    use frogspawn_core::worlds;
    #[test]
    fn gallery_tracks_only_live_world_locks_and_rejects_replacements() {
        use std::io::{Read, Write};
        use std::process::{Command, Stdio};
        // An independent process, as POSIX locks are process-scoped.
        if let Some(path) = std::env::var_os("FROGSPAWN_TEST_SESSION") {
            let file = std::fs::File::create(path).unwrap();
            fcntl_lock(&file, FlockOperation::NonBlockingLockExclusive).unwrap();
            std::io::stderr().write_all(b"!").unwrap();
            let mut byte = [0];
            let _ = std::io::stdin().read(&mut byte);
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path());
        let one = installation::create(&store, "One", "hill", "1.20.1").unwrap();
        let world = worlds::create(&store, &one, "Valley", worlds::Mode::Survival, 7).unwrap();
        let game = one.game_folder(&store);
        let lock = game.join("saves").join(world).join("session.lock");
        let mut watch = watch(&store, &one).unwrap();
        let mut child=Command::new(std::env::current_exe().unwrap())
            .args(["--exact","screenshots::capture_tests::gallery_tracks_only_live_world_locks_and_rejects_replacements","--nocapture"])
            .env("FROGSPAWN_TEST_SESSION",lock)
            .stdin(Stdio::piped()).stderr(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let mut ready = [0];
        child
            .stderr
            .as_mut()
            .unwrap()
            .read_exact(&mut ready)
            .unwrap();
        assert_eq!(ready, [b'!']);
        let image = image::RgbImage::new(8, 8);
        let path = game.join("screenshots/a.png");
        image.save(&path).unwrap();
        watch();
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        image.save(game.join("screenshots/b.png")).unwrap();
        watch();
        drop(watch);
        let shots = list(&Store::new(dir.path()));
        let tagged = shots.iter().find(|s| s.path == path).unwrap();
        assert_eq!(tagged.world.as_deref(), Some("Valley"));
        assert!(
            shots
                .iter()
                .find(|s| s.path != path)
                .unwrap()
                .world
                .is_none()
        );
        std::fs::rename(&path, game.join("saved.png")).unwrap();
        image.save(&path).unwrap();
        assert!(delete(&store, &one, tagged).is_err());
        assert!(path.exists());
        assert!(list(&store).iter().all(|s| s.world.is_none()));
    }
}
