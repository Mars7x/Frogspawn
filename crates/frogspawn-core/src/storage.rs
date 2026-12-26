//! What's kept, how large it is, and which game files nothing uses any more.

use crate::installation::Installation;
use crate::loader;
use crate::plan::AssetIndex;
use crate::prepare::kept;
use crate::store::{Store, inside};
use crate::version::Version;
use crate::{Error, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// How large everything is, in bytes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Storage {
    /// Game files no installation uses.
    pub unused: u64,
    /// Those that are used.
    pub shared: u64,
    pub backups: u64,
    /// Each installation, by its id.
    pub each: Vec<(String, u64)>,
}

pub fn measure(store: &Store, all: &[Installation]) -> Storage {
    let unused: u64 = unused(store, all).iter().map(|path| size(path)).sum();
    Storage {
        unused,
        shared: size(&store.shared()).saturating_sub(unused),
        backups: size(&store.backups()),
        each: all
            .iter()
            .map(|one| (one.id.clone(), size(&one.folder(store))))
            .collect(),
    }
}

/// Deletes the game files no installation uses.
pub fn clear(store: &Store, all: &[Installation]) -> Result<()> {
    for path in unused(store, all) {
        let gone = match path.is_dir() {
            true => std::fs::remove_dir_all(&path),
            false => std::fs::remove_file(&path),
        };
        match gone {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(Error::Disk(error));
            }
            _ => {}
        }
    }
    Ok(())
}

/// A file's size, or a folder's with all that's in it. Links count for
/// nothing and aren't followed.
fn size(path: &Path) -> u64 {
    let Ok(found) = std::fs::symlink_metadata(path) else {
        return 0;
    };
    if !found.is_dir() {
        return if found.is_file() { found.len() } else { 0 };
    }
    let within = std::fs::read_dir(path).into_iter().flatten().flatten();
    within.map(|entry| size(&entry.path())).sum()
}

/// What can go: versions, mod loaders, Javas and assets that belong to no
/// installation. Where one's needs aren't all known, those that might be its
/// own stay. Libraries stay too: a mod loader makes some of them itself.
fn unused(store: &Store, all: &[Installation]) -> Vec<PathBuf> {
    let shared = store.shared();
    let versions: HashSet<&str> = all.iter().map(|one| one.version.as_str()).collect();
    let mut gone = others(&shared.join("versions"), |name| versions.contains(name));
    let loaders: HashSet<PathBuf> = all
        .iter()
        .filter_map(|one| loader::folder(store, one.loader.as_ref()?, &one.version).ok())
        .collect();
    gone.extend(
        others(&shared.join("loaders"), |_| false)
            .into_iter()
            .filter(|path| !loaders.contains(path)),
    );
    let known: Option<Vec<Version>> = versions.iter().map(|id| kept(store, id)).collect();
    let Some(known) = known else {
        return gone;
    };
    let javas: HashSet<String> = known
        .iter()
        .map(|version| version.java().to_string())
        .collect();
    gone.extend(others(&shared.join("java"), |name| {
        // A newer release that's to take its place, or on its way.
        javas.contains(name.split('.').next().unwrap_or(name))
    }));

    let indexes = store.assets().join("indexes");
    let mut used = HashSet::new();
    let mut names = HashSet::new();
    for version in &known {
        let name = format!("{}.json", version.asset_index.id);
        let list = inside(&name).and_then(|name| Ok(std::fs::read(indexes.join(name))?));
        let Ok(files) = list.and_then(|list| AssetIndex::read(&list)?.files(store)) else {
            return gone;
        };
        used.extend(files.into_iter().map(|file| file.path));
        names.insert(name);
    }
    gone.extend(others(&indexes, |name| names.contains(name)));
    // The same again, by name: see `old.rs`.
    let by_name = store.assets().join("virtual");
    gone.extend(others(&by_name, |id| names.contains(&format!("{id}.json"))));
    for folder in others(&store.assets().join("objects"), |_| false) {
        gone.extend(
            others(&folder, |_| false)
                .into_iter()
                .filter(|path| !used.contains(path)),
        );
    }
    gone
}

/// What's in `folder` but for what `keep` says by its name.
fn others(folder: &Path, keep: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    let within = std::fs::read_dir(folder).into_iter().flatten().flatten();
    within
        .filter(|entry| entry.file_name().to_str().is_some_and(|name| !keep(name)))
        .map(|entry| entry.path())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installation;
    use crate::store::write;

    const USED: &str = "0123456789012345678901234567890123456789";
    const OTHER: &str = "9923456789012345678901234567890123456789";

    fn version(store: &Store, id: &str, java: u32) {
        let version = format!(
            r#"{{"id":"{id}","type":"release","mainClass":"a","javaVersion":{{"majorVersion":{java}}},
            "assetIndex":{{"id":"{id}","sha1":"","size":0,"url":""}},"downloads":{{}},"libraries":[],
            "arguments":{{"game":[],"jvm":[]}}}}"#
        );
        write(&store.version(id).join("version.json"), version.as_bytes()).unwrap();
        write(&store.java(java).join("bin/java"), b"java").unwrap();
    }

    #[test]
    fn only_what_nothing_uses_goes() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        version(&store, "1.21", 21);
        version(&store, "1.20.1", 17);
        let objects = store.assets().join("objects");
        for hash in [USED, OTHER] {
            write(&objects.join(&hash[..2]).join(hash), b"12345").unwrap();
        }
        let index = store.assets().join("indexes/1.21.json");
        let list = format!(r#"{{"objects":{{"a":{{"hash":"{USED}","size":5}}}}}}"#);
        let one = installation::create(&store, "One", "hill", "1.21").unwrap();
        let all = [one];

        // Which assets it needs isn't known: all of them stay.
        clear(&store, &all).unwrap();
        assert!(objects.join("99").join(OTHER).exists());
        assert!(!store.version("1.20.1").exists() && !store.java(17).exists());

        write(&index, list.as_bytes()).unwrap();
        assert_eq!(measure(&store, &all).unused, 5);
        clear(&store, &all).unwrap();
        assert!(objects.join("01").join(USED).exists());
        assert!(!objects.join("99").join(OTHER).exists());
        assert!(store.version("1.21").exists() && store.java(21).exists());
        let now = measure(&store, &all);
        assert_eq!((now.unused, now.each.len()), (0, 1));
        assert!(now.shared > 0);
    }
}
