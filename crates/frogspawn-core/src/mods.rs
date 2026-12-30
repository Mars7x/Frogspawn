//! What an installation has on top of the game: mods, resource packs and
//! shaders. Which there are, putting more in with all they need, newer ones,
//! and the way back from any of it.

use crate::fetch::{Check, Fetcher, File, Progress};
use crate::guard;
use crate::installation::{self, Installation, now};
use crate::loader::{Kind, Loader, Offered, chosen, opened, part};
use crate::looks::{self, one_at_a_time};
use crate::modrinth::{self, Release, Sort, best};
use crate::store::{Store, inside, write};
use crate::sum::{self, Sum};
use crate::{Error, Result};
use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

/// On the end of a mod's file that's off, so the game passes over it.
const OFF: &str = ".disabled";

/// Something an installation has.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    pub sort: Sort,
    /// Its file's name while it's on.
    pub file: String,
    pub name: String,
    pub on: bool,
    pub sha1: String,
    pub size: u64,
    /// What Modrinth says of it. Nothing for a file it doesn't know.
    pub from: Option<From>,
    /// Only here because something else needs it.
    #[serde(default)]
    pub helper: bool,
    /// It came with the pack.
    #[serde(default)]
    pub packed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct From {
    pub project: String,
    /// The id of the version it is.
    pub version: String,
    /// What its maker calls that version.
    pub number: String,
    /// "release", "beta" or "alpha", or nothing where it wasn't kept yet.
    #[serde(default)]
    pub kind: String,
    pub published: String,
    /// What that version is for.
    pub games: Vec<String>,
    pub loaders: Vec<String>,
    /// The projects it needs, and which version of each, where it says.
    pub needs: Vec<(String, Option<String>)>,
    /// The projects it can't be used with.
    pub clashes: Vec<String>,
    pub icon: Option<String>,
}

impl Added {
    pub fn project(&self) -> Option<&str> {
        self.from.as_ref().map(|from| from.project.as_str())
    }

    fn needs(&self, other: &Added) -> bool {
        let (Some(from), Some(project)) = (&self.from, other.project()) else {
            return false;
        };
        from.needs.iter().any(|(needed, _)| needed == project)
    }

    /// Whether it's for the version and loader `one` has. What came with a pack
    /// is: who made that chose it, whatever its own page says.
    pub fn fits(&self, one: &Installation) -> bool {
        let Some(from) = self.from.as_ref().filter(|_| !self.packed) else {
            return true;
        };
        let runs = one.loader.as_ref().map(|loader| loader.kind.runs());
        let ours = |loader: &String| runs.is_some_and(|runs| runs.contains(&loader.as_str()));
        from.games.contains(&one.version)
            && (self.sort != Sort::Mod || from.loaders.iter().any(ours))
    }

    /// Whether either says it can't be used with the other.
    pub fn clashes(&self, other: &Added) -> bool {
        if self.packed && other.packed {
            return false;
        }
        let says = |one: &Added, other: &Added| {
            let project = other.project();
            one.from
                .as_ref()
                .is_some_and(|from| from.clashes.iter().any(|one| Some(one.as_str()) == project))
        };
        says(self, other) || says(other, self)
    }

    /// What tells one file from another: a pack and a shader can have the same
    /// name.
    fn key(&self) -> (Sort, String, u64) {
        (self.sort, self.file.clone(), self.size)
    }

    /// Whether they're in the same place.
    pub fn is(&self, other: &Added) -> bool {
        (self.sort, &self.file) == (other.sort, &other.file)
    }

    fn path(&self, store: &Store, one: &Installation) -> PathBuf {
        let folder = folder(store, one, self.sort);
        // Which packs and shader are on, the game's own settings say.
        match self.on || self.sort != Sort::Mod {
            true => folder.join(&self.file),
            false => folder.join(format!("{}{OFF}", self.file)),
        }
    }
}

/// The folder the game looks for them in.
pub fn folder(store: &Store, one: &Installation, sort: Sort) -> PathBuf {
    one.game_folder(store).join(match sort {
        Sort::Mod | Sort::Pack => "mods",
        Sort::Textures if looks::are_textures(&one.version) => "texturepacks",
        Sort::Textures => "resourcepacks",
        Sort::Shaders => "shaderpacks",
    })
}

const SORTS: [Sort; 3] = [Sort::Mod, Sort::Textures, Sort::Shaders];

fn list_file(store: &Store, one: &Installation) -> PathBuf {
    one.folder(store).join("mods.json")
}

/// What `one` has, as it is on the disk: files put there by hand are in it,
/// and those taken away aren't. Of its packs, the one on top is first.
pub fn list(store: &Store, one: &Installation) -> Vec<Added> {
    let kept = std::fs::read(list_file(store, one)).ok();
    let kept: Vec<Added> = kept
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    let mut all = Vec::new();
    for sort in SORTS {
        let place = folder(store, one, sort);
        // The game writes here too, and could leave a link in its place.
        if !std::fs::symlink_metadata(&place).is_ok_and(|found| found.is_dir()) {
            continue;
        }
        let used = looks::used(store, one, sort);
        let entries = std::fs::read_dir(&place).into_iter().flatten().flatten();
        for entry in entries {
            let Ok(found) = entry.metadata() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            let (file, on) = match name.strip_suffix(OFF) {
                Some(file) => (file.to_owned(), false),
                None if sort == Sort::Mod => (name, true),
                None => {
                    let on = used.contains(&name);
                    (name, on)
                }
            };
            let ends = if sort == Sort::Mod { ".jar" } else { ".zip" };
            if !found.is_file() || !file.to_ascii_lowercase().ends_with(ends) {
                continue;
            }
            if sort == Sort::Textures
                && looks::local_skin::generated(&one.game_folder(store), &file)
            {
                continue;
            }
            // Put there again by hand while it's off: only one can be told of.
            if sort == Sort::Mod && !on && place.join(&file).exists() {
                continue;
            }
            // As they were turned off once.
            if sort != Sort::Mod && entry.path() != place.join(&file) {
                match place.join(&file).exists() {
                    true => continue,
                    false if std::fs::rename(entry.path(), place.join(&file)).is_err() => continue,
                    false => {}
                }
            }
            let path = match sort {
                Sort::Mod => entry.path(),
                _ => place.join(&file),
            };
            let known = kept
                .iter()
                .find(|one| one.sort == sort && one.file == file && one.size == found.len());
            all.push(match known {
                Some(known) => Added {
                    on,
                    ..known.clone()
                },
                None => Added {
                    name: match found.len() <= LARGEST {
                        true => called(guard::open(&one.game_folder(store), &path), &file),
                        false => file.clone(),
                    },
                    sort,
                    file,
                    on,
                    // Worked out when it's asked about: see `identify`.
                    sha1: String::new(),
                    size: found.len(),
                    from: None,
                    helper: false,
                    packed: false,
                },
            });
        }
    }
    sort(&mut all);
    // As they were last, with those that have come since on top.
    let last = |one: &Added| {
        let mut kept = kept.iter().filter(|kept| kept.sort == one.sort);
        kept.position(|kept| kept.file == one.file)
            .map_or(0, |at| at + 1)
    };
    let of = |one: &Added| one.sort == Sort::Textures;
    let mut packs: Vec<Added> = all.extract_if(.., |one| of(one)).collect();
    packs.sort_by_key(last);
    // Those that are used go by the game's order, in the places they have.
    let used = looks::used(store, one, Sort::Textures);
    let mut on: Vec<Added> = packs.iter().filter(|one| one.on).cloned().collect();
    on.sort_by_key(|one| used.iter().position(|file| *file == one.file));
    let mut on = on.into_iter();
    for there in packs.iter_mut().filter(|one| one.on) {
        if let Some(next) = on.next() {
            *there = next;
        }
    }
    all.extend(packs);
    all
}

/// By name, but for packs: their order is the player's.
fn sort(all: &mut [Added]) {
    all.sort_by_cached_key(|one| match one.sort {
        Sort::Textures => (true, String::new(), String::new()),
        _ => (false, one.name.to_lowercase(), one.file.clone()),
    });
}

fn save(store: &Store, one: &Installation, all: &[Added]) -> Result<()> {
    let bytes =
        serde_json::to_vec_pretty(all).map_err(|error| Error::Unknown(error.to_string()))?;
    write(&list_file(store, one), &bytes)
}

/// The largest file that's looked into: none is anywhere near, but a game can
/// say one of its own is.
pub(crate) const LARGEST: u64 = 2 << 30;

/// A mod's name, as its jar says it, or else its file's.
fn called(jar: Result<std::fs::File>, file: &str) -> String {
    let said = || {
        let mut jar = opened(jar.ok()?).ok()?;
        let about: serde_json::Value =
            serde_json::from_slice(&part(&mut jar, "fabric.mod.json").ok()?).ok()?;
        let name = about.get("name")?.as_str()?.trim();
        (!name.is_empty()).then(|| name.chars().take(80).collect())
    };
    said().unwrap_or_else(|| {
        file.rsplit_once('.')
            .map_or(file, |(name, _)| name)
            .to_owned()
    })
}

/// A file a pack carries itself, that's to be at `path` in the game's folder,
/// if it's a mod, a resource pack or a shader. It's `here` till then.
pub(crate) fn carried(path: &str, here: &Path) -> Result<Option<New>> {
    let Some((sort, name)) = path
        .split_once('/')
        .filter(|(_, name)| !name.contains('/'))
        .and_then(|(folder, name)| Some((crate::packs::sort_of(folder)?, name)))
    else {
        return Ok(None);
    };
    let (file, on) = match name.strip_suffix(OFF) {
        Some(file) => (file, false),
        None => (name, true),
    };
    let ends = if sort == Sort::Mod { ".jar" } else { ".zip" };
    if !file.to_ascii_lowercase().ends_with(ends) {
        return Ok(None);
    }
    Ok(Some(New {
        added: Added {
            sort,
            file: plain(file)?,
            name: called(Ok(std::fs::File::open(here)?), file),
            on,
            sha1: String::new(),
            size: std::fs::metadata(here)?.len(),
            from: None,
            helper: false,
            packed: true,
        },
        url: String::new(),
        sha512: String::new(),
        here: Some(here.to_owned()),
    }))
}

/// Asks Modrinth about the files put there by hand, so they get updates and
/// checks like the rest. Gives back the whole list.
pub fn identify(fetcher: &Fetcher, store: &Store, one: &Installation) -> Result<Vec<Added>> {
    let found = look_up(fetcher, store, one)?;
    note(store, one, &found)
}

/// What was found out about files put there by hand.
#[derive(Default)]
pub struct Found {
    /// The sum of each file: its sort, its name and its size.
    sums: HashMap<(Sort, String, u64), String>,
    /// Its name and where it's from, by its sum.
    known: HashMap<String, (Option<String>, From)>,
}

/// Finds out about them, which can take a while and changes nothing.
pub fn look_up(fetcher: &Fetcher, store: &Store, one: &Installation) -> Result<Found> {
    let mut all = list(store, one);
    let mut found = Found::default();
    let unknown = |added: &&mut Added| added.sha1.is_empty() && added.size <= LARGEST;
    for added in all.iter_mut().filter(unknown) {
        added.sha1 = sum(guard::open(
            &one.game_folder(store),
            &added.path(store, one),
        )?)?;
        found.sums.insert(added.key(), added.sha1.clone());
    }
    if found.sums.is_empty() {
        return Ok(found);
    }
    let known = |added: &&Added| added.from.is_none() && !added.sha1.is_empty();
    let sums = all.iter().filter(known);
    let sums: Vec<String> = sums.map(|added| added.sha1.clone()).collect();
    let known = modrinth::known(fetcher, &sums)?;
    let ids: Vec<String> = known.values().map(|one| one.project_id.clone()).collect();
    let about = about(fetcher, &ids)?;
    for (sum, release) in &known {
        let project = about.get(&release.project_id);
        let name = project.map(|(title, _)| title.clone());
        let from = from(release, project.and_then(|(_, icon)| icon.clone()));
        found.known.insert(sum.clone(), (name, from));
    }
    Ok(found)
}

/// Keeps what was `found`, in the list as it is by now: it may have changed
/// while that was asked. The whole list.
pub fn note(store: &Store, one: &Installation, found: &Found) -> Result<Vec<Added>> {
    let mut all = list(store, one);
    if found.sums.is_empty() {
        return Ok(all);
    }
    for added in &mut all {
        if added.sha1.is_empty()
            && let Some(sum) = found.sums.get(&added.key())
        {
            added.sha1.clone_from(sum);
        }
        if let Some((name, from)) = found
            .known
            .get(&added.sha1)
            .filter(|_| added.from.is_none())
        {
            if let Some(name) = name {
                added.name.clone_from(name);
            }
            added.from = Some(from.clone());
        }
    }
    sort(&mut all);
    save(store, one, &all)?;
    Ok(all)
}

fn sum(mut file: std::fs::File) -> Result<String> {
    let (mut sum, mut buffer) = (Sum::new(sum::Kind::Sha1), vec![0; 64 << 10]);
    loop {
        match std::io::Read::read(&mut file, &mut buffer)? {
            0 => return Ok(sum.written()),
            read => sum.add(&buffer[..read]),
        }
    }
}

type About = HashMap<String, (String, Option<String>)>;

/// The names and pictures of projects.
fn about(fetcher: &Fetcher, ids: &[String]) -> Result<About> {
    if ids.is_empty() {
        return Ok(About::new());
    }
    let all = modrinth::projects(fetcher, ids)?;
    let each = all.into_iter();
    Ok(each
        .map(|one| (one.id, (one.title, one.icon_url)))
        .collect())
}

fn from(release: &Release, icon: Option<String>) -> From {
    let of = |kind: &'static str| {
        let all = release.dependencies.iter();
        all.filter(move |one| one.dependency_type == kind)
            .filter_map(|one| Some((one.project_id.clone()?, one.version_id.clone())))
    };
    From {
        project: release.project_id.clone(),
        version: release.id.clone(),
        number: release.version_number.clone(),
        kind: release.version_type.clone(),
        published: release.date_published.clone(),
        games: release.game_versions.clone(),
        loaders: release.loaders.clone(),
        needs: of("required").collect(),
        clashes: of("incompatible").map(|(project, _)| project).collect(),
        icon,
    }
}

/// One to download.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct New {
    pub added: Added,
    pub url: String,
    pub sha512: String,
    /// Where it is, if it needn't be downloaded.
    pub here: Option<PathBuf>,
}

fn new(release: &Release, sort: Sort) -> Result<New> {
    let file = release
        .file()
        .ok_or_else(|| Error::Unknown("a version with no file".to_owned()))?;
    let name = plain(&file.filename)?;
    Ok(New {
        url: file.url.clone(),
        sha512: file.hashes.sha512.clone(),
        here: None,
        added: Added {
            sort,
            file: name,
            name: file.filename.clone(),
            on: true,
            sha1: file.hashes.sha1.clone(),
            size: file.size,
            from: Some(from(release, None)),
            helper: false,
            packed: false,
        },
    })
}

/// Finds out what files a pack lists are, by asking Modrinth.
pub(crate) fn name(fetcher: &Fetcher, all: &mut [New]) -> Result<()> {
    let sums: Vec<String> = all.iter().map(|new| new.added.sha1.clone()).collect();
    let known = modrinth::known(fetcher, &sums)?;
    let ids: Vec<String> = known.values().map(|one| one.project_id.clone()).collect();
    let about = about(fetcher, &ids)?;
    for new in all {
        if let Some(release) = known.get(&new.added.sha1) {
            new.added.from = Some(from(release, None));
            introduce(&mut new.added, &about);
        }
    }
    Ok(())
}

/// A file's name with no folder in it.
pub(crate) fn plain(name: &str) -> Result<String> {
    let path = inside(name)?;
    match path.components().count() == 1 && !name.contains('\\') {
        true => Ok(name.to_owned()),
        false => Err(Error::Unknown(format!("a file called “{name}”"))),
    }
}

/// What putting something in takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// The loader, if there was none.
    pub loader: Option<Loader>,
    /// It first, then all it needs.
    pub new: Vec<New>,
    /// The one there is that it can't be used with.
    pub clash: Option<Added>,
}

/// The mod that runs shaders, by loader.
const SHADERS: &str = "iris";

/// A different game version may be tried, but the loader still needs to read the file.
pub fn for_loader(file: &Release, sort: Sort, loader: Option<&Loader>) -> bool {
    let runs = |kind: Kind| {
        file.loaders
            .iter()
            .any(|s| kind.runs().contains(&s.as_str()))
    };
    file.file().is_some()
        && (sort != Sort::Mod
            || loader.map_or_else(
                || Kind::ALL.into_iter().any(runs),
                |loader| runs(loader.kind),
            ))
}

/// What it takes to put `project` in `one`, which has `all`.
pub fn wanted(
    fetcher: &Fetcher,
    offered: &Offered,
    one: &Installation,
    all: &[Added],
    project: &str,
    sort: Sort,
) -> Result<Wanted> {
    wanted_for(fetcher, offered, one, all, project, sort, None)
}

/// Only the explicitly requested file may target another game version.
/// Loader installation, shaders' runtime and unpinned dependencies still
/// use the game that will actually launch.
pub fn wanted_for(
    fetcher: &Fetcher,
    offered: &Offered,
    one: &Installation,
    all: &[Added],
    project: &str,
    sort: Sort,
    release_id: Option<&str>,
) -> Result<Wanted> {
    let game = one.version.as_str();
    let mut selected = release_id
        .map(|id| modrinth::release(fetcher, id))
        .transpose()?;
    if let Some(file) = &selected
        && (file.project_id != project
            || Some(file.id.as_str()) != release_id
            || sort == Sort::Pack
            || !for_loader(file, sort, one.loader.as_ref()))
    {
        return Err(Error::NotFor(game.to_owned()));
    }
    let not_for = || Error::NotFor(game.to_owned());
    let mut loader = one.loader.clone();
    let mut queue: Vec<(String, Option<String>, Sort)> = Vec::new();
    let mut found: Vec<New> = Vec::new();
    match sort {
        Sort::Mod => queue.push((project.to_owned(), None, sort)),
        Sort::Textures | Sort::Shaders | Sort::Pack => {
            if let Some(file) = selected.take() {
                found.push(new(&file, sort)?);
            } else {
                let releases = modrinth::releases(fetcher, project, game, &[])?;
                found.push(new(best(&releases).ok_or_else(not_for)?, sort)?);
            }
            if sort == Sort::Shaders {
                let runs = modrinth::project(fetcher, SHADERS)?;
                queue.push((runs.id, None, Sort::Mod));
            }
        }
    }
    if loader.is_none()
        && let Some((project, ..)) = queue.first()
    {
        // The first loader that it and the game are both ready for.
        let releases = match &selected {
            Some(file) => vec![file.clone()],
            None => modrinth::releases(fetcher, project, game, &[])?,
        };
        let kinds = Kind::ALL.into_iter().filter(|kind| {
            let runs = kind.runs();
            let mut names = releases.iter().flat_map(|release| &release.loaders);
            names.any(|name| runs.contains(&name.as_str()))
        });
        loader = kinds.into_iter().find_map(|kind| offered.of(kind, game));
        if loader.is_none() {
            return Err(not_for());
        }
    }
    let runs = loader.as_ref().map_or(&[][..], |loader| loader.kind.runs());
    let mut seen: HashSet<String> = all
        .iter()
        .filter_map(|added| added.project().map(str::to_owned))
        .collect();
    while let Some((project, exact, sort)) = queue.pop() {
        if !seen.insert(project.clone()) {
            continue;
        }
        let release = match (selected.take(), exact) {
            (Some(file), _) => file,
            // It says which version it needs.
            (_, Some(version)) => modrinth::release(fetcher, &version)?,
            (_, None) => {
                let releases = modrinth::releases(fetcher, &project, game, runs)?;
                best(&releases).ok_or_else(not_for)?.clone()
            }
        };
        let mut next = new(&release, sort)?;
        next.added.helper = !found.is_empty();
        for (needed, version) in next.added.from.iter().flat_map(|from| &from.needs) {
            queue.push((needed.clone(), version.clone(), Sort::Mod));
        }
        found.push(next);
    }
    let projects = found.iter().filter_map(|new| new.added.project());
    let projects: Vec<String> = projects.map(str::to_owned).collect();
    let about = about(fetcher, &projects)?;
    for new in &mut found {
        introduce(&mut new.added, &about);
    }
    let clash = all
        .iter()
        .filter(|there| there.on)
        .find(|there| found.iter().any(|new| new.added.clashes(there)));
    Ok(Wanted {
        clash: clash.cloned(),
        loader: loader.filter(|_| one.loader.is_none()),
        new: found,
    })
}

fn introduce(added: &mut Added, about: &About) {
    if let Some((title, icon)) = added.project().and_then(|project| about.get(project)) {
        added.name.clone_from(title);
        if let Some(from) = &mut added.from {
            from.icon.clone_from(icon);
        }
    }
}

/// What's newer for `one`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Updates {
    /// Each with the file it takes the place of.
    pub ready: Vec<(String, New)>,
    /// Files whose newer version doesn't work yet with something that's
    /// here, and that one's name.
    pub held: Vec<(String, String)>,
}

/// Looks for newer versions of `all`, which `one` has. What its pack put there
/// is updated with the pack, as it was put together, so the others have to go
/// with it as it is.
pub fn updates(fetcher: &Fetcher, one: &Installation, all: &[Added]) -> Result<Updates> {
    let own = all
        .iter()
        .filter(|there| one.pack.is_none() || !there.packed);
    let own: Vec<Added> = own.cloned().collect();
    let found = newest(fetcher, &own, &one.version, one.loader.as_ref())?;
    Ok(held_back(all, found))
}

/// The newest of each of `all` for `game`, by its file. One with no version
/// for it is left out.
fn newest(
    fetcher: &Fetcher,
    all: &[Added],
    game: &str,
    loader: Option<&Loader>,
) -> Result<Vec<(String, New)>> {
    let mut found = Vec::new();
    for sort in SORTS {
        let these = all
            .iter()
            .filter(|one| one.sort == sort && one.from.is_some());
        let these: Vec<&Added> = these.collect();
        let loaders: &[&str] = match sort {
            Sort::Mod => loader.map_or(&[], |loader| loader.kind.runs()),
            Sort::Textures => &["minecraft"],
            Sort::Shaders | Sort::Pack => &["iris", "optifine", "canvas", "vanilla"],
        };
        let ask =
            |sums: &[String], kinds: &[&str]| modrinth::newest(fetcher, sums, game, loaders, kinds);
        let newest = finished(&these, ask)?;
        for there in these {
            let Some(release) = newest.get(&there.sha1) else {
                continue;
            };
            let mut next = new(release, sort)?;
            next.added.name.clone_from(&there.name);
            (next.added.on, next.added.helper) = (there.on, there.helper);
            next.added.packed = there.packed;
            if let (Some(next), Some(from)) = (&mut next.added.from, &there.from) {
                next.icon.clone_from(&from.icon);
            }
            found.push((there.file.clone(), next));
        }
    }
    Ok(found)
}

/// The newest of `these`, by their sums: a finished version, or else a beta,
/// or else an alpha. One that's a beta itself is followed by betas.
fn finished(
    these: &[&Added],
    ask: impl Fn(&[String], &[&str]) -> Result<HashMap<String, Release>>,
) -> Result<HashMap<String, Release>> {
    const KINDS: [&str; 3] = ["release", "beta", "alpha"];
    let mut found: HashMap<String, Release> = HashMap::new();
    for least in 0..KINDS.len() {
        let follows = |there: &Added| {
            let kind = there.from.as_ref().map_or("", |from| &*from.kind);
            KINDS.iter().position(|one| *one == kind).unwrap_or(0)
        };
        let sums = these
            .iter()
            .filter(|there| follows(there) >= least || !found.contains_key(&there.sha1))
            .map(|there| there.sha1.clone());
        let sums: Vec<String> = sums.collect();
        found.extend(ask(&sums, &KINDS[..=least])?);
    }
    Ok(found)
}

/// Of what's newest, what can be used with everything else.
fn held_back(all: &[Added], newest: Vec<(String, New)>) -> Updates {
    let mut ready: Vec<(String, New)> = newest
        .into_iter()
        .filter(|(file, new)| {
            let there = all.iter().find(|one| one.file == *file);
            let there = there.and_then(|one| one.from.as_ref());
            // One that's here may be newer: a beta someone chose.
            let next = new.added.from.as_ref();
            matches!((there, next), (Some(there), Some(next))
                if there.version != next.version && there.published < next.published)
        })
        .collect();
    let mut held = Vec::new();
    // One held back may hold back another that was made for it.
    loop {
        let after: Vec<&Added> = all
            .iter()
            .map(|there| {
                let next = ready.iter().find(|(file, _)| *file == there.file);
                next.map_or(there, |(_, new)| &new.added)
            })
            .collect();
        let stuck = ready
            .iter()
            .position(|(file, new)| stops(all, &after, file, &new.added).is_some());
        let Some(at) = stuck else {
            break;
        };
        let (file, new) = &ready[at];
        let by = stops(all, &after, file, &new.added).unwrap_or_default();
        held.push((file.clone(), by));
        ready.remove(at);
    }
    Updates { ready, held }
}

/// The one that keeps `next` from taking the place of `file`: it was made for
/// just the version there is now, or can't be used with the next.
fn stops(all: &[Added], after: &[&Added], file: &str, next: &Added) -> Option<String> {
    let there = all.iter().find(|one| one.file == file)?;
    let (was, will) = (there.from.as_ref()?, next.from.as_ref()?);
    let other = after.iter().find(|other| {
        let Some(from) = other.from.as_ref().filter(|_| other.on) else {
            return false;
        };
        if from.project == will.project {
            return false;
        }
        let exact = from.needs.iter().any(|(project, version)| {
            *project == will.project && *version == Some(was.version.clone())
        });
        exact || (next.clashes(other) && !there.clashes(other))
    });
    other.map(|other| other.name.clone())
}

/// How something goes with a version of the game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fit {
    /// This one of it works.
    Works(Box<New>),
    /// It has none for it.
    None,
    /// It's a file Modrinth doesn't know.
    Unsure,
}

/// How each of `all` goes with `game` and `loader`, by its file.
pub fn fits(
    fetcher: &Fetcher,
    all: &[Added],
    game: &str,
    loader: Option<&Loader>,
) -> Result<Vec<(String, Fit)>> {
    let mut newest: HashMap<String, New> =
        newest(fetcher, all, game, loader)?.into_iter().collect();
    let each = all.iter().map(|there| {
        let fit = match (&there.from, newest.remove(&there.file)) {
            (None, _) => Fit::Unsure,
            (Some(_), Some(new)) => Fit::Works(Box::new(new)),
            (Some(_), None) => Fit::None,
        };
        (there.file.clone(), fit)
    });
    Ok(each.collect())
}

/// What's needed by those that are on and isn't there, or is off.
pub fn lacking(all: &[Added]) -> Vec<(&Added, &str)> {
    let on = |project: &str| {
        all.iter()
            .any(|one| one.on && one.project() == Some(project))
    };
    let needs = all.iter().filter(|one| one.on).flat_map(|one| {
        let needs = one.from.iter().flat_map(|from| &from.needs);
        needs.map(move |(project, _)| (one, project.as_str()))
    });
    needs.filter(|(_, project)| !on(project)).collect()
}

/// The names of those that are on and need `added`.
pub fn needed_by<'a>(all: &'a [Added], added: &Added) -> Vec<&'a str> {
    let needing = all.iter().filter(|one| one.on && one.needs(added));
    needing.map(|one| one.name.as_str()).collect()
}

/// Why a mod that's on won't work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble<'a> {
    /// It's for another version of the game, or another loader.
    Unfit,
    /// It can't be used with this one, which is on too.
    Clash(&'a Added),
}

/// The mods of `all` that won't work in `one`, as far as Modrinth says.
/// Files it doesn't know aren't judged.
pub fn troubles<'a>(one: &Installation, all: &'a [Added]) -> Vec<(&'a Added, Trouble<'a>)> {
    let on = all
        .iter()
        .filter(|added| added.on && added.sort == Sort::Mod);
    let on: Vec<&Added> = on.collect();
    let mut found: Vec<(&Added, Trouble)> = Vec::new();
    for (at, added) in on.iter().enumerate() {
        if !added.fits(one) {
            found.push((added, Trouble::Unfit));
        } else if let Some(other) = on[..at]
            .iter()
            .find(|other| other.fits(one) && added.clashes(other))
        {
            found.push((added, Trouble::Clash(other)));
        }
    }
    found
}

// ---- changing them

/// How an installation was before a change, to go back to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Before {
    /// What was changed: "3 mods updated".
    pub why: String,
    pub at: u64,
    pub version: String,
    pub loader: Option<Loader>,
    #[serde(default)]
    pack: Option<crate::packs::From>,
    all: Vec<Added>,
    /// The other files that were changed, in the game's folder.
    #[serde(default)]
    files: Vec<String>,
    /// Those of `files` that weren't there before.
    #[serde(default)]
    came: Vec<String>,
    /// The mods, packs and shaders the change brought.
    #[serde(default)]
    new: Vec<(Sort, String, u64)>,
    /// The version it was changed to.
    #[serde(default)]
    next: String,
}

fn before_folder(store: &Store, one: &Installation) -> PathBuf {
    one.folder(store).join("before")
}

/// How `one` was before the last change that can be taken back.
pub fn before(store: &Store, one: &Installation) -> Option<Before> {
    how(&before_folder(store, one))
}

fn how(kept: &Path) -> Option<Before> {
    let bytes = std::fs::read(kept.join(HOW)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Where all that a change takes away is till it's done, with how it was: if
/// it's there, the change was cut short.
fn changing(store: &Store, one: &Installation) -> PathBuf {
    one.folder(store).join("changing")
}

/// Undoes the last change to `one` if it's only half made, because undoing it
/// failed then: the disk was full, say. Nothing else may be changed before.
pub fn undo_last(store: &Store, one: &mut Installation) -> Result<()> {
    let kept = changing(store, one);
    match kept.join(HOW).exists() {
        true => back_from(store, one, &kept),
        false => Ok(()),
    }
}

/// Undoes changes that were cut short, as Frogspawn was stopped or the power
/// went. Nothing else may be at work on the installations.
pub fn undo_unfinished(store: &Store) {
    let all = std::fs::read_dir(store.installations())
        .into_iter()
        .flatten();
    for folder in all
        .flatten()
        .filter(|one| one.path().join("changing").exists())
    {
        let id = folder.file_name().to_string_lossy().into_owned();
        let undone = installation::read(store, &id).and_then(|mut one| {
            let kept = changing(store, &one);
            // Another Frogspawn that's open may be at it still.
            let Some(_held) = hold(&kept)? else {
                return Ok(());
            };
            // That's written before anything is moved.
            match kept.join(HOW).exists() {
                true => back_from(store, &mut one, &kept),
                false => remove_folder(&kept),
            }
        });
        match undone {
            Ok(()) => log::info!("A change to {id} isn\u{2019}t half done any more"),
            Err(error) => log::error!("A change to {id} was cut short: {error}"),
        }
    }
}

/// Holds the folder of a change while it's made, unless another Frogspawn does.
fn hold(place: &Path) -> Result<Option<OwnedFd>> {
    let folder = std::fs::File::open(place)?;
    match flock(&folder, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(Some(folder.into())),
        Err(Errno::WOULDBLOCK) => Ok(None),
        Err(error) => Err(std::io::Error::from(error).into()),
    }
}

/// How an installation was, in a folder with what a change took away.
const HOW: &str = "before.json";

/// Where the other files that were changed are kept.
const OTHERS: &str = "files";

/// Forgets it: the change stays.
pub fn keep(store: &Store, one: &Installation) -> Result<()> {
    remove_folder(&before_folder(store, one))
}

fn remove_folder(folder: &Path) -> Result<()> {
    match std::fs::remove_dir_all(folder) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// What an installation is to be.
#[derive(Clone, Debug)]
pub struct Next {
    /// What it had when this was worked out. A file that's come since is left
    /// where it is.
    pub was: Vec<Added>,
    pub version: String,
    pub loader: Option<Loader>,
    /// All it's to have.
    pub all: Vec<Added>,
    /// Those of `all` that aren't here yet.
    pub new: Vec<New>,
    /// A pack's other files: where each goes in the game's folder, and where
    /// it is now.
    pub files: Vec<(String, PathBuf)>,
}

impl Next {
    /// How much there is to download for it, in bytes, besides the game.
    pub fn size(&self) -> u64 {
        let missing = self.new.iter().filter(|new| new.here.is_none());
        missing.map(|new| new.added.size).sum()
    }
}

/// Makes `one` what `next` says. Everything is downloaded and checked before
/// anything is changed. With `why`, there's a way back.
pub fn apply(
    fetcher: &Fetcher,
    store: &Store,
    one: &mut Installation,
    mut next: Next,
    why: Option<&str>,
    progress: &Progress,
) -> Result<()> {
    let coming = tempfile::Builder::new()
        .prefix("coming-")
        .tempdir_in(one.folder(store))?;
    let files = next.new.iter().filter(|new| new.here.is_none());
    let files = files.map(|new| {
        Ok(File {
            url: new.url.clone(),
            path: sorted(coming.path(), new.added.sort, &new.added.file)?,
            check: Check::Sha512(new.sha512.clone()),
            size: (new.added.size > 0).then_some(new.added.size),
        })
    });
    fetcher.all(&files.collect::<Result<Vec<_>>>()?, progress)?;
    progress.check()?;
    // Not every pack says how large its files are, and some are wrong. By its
    // size a file is known again.
    let said = next.new.iter_mut().map(|new| &mut new.added);
    for added in said.chain(&mut next.all) {
        let here = sorted(coming.path(), added.sort, &added.file)?;
        if let Ok(about) = std::fs::metadata(here) {
            added.size = about.len();
        }
    }

    let was = list(store, one);
    let game = one.game_folder(store);
    let place = changing(store, one);
    // What an earlier change took away may only be there: see `undo_last`.
    if place.join(HOW).exists() {
        return Err(Error::Unknown(
            "the change before this isn\u{2019}t undone".to_owned(),
        ));
    }
    remove_folder(&place)?;
    std::fs::create_dir(&place)?;
    let _held = hold(&place)?;
    let files: Vec<String> = next.files.iter().map(|(path, _)| path.clone()).collect();
    let mut came = Vec::new();
    for path in &files {
        if std::fs::symlink_metadata(game.join(inside(path)?)).is_err() {
            came.push(path.clone());
        }
    }
    let mut before = Before {
        why: why.unwrap_or_default().to_owned(),
        at: now(),
        version: one.version.clone(),
        loader: one.loader.clone(),
        pack: one.pack.clone(),
        all: was.clone(),
        files,
        came,
        new: next.new.iter().map(|new| new.added.key()).collect(),
        next: next.version.clone(),
    };
    before.write(&place)?;
    let ways = Ways {
        coming: coming.path(),
        game: &game,
        place: &place,
    };
    let made = move_all(store, one, &next, &was, &ways).and_then(|()| {
        one.version = next.version;
        one.loader = next.loader;
        save(store, one, &next.all)?;
        installation::save(store, one)?;
        let trash = store.trash_place()?;
        if why.is_none() {
            return Ok(std::fs::rename(&place, trash.join("change"))?);
        }
        // A world that came stays: it may have been played in since.
        let stays = |path: &String| !path.starts_with("saves/");
        before.files.retain(stays);
        before.came.retain(stays);
        before.write(&place)?;
        // The way back from an earlier change goes only now.
        let kept = before_folder(store, one);
        crate::store::move_if_there(&kept, &trash.join("before"))?;
        std::fs::rename(&place, &kept)?;
        if let Err(error) = remove_folder(&trash) {
            log::warn!("An earlier way back is still there: {error}");
        }
        Ok(())
    });
    if let Err(error) = made {
        // As it was: half of a change is worse than none.
        if let Err(error) = back_from(store, one, &place) {
            log::error!("Couldn\u{2019}t put {} back as it was: {error}", one.id);
        }
        return Err(error);
    }
    choose_or_say(store, one, &next.all);
    Ok(())
}

impl Before {
    fn write(&self, place: &Path) -> Result<()> {
        let bytes = serde_json::to_vec(self).map_err(|error| Error::Unknown(error.to_string()))?;
        write(&place.join(HOW), &bytes)
    }
}

/// The folders a change moves files between.
struct Ways<'a> {
    /// Where what's downloaded is.
    coming: &'a Path,
    game: &'a Path,
    /// Where what goes away is kept.
    place: &'a Path,
}

/// Where a file of `sort` is in a folder with all of them.
fn sorted(root: &Path, sort: Sort, file: &str) -> Result<PathBuf> {
    Ok(root.join(format!("{sort:?}")).join(plain(file)?))
}

/// Moves files as `next` has them.
fn move_all(
    store: &Store,
    one: &Installation,
    next: &Next,
    was: &[Added],
    ways: &Ways,
) -> Result<()> {
    let (game, place) = (ways.game, ways.place);
    let then = Installation {
        version: next.version.clone(),
        ..one.clone()
    };
    let comes = |there: &Added| next.new.iter().any(|new| new.added.is(there));
    let stays =
        |there: &Added| !comes(there) && next.all.iter().any(|one| one.key() == there.key());
    // One that came while this was worked out and downloaded isn't in `next`
    // because nobody knew of it.
    let goes = |there: &Added| {
        comes(there) || !stays(there) && next.was.iter().any(|was| was.key() == there.key())
    };
    for (path, from) in &next.files {
        let to = game.join(inside(path)?);
        guard::shift((game, &to), (place, &place.join(OTHERS).join(path)))?;
        let root = from.parent().unwrap_or(from);
        guard::shift((root, from), (game, &to))?;
    }
    for there in was.iter().filter(|there| goes(there)) {
        let from = there.path(store, one);
        let to = sorted(place, there.sort, &there.file)?;
        guard::shift((game, &from), (place, &to))?;
    }
    for new in &next.new {
        let from = match &new.here {
            Some(here) => here.clone(),
            None => sorted(ways.coming, new.added.sort, &new.added.file)?,
        };
        let root = from.parent().unwrap_or(&from);
        let to = new.added.path(store, &then);
        guard::shift((root, &from), (game, &to))?;
    }
    for there in was.iter().filter(|there| !goes(there)) {
        let wanted = next.all.iter().find(|one| one.is(there)).unwrap_or(there);
        let (from, to) = (there.path(store, one), wanted.path(store, &then));
        if from != to {
            make_room(store, game, &to)?;
            guard::shift((game, &from), (game, &to))?;
        }
    }
    Ok(())
}

/// Makes room at `to` in the game's folder: what's there goes to the trash.
/// It's the same mod, turned off, with another put there by hand since.
fn make_room(store: &Store, game: &Path, to: &Path) -> Result<()> {
    if std::fs::symlink_metadata(to).is_err() {
        return Ok(());
    }
    let place = store.trash_place()?;
    let name = to.file_name().unwrap_or_default();
    guard::shift((game, to), (&place, &place.join(name)))
}

/// Has the game use those that are on, once they're where they belong. What
/// can't be written leaves the game as it was, and isn't worth undoing it all.
fn choose_or_say(store: &Store, one: &Installation, all: &[Added]) {
    if let Err(error) = looks::choose(store, one, all) {
        log::warn!("The game\u{2019}s own settings stay as they are: {error}");
    }
}

/// Makes `one` what it was before the last change.
pub fn go_back(store: &Store, one: &mut Installation) -> Result<()> {
    let kept = before_folder(store, one);
    back_from(store, one, &kept)
}

/// Makes `one` what it was, with what's in `kept`.
fn back_from(store: &Store, one: &mut Installation, kept: &Path) -> Result<()> {
    let before = how(kept).ok_or_else(|| Error::Unknown("no way back".to_owned()))?;
    let game = one.game_folder(store);
    let last = Installation {
        version: before.version.clone(),
        ..one.clone()
    };
    let half = kept == changing(store, one);
    if half && before.next != before.version {
        // Those it had moved already, to where the next version has them.
        let next = Installation {
            version: before.next.clone(),
            ..one.clone()
        };
        for then in &before.all {
            let to = then.path(store, &last);
            for on in [true, false] {
                let there = Added { on, ..then.clone() }.path(store, &next);
                if there != to && std::fs::symlink_metadata(&to).is_err() {
                    guard::shift((&game, &there), (&game, &to))?;
                }
            }
        }
    }
    // What's come since goes to the trash, in case it was put there by hand.
    let mut trash = None;
    for there in list(store, one) {
        let path = there.path(store, one);
        match before.all.iter().find(|one| one.key() == there.key()) {
            Some(then) => {
                let then = then.path(store, &last);
                if then != path {
                    make_room(store, &game, &then)?;
                    guard::shift((&game, &path), (&game, &then))?;
                }
            }
            // Put there by hand since, and none of the change's.
            None if half && !before.new.contains(&there.key()) => {}
            None => {
                let place = match &trash {
                    Some(place) => place,
                    None => trash.insert(store.trash_place()?),
                };
                guard::shift(
                    (&game, &path),
                    (place, &sorted(place, there.sort, &there.file)?),
                )?;
            }
        }
    }
    for then in &before.all {
        let from = sorted(kept, then.sort, &then.file)?;
        guard::shift((kept, &from), (&game, &then.path(store, &last)))?;
    }
    for path in &before.files {
        // One that's back already, where this was tried before, stays.
        let was = std::fs::symlink_metadata(kept.join(OTHERS).join(inside(path)?));
        if was.is_err() && !before.came.contains(path) {
            continue;
        }
        let place = match &trash {
            Some(place) => place,
            None => trash.insert(store.trash_place()?),
        };
        let (own, inner) = (game.join(inside(path)?), Path::new(OTHERS).join(path));
        guard::shift((&game, &own), (place, &place.join(&inner)))?;
        guard::shift((kept, &kept.join(&inner)), (&game, &own))?;
    }
    one.version.clone_from(&before.version);
    one.loader.clone_from(&before.loader);
    one.pack.clone_from(&before.pack);
    save(store, one, &before.all)?;
    installation::save(store, one)?;
    choose_or_say(store, one, &before.all);
    remove_folder(kept)
}

/// Turns one on or off.
pub fn turn(store: &Store, one: &Installation, sort: Sort, file: &str, on: bool) -> Result<()> {
    let mut all = list(store, one);
    let was = all.clone();
    turned(&mut all, sort, file, on, &one.version);
    if sort != Sort::Mod {
        looks::choose(store, one, &all)?;
    }
    for (was, added) in was.iter().zip(&all) {
        let (from, to) = (was.path(store, one), added.path(store, one));
        if from != to {
            let game = one.game_folder(store);
            make_room(store, &game, &to)?;
            guard::shift((&game, &from), (&game, &to))?;
        }
    }
    save(store, one, &all)
}

/// `all` with one of them turned on or off: where only one can be on, the
/// others are off then.
pub fn turned(all: &mut [Added], sort: Sort, file: &str, on: bool, version: &str) {
    let alone = on && one_at_a_time(sort, version);
    for added in all.iter_mut().filter(|added| added.sort == sort) {
        match added.file == file {
            true => added.on = on,
            false => added.on &= !alone,
        }
    }
}

/// Puts its packs in the order of `files`, the one on top first.
pub fn reorder(store: &Store, one: &Installation, files: &[String]) -> Result<()> {
    let mut all = list(store, one);
    ordered(&mut all, files);
    looks::choose(store, one, &all)?;
    save(store, one, &all)
}

/// `all` with its packs in the order of `files`. One that isn't in it stays
/// under them.
pub fn ordered(all: &mut [Added], files: &[String]) {
    all.sort_by_key(|added| match added.sort {
        Sort::Textures => {
            let at = files.iter().position(|file| *file == added.file);
            1 + at.unwrap_or(files.len())
        }
        _ => 0,
    });
}

/// Takes one out, and what was only here for it. Where they're kept, for
/// [`put_back`].
pub fn remove(store: &Store, one: &Installation, sort: Sort, file: &str) -> Result<Removed> {
    let was = list(store, one);
    let mut all = was.clone();
    let mut gone: Vec<Added> = all
        .extract_if(.., |added| (added.sort, &*added.file) == (sort, file))
        .collect();
    // Those nothing needs any more, one after another.
    loop {
        let spare = all.iter().position(|added| {
            added.helper
                && gone.iter().any(|gone| gone.needs(added))
                && !all.iter().any(|other| other.needs(added))
        });
        let Some(at) = spare else {
            break;
        };
        gone.push(all.remove(at));
    }
    let (place, game) = (store.trash_place()?, one.game_folder(store));
    let mut taken = gone.iter().try_for_each(|added| {
        let to = sorted(&place, added.sort, &added.file)?;
        guard::shift((&game, &added.path(store, one)), (&place, &to))
    });
    taken = taken.and_then(|()| save(store, one, &all));
    if let Err(error) = taken {
        for added in &gone {
            let from = sorted(&place, added.sort, &added.file)?;
            guard::shift((&place, &from), (&game, &added.path(store, one)))?;
        }
        return Err(error);
    }
    choose_or_say(store, one, &all);
    let packs = was.iter().filter(|added| added.sort == Sort::Textures);
    let order = packs.map(|added| added.file.clone()).collect();
    Ok(Removed { place, gone, order })
}

/// What was taken out.
#[derive(Clone, Debug)]
pub struct Removed {
    place: PathBuf,
    gone: Vec<Added>,
    /// The order its packs were in.
    order: Vec<String>,
}

pub fn put_back(store: &Store, one: &Installation, removed: &Removed) -> Result<()> {
    let mut all = list(store, one);
    for added in &removed.gone {
        // One of that name put there since is what the player wants by now.
        if all.iter().any(|one| one.is(added)) {
            continue;
        }
        let to = (&*one.game_folder(store), &*added.path(store, one));
        let from = sorted(&removed.place, added.sort, &added.file)?;
        guard::shift((&removed.place, &from), to)?;
        // Another may have been chosen since, where there's only one.
        let taken = one_at_a_time(added.sort, &one.version)
            && all.iter().any(|one| one.sort == added.sort && one.on);
        all.push(Added {
            on: added.on && !taken,
            ..added.clone()
        });
    }
    sort(&mut all);
    ordered(&mut all, &removed.order);
    save(store, one, &all)?;
    choose_or_say(store, one, &all);
    Ok(())
}

/// Puts a file from somewhere else in. A pack or a shader is used at once.
pub fn add_file(store: &Store, one: &Installation, file: &Path) -> Result<String> {
    let name = file.file_name().map(|name| name.to_string_lossy());
    let name = plain(&name.unwrap_or_default())?;
    let mut inner = chosen(file, Error::NotAMod)?;
    let has = |inner: &mut _, name: &str| part(inner, name).is_ok();
    let sort = if name.to_ascii_lowercase().ends_with(".jar") {
        Sort::Mod
    } else if has(&mut inner, "pack.mcmeta") {
        Sort::Textures
    } else if inner
        .file_names()
        .flatten()
        .any(|name| name.starts_with("shaders/"))
    {
        Sort::Shaders
    } else {
        return Err(Error::NotAMod);
    };
    let to = folder(store, one, sort).join(&name);
    let game = one.game_folder(store);
    let place = guard::to_be(&game, &to)?;
    // Or there, and off.
    let there = list(store, one);
    let there = there
        .iter()
        .any(|one| (one.sort, &one.file) == (sort, &name));
    if there || std::fs::symlink_metadata(&place).is_ok() {
        return Err(Error::Here);
    }
    guard::put(&game, &to, &mut std::fs::File::open(file)?)?;
    if sort != Sort::Mod {
        turn(store, one, sort, &name, true)?;
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn added(name: &str, version: &str, needs: &[(&str, Option<&str>)]) -> Added {
        Added {
            sort: Sort::Mod,
            file: format!("{name}-{version}.jar"),
            name: name.to_owned(),
            on: true,
            sha1: "s".into(),
            size: 3,
            helper: false,
            packed: false,
            from: Some(From {
                project: name.to_owned(),
                version: version.to_owned(),
                number: version.to_owned(),
                kind: "release".to_owned(),
                published: version.to_owned(),
                games: Vec::new(),
                loaders: Vec::new(),
                needs: needs
                    .iter()
                    .map(|(name, version)| ((*name).to_owned(), version.map(str::to_owned)))
                    .collect(),
                clashes: Vec::new(),
                icon: None,
            }),
        }
    }

    fn next(there: &Added, version: &str, needs: &[(&str, Option<&str>)]) -> (String, New) {
        let new = New {
            added: added(&there.name, version, needs),
            url: String::new(),
            sha512: String::new(),
            here: None,
        };
        (there.file.clone(), new)
    }

    #[test]
    fn an_update_waits_for_what_needs_the_old_one() {
        let sodium = added("sodium", "1", &[]);
        let iris = added("iris", "1", &[("sodium", Some("1"))]);
        let all = [sodium.clone(), iris.clone()];
        let found = held_back(&all, vec![next(&sodium, "2", &[])]);
        assert!(found.ready.is_empty());
        assert_eq!(found.held, [("sodium-1.jar".into(), "iris".into())]);
        // Both at once are fine.
        let both = vec![
            next(&sodium, "2", &[]),
            next(&iris, "2", &[("sodium", Some("2"))]),
        ];
        let found = held_back(&all, both);
        assert_eq!((found.ready.len(), found.held.len()), (2, 0));
        // An older one isn't an update.
        let found = held_back(&all, vec![next(&sodium, "0", &[])]);
        assert_eq!(found, Updates::default());
    }

    #[test]
    fn a_file_of_unknown_size_is_added() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let mut one = installation::create(&store, "Pack", "hill", "1.20.1").unwrap();
        let from = crate::fetch::tests::serve(|_| Some(b"a mod".to_vec())) + "/a";
        let mut new = next(&added("sodium", "1", &[]), "1", &[]).1;
        new.added.size = 0;
        new.url = from;
        new.sha512 = crate::sum::sum(crate::sum::Kind::Sha512, b"a mod");
        let change = Next {
            was: Vec::new(),
            version: one.version.clone(),
            loader: None,
            all: vec![new.added.clone()],
            new: vec![new],
            files: Vec::new(),
        };
        let fetcher = Fetcher::plain();
        apply(
            &fetcher,
            &store,
            &mut one,
            change,
            None,
            &Progress::default(),
        )
        .unwrap();
        let there = list(&store, &one);
        assert_eq!((there.len(), there[0].size), (1, 5));
        assert_eq!(there[0].name, "sodium");
    }

    #[test]
    fn updates_are_finished_versions_first() {
        let kinds = |kinds: [&str; 4]| {
            let all = kinds.iter().enumerate().map(|(at, kind)| {
                let mut one = added("mod", "1", &[]);
                one.sha1 = at.to_string();
                one.from.as_mut().unwrap().kind = (*kind).to_owned();
                one
            });
            all.collect::<Vec<Added>>()
        };
        // The first two have a finished version, the third only a beta.
        let all = kinds(["release", "beta", "", "release"]);
        let ask = |sums: &[String], kinds: &[&str]| {
            let has = |sum: &String| match (sum.as_str(), kinds.len()) {
                ("3", _) | ("2", 1) => None,
                (sum, 1) => Some((sum.to_owned(), "release")),
                (sum, _) => Some((sum.to_owned(), "beta")),
            };
            let found = sums.iter().filter_map(has).map(|(sum, kind)| {
                let release = serde_json::json!({
                    "id": "1", "project_id": "mod", "version_type": kind, "files": [],
                });
                (sum, serde_json::from_value(release).unwrap())
            });
            Ok(found.collect())
        };
        let these: Vec<&Added> = all.iter().collect();
        let found = finished(&these, ask).unwrap();
        let kind = |sum: &str| {
            found
                .get(sum)
                .map(|one: &Release| one.version_type.as_str())
        };
        assert_eq!(kind("0"), Some("release"));
        assert_eq!(kind("1"), Some("beta"));
        assert_eq!(kind("2"), Some("beta"));
        assert_eq!(kind("3"), None);
    }

    #[test]
    fn a_mod_there_twice_loses_neither() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "Twice", "hill", "1.20.1").unwrap();
        let there = added("sodium", "1", &[]);
        put(&store, &one, std::slice::from_ref(&there));
        let off = Added {
            on: false,
            ..there.clone()
        };
        write(&off.path(&store, &one), b"older").unwrap();
        assert_eq!(list(&store, &one).len(), 1);
        turn(&store, &one, Sort::Mod, &there.file, false).unwrap();
        assert_eq!(list(&store, &one).len(), 1);
        assert_eq!(std::fs::read(off.path(&store, &one)).unwrap(), b"abc");
        let trash = folder.path().join("trash");
        let kept = std::fs::read_dir(trash).unwrap().flatten();
        let kept = kept.flat_map(|place| std::fs::read_dir(place.path()).unwrap().flatten());
        let kept: Vec<_> = kept
            .map(|file| std::fs::read(file.path()).unwrap())
            .collect();
        assert_eq!(kept, [b"older"]);
    }

    fn put(store: &Store, one: &Installation, all: &[Added]) {
        for added in all {
            write(&added.path(store, one), b"abc").unwrap();
        }
        save(store, one, all).unwrap();
    }

    #[test]
    fn taking_one_out_takes_its_helpers() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "26.4.1").unwrap();
        let mut api = added("api", "1", &[]);
        api.helper = true;
        let all = [
            api,
            added("map", "1", &[("api", None)]),
            added("zoom", "1", &[("api", None)]),
        ];
        put(&store, &one, &all);
        assert_eq!(list(&store, &one), all);
        remove(&store, &one, Sort::Mod, "map-1.jar").unwrap();
        assert_eq!(list(&store, &one).len(), 2);
        let removed = remove(&store, &one, Sort::Mod, "zoom-1.jar").unwrap();
        assert!(list(&store, &one).is_empty());
        put_back(&store, &one, &removed).unwrap();
        assert_eq!(list(&store, &one).len(), 2);
        turn(&store, &one, Sort::Mod, "api-1.jar", false).unwrap();
        let now = list(&store, &one);
        assert!(!now[0].on);
        assert_eq!(lacking(&now), [(&now[1], "api")]);
    }

    #[test]
    fn a_change_can_be_taken_back() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let mut one = installation::create(&store, "One", "hill", "26.4.1").unwrap();
        let all = [added("map", "1", &[]), added("zoom", "1", &[])];
        put(&store, &one, &all);
        let next = Next {
            was: all.to_vec(),
            version: "26.4".into(),
            loader: None,
            all: vec![Added {
                on: false,
                ..all[1].clone()
            }],
            new: Vec::new(),
            files: Vec::new(),
        };
        let progress = Progress::default();
        apply(
            &Fetcher::plain(),
            &store,
            &mut one,
            next,
            Some("Changed"),
            &progress,
        )
        .unwrap();
        assert_eq!(one.version, "26.4");
        let now = list(&store, &one);
        assert_eq!((now.len(), now[0].on), (1, false));
        assert_eq!(before(&store, &one).unwrap().why, "Changed");
        go_back(&store, &mut one).unwrap();
        assert_eq!(one.version, "26.4.1");
        assert_eq!(list(&store, &one), all);
        assert!(before(&store, &one).is_none());
    }

    /// `one` with map and zoom, and what gives it a newer map.
    fn newer_map(root: &Path) -> (Store, Installation, Next) {
        let store = Store::new(root);
        let one = installation::create(&store, "One", "hill", "26.4.1").unwrap();
        let all = [added("map", "1", &[]), added("zoom", "1", &[])];
        put(&store, &one, &all);
        let map = added("map", "2", &[]);
        let here = root.join("map-2.jar");
        std::fs::write(&here, "new").unwrap();
        let next = Next {
            was: all.to_vec(),
            version: one.version.clone(),
            loader: None,
            all: vec![map.clone(), all[1].clone()],
            new: vec![New {
                added: map,
                url: String::new(),
                sha512: String::new(),
                here: Some(here),
            }],
            files: Vec::new(),
        };
        (store, one, next)
    }

    /// Some packs are wrong about how large their files are.
    #[test]
    fn a_wrong_size_does_no_harm() {
        let server = crate::fetch::tests::serve(|_| Some(b"hello".to_vec()));
        for said in [2, 5, 9] {
            let folder = tempfile::tempdir().unwrap();
            let (store, mut one, mut next) = newer_map(folder.path());
            next.new[0].here = None;
            next.new[0].url = format!("{server}/map");
            next.new[0].sha512 = sum::sum(sum::Kind::Sha512, b"hello");
            next.new[0].added.size = said;
            next.all[0].size = said;
            let (fetcher, progress) = (Fetcher::plain(), Progress::default());
            apply(&fetcher, &store, &mut one, next, None, &progress).unwrap();
            let map = list(&store, &one).into_iter().find(|one| one.size == 5);
            // It's still known what it is.
            assert!(map.unwrap().from.is_some());
        }
    }

    fn files(store: &Store, one: &Installation) -> Vec<String> {
        let all = list(store, one).into_iter();
        all.map(|added| added.file).collect()
    }

    /// A file that comes while others are downloaded is nobody's to take.
    #[test]
    fn what_came_meanwhile_stays() {
        let folder = tempfile::tempdir().unwrap();
        let (store, mut one, next) = newer_map(folder.path());
        std::fs::write(super::folder(&store, &one, Sort::Mod).join("mine.jar"), "x").unwrap();
        apply(
            &Fetcher::plain(),
            &store,
            &mut one,
            next,
            None,
            &Progress::default(),
        )
        .unwrap();
        assert_eq!(files(&store, &one), ["map-2.jar", "mine.jar", "zoom-1.jar"]);
    }

    /// Half of a change is taken back, and the way back from the one before it
    /// is there still.
    #[test]
    fn a_change_that_fails_changes_nothing() {
        for why in [None, Some("Changed")] {
            let folder = tempfile::tempdir().unwrap();
            let (store, mut one, mut next) = newer_map(folder.path());
            let was = Next {
                all: next.was.clone(),
                new: Vec::new(),
                ..next.clone()
            };
            let (fetcher, progress) = (Fetcher::plain(), Progress::default());
            apply(&fetcher, &store, &mut one, was, Some("Earlier"), &progress).unwrap();
            // Its folder can't be made: there's a file in its place.
            let game = one.game_folder(&store);
            std::fs::write(game.join("shaderpacks"), "").unwrap();
            let mut shader = next.new[0].clone();
            shader.added.sort = Sort::Shaders;
            shader.here = Some(folder.path().join("shader.zip"));
            std::fs::write(folder.path().join("shader.zip"), "new").unwrap();
            next.new.push(shader);
            assert!(apply(&fetcher, &store, &mut one, next, why, &progress).is_err());
            assert_eq!(files(&store, &one), ["map-1.jar", "zoom-1.jar"]);
            assert_eq!(before(&store, &one).unwrap().why, "Earlier");
        }
    }

    /// Frogspawn stopped as it moved files: it's as if it had never begun.
    #[test]
    fn a_change_that_was_cut_short_is_undone() {
        let folder = tempfile::tempdir().unwrap();
        let (store, mut one, mut next) = newer_map(folder.path());
        let game = one.game_folder(&store);
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(game.join("config/a"), "mine").unwrap();
        let from = folder.path().join("a");
        std::fs::write(&from, "pack").unwrap();
        next.files.push(("config/a".into(), from));
        let (fetcher, progress) = (Fetcher::plain(), Progress::default());
        apply(&fetcher, &store, &mut one, next, Some("Changed"), &progress).unwrap();
        // All but the end of it.
        std::fs::rename(before_folder(&store, &one), changing(&store, &one)).unwrap();
        {
            // Another is at it still.
            let _held = hold(&changing(&store, &one)).unwrap().unwrap();
            undo_unfinished(&store);
            assert_eq!(files(&store, &one), ["map-2.jar", "zoom-1.jar"]);
        }
        // One put there by hand since isn't the change's to take away.
        let mods = super::folder(&store, &one, Sort::Mod);
        std::fs::write(mods.join("hand.jar"), "x").unwrap();
        undo_unfinished(&store);
        assert_eq!(files(&store, &one), ["hand.jar", "map-1.jar", "zoom-1.jar"]);
        std::fs::remove_file(mods.join("hand.jar")).unwrap();
        assert_eq!(std::fs::read(game.join("config/a")).unwrap(), b"mine");
        assert!(!changing(&store, &one).exists() && before(&store, &one).is_none());
        // Nothing was moved yet.
        std::fs::create_dir(changing(&store, &one)).unwrap();
        undo_unfinished(&store);
        assert_eq!(files(&store, &one), ["map-1.jar", "zoom-1.jar"]);
        assert!(!changing(&store, &one).exists());
    }

    /// A change that couldn't even be undone has the only copy of what it took.
    #[test]
    fn whats_left_of_a_change_isnt_thrown_away() {
        let folder = tempfile::tempdir().unwrap();
        let (store, mut one, next) = newer_map(folder.path());
        let again = next.clone();
        let (fetcher, progress) = (Fetcher::plain(), Progress::default());
        apply(&fetcher, &store, &mut one, next, Some("Changed"), &progress).unwrap();
        std::fs::rename(before_folder(&store, &one), changing(&store, &one)).unwrap();
        assert!(apply(&fetcher, &store, &mut one, again, None, &progress).is_err());
        undo_last(&store, &mut one).unwrap();
        assert_eq!(files(&store, &one), ["map-1.jar", "zoom-1.jar"]);
        undo_last(&store, &mut one).unwrap();
    }

    /// Half made, what the next version has elsewhere is there already.
    #[test]
    fn packs_come_back_from_the_next_versions_folder() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let mut one = installation::create(&store, "One", "hill", "1.5.2").unwrap();
        let game = one.game_folder(&store);
        std::fs::create_dir_all(game.join("texturepacks")).unwrap();
        std::fs::write(game.join("texturepacks/a.zip"), "a").unwrap();
        let was = list(&store, &one);
        let next = Next {
            was: was.clone(),
            version: "1.6.4".into(),
            loader: None,
            all: was,
            new: Vec::new(),
            files: Vec::new(),
        };
        let (fetcher, progress) = (Fetcher::plain(), Progress::default());
        apply(&fetcher, &store, &mut one, next, Some("Changed"), &progress).unwrap();
        assert!(game.join("resourcepacks/a.zip").exists());
        std::fs::rename(before_folder(&store, &one), changing(&store, &one)).unwrap();
        // It stopped before the version was written down.
        one.version = "1.5.2".into();
        undo_last(&store, &mut one).unwrap();
        assert!(game.join("texturepacks/a.zip").exists());
    }

    /// A file that says it's huge isn't looked into, nor one put there since
    /// written over.
    #[test]
    fn a_mods_files_are_left_alone() {
        let folder = tempfile::tempdir().unwrap();
        let (store, one, _) = newer_map(folder.path());
        let mods = super::folder(&store, &one, Sort::Mod);
        let huge = std::fs::File::create(mods.join("huge.jar")).unwrap();
        huge.set_len(1 << 42).unwrap();
        assert_eq!(files(&store, &one), ["huge.jar", "map-1.jar", "zoom-1.jar"]);
        std::fs::remove_file(mods.join("huge.jar")).unwrap();
        let removed = remove(&store, &one, Sort::Mod, "map-1.jar").unwrap();
        std::fs::write(mods.join("map-1.jar"), "since").unwrap();
        put_back(&store, &one, &removed).unwrap();
        assert_eq!(files(&store, &one), ["map-1.jar", "zoom-1.jar"]);
        assert_eq!(std::fs::read(mods.join("map-1.jar")).unwrap(), b"since");
    }

    /// The game's settings could be a link, or in letters of another time.
    #[test]
    fn settings_that_cant_be_read_stop_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (store, mut one, next) = newer_map(folder.path());
        std::fs::write(one.game_folder(&store).join("options.txt"), b"a:\xff\n").unwrap();
        let (fetcher, progress) = (Fetcher::plain(), Progress::default());
        apply(&fetcher, &store, &mut one, next, Some("Changed"), &progress).unwrap();
        assert_eq!(files(&store, &one), ["map-2.jar", "zoom-1.jar"]);
        go_back(&store, &mut one).unwrap();
        assert_eq!(files(&store, &one), ["map-1.jar", "zoom-1.jar"]);
        let removed = remove(&store, &one, Sort::Mod, "map-1.jar").unwrap();
        put_back(&store, &one, &removed).unwrap();
        assert_eq!(files(&store, &one), ["map-1.jar", "zoom-1.jar"]);
    }

    /// A pack's own files come back as they were, and are never thrown away
    /// where there's nothing to put in their place.
    #[test]
    fn the_players_own_files_come_back() {
        let folder = tempfile::tempdir().unwrap();
        let (store, mut one, mut next) = newer_map(folder.path());
        let game = one.game_folder(&store);
        std::fs::create_dir_all(game.join("config")).unwrap();
        std::fs::write(game.join("config/a"), "mine").unwrap();
        for name in ["a", "b"] {
            let from = folder.path().join(name);
            std::fs::write(&from, "pack").unwrap();
            next.files.push((format!("config/{name}"), from));
        }
        let (fetcher, progress) = (Fetcher::plain(), Progress::default());
        apply(&fetcher, &store, &mut one, next, Some("Changed"), &progress).unwrap();
        let read = |name: &str| std::fs::read_to_string(game.join("config").join(name)).ok();
        assert_eq!(read("a").as_deref(), Some("pack"));
        // As if going back had stopped once this was back.
        let kept = before_folder(&store, &one).join("files/config/a");
        std::fs::rename(kept, game.join("config/a")).unwrap();
        go_back(&store, &mut one).unwrap();
        assert_eq!((read("a").as_deref(), read("b")), (Some("mine"), None));
    }

    /// What's found out goes in the list as it is by then.
    #[test]
    fn whats_found_out_undoes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "26.4.1").unwrap();
        let mut map = added("map", "1", &[]);
        let from = map.from.take().unwrap();
        map.sha1 = String::new();
        put(&store, &one, &[map.clone(), added("zoom", "1", &[])]);
        let mut found = Found::default();
        found.sums.insert(map.key(), "m".into());
        found.known.insert("m".into(), (Some("Map".into()), from));
        // One's gone and one's turned off meanwhile.
        remove(&store, &one, Sort::Mod, "zoom-1.jar").unwrap();
        turn(&store, &one, Sort::Mod, "map-1.jar", false).unwrap();
        let all = note(&store, &one, &found).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!((&*all[0].name, all[0].on), ("Map", false));
        assert_eq!(all[0].project(), Some("map"));
        assert_eq!(list(&store, &one), all);
    }

    #[test]
    fn names_stay_in_their_folder() {
        assert!(plain("a.jar").is_ok());
        for bad in ["../a.jar", "a/b.jar", "/a.jar", "", "a\\b.jar"] {
            assert!(plain(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn says_what_wont_work() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let mut one = installation::create(&store, "One", "hill", "1.21").unwrap();
        one.loader = Some(Loader {
            kind: Kind::Fabric,
            version: "1".to_owned(),
        });
        let made = |name: &str, game: &str, loader: &str| {
            let mut made = added(name, "1", &[]);
            let from = made.from.as_mut().unwrap();
            (from.games, from.loaders) = (vec![game.to_owned()], vec![loader.to_owned()]);
            made
        };
        let mut all = vec![
            made("fine", "1.21", "fabric"),
            made("old", "1.20.1", "fabric"),
            made("other", "1.21", "neoforge"),
            made("clash", "1.21", "fabric"),
        ];
        all[3].from.as_mut().unwrap().clashes = vec!["fine".to_owned()];
        let found = troubles(&one, &all);
        assert_eq!(
            found,
            [
                (&all[1], Trouble::Unfit),
                (&all[2], Trouble::Unfit),
                (&all[3], Trouble::Clash(&all[0])),
            ]
        );
        for one in &mut all {
            one.on = false;
        }
        assert!(troubles(&one, &all).is_empty());
        // Whoever made a pack chose what's in it.
        for added in &mut all {
            (added.on, added.packed) = (true, true);
        }
        assert!(troubles(&one, &all).is_empty());
    }
}
