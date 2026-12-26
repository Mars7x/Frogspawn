//! The pictures taken with F2 in each installation, and small copies of them.

use frogspawn_core::guard;
use frogspawn_core::installation;
use frogspawn_core::store::Store;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngDecoder;
use image::{DynamicImage, ImageDecoder};
use std::collections::BTreeSet;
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
}

/// All of them, the newest first, each with its small copy made.
pub fn list(store: &Store) -> Vec<Screenshot> {
    let mut all: Vec<Screenshot> = installation::list(store)
        .unwrap_or_default()
        .iter()
        .flat_map(|one| {
            let small = store.previews().join(&one.id);
            let shots = within(&one.game_folder(store).join("screenshots"), &small, &one.id);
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
        let about = file.metadata().ok()?;
        let picture = about.is_file() && path.extension()? == "png";
        let taken = about.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        // Another in its place, by the same name, is drawn anew.
        let since = taken.duration_since(SystemTime::UNIX_EPOCH);
        let since = since.unwrap_or_default().as_millis();
        let name = path.file_stem()?.to_string_lossy();
        let name: String = name.chars().take(50).collect();
        picture.then(|| Screenshot {
            small: small.join(format!("{name} {since:x} {:x}.jpg", about.len())),
            path,
            of: of.to_owned(),
            taken,
        })
    });
    shots.collect()
}

/// Deletes the small copies in `small` of those that are gone.
fn forget_others(small: &Path, shots: &[Screenshot]) {
    let kept: BTreeSet<&Path> = shots.iter().map(|shot| &*shot.small).collect();
    for file in std::fs::read_dir(small).into_iter().flatten().flatten() {
        let path = file.path();
        if path.extension().is_some_and(|end| end == "jpg") && !kept.contains(&*path) {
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
