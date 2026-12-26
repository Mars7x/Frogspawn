//! What an installation has on top of the game: mods, resource packs and
//! shaders. Which there are, putting more in with all they need, newer ones,
//! and the way back from any of it.

use crate::fetch::{Check, Fetcher, File, Progress, hex};
use crate::guard;
use crate::installation::{self, Installation, now};
use crate::loader::{Kind, Loader, Offered, open, opened, part};
use crate::looks::{self, one_at_a_time};
use crate::modrinth::{self, Release, Sort, best};
use crate::store::{Store, inside, write};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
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
                    name: called(guard::open(&one.game_folder(store), &path), &file),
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
    let mut all = list(store, one);
    let mut asked = false;
    for added in all.iter_mut().filter(|added| added.sha1.is_empty()) {
        added.sha1 = sum(guard::open(
            &one.game_folder(store),
            &added.path(store, one),
        )?)?;
        asked = true;
    }
    if !asked {
        return Ok(all);
    }
    let sums = all.iter().filter(|added| added.from.is_none());
    let sums: Vec<String> = sums.map(|added| added.sha1.clone()).collect();
    let known = modrinth::known(fetcher, &sums)?;
    let ids: Vec<String> = known.values().map(|one| one.project_id.clone()).collect();
    let about = about(fetcher, &ids)?;
    for added in &mut all {
        if let Some(release) = known.get(&added.sha1).filter(|_| added.from.is_none()) {
            let project = about.get(&release.project_id);
            if let Some((title, _)) = project {
                added.name.clone_from(title);
            }
            added.from = Some(from(release, project.and_then(|(_, icon)| icon.clone())));
        }
    }
    sort(&mut all);
    save(store, one, &all)?;
    Ok(all)
}

fn sum(mut file: std::fs::File) -> Result<String> {
    let (mut sha1, mut buffer) = (Sha1::new(), vec![0; 64 << 10]);
    loop {
        match std::io::Read::read(&mut file, &mut buffer)? {
            0 => return Ok(hex(&sha1.finalize())),
            read => sha1.update(&buffer[..read]),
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

/// What it takes to put `project` in `one`, which has `all`.
pub fn wanted(
    fetcher: &Fetcher,
    offered: &Offered,
    one: &Installation,
    all: &[Added],
    project: &str,
    sort: Sort,
) -> Result<Wanted> {
    let game = one.version.as_str();
    let not_for = || Error::NotFor(game.to_owned());
    let mut loader = one.loader.clone();
    let mut queue: Vec<(String, Option<String>, Sort)> = Vec::new();
    let mut found: Vec<New> = Vec::new();
    match sort {
        Sort::Mod => queue.push((project.to_owned(), None, sort)),
        Sort::Textures | Sort::Shaders | Sort::Pack => {
            let releases = modrinth::releases(fetcher, project, game, &[])?;
            found.push(new(best(&releases).ok_or_else(not_for)?, sort)?);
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
        let releases = modrinth::releases(fetcher, project, game, &[])?;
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
        let release = match exact {
            // It says which version it needs.
            Some(version) => modrinth::release(fetcher, &version)?,
            None => {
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

/// Looks for newer versions of `all`, which `one` has.
pub fn updates(fetcher: &Fetcher, one: &Installation, all: &[Added]) -> Result<Updates> {
    let found = newest(fetcher, all, &one.version, one.loader.as_ref())?;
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
        let sums: Vec<String> = these.iter().map(|one| one.sha1.clone()).collect();
        let loaders: &[&str] = match sort {
            Sort::Mod => loader.map_or(&[], |loader| loader.kind.runs()),
            Sort::Textures => &["minecraft"],
            Sort::Shaders | Sort::Pack => &["iris", "optifine", "canvas", "vanilla"],
        };
        let newest = modrinth::newest(fetcher, &sums, game, loaders)?;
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
}

fn before_folder(store: &Store, one: &Installation) -> PathBuf {
    one.folder(store).join("before")
}

/// How `one` was before the last change that can be taken back.
pub fn before(store: &Store, one: &Installation) -> Option<Before> {
    let bytes = std::fs::read(before_folder(store, one).join("before.json")).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Where the other files that were changed are kept.
const OTHERS: &str = "files";

/// Forgets it: the change stays.
pub fn keep(store: &Store, one: &Installation) -> Result<()> {
    match std::fs::remove_dir_all(before_folder(store, one)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// What an installation is to be.
#[derive(Clone, Debug)]
pub struct Next {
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

/// Makes `one` what `next` says. Everything is downloaded and checked before
/// anything is changed. With `why`, there's a way back.
pub fn apply(
    fetcher: &Fetcher,
    store: &Store,
    one: &mut Installation,
    next: Next,
    why: Option<&str>,
    progress: &Progress,
) -> Result<()> {
    let coming = tempfile::Builder::new()
        .prefix("coming-")
        .tempdir_in(one.folder(store))?;
    let place = |root: &Path, sort: Sort, file: &str| -> Result<PathBuf> {
        Ok(root.join(format!("{sort:?}")).join(plain(file)?))
    };
    let files = next.new.iter().filter(|new| new.here.is_none());
    let files = files.map(|new| {
        Ok(File {
            url: new.url.clone(),
            path: place(coming.path(), new.added.sort, &new.added.file)?,
            check: Check::Sha512(new.sha512.clone()),
            size: Some(new.added.size),
        })
    });
    fetcher.all(&files.collect::<Result<Vec<_>>>()?, progress)?;
    progress.check()?;

    let was = list(store, one);
    let game = one.game_folder(store);
    let kept = before_folder(store, one);
    if let Some(why) = why {
        keep(store, one)?;
        let before = Before {
            why: why.to_owned(),
            at: now(),
            version: one.version.clone(),
            loader: one.loader.clone(),
            pack: one.pack.clone(),
            all: was.clone(),
            // A world that comes stays: it may have been played in since.
            files: next
                .files
                .iter()
                .map(|(path, _)| path.clone())
                .filter(|path| !path.starts_with("saves/"))
                .collect(),
        };
        let bytes =
            serde_json::to_vec(&before).map_err(|error| Error::Unknown(error.to_string()))?;
        write(&kept.join("before.json"), &bytes)?;
    }
    let then = Installation {
        version: next.version.clone(),
        ..one.clone()
    };
    let stays = |there: &Added| {
        next.all.iter().any(|one| {
            (one.sort, &one.file, one.size) == (there.sort, &there.file, there.size)
                && !next.new.iter().any(|new| new.added.file == one.file)
        })
    };
    for (path, from) in &next.files {
        let to = game.join(inside(path)?);
        if why.is_some() {
            guard::shift((&game, &to), (&kept, &kept.join(OTHERS).join(path)))?;
        }
        let root = from.parent().unwrap_or(from);
        guard::shift((root, from), (&game, &to))?;
    }
    for there in was.iter().filter(|there| !stays(there)) {
        let from = there.path(store, one);
        match why {
            Some(_) => {
                let to = place(&kept, there.sort, &there.file)?;
                guard::shift((&game, &from), (&kept, &to))?;
            }
            None => std::fs::remove_file(guard::there(&game, &from)?)?,
        }
    }
    for new in &next.new {
        let from = match &new.here {
            Some(here) => here.clone(),
            None => place(coming.path(), new.added.sort, &new.added.file)?,
        };
        let root = from.parent().unwrap_or(&from);
        guard::shift((root, &from), (&game, &new.added.path(store, &then)))?;
    }
    for there in was.iter().filter(|there| stays(there)) {
        let on = next
            .all
            .iter()
            .find(|one| (one.sort, &one.file) == (there.sort, &there.file));
        if let Some(wanted) = on {
            let (from, to) = (there.path(store, one), wanted.path(store, &then));
            if from != to {
                guard::shift((&game, &from), (&game, &to))?;
            }
        }
    }
    one.version = next.version;
    one.loader = next.loader;
    looks::choose(store, one, &next.all)?;
    save(store, one, &next.all)?;
    installation::save(store, one)
}

/// Makes `one` what it was before the last change.
pub fn go_back(store: &Store, one: &mut Installation) -> Result<()> {
    let before = before(store, one).ok_or_else(|| Error::Unknown("no way back".to_owned()))?;
    let kept = before_folder(store, one);
    let game = one.game_folder(store);
    let last = Installation {
        version: before.version.clone(),
        ..one.clone()
    };
    let was = |there: &Added| {
        let mut all = before.all.iter();
        all.any(|one| (one.sort, &one.file, one.size) == (there.sort, &there.file, there.size))
    };
    // What's come since goes to the trash, in case it was put there by hand.
    let mut trash = None;
    for there in list(store, one) {
        let path = there.path(store, one);
        match before.all.iter().find(|_| was(&there)) {
            Some(_) => {
                let then = before
                    .all
                    .iter()
                    .find(|one| (one.sort, &one.file) == (there.sort, &there.file));
                if let Some(then) = then.map(|then| then.path(store, &last))
                    && then != path
                {
                    guard::shift((&game, &path), (&game, &then))?;
                }
            }
            None => {
                let place = match &trash {
                    Some(place) => place,
                    None => trash.insert(store.trash_place()?),
                };
                guard::shift((&game, &path), (place, &place.join(&there.file)))?;
            }
        }
    }
    for then in &before.all {
        let from = kept
            .join(format!("{:?}", then.sort))
            .join(plain(&then.file)?);
        guard::shift((&kept, &from), (&game, &then.path(store, &last)))?;
    }
    for path in &before.files {
        let place = match &trash {
            Some(place) => place,
            None => trash.insert(store.trash_place()?),
        };
        let (own, inner) = (game.join(inside(path)?), Path::new(OTHERS).join(path));
        guard::shift((&game, &own), (place, &place.join(&inner)))?;
        guard::shift((&kept, &kept.join(&inner)), (&game, &own))?;
    }
    one.version.clone_from(&before.version);
    one.loader.clone_from(&before.loader);
    one.pack.clone_from(&before.pack);
    looks::choose(store, one, &before.all)?;
    save(store, one, &before.all)?;
    installation::save(store, one)?;
    keep(store, one)
}

/// Turns one on or off.
pub fn turn(store: &Store, one: &Installation, file: &str, on: bool) -> Result<()> {
    let mut all = list(store, one);
    let was = all.clone();
    turned(&mut all, file, on, &one.version);
    for (was, added) in was.iter().zip(&all) {
        let (from, to) = (was.path(store, one), added.path(store, one));
        if from != to {
            let game = one.game_folder(store);
            guard::shift((&game, &from), (&game, &to))?;
        }
    }
    looks::choose(store, one, &all)?;
    save(store, one, &all)
}

/// `all` with one of them turned on or off: where only one can be on, the
/// others are off then.
pub fn turned(all: &mut [Added], file: &str, on: bool, version: &str) {
    let of = all.iter().find(|added| added.file == file);
    let Some(sort) = of.map(|added| added.sort) else {
        return;
    };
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
pub fn remove(store: &Store, one: &Installation, file: &str) -> Result<Removed> {
    let was = list(store, one);
    let mut all = was.clone();
    let mut gone: Vec<Added> = all.extract_if(.., |added| added.file == file).collect();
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
    let place = store.trash_place()?;
    for added in &gone {
        let from = (&*one.game_folder(store), &*added.path(store, one));
        guard::shift(from, (&place, &place.join(&added.file)))?;
    }
    looks::choose(store, one, &all)?;
    save(store, one, &all)?;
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
        let to = (&*one.game_folder(store), &*added.path(store, one));
        guard::shift((&removed.place, &removed.place.join(&added.file)), to)?;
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
    looks::choose(store, one, &all)?;
    save(store, one, &all)
}

/// Puts a file from somewhere else in. A pack or a shader is used at once.
pub fn add_file(store: &Store, one: &Installation, file: &Path) -> Result<String> {
    let name = file.file_name().map(|name| name.to_string_lossy());
    let name = plain(&name.unwrap_or_default())?;
    let mut inner = open(file)?;
    let has = |inner: &mut _, name: &str| part(inner, name).is_ok();
    let sort = if name.to_ascii_lowercase().ends_with(".jar") {
        Sort::Mod
    } else if has(&mut inner, "pack.mcmeta") {
        Sort::Textures
    } else if inner.file_names().any(|name| name.starts_with("shaders/")) {
        Sort::Shaders
    } else {
        return Err(Error::NotAMod);
    };
    let to = folder(store, one, sort).join(&name);
    let game = one.game_folder(store);
    let place = guard::to_be(&game, &to)?;
    if std::fs::symlink_metadata(&place).is_ok() {
        return Err(Error::Disk(std::io::ErrorKind::AlreadyExists.into()));
    }
    guard::put(&game, &to, &mut std::fs::File::open(file)?)?;
    if sort != Sort::Mod {
        turn(store, one, &name, true)?;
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
        remove(&store, &one, "map-1.jar").unwrap();
        assert_eq!(list(&store, &one).len(), 2);
        let removed = remove(&store, &one, "zoom-1.jar").unwrap();
        assert!(list(&store, &one).is_empty());
        put_back(&store, &one, &removed).unwrap();
        assert_eq!(list(&store, &one).len(), 2);
        turn(&store, &one, "api-1.jar", false).unwrap();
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
