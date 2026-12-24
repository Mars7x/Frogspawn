//! The installations: each a version of Minecraft with a folder of its own
//! for its worlds and settings.

use crate::loader::Loader;
use crate::packs;
use crate::store::{Store, move_if_there, write};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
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
    /// What runs its mods.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loader: Option<Loader>,
    /// The mod pack it was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pack: Option<packs::From>,
    /// In GB.
    pub memory: u32,
    /// Seconds since 1970.
    pub created: u64,
    pub played: Option<u64>,
    /// When each of its servers was last joined, by address.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub joined: BTreeMap<String, u64>,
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
        let Ok(bytes) = std::fs::read(folder.path().join("installation.json")) else {
            continue;
        };
        match serde_json::from_slice::<Installation>(&bytes) {
            Ok(found) => all.push(Installation {
                id,
                memory: found.memory.clamp(*MEMORY.start(), *MEMORY.end()),
                ..found
            }),
            Err(error) => log::warn!("The installation {id} can’t be read: {error}"),
        }
    }
    sort(&mut all);
    Ok(all)
}

pub fn sort(all: &mut [Installation]) {
    all.sort_by(|a, b| b.newest().cmp(&a.newest()).then_with(|| a.id.cmp(&b.id)));
}

/// Makes a new one, with a folder that's its own.
pub fn create(store: &Store, name: &str, block: &str, version: &str) -> Result<Installation> {
    std::fs::create_dir_all(store.installations())?;
    let base = folder_name(name);
    let mut count = 1;
    let id = loop {
        let id = match count {
            1 => base.clone(),
            _ => format!("{base}-{count}"),
        };
        match std::fs::create_dir(store.installations().join(&id)) {
            Ok(()) => break id,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => count += 1,
            Err(error) => return Err(error.into()),
        }
    };
    let made = Installation {
        id,
        name: name.to_owned(),
        block: block.to_owned(),
        version: version.to_owned(),
        loader: None,
        pack: None,
        memory: MEMORY_FIRST,
        created: now(),
        played: None,
        joined: BTreeMap::new(),
    };
    save(store, &made)?;
    Ok(made)
}

pub fn save(store: &Store, installation: &Installation) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(installation)
        .map_err(|error| Error::Unknown(error.to_string()))?;
    write(
        &installation.folder(store).join("installation.json"),
        &bytes,
    )
}

/// Puts it in the trash, its worlds and their backups with it. Where it's
/// kept there.
pub fn delete(store: &Store, installation: &Installation) -> Result<PathBuf> {
    crate::store::inside(&installation.id)?;
    let _ = std::fs::remove_dir_all(store.previews().join(&installation.id));
    let place = store.trash_place()?;
    std::fs::rename(installation.folder(store), place.join("installation"))?;
    move_if_there(
        &store.backups().join(&installation.id),
        &place.join("backups"),
    )?;
    Ok(place)
}

/// Takes it out of the trash again.
pub fn undelete(store: &Store, installation: &Installation, place: &Path) -> Result<()> {
    let to = installation.folder(store);
    if to.exists() {
        return Err(Error::Disk(std::io::ErrorKind::AlreadyExists.into()));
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
