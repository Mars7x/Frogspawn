//! The installations: each a version of Minecraft with a folder of its own
//! for its worlds and settings.

use crate::loader::Loader;
use crate::packs;
use crate::store::{Store, move_if_there, write};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// The least and most memory an installation may have, and what a new one
/// gets, in GB.
pub const MEMORY: std::ops::RangeInclusive<u32> = 2..=12;
const MEMORY_FIRST: u32 = 4;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installation {
    /// Its folder's name, which never changes.
    #[serde(skip)]
    pub id: String,
    pub name: String,
    /// The block it's shown as.
    pub block: String,
    pub version: String,
    /// Rust Edition uses Horizon in its own game directory. Older installations use Java.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub horizon: bool,
    /// What runs its mods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loader: Option<Loader>,
    /// The mod pack it was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<packs::From>,
    /// What it goes by between friends, once it's been sent to one or come
    /// from one: the same on both sides.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared: Option<String>,
    /// What was sent, as a number: another once it's changed since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<u64>,
    /// The pack it's being made from, till all of that is in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coming: Option<packs::Coming>,
    /// A version it's to move to once all its mods work with that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wants: Option<String>,
    /// In GB.
    pub memory: u32,
    /// Whether its mods may listen to the microphone.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hears: bool,
    /// Whether they may see through the camera.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sees: bool,
    /// Seconds since 1970.
    pub created: u64,
    pub played: Option<u64>,
    /// When each of its servers was last joined, by address.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub joined: BTreeMap<String, u64>,
    /// When those added from here were.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub added: BTreeMap<String, u64>,
}

impl Installation {
    /// When something last happened to it, to put the newest first.
    pub fn newest(&self) -> u64 {
        self.played.unwrap_or(0).max(self.created)
    }

    /// The folder the game keeps its worlds and settings in.
    pub fn game_folder(&self, store: &Store) -> PathBuf {
        self.folder(store).join("game")
    }

    pub fn folder(&self, store: &Store) -> PathBuf {
        store.installations().join(&self.id)
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// All of them, the newest first. One that can't be read is left alone and
/// left out.
pub fn list(store: &Store) -> Result<Vec<Installation>> {
    let folders = match std::fs::read_dir(store.installations()) {
        Ok(folders) => folders,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut all = Vec::new();
    for folder in folders {
        let folder = folder?;
        let Ok(id) = folder.file_name().into_string() else {
            continue;
        };
        match read(store, &id) {
            Ok(found) => all.push(found),
            Err(Error::Disk(_)) => {}
            Err(error) => log::warn!("The installation {id} can’t be read: {error}"),
        }
    }
    sort(&mut all);
    Ok(all)
}

/// The one in the folder called `id`, as it was last written down.
pub fn read(store: &Store, id: &str) -> Result<Installation> {
    let path = store.installations().join(id).join("installation.json");
    let found: Installation = serde_json::from_slice(&std::fs::read(path)?)
        .map_err(|error| Error::Damaged(error.to_string()))?;
    Ok(Installation {
        id: id.to_owned(),
        memory: found.memory.clamp(*MEMORY.start(), *MEMORY.end()),
        ..found
    })
}

pub fn sort(all: &mut [Installation]) {
    all.sort_by(|a, b| b.newest().cmp(&a.newest()).then_with(|| a.id.cmp(&b.id)));
}

/// Makes a new one, with a folder that's its own.
pub fn create(store: &Store, name: &str, block: &str, version: &str) -> Result<Installation> {
    let made = make(store, name, block, version)?;
    save(store, &made)?;
    Ok(made)
}

/// The same, but for writing down what it is.
pub fn make(store: &Store, name: &str, block: &str, version: &str) -> Result<Installation> {
    Ok(Installation {
        id: new_folder(store, name)?,
        name: name.to_owned(),
        block: block.to_owned(),
        version: version.to_owned(),
        horizon: false,
        loader: None,
        pack: None,
        shared: None,
        sent: None,
        coming: None,
        wants: None,
        memory: MEMORY_FIRST,
        hears: false,
        sees: false,
        created: now(),
        played: None,
        joined: BTreeMap::new(),
        added: BTreeMap::new(),
    })
}

/// The folders of those deleted since the launcher opened.
fn deleted() -> MutexGuard<'static, BTreeSet<PathBuf>> {
    static ALL: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    ALL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Makes a folder for an installation called `name`. Its name.
fn new_folder(store: &Store, name: &str) -> Result<String> {
    std::fs::create_dir_all(store.installations())?;
    let base = folder_name(name);
    let mut count = 1;
    loop {
        let id = match count {
            1 => base.clone(),
            _ => format!("{base}-{count}"),
        };
        // One that was just deleted can come back, and is told by its folder.
        if deleted().contains(&store.installations().join(&id)) {
            count += 1;
            continue;
        }
        match std::fs::create_dir(store.installations().join(&id)) {
            Ok(()) => return Ok(id),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => count += 1,
            Err(error) => return Err(error.into()),
        }
    }
}

/// Makes another just like `one`, with its worlds, mods and settings, but not
/// their backups.
pub fn copy(store: &Store, one: &Installation, name: &str, block: &str) -> Result<Installation> {
    let made = Installation {
        id: new_folder(store, name)?,
        name: name.to_owned(),
        block: block.to_owned(),
        shared: None,
        sent: None,
        wants: None,
        created: now(),
        played: None,
        joined: BTreeMap::new(),
        added: BTreeMap::new(),
        ..one.clone()
    };
    let folder = made.folder(store);
    let copied = || {
        // Elsewhere till all of it's there: what's cut short is cleared away.
        std::fs::create_dir_all(store.making())?;
        let making = tempfile::tempdir_in(store.making())?;
        copy_folder(&one.game_folder(store), &making.path().join("game"))?;
        let list = one.folder(store).join("mods.json");
        if list.exists() {
            std::fs::copy(list, making.path().join("mods.json"))?;
        }
        std::fs::rename(making.keep(), &folder)?;
        crate::worlds::call_copies(store, &made)?;
        // Last: without it the folder isn't an installation yet.
        save(store, &made)
    };
    if let Err(error) = copied() {
        std::fs::remove_dir_all(&folder)?;
        return Err(error);
    }
    Ok(made)
}

/// Links are left out, as the game could have made them to anywhere, and so
/// is the lock it holds on a world.
pub(crate) fn copy_folder(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    if !std::fs::symlink_metadata(from).is_ok_and(|found| found.is_dir()) {
        return Ok(());
    }
    crate::guard::walk(from, from, &mut |path, file| {
        match file {
            None => std::fs::create_dir(to.join(path))?,
            Some(_) if path.ends_with("session.lock") => {}
            Some(mut file) => {
                std::io::copy(&mut file, &mut std::fs::File::create(to.join(path))?)?;
            }
        }
        Ok(())
    })
}

pub fn save(store: &Store, installation: &Installation) -> Result<()> {
    let (path, bytes) = written(store, installation)?;
    write(&path, &bytes)
}

/// The file `installation` is kept in, and what goes in it.
pub fn written(store: &Store, installation: &Installation) -> Result<(PathBuf, Vec<u8>)> {
    let bytes = serde_json::to_vec_pretty(installation)
        .map_err(|error| Error::Unknown(error.to_string()))?;
    Ok((installation.folder(store).join("installation.json"), bytes))
}

/// Puts it in the trash, its worlds and their backups with it. Where it's
/// kept there.
pub fn delete(store: &Store, installation: &Installation) -> Result<PathBuf> {
    crate::store::inside(&installation.id)?;
    let _ = std::fs::remove_dir_all(store.previews().join(&installation.id));
    let place = store.trash_place()?;
    let folder = installation.folder(store);
    std::fs::rename(&folder, place.join("installation"))?;
    let backups = store.backups().join(&installation.id);
    if let Err(error) = move_if_there(&backups, &place.join("backups")) {
        // Not in the trash without a way out of it.
        std::fs::rename(place.join("installation"), folder)?;
        return Err(error);
    }
    deleted().insert(folder);
    Ok(place)
}

/// Takes it out of the trash again.
pub fn undelete(store: &Store, installation: &Installation, place: &Path) -> Result<()> {
    let to = installation.folder(store);
    if to.exists() {
        return Err(Error::Here);
    }
    std::fs::rename(place.join("installation"), to)?;
    move_if_there(
        &place.join("backups"),
        &store.backups().join(&installation.id),
    )
}

/// A folder's name made from the installation's: plain letters and numbers,
/// so that every tool can deal with it.
fn folder_name(name: &str) -> String {
    let mut plain = String::new();
    for letter in name.chars().flat_map(char::to_lowercase) {
        if letter.is_ascii_alphanumeric() {
            plain.push(letter);
        } else if !plain.is_empty() && !plain.ends_with('-') {
            plain.push('-');
        }
        if plain.len() >= 40 {
            break;
        }
    }
    let plain = plain.trim_end_matches('-');
    match plain.is_empty() {
        true => "installation".to_owned(),
        false => plain.to_owned(),
    }
}

/// `name`, with a number after it if another has it.
pub fn free_name(name: &str, all: &[Installation]) -> String {
    let taken = |name: &str| all.iter().any(|other| other.name == name);
    let mut free = name.to_owned();
    let mut count = 2;
    while taken(&free) {
        free = format!("{name} {count}");
        count += 1;
    }
    free
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_made_after_a_deletion_leaves_it_room_to_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let make = || create(&store, "Mine", "hill", "26.4.1").unwrap();
        let first = make();
        let place = delete(&store, &first).unwrap();
        assert_ne!(make().id, first.id);
        undelete(&store, &first, &place).unwrap();
        assert_eq!(list(&store).unwrap().len(), 2);
    }

    #[test]
    fn made_kept_and_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        assert_eq!(list(&store).unwrap(), []);
        let mut one = create(&store, "My Minecraft", "hill", "26.4.1").unwrap();
        let two = create(&store, "My Minecraft", "lake", "1.20.1").unwrap();
        assert_eq!(
            (one.id.as_str(), two.id.as_str()),
            ("my-minecraft", "my-minecraft-2")
        );
        one.name = "Renamed".to_owned();
        one.played = Some(now() + 60);
        save(&store, &one).unwrap();
        // The one just played comes first.
        assert_eq!(list(&store).unwrap(), [one.clone(), two.clone()]);

        std::fs::create_dir_all(two.game_folder(&store).join("saves/World")).unwrap();
        let place = delete(&store, &two).unwrap();
        assert_eq!(list(&store).unwrap(), [one.clone()]);
        assert_eq!(std::fs::read_dir(store.installations()).unwrap().count(), 1);
        undelete(&store, &two, &place).unwrap();
        assert_eq!(list(&store).unwrap(), [one, two.clone()]);
        assert!(two.game_folder(&store).join("saves/World").exists());
        delete(&store, &two).unwrap();
        store.empty_trash().unwrap();
        assert!(!store.trash().exists());
    }

    #[test]
    fn a_copy_is_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let mut one = create(&store, "One", "hill", "26.4.1").unwrap();
        (one.memory, one.played, one.shared) = (8, Some(5), Some("a".to_owned()));
        let game = one.game_folder(&store);
        let world = game.join("saves/Lake");
        std::fs::create_dir_all(&world).unwrap();
        std::fs::write(world.join("level.dat"), "lake").unwrap();
        std::fs::write(world.join("session.lock"), "").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", game.join("link")).unwrap();
        let pond = crate::worlds::create(&store, &one, "Pond", crate::worlds::Mode::Creative, 7);
        let two = copy(&store, &one, "One copy", "lake").unwrap();
        let names = |of| -> Vec<String> {
            let all = crate::worlds::list(&store, of).into_iter();
            all.map(|world| world.name).collect()
        };
        assert_eq!(
            (names(&one), names(&two)),
            (vec!["Pond".into()], vec!["Pond copy".into()])
        );
        assert_eq!(pond.unwrap(), "Pond");
        assert_eq!((two.memory, two.played), (8, None));
        assert_eq!((two.id.as_str(), &two.shared), ("one-copy", &None));
        let there = two.game_folder(&store);
        std::fs::write(world.join("level.dat"), "changed").unwrap();
        let level = std::fs::read(there.join("saves/Lake/level.dat")).unwrap();
        assert_eq!(level, b"lake");
        assert!(!there.join("saves/Lake/session.lock").exists());
        assert!(std::fs::symlink_metadata(there.join("link")).is_err());
        assert!(list(&store).unwrap().contains(&two));
    }

    #[test]
    fn folder_names_are_plain() {
        assert_eq!(folder_name("Émile’s  Game!"), "mile-s-game");
        assert_eq!(folder_name("../../etc"), "etc");
        assert_eq!(folder_name("世界"), "installation");
    }

    #[test]
    fn names_are_free() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = create(&store, "My Minecraft", "hill", "1.20.1").unwrap();
        assert_eq!(free_name("My Minecraft", &[one]), "My Minecraft 2");
        assert_eq!(free_name("My Minecraft", &[]), "My Minecraft");
    }
}
