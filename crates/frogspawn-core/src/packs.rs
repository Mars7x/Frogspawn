//! Mod packs: a version of the game, a loader, and all the mods and settings
//! someone put together, as Modrinth's `.mrpack` files say it.

use crate::fetch::{Check, Fetcher, File, Progress};
use crate::installation::{self, Installation};
use crate::loader::{Kind, Loader, open, part};
use crate::modrinth::{self, Release, Sort, best};
use crate::mods::{self, Added, New, Next};
use crate::store::{Store, inside};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

/// The most one of a pack's own files may be, unpacked.
const FILE_LIMIT: u64 = 512 << 20;

/// The pack an installation was made from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct From {
    pub project: String,
    /// The id of its version, and what its maker calls it.
    pub version: String,
    pub number: String,
    pub name: String,
}

#[derive(Deserialize)]
struct Index {
    files: Vec<Listed>,
    dependencies: HashMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    path: String,
    hashes: modrinth::Hashes,
    downloads: Vec<String>,
    #[serde(default)]
    file_size: u64,
    #[serde(default)]
    env: HashMap<String, String>,
}

/// A pack that's been read, its own file still beside it.
pub struct Pack {
    index: Index,
    pub version: String,
    pub loader: Option<Loader>,
    file: tempfile::TempPath,
}

/// The newest finished version of the pack `project`.
pub fn newest(fetcher: &Fetcher, project: &str) -> Result<Release> {
    let all = modrinth::all_releases(fetcher, project)?;
    best(&all)
        .cloned()
        .ok_or_else(|| Error::Unknown("a pack with no version".to_owned()))
}

/// Downloads and reads one.
pub fn read(
    fetcher: &Fetcher,
    store: &Store,
    release: &Release,
    progress: &Progress,
) -> Result<Pack> {
    let from = release
        .file()
        .ok_or_else(|| Error::Unknown("a pack with no file".to_owned()))?;
    let making = store.making();
    std::fs::create_dir_all(&making)?;
    let path = tempfile::NamedTempFile::new_in(&making)?.into_temp_path();
    let file = File {
        url: from.url.clone(),
        path: path.to_path_buf(),
        check: Check::Sha512(from.hashes.sha512.clone()),
        size: Some(from.size),
    };
    fetcher.all(&[file], progress)?;
    let bytes = part(&mut open(&path)?, "modrinth.index.json")?;
    let index: Index =
        serde_json::from_slice(&bytes).map_err(|error| Error::Unknown(error.to_string()))?;
    let version = index.dependencies.get("minecraft").cloned();
    let version = version.ok_or_else(|| Error::Unknown("a pack for no version".to_owned()))?;
    let loader = index.dependencies.iter().find_map(|(name, version)| {
        let kind = Kind::from_id(name.trim_end_matches("-loader"))?;
        Some(Loader {
            kind,
            version: version.clone(),
        })
    });
    if let Some(loader) = loader.as_ref().filter(|loader| loader.kind == Kind::Forge) {
        return Err(Error::NoLoader(loader.kind.name()));
    }
    Ok(Pack {
        index,
        version,
        loader,
        file: path,
    })
}

fn sort_of(folder: &str) -> Option<Sort> {
    match folder {
        "mods" => Some(Sort::Mod),
        "resourcepacks" => Some(Sort::Textures),
        "shaderpacks" => Some(Sort::Shaders),
        _ => None,
    }
}

/// Puts a pack in `one`: in place of what the pack it came from put there,
/// with what was added by hand left as it is. With `why`, there's a way back.
pub fn install(
    fetcher: &Fetcher,
    store: &Store,
    one: &mut Installation,
    pack: Pack,
    from: From,
    why: Option<&str>,
    progress: &Progress,
) -> Result<()> {
    let game = one.game_folder(store);
    let (mut new, mut others) = (Vec::new(), Vec::new());
    for listed in &pack.index.files {
        if listed
            .env
            .get("client")
            .is_some_and(|it| it == "unsupported")
        {
            continue;
        }
        let path = inside(&listed.path)?;
        let url = listed.downloads.first().cloned();
        let url = url.ok_or_else(|| Error::Unknown(format!("nowhere to get {}", listed.path)))?;
        let sort = match listed.path.split_once('/') {
            Some((folder, file)) if !file.contains('/') => sort_of(folder).map(|sort| (sort, file)),
            _ => None,
        };
        match sort {
            Some((sort, file)) => new.push(New {
                url,
                sha512: listed.hashes.sha512.clone(),
                added: Added {
                    sort,
                    file: file.to_owned(),
                    name: file
                        .rsplit_once('.')
                        .map_or(file, |(name, _)| name)
                        .to_owned(),
                    on: true,
                    sha1: listed.hashes.sha1.clone(),
                    size: listed.file_size,
                    from: None,
                    helper: false,
                    packed: true,
                },
            }),
            None => others.push(File {
                url,
                path: game.join(path),
                check: Check::Sha512(listed.hashes.sha512.clone()),
                size: Some(listed.file_size),
            }),
        }
    }
    mods::name(fetcher, &mut new)?;
    // Its own settings go in first: a mod would read them as it starts.
    fetcher.all(&others, progress)?;
    unpack(&pack.file, &game)?;
    let there = mods::list(store, one);
    let mut all: Vec<Added> = there.into_iter().filter(|added| !added.packed).collect();
    let has = |added: &Added, all: &[Added]| {
        all.iter()
            .any(|one| (one.sort, &one.file) == (added.sort, &added.file))
    };
    // Mods that came as files of the pack's own are the pack's too.
    for added in &mut all {
        added.packed = added.from.is_none() && one.pack.is_none();
    }
    new.retain(|new| !has(&new.added, &all));
    all.extend(new.iter().map(|new| new.added.clone()));
    let next = Next {
        version: pack.version,
        loader: pack.loader,
        all,
        new,
    };
    mods::apply(fetcher, store, one, next, why, progress)?;
    one.pack = Some(from);
    installation::save(store, one)
}

/// Unpacks what a pack carries itself into the game's folder.
fn unpack(file: &Path, game: &Path) -> Result<()> {
    let mut zip = open(file)?;
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    // Those for players are later, so they stay on top.
    for within in ["overrides/", "client-overrides/"] {
        for name in names.iter().filter(|name| !name.ends_with('/')) {
            let Some(path) = name.strip_prefix(within) else {
                continue;
            };
            let to = game.join(inside(path)?);
            if let Some(folder) = to.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let from = zip
                .by_name(name)
                .map_err(|error| Error::Damaged(error.to_string()))?;
            // A new file beside it, moved into its place: never through a
            // link that's there.
            let folder = to.parent().unwrap_or(game);
            let mut kept = tempfile::NamedTempFile::new_in(folder)?;
            std::io::copy(&mut std::io::Read::take(from, FILE_LIMIT), &mut kept)?;
            kept.persist(&to).map_err(|error| error.error)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn unpacks_only_inside() {
        let folder = tempfile::tempdir().unwrap();
        let make = |names: &[&str]| {
            let path = folder.path().join("a.mrpack");
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            for name in names {
                let options = zip::write::SimpleFileOptions::default();
                zip.start_file(*name, options).unwrap();
                zip.write_all(name.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
            path
        };
        let game = folder.path().join("game");
        let good = make(&["client-overrides/a", "overrides/a", "overrides/b/c", "d"]);
        unpack(&good, &game).unwrap();
        assert_eq!(
            std::fs::read(game.join("a")).unwrap(),
            b"client-overrides/a"
        );
        assert!(game.join("b/c").exists() && !game.join("d").exists());
        let bad = make(&["overrides/../../out"]);
        assert!(unpack(&bad, &game).is_err());
        assert!(!folder.path().join("out").exists());
    }
}
