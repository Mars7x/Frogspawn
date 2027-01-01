//! iPhone installations are always Horizon installations. The first one uses
//! the original preview's directory, so upgrading never moves a saved world.
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize, Clone)]
pub struct Installation {
    pub name: String,
    pub distance: u8,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Library {
    pub selected: usize,
    pub installations: Vec<Installation>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            selected: 0,
            installations: vec![Installation {
                name: "Rust Edition".into(),
                distance: 12,
            }],
        }
    }
}

impl Library {
    const FILE: &str = "installations.json";

    pub fn load(root: &Path) -> io::Result<Self> {
        let data = match fs::read(root.join(Self::FILE)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e),
        };
        let library: Self = serde_json::from_slice(&data)?;
        if library.selected >= library.installations.len()
            || library
                .installations
                .iter()
                .any(|i| !(2..=128).contains(&i.distance) || i.name.trim().is_empty())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid installation settings",
            ));
        }
        Ok(library)
    }

    pub fn save(&self, root: &Path) -> io::Result<()> {
        fs::create_dir_all(root)?;
        let mut tmp = tempfile::NamedTempFile::new_in(root)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.as_file().sync_all()?;
        tmp.persist(root.join(Self::FILE))?;
        Ok(())
    }

    pub fn edit(&mut self, name: &str, distance: u8, new: bool) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err("Use a name between 1 and 64 characters.".into());
        }
        if self.installations.iter().enumerate().any(|(i, item)| {
            (new || i != self.selected) && item.name.to_lowercase() == name.to_lowercase()
        }) {
            return Err("An installation already has that name.".into());
        }
        let item = Installation {
            name: name.into(),
            distance,
        };
        if new {
            self.selected = self.installations.len();
            self.installations.push(item);
        } else {
            self.installations[self.selected] = item;
        }
        Ok(())
    }

    // Installations are append-only. Display names are never filesystem paths.
    pub fn game(&self, root: &Path) -> PathBuf {
        if self.selected == 0 {
            root.join("game")
        } else {
            root.join("installations")
                .join(self.selected.to_string())
                .join("game")
        }
    }
}

pub fn files(root: &Path, worlds: bool) -> io::Result<Vec<PathBuf>> {
    let folder = root.join(if worlds { "saves" } else { "screenshots" });
    if !folder.try_exists()? {
        return Ok(vec![]);
    }
    if !folder.symlink_metadata()?.is_dir() {
        return Err(io::Error::other("Expected a game folder"));
    }
    let mut paths = vec![];
    for item in fs::read_dir(folder)? {
        let item = item?;
        let path = item.path();
        let ty = item.file_type()?;
        if worlds {
            if !ty.is_dir()
                || !path
                    .join("level.dat")
                    .symlink_metadata()
                    .is_ok_and(|s| s.is_file())
            {
                continue;
            }
        } else if !ty.is_file()
            || !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("png"))
        {
            continue;
        }
        paths.push(path);
    }
    paths.sort();
    if !worlds {
        paths.reverse()
    }
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upgrade_create_rename_relaunch() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let mut lib = Library::load(root).unwrap();
        let save = root.join("game/saves/Sept");
        fs::create_dir_all(&save).unwrap();
        fs::write(save.join("level.dat"), [1]).unwrap();
        assert_eq!(files(&lib.game(root), true).unwrap(), [save]);
        assert!(lib.edit("rust edition", 8, true).is_err());
        lib.edit("Second", 8, true).unwrap();
        let game = lib.game(root);
        assert!(files(&game, true).unwrap().is_empty());
        lib.edit("Another / name", 16, false).unwrap();
        lib.save(root).unwrap();
        let restored = Library::load(root).unwrap();
        assert_eq!(restored.game(root), game);
        assert_eq!(restored.installations[1].distance, 16);
    }
    #[test]
    fn invalid_settings_do_not_reset_saves() {
        let d = tempfile::tempdir().unwrap();
        fs::write(
            d.path().join(Library::FILE),
            br#"{"selected":0,"installations":[]}"#,
        )
        .unwrap();
        assert!(Library::load(d.path()).is_err());
    }
}
