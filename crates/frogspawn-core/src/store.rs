//! Where everything is kept. Game files are shared by the installations and
//! never written to by a game; each installation has a folder of its own.

use crate::{Error, Result};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

/// On the front of the name of a trash that's being emptied.
const EMPTYING: &str = ".emptying-";

impl Store {
    pub fn new(root: impl Into<PathBuf>) -> Store {
        Store { root: root.into() }
    }

    /// The game's files, shared and only read by a game.
    pub fn shared(&self) -> PathBuf {
        self.root.join("shared")
    }

    pub fn settings(&self) -> PathBuf {
        self.root.join("settings.json")
    }

    /// Settings that couldn't be read, put aside.
    pub fn damaged_settings(&self) -> PathBuf {
        self.root.join("settings.damaged.json")
    }

    /// The keys and the mouse as last set in a game.
    pub fn controls(&self) -> PathBuf {
        self.root.join("controls.txt")
    }

    /// Small copies of screenshots, by installation.
    pub fn previews(&self) -> PathBuf {
        self.root.join("previews")
    }

    /// What was worked out from the game's own files ([`known`](crate::known)).
    pub fn known(&self) -> PathBuf {
        self.root.join("known")
    }

    /// Where what's still being made is, out of what a game or an installer
    /// can only read.
    pub fn making(&self) -> PathBuf {
        self.root.join("making")
    }

    /// Skins and capes.
    pub fn looks(&self) -> PathBuf {
        self.root.join("looks")
    }

    /// Backups of worlds, by installation: out of the game's reach.
    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }

    /// What was deleted since Frogspawn was opened, for Undo.
    pub fn trash(&self) -> PathBuf {
        self.root.join("trash")
    }

    /// A new folder in the trash.
    pub fn trash_place(&self) -> Result<PathBuf> {
        std::fs::create_dir_all(self.trash())?;
        let place = tempfile::Builder::new()
            .prefix("deleted-")
            .tempdir_in(self.trash())?;
        Ok(place.keep())
    }

    /// Deletes what was left unfinished as Frogspawn was stopped.
    pub fn forget_unfinished(&self) {
        let all = std::fs::read_dir(self.making()).into_iter().flatten();
        for entry in all.flatten() {
            if is_old(&entry) {
                let path = entry.path();
                let _ = std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir_all(&path));
            }
        }
        let all = std::fs::read_dir(self.installations())
            .into_iter()
            .flatten();
        for one in all.flatten().map(|one| one.path()) {
            // What was coming, and worlds that weren't in their places yet. One
            // that was taken out of its place is kept: see `worlds::go_back`.
            forget_in(&one, &["coming-"]);
            forget_in(&one.join("game/saves"), &[ADDING, GOING_BACK]);
        }
    }

    /// Deletes what's in the trash for good.
    ///
    /// It's moved away first: what's deleted meanwhile goes to a new trash.
    pub fn empty_trash(&self) -> Result<()> {
        if self.trash().exists() {
            let place = tempfile::Builder::new()
                .prefix(EMPTYING)
                .tempdir_in(&self.root)?;
            std::fs::rename(self.trash(), place.keep().join("trash"))?;
        }
        // Those from before too, if it was closed as it did this.
        for entry in std::fs::read_dir(&self.root)?.flatten() {
            if entry.file_name().to_string_lossy().starts_with(EMPTYING) {
                std::fs::remove_dir_all(entry.path())?;
            }
        }
        Ok(())
    }

    pub fn installations(&self) -> PathBuf {
        self.root.join("installations")
    }

    pub fn libraries(&self) -> PathBuf {
        self.shared().join("libraries")
    }

    pub fn assets(&self) -> PathBuf {
        self.shared().join("assets")
    }

    pub fn version(&self, id: &str) -> PathBuf {
        self.shared().join("versions").join(id)
    }

    pub fn java(&self, major: u32) -> PathBuf {
        self.shared().join("java").join(major.to_string())
    }
}

/// Worlds on their way into `saves`, in folders whose names start so.
pub(crate) const ADDING: &str = ".adding-";
pub(crate) const GOING_BACK: &str = ".going-back-";
/// What was there before, in one of those.
pub(crate) const OLD: &str = ".old";

/// Deletes the old folders in `folder` whose names start with any of `starts`.
fn forget_in(folder: &Path, starts: &[&str]) {
    let real = std::fs::symlink_metadata(folder).is_ok_and(|about| about.is_dir());
    let all = real.then(|| std::fs::read_dir(folder).ok()).flatten();
    for entry in all.into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if starts.iter().any(|start| name.starts_with(start))
            && is_old(&entry)
            && !entry.path().join(OLD).exists()
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether it's from before today: what isn't may still be going on.
pub(crate) fn is_old(entry: &std::fs::DirEntry) -> bool {
    const DAY: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    let since = entry.metadata().and_then(|about| about.modified());
    since.is_ok_and(|since| since.elapsed().is_ok_and(|ago| ago > DAY))
}

/// `path` as one that stays inside the folder it's joined to: names from a
/// downloaded list are never trusted to.
pub fn inside(path: &str) -> Result<&Path> {
    let relative = Path::new(path);
    let plain = relative
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    if path.is_empty() || !plain {
        return Err(Error::Unknown(format!("the path “{path}”")));
    }
    Ok(relative)
}

/// Moves `from` to `to` if it's there, making the folder it goes in.
pub fn move_if_there(from: &Path, to: &Path) -> Result<()> {
    if std::fs::symlink_metadata(from).is_err() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(std::fs::rename(from, to)?)
}

/// Saves something where the player chose, with `fill`. A file that's there
/// already is only replaced by a whole one.
pub(crate) fn save_to(
    path: &Path,
    fill: impl FnOnce(&mut std::fs::File) -> Result<()>,
) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut file = tempfile::Builder::new()
        .permissions(std::fs::Permissions::from_mode(0o666))
        .tempfile_in(folder)?;
    fill(file.as_file_mut())?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// Writes a file whole or not at all.
pub fn write(path: &Path, contents: &[u8]) -> Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(contents)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whats_left_unfinished_goes_but_for_a_world() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = store.installations().join("one");
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 24 * 60 * 60);
        let make = |path: &str, aged: bool| {
            let path = one.join(path);
            std::fs::create_dir_all(&path).unwrap();
            if aged {
                let folder = std::fs::File::open(&path).unwrap();
                folder.set_modified(old).unwrap();
            }
            path
        };
        let gone = [
            make("coming-a", true),
            make("game/saves/.adding-a", true),
            make("game/saves/.going-back-a", true),
        ];
        make("game/saves/.going-back-b/.old", false);
        let stays = [
            make("coming-b", false),
            make("game/saves/Home", true),
            make("game/saves/.going-back-b", true),
        ];
        store.forget_unfinished();
        assert!(gone.iter().all(|path| !path.exists()));
        assert!(stays.iter().all(|path| path.exists()));
    }

    #[test]
    fn the_trash_is_emptied_and_used_again() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        store.empty_trash().unwrap();
        std::fs::write(store.trash_place().unwrap().join("a"), "a").unwrap();
        // Closed as it was being emptied once.
        std::fs::create_dir_all(folder.path().join(".emptying-x/trash/b")).unwrap();
        store.empty_trash().unwrap();
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
        assert!(store.trash_place().unwrap().exists());
    }

    #[test]
    fn paths_stay_inside() {
        assert!(inside("com/mojang/a.jar").is_ok());
        for bad in ["", "/etc/passwd", "../a", "a/../../b", "./a"] {
            assert!(inside(bad).is_err(), "{bad}");
        }
    }
}
