//! Mod packs: a version of the game, a loader, and all the mods and settings
//! someone put together, as Modrinth's `.mrpack` files say it.

use crate::fetch::{Check, Fetcher, File, Progress};
use crate::installation::{self, Installation};
use crate::loader::{Kind, Loader, open, part};
use crate::looks;
use crate::modrinth::{self, Release, Sort, best};
use crate::mods::{self, Added, New, Next};
use crate::store::{Store, inside};
use crate::worlds::{self, packing, put};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// The most one of a pack's own files may be, unpacked.
const FILE_LIMIT: u64 = 512 << 20;
/// Where a pack may have its files come from: Modrinth's own rule. It could
/// have been put together by anyone, so nothing else is asked for anything.
const HOSTS: [&str; 4] = [
    "https://cdn.modrinth.com/",
    "https://github.com/",
    "https://raw.githubusercontent.com/",
    "https://gitlab.com/",
];
/// In the file one friend sends another, beside what every launcher reads:
/// which installation it is, to know it again when it's sent anew.
const MARK: &str = "frogspawn.json";
/// The files a mod keeps its settings in.
const SETTINGS: [&str; 9] = [
    "json",
    "json5",
    "toml",
    "properties",
    "cfg",
    "conf",
    "txt",
    "snbt",
    "yaml",
];

/// The pack an installation was made from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct From {
    pub project: String,
    /// The id of its version, and what its maker calls it.
    pub version: String,
    pub number: String,
    pub name: String,
}

/// A pack an installation is being made from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Coming {
    /// By its project on Modrinth.
    Project(String),
    /// A file, kept with the installation till then: see [`waiting`].
    File,
}

/// Where the file an installation is being made from waits.
pub fn waiting(store: &Store, one: &Installation) -> PathBuf {
    one.folder(store).join("coming.mrpack")
}

/// Where an installation's pack is from.
pub enum Source {
    Modrinth(From),
    /// A file, and what it says it goes by between friends.
    File(Option<String>),
}

#[derive(Deserialize)]
struct Index {
    #[serde(default)]
    name: String,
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
    /// What it's called.
    pub name: String,
    /// What it goes by between friends.
    pub shared: Option<String>,
    pub version: String,
    pub loader: Option<Loader>,
    file: Kept,
}

/// Its file: one that was downloaded, or someone's own.
enum Kept {
    Fetched(tempfile::TempPath),
    Theirs(PathBuf),
}

impl Kept {
    fn path(&self) -> &Path {
        match self {
            Kept::Fetched(path) => path,
            Kept::Theirs(path) => path,
        }
    }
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
    read_from(Kept::Fetched(path))
}

/// Reads one that's a file already.
pub fn read_file(file: &Path) -> Result<Pack> {
    read_from(Kept::Theirs(file.to_owned()))
}

fn read_from(file: Kept) -> Result<Pack> {
    let mut zip = open(file.path())?;
    let bytes = part(&mut zip, "modrinth.index.json").map_err(|_| Error::NotAPack)?;
    let mark = part(&mut zip, MARK).ok();
    let mark = mark.and_then(|bytes| serde_json::from_slice::<Mark>(&bytes).ok());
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
    // Without the one it's for, none of its mods would run.
    if loader.is_none() && index.dependencies.len() > 1 {
        return Err(Error::NoLoader);
    }
    let name: String = index.name.trim().chars().take(60).collect();
    Ok(Pack {
        name,
        shared: mark.map(|mark| mark.id),
        index,
        version,
        loader,
        file,
    })
}

#[derive(Serialize, Deserialize)]
struct Mark {
    id: String,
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
    source: Source,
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
        let allowed = |url: &&String| HOSTS.iter().any(|host| url.starts_with(host));
        let url = listed.downloads.iter().find(allowed).cloned();
        let url = url.ok_or_else(|| Error::Unknown(format!("nowhere to get {}", listed.path)))?;
        match place(&listed.path) {
            Some((sort, file)) => new.push(New {
                url,
                sha512: listed.hashes.sha512.clone(),
                added: Added {
                    sort,
                    file: file.to_owned(),
                    name: plain_name(file).to_owned(),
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
    let was = mods::list(store, one);
    // Its own settings go in first: a mod would read them as it starts.
    fetcher.all(&others, progress)?;
    let own = unpack(pack.file.path(), &game)?;
    // Mods that came as files of the pack's own are the pack's too.
    let mut all = mods::list(store, one);
    let same =
        |a: &Added, b: &Added| a.sort == b.sort && a.from.is_some() && a.project() == b.project();
    for added in &mut all {
        added.packed |= own.contains(&(added.sort, added.file.clone()));
    }
    all.retain(|added| !added.packed || own.contains(&(added.sort, added.file.clone())));
    let has = |added: &Added, all: &[Added]| {
        all.iter()
            .any(|one| (one.sort, &one.file) == (added.sort, &added.file))
    };
    new.retain(|new| !has(&new.added, &all));
    // Which of its packs and shaders are used is for its settings to say. One
    // a friend sent has only those that are.
    for new in new.iter_mut().filter(|new| new.added.sort != Sort::Mod) {
        let used = looks::used(store, one, new.added.sort);
        let was = was.iter().any(|was| was.on && same(was, &new.added));
        new.added.on = match source {
            Source::Modrinth(_) => was || used.contains(&new.added.file),
            Source::File(_) => true,
        };
    }
    all.extend(new.iter().map(|new| new.added.clone()));
    let next = Next {
        version: pack.version,
        loader: pack.loader,
        all,
        new,
    };
    mods::apply(fetcher, store, one, next, why, progress)?;
    match source {
        Source::Modrinth(from) => one.pack = Some(from),
        Source::File(shared) => one.shared = shared,
    }
    installation::save(store, one)
}

/// What the file at `path` of a pack is to the game, and its name, if it's a
/// mod, a resource pack or a shader.
fn place(path: &str) -> Option<(Sort, &str)> {
    let (folder, file) = path.split_once('/')?;
    let sort = sort_of(folder)?;
    (!file.contains('/')).then_some((sort, file))
}

/// Unpacks what a pack carries itself into the game's folder. Which mods
/// were in it. A world that's there already stays as it is.
fn unpack(file: &Path, game: &Path) -> Result<HashSet<(Sort, String)>> {
    let mut zip = open(file)?;
    let mut own = HashSet::new();
    let worlds = std::fs::read_dir(game.join("saves")).into_iter().flatten();
    let worlds: HashSet<String> = worlds
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    let names: Vec<String> = zip.file_names().map(str::to_owned).collect();
    // Those for players are later, so they stay on top.
    for within in ["overrides/", "client-overrides/"] {
        for name in names.iter().filter(|name| !name.ends_with('/')) {
            let Some(path) = name.strip_prefix(within) else {
                continue;
            };
            let to = game.join(inside(path)?);
            let world = path
                .strip_prefix("saves/")
                .and_then(|path| path.split('/').next());
            if world.is_some_and(|world| worlds.contains(world)) {
                continue;
            }
            own.extend(place(path).map(|(sort, file)| (sort, file.to_owned())));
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
            std::io::copy(&mut from.take(FILE_LIMIT), &mut kept)?;
            kept.persist(&to).map_err(|error| error.error)?;
        }
    }
    Ok(own)
}

/// The mods, resource packs and shaders a pack would bring and take away, by
/// name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub come: Vec<String>,
    pub go: Vec<String>,
}

/// What would be different with `pack` in `one`.
pub fn changes(
    fetcher: &Fetcher,
    store: &Store,
    one: &Installation,
    pack: &Pack,
) -> Result<Changes> {
    let (come, go) = differences(store, one, pack)?;
    let sums: Vec<String> = come.iter().filter_map(|(_, sum)| sum.clone()).collect();
    let known = modrinth::known(fetcher, &sums)?;
    let ids: Vec<String> = known.values().map(|one| one.project_id.clone()).collect();
    let projects = match ids.is_empty() {
        true => Vec::new(),
        false => modrinth::projects(fetcher, &ids)?,
    };
    let come = come.into_iter().map(|(file, sum)| {
        let project = sum.and_then(|sum| Some(&known.get(&sum)?.project_id));
        let project = project.and_then(|id| projects.iter().find(|one| one.id == *id));
        project.map_or_else(|| plain_name(&file).to_owned(), |one| one.title.clone())
    });
    Ok(Changes {
        come: come.collect(),
        go,
    })
}

type Files = Vec<(String, Option<String>)>;

/// The files that would come, with the SHA-1 of those that are links, and the
/// names of those that would go.
fn differences(store: &Store, one: &Installation, pack: &Pack) -> Result<(Files, Vec<String>)> {
    let there = mods::list(store, one);
    let listed = pack.index.files.iter().filter_map(|listed| {
        let sum = listed.hashes.sha1.clone();
        Some((place(&listed.path)?.1.to_owned(), Some(sum)))
    });
    let mut files: Files = listed.collect();
    let zip = open(pack.file.path())?;
    let own = zip.file_names().filter_map(|name| {
        let path = name
            .strip_prefix("overrides/")
            .or_else(|| name.strip_prefix("client-overrides/"))?;
        Some(place(path)?.1.to_owned())
    });
    files.extend(own.filter(|file| !file.is_empty()).map(|file| (file, None)));
    let comes = |file: &str| files.iter().any(|(name, _)| name == file);
    let gone = there
        .iter()
        .filter(|added| added.packed && !comes(&added.file));
    let gone = gone.map(|added| added.name.clone()).collect();
    files.retain(|(file, _)| !there.iter().any(|added| added.file == *file));
    Ok((files, gone))
}

/// A file's name without its end.
fn plain_name(file: &str) -> &str {
    file.rsplit_once('.').map_or(file, |(name, _)| name)
}

/// Saves `one` as a file a friend can open, in this launcher or another: its
/// version, its loader, and the mods that are on, as links to Modrinth where
/// it has them. With `worlds`, those too.
pub fn send(
    fetcher: &Fetcher,
    store: &Store,
    one: &Installation,
    worlds: bool,
    to: &Path,
) -> Result<()> {
    let all = mods::identify(fetcher, store, one)?;
    let sums: Vec<String> = all.iter().map(|added| added.sha1.clone()).collect();
    let known = modrinth::known(fetcher, &sums)?;
    save(
        store,
        one,
        &all,
        &known,
        worlds,
        &mut std::fs::File::create(to)?,
    )
}

fn save(
    store: &Store,
    one: &Installation,
    all: &[Added],
    known: &HashMap<String, Release>,
    worlds: bool,
    to: &mut std::fs::File,
) -> Result<()> {
    let game = one.game_folder(store);
    let (mut files, mut own) = (Vec::new(), Vec::new());
    for added in all.iter().filter(|added| added.on) {
        let folder = match added.sort {
            Sort::Mod | Sort::Pack => "mods",
            Sort::Textures => "resourcepacks",
            Sort::Shaders => "shaderpacks",
        };
        let path = format!("{folder}/{}", added.file);
        let release = known.get(&added.sha1);
        let file = release.and_then(|release| {
            let mut files = release.files.iter();
            files.find(|file| file.hashes.sha1 == added.sha1)
        });
        match file {
            Some(file) => files.push(serde_json::json!({
                "path": path,
                "hashes": { "sha1": file.hashes.sha1, "sha512": file.hashes.sha512 },
                "env": { "client": "required", "server": "optional" },
                "downloads": [file.url],
                "fileSize": file.size,
            })),
            None => own.push(path),
        }
    }
    let mut needs = HashMap::from([("minecraft".to_owned(), one.version.clone())]);
    if let Some(loader) = &one.loader {
        let name = match loader.kind {
            Kind::Fabric => "fabric-loader",
            Kind::Quilt => "quilt-loader",
            Kind::NeoForge => "neoforge",
        };
        needs.insert(name.to_owned(), loader.version.clone());
    }
    let index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "versionId": installation::now().to_string(),
        "name": one.name,
        "files": files,
        "dependencies": needs,
    });
    let mut zip = zip::ZipWriter::new(to);
    let options = zip::write::SimpleFileOptions::default().large_file(true);
    let begin =
        |zip: &mut zip::ZipWriter<_>, name: &str| zip.start_file(name, options).map_err(packing);
    begin(&mut zip, "modrinth.index.json")?;
    zip.write_all(index.to_string().as_bytes())?;
    if let Some(id) = &one.shared {
        begin(&mut zip, MARK)?;
        zip.write_all(serde_json::json!({ "id": id }).to_string().as_bytes())?;
    }
    for path in own {
        begin(&mut zip, &format!("overrides/{path}"))?;
        std::io::copy(&mut std::fs::File::open(game.join(path))?, &mut zip)?;
    }
    for path in settings(&game) {
        begin(&mut zip, &format!("overrides/{path}"))?;
        std::io::copy(&mut std::fs::File::open(game.join(path))?, &mut zip)?;
    }
    if worlds {
        for world in worlds::list(store, one) {
            let home = worlds::home(store, one, &world.folder)?;
            let top = format!("overrides/saves/{}", world.folder);
            put(&mut zip, &home, &top)?;
        }
    }
    zip.finish().map_err(packing)?.flush()?;
    Ok(())
}

/// The mods' own settings, by their places in the game's folder.
fn settings(game: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut left = vec!["config".to_owned()];
    while let Some(folder) = left.pop() {
        // Never through a link the game could have left.
        let path = game.join(&folder);
        if !std::fs::symlink_metadata(&path).is_ok_and(|found| found.is_dir()) {
            continue;
        }
        for entry in std::fs::read_dir(path).into_iter().flatten().flatten() {
            let (Ok(kind), Ok(name)) = (entry.file_type(), entry.file_name().into_string()) else {
                continue;
            };
            let end = name.rsplit_once('.').map(|(_, end)| end);
            let path = format!("{folder}/{name}");
            if kind.is_dir() {
                left.push(path);
            } else if kind.is_file() && end.is_some_and(|end| SETTINGS.contains(&end)) {
                found.push(path);
            }
        }
    }
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn a_pack_for_a_loader_there_is_not_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.mrpack");
        let read = |needs: serde_json::Value| {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file("modrinth.index.json", options).unwrap();
            let index = serde_json::json!({
                "formatVersion": 1, "game": "minecraft", "versionId": "1", "name": "a",
                "files": [], "dependencies": needs,
            });
            zip.write_all(index.to_string().as_bytes()).unwrap();
            zip.finish().unwrap();
            read_file(&path)
        };
        let other = read(serde_json::json!({ "minecraft": "1.20.1", "other": "1" }));
        assert!(matches!(other, Err(Error::NoLoader)));
        assert!(read(serde_json::json!({ "minecraft": "1.20.1" })).is_ok());
        let fabric = serde_json::json!({ "minecraft": "1.20.1", "fabric-loader": "0.19" });
        assert_eq!(read(fabric).unwrap().loader.unwrap().kind, Kind::Fabric);
    }

    #[test]
    fn goes_to_a_friend_and_is_known_again() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let mut one = installation::create(&store, "Moss’s farm", "hill", "26.4.1").unwrap();
        one.shared = Some("a1".to_owned());
        one.loader = Some(Loader {
            kind: Kind::Fabric,
            version: "0.19".to_owned(),
        });
        let game = one.game_folder(&store);
        let write = |path: &str, text: &str| {
            let path = game.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("mods/own.jar", "own");
        write("mods/off.jar.disabled", "off");
        write("mods/known.jar", "known");
        write("config/own/a.json", "{}");
        write("config/own/cache.bin", "no");
        write("options.txt", "mine");
        let mut all = mods::list(&store, &one);
        for added in &mut all {
            added.sha1 = added.file.clone();
        }
        let release: Release = serde_json::from_value(serde_json::json!({
            "id": "v", "project_id": "p", "files": [{
                "url": "https://cdn.modrinth.com/known.jar", "filename": "known.jar",
                "size": 5, "hashes": { "sha1": "known.jar", "sha512": "x" },
            }],
        }))
        .unwrap();
        let known = HashMap::from([("known.jar".to_owned(), release)]);
        let path = folder.path().join("farm.mrpack");
        let mut file = std::fs::File::create(&path).unwrap();
        save(&store, &one, &all, &known, true, &mut file).unwrap();

        let pack = read_file(&path).unwrap();
        assert_eq!(
            (pack.name.as_str(), pack.version.as_str()),
            ("Moss’s farm", "26.4.1")
        );
        assert_eq!((&pack.shared, &pack.loader), (&one.shared, &one.loader));
        assert_eq!(pack.index.files[0].path, "mods/known.jar");
        assert_eq!(pack.index.files.len(), 1);
        let two = installation::create(&store, "Two", "lake", "26.4.1").unwrap();
        let (new, gone) = differences(&store, &two, &pack).unwrap();
        let known = ("known.jar".to_owned(), Some("known.jar".to_owned()));
        assert_eq!(
            (new, gone),
            (vec![known, ("own.jar".to_owned(), None)], vec![])
        );
        let there = two.game_folder(&store);
        let own = unpack(&path, &there).unwrap();
        assert_eq!(own, HashSet::from([(Sort::Mod, "own.jar".to_owned())]));
        assert!(there.join("config/own/a.json").exists());
        assert!(!there.join("config/own/cache.bin").exists());
        assert!(!there.join("options.txt").exists());
        assert!(read_file(&game.join("mods/own.jar")).is_err());
    }

    #[test]
    fn a_world_there_already_stays() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.mrpack");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for name in [
            "overrides/saves/Lake/level.dat",
            "overrides/saves/New/level.dat",
        ] {
            let options = zip::write::SimpleFileOptions::default();
            zip.start_file(name, options).unwrap();
            zip.write_all(b"theirs").unwrap();
        }
        zip.finish().unwrap();
        let game = folder.path().join("game");
        std::fs::create_dir_all(game.join("saves/Lake")).unwrap();
        std::fs::write(game.join("saves/Lake/level.dat"), "mine").unwrap();
        unpack(&path, &game).unwrap();
        let read = |world: &str| std::fs::read(game.join("saves").join(world).join("level.dat"));
        assert_eq!(read("Lake").unwrap(), b"mine");
        assert_eq!(read("New").unwrap(), b"theirs");
    }
}
