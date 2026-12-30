//! Modrinth, away from the window: looking for things, their pictures, and
//! putting them in, updating them and moving to another version.

use crate::holds::{View, view_of};
use crate::play;
use frogspawn_core::fetch::{Fetcher, Progress};
use frogspawn_core::installation::{self, Installation};
use frogspawn_core::loader::{Loader, Offered, offered};
use frogspawn_core::modrinth::{self, Found, Hit, Project, Search, Sort};
use frogspawn_core::mods::{self, Added, Fit, Next, Updates};
use frogspawn_core::packs::{self, Source};
use frogspawn_core::prepare::prepare;
use frogspawn_core::store::Store;
use frogspawn_core::worlds;
use frogspawn_core::{Error, Result};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

/// How many of those that won't work here are named.
const OTHERS: usize = 5;
/// How many pictures are fetched at once.
const AT_ONCE: usize = 6;
/// How long a picture is kept once it's been looked at.
const PICTURES_STAY: Duration = Duration::from_hours(24 * 30);

/// What was found, and what else goes by those words but won't work here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Results {
    pub found: Found,
    pub others: Vec<Hit>,
}

pub fn search(search: &Search) -> Result<Results> {
    let fetcher = Fetcher::default();
    let found = modrinth::search(&fetcher, search)?;
    let narrowed = search.game.is_some() || !search.loaders.is_empty();
    let mut others = Vec::new();
    if narrowed && !search.words.is_empty() && search.skip == 0 {
        let wide = Search {
            game: None,
            loaders: Vec::new(),
            ..search.clone()
        };
        others = modrinth::search(&fetcher, &wide)?.hits;
        others.retain(|other| !found.hits.iter().any(|hit| hit.id == other.id));
        others.truncate(OTHERS);
    }
    Ok(Results { found, others })
}

/// All there is to say about something, and who made it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct About {
    pub project: Project,
    pub maker: Option<String>,
    pub releases: std::sync::Arc<[modrinth::Release]>,
    pub chosen: HashMap<String, String>,
}

pub fn about(id: &str) -> Result<About> {
    let fetcher = Fetcher::default();
    let project = modrinth::project(&fetcher, id)?;
    // It's still worth showing without.
    let maker = modrinth::maker(&fetcher, id).ok().flatten();
    let releases = if project.project_type == "modpack" {
        Vec::new()
    } else {
        modrinth::all_releases(&fetcher, id).unwrap_or_default()
    };
    Ok(About {
        project,
        maker,
        releases: releases.into(),
        chosen: HashMap::new(),
    })
}

/// Fetches pictures, telling of each as it's here, or that it can't be.
pub fn pictures(store: &Store, urls: Vec<String>, tell: &(dyn Fn(String, Option<View>) + Sync)) {
    let fetcher = Fetcher::default();
    let folder = store.previews().join("modrinth");
    let queue = Mutex::new(urls.into_iter());
    let next = || queue.lock().ok().and_then(|mut queue| queue.next());
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                while let Some(url) = next() {
                    let bytes = fetcher.text(&url);
                    let view = bytes.and_then(|bytes| view_of(&bytes, None, &folder));
                    if let Err(error) = &view {
                        log::info!("{url} isn’t shown: {error}");
                    }
                    tell(url, view.ok());
                }
            });
        }
    });
}

/// Lets go of pictures nobody has looked at for a while.
pub fn tidy(store: &Store) {
    let folder = std::fs::read_dir(store.previews().join("modrinth"));
    for entry in folder.into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|found| found.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|since| since > PICTURES_STAY);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// What a change to an installation's mods is.
#[derive(Clone, Debug)]
pub enum Task {
    /// Something from Modrinth, with all it needs. One it clashes with is
    /// turned off if `anyway`.
    Add {
        project: String,
        sort: Sort,
        release_id: Option<String>,
        anyway: bool,
    },
    /// Everything that's newer.
    Update,
    /// The newest version of the pack it's from.
    UpdatePack,
    /// Another version of the game, or another loader.
    Move {
        version: String,
        loader: Option<Loader>,
    },
    /// What a friend sent of it, anew.
    Friend(PathBuf),
    GoBack,
}

/// How a [`Task`] went.
pub enum Outcome {
    /// It's done, and how the installation is now.
    Done(Installation),
    /// It can't be used with this one, which is on.
    Clash(Added),
}

pub fn run(
    store: &Store,
    one: &Installation,
    task: Task,
    keep: usize,
    progress: &Progress,
) -> Result<Outcome> {
    let id = one.id.clone();
    crate::holds::alone(&[&id], || run_alone(store, one, task, keep, progress))
}

fn run_alone(
    store: &Store,
    one: &Installation,
    task: Task,
    keep: usize,
    progress: &Progress,
) -> Result<Outcome> {
    let fetcher = Fetcher::default();
    // Another change may have been made while this one waited.
    let mut one = frogspawn_core::installation::list(store)?
        .into_iter()
        .find(|now| now.id == one.id)
        .ok_or(Error::Stopped)?;
    frogspawn_core::mods::undo_last(store, &mut one)?;
    let back_up = |one: &Installation, why: &str, keep: usize| -> Result<()> {
        for world in worlds::list(store, one).iter().filter(|world| !world.fresh) {
            progress.check()?;
            worlds::back_up(store, one, &world.folder, why, keep)?;
        }
        Ok(())
    };
    // The loader and all it needs come first: if they can't, nothing's changed.
    let ready = |version: &str, loader: Option<&Loader>| {
        let step = |step: &_| play::step(step, progress);
        prepare(&fetcher, store, version, loader, progress, &step).map(|_| ())
    };
    match task {
        Task::Add {
            project,
            sort,
            release_id,
            anyway,
        } => {
            let was = mods::identify(&fetcher, store, &one)?;
            let mut all = was.clone();
            let offered = match one.loader {
                Some(_) => Offered::default(),
                None => offered(&fetcher, store)?,
            };
            let wanted = mods::wanted_for(
                &fetcher,
                &offered,
                &one,
                &all,
                &project,
                sort,
                release_id.as_deref(),
            )?;
            if let Some(clash) = wanted.clash {
                if !anyway {
                    return Ok(Outcome::Clash(clash));
                }
                for added in all.iter_mut().filter(|added| added.file == clash.file) {
                    added.on = false;
                }
            }
            // What's new is on top, and is the one that's used.
            let new = wanted.new.iter().map(|new| new.added.clone());
            all.splice(0..0, new);
            let next = Next {
                was,
                version: one.version.clone(),
                loader: wanted.loader.or(one.loader.clone()),
                all,
                new: wanted.new,
                files: Vec::new(),
            };
            progress.expect(next.size());
            ready(&next.version, next.loader.as_ref())?;
            mods::apply(&fetcher, store, &mut one, next, None, progress)?;
        }
        Task::Update => {
            let all = mods::identify(&fetcher, store, &one)?;
            let updates = mods::updates(&fetcher, &one, &all)?;
            let count = updates.ready.len();
            if count == 0 {
                return Ok(Outcome::Done(one));
            }
            back_up(&one, "Before updating mods", keep)?;
            let why = match count {
                1 => "1 mod updated".to_owned(),
                _ => format!("{count} mods updated"),
            };
            let next = replaced(&one, all.clone(), all, updates.ready);
            progress.expect(next.size());
            ready(&next.version, next.loader.as_ref())?;
            mods::apply(&fetcher, store, &mut one, next, Some(&why), progress)?;
        }
        Task::UpdatePack => {
            let Some(from) = one.pack.clone() else {
                return Ok(Outcome::Done(one));
            };
            let release = packs::newest(&fetcher, &from.project)?;
            if release.id == from.version {
                return Ok(Outcome::Done(one));
            }
            let pack = packs::read(&fetcher, store, &release, progress)?;
            progress.expect(pack.size());
            ready(&pack.version, pack.loader.as_ref())?;
            back_up(&one, "Before updating the pack", keep)?;
            let why = format!("{} updated to {}", from.name, release.version_number);
            let from = packs::From {
                version: release.id.clone(),
                number: release.version_number.clone(),
                ..from
            };
            let from = Source::Modrinth(from);
            packs::install(&fetcher, store, &mut one, pack, from, Some(&why), progress)?;
        }
        Task::Friend(file) => {
            let pack = packs::read_file(&file)?;
            progress.expect(pack.size());
            ready(&pack.version, pack.loader.as_ref())?;
            back_up(&one, "Before updating", keep)?;
            let why = format!("{} updated", one.name);
            let from = Source::File(one.shared.clone());
            packs::install(&fetcher, store, &mut one, pack, from, Some(&why), progress)?;
        }
        Task::Move { version, loader } => {
            let all = mods::identify(&fetcher, store, &one)?;
            let fits = mods::fits(&fetcher, &all, &version, loader.as_ref())?;
            let mut new = Vec::new();
            let mut stay = all.clone();
            for (file, fit) in fits {
                match fit {
                    Fit::Works(next) => new.push((file, *next)),
                    Fit::None => {
                        for added in stay.iter_mut().filter(|added| added.file == file) {
                            added.on = false;
                        }
                    }
                    // Nobody knows: it's left as it is, and said so before.
                    Fit::Unsure => {}
                }
            }
            // Those that are the right ones already stay as they are.
            new.retain(|(file, next)| {
                let there = stay.iter().find(|added| added.file == *file);
                there.is_some_and(|there| there.sha1 != next.added.sha1)
            });
            let name = |loader: &Option<Loader>| {
                loader
                    .as_ref()
                    .map_or("no mod loader", |loader| loader.kind.name())
            };
            let (before, why) = match one.version == version {
                true => (
                    "Before changing mod loader",
                    format!("Changed from {} to {}", name(&one.loader), name(&loader)),
                ),
                false => (
                    "Before changing version",
                    format!("Changed from {} to {version}", one.version),
                ),
            };
            back_up(&one, before, keep)?;
            // Nothing more to wait for.
            one.wants.take_if(|wanted| *wanted == version);
            let next = Next {
                version,
                loader,
                ..replaced(&one, all, stay, new)
            };
            progress.expect(next.size());
            ready(&next.version, next.loader.as_ref())?;
            mods::apply(&fetcher, store, &mut one, next, Some(&why), progress)?;
        }
        Task::GoBack => {
            let Some(before) = mods::before(store, &one) else {
                return Ok(Outcome::Done(one));
            };
            let changed = before.version != one.version;
            // Found first: with one more there may be no room for those.
            let mut then = Vec::new();
            for world in worlds::list(store, &one) {
                if changed && !world.fresh && world.played >= before.at {
                    let backups = worlds::backups(store, &one, &world.folder);
                    let last = backups.into_iter().find(|one| one.made <= before.at);
                    then.extend(last.map(|backup| (world.folder, backup)));
                }
            }
            // Those that go back as well are backed up as they do.
            for world in worlds::list(store, &one) {
                if !world.fresh && then.iter().all(|(gone, _)| *gone != world.folder) {
                    progress.check()?;
                    let why = "Before going back";
                    worlds::back_up(store, &one, &world.folder, why, usize::MAX)?;
                }
            }
            mods::go_back(store, &mut one)?;
            // A world the newer version has been in may not open in the older.
            for (world, backup) in &then {
                worlds::go_back(store, &one, world, backup, keep)?;
            }
            for world in worlds::list(store, &one) {
                worlds::prune(store, &one, &world.folder, keep)?;
            }
        }
    }
    ready(&one.version, one.loader.as_ref())?;
    Ok(Outcome::Done(one))
}

/// `all` with each of `new` in the place of its file.
fn replaced(
    one: &Installation,
    was: Vec<Added>,
    all: Vec<Added>,
    new: Vec<(String, mods::New)>,
) -> Next {
    let all = all.into_iter().map(|there| {
        let next = new
            .iter()
            .find(|(file, new)| (new.added.sort, file) == (there.sort, &there.file));
        next.map_or(there, |(_, new)| new.added.clone())
    });
    Next {
        was,
        version: one.version.clone(),
        loader: one.loader.clone(),
        all: all.collect(),
        new: new.into_iter().map(|(_, new)| new).collect(),
        files: Vec::new(),
    }
}

/// What's newer for an installation, and for the pack it's from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Newer {
    pub mods: Updates,
    /// What the pack's newest version is called.
    pub pack: Option<String>,
}

/// All that `one` has, with what Modrinth knows of it. Other changes to it
/// only wait while that's written down, not while it's asked.
fn known(fetcher: &Fetcher, store: &Store, one: &Installation) -> Result<Vec<Added>> {
    let found = mods::look_up(fetcher, store, one)?;
    crate::holds::alone(&[&one.id], || mods::note(store, one, &found))
}

pub fn newer(store: &Store, one: &Installation) -> Result<Newer> {
    let fetcher = Fetcher::default();
    let all = known(&fetcher, store, one)?;
    let mut newer = Newer {
        mods: mods::updates(&fetcher, one, &all)?,
        pack: None,
    };
    if let Some(from) = &one.pack {
        let release = packs::newest(&fetcher, &from.project)?;
        newer.pack = (release.id != from.version).then_some(release.version_number);
    }
    Ok(newer)
}

/// A file a friend sent, looked into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sent {
    pub file: PathBuf,
    pub name: String,
    /// Which installation it's of, if it's one that's here, and what would
    /// change in it.
    pub here: Option<(String, Differs)>,
}

/// What a newer one would change, by the mods' names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Differs {
    pub version: Option<String>,
    pub adds: Vec<String>,
    pub updates: Vec<String>,
    pub removes: Vec<String>,
}

pub fn sent(store: &Store, file: PathBuf) -> Result<Sent> {
    let pack = packs::read_file(&file)?;
    let name = match pack.name.is_empty() {
        true => "From a friend".to_owned(),
        false => pack.name.clone(),
    };
    let all = installation::list(store)?;
    let one = pack.shared.as_ref();
    let one = one.and_then(|id| all.into_iter().find(|one| one.shared.as_ref() == Some(id)));
    let Some(one) = one else {
        return Ok(Sent {
            file,
            name,
            here: None,
        });
    };
    let changes = packs::changes(&Fetcher::default(), store, &one, &pack)?;
    let (mut adds, mut removes) = (changes.come, changes.go);
    let updates: Vec<String> = adds.extract_if(.., |name| removes.contains(name)).collect();
    removes.retain(|name| !updates.contains(name));
    let version = (pack.version != one.version).then_some(pack.version);
    let differs = Differs {
        version,
        adds,
        updates,
        removes,
    };
    Ok(Sent {
        file,
        name,
        here: Some((one.id, differs)),
    })
}

/// For each project, the versions of the game and the loaders it's for.
pub type Reach = HashMap<String, (Vec<String>, Vec<String>)>;

/// What `all` can be used with, and the loaders there are.
pub fn reach(store: &Store, all: &[Added]) -> Result<(Reach, Offered)> {
    let fetcher = Fetcher::default();
    let ids = all.iter().filter_map(Added::project);
    let ids: Vec<String> = ids.map(str::to_owned).collect();
    let projects = match ids.is_empty() {
        true => Vec::new(),
        false => modrinth::projects(&fetcher, &ids)?,
    };
    let reach = projects
        .into_iter()
        .map(|one| (one.id, (one.game_versions, one.loaders)));
    Ok((reach.collect(), offered(&fetcher, store)?))
}

/// The files of `all` that won't work with a version and a loader, and those
/// nobody knows about.
pub fn left_out(
    all: &[Added],
    version: &str,
    loader: Option<&Loader>,
) -> Result<(Vec<String>, Vec<String>)> {
    let fits = mods::fits(&Fetcher::default(), all, version, loader)?;
    let of = |wanted: fn(&Fit) -> bool| {
        let files = fits.iter().filter(|(_, fit)| wanted(fit));
        files.map(|(file, _)| file.clone()).collect()
    };
    Ok((
        of(|fit| matches!(fit, Fit::None)),
        of(|fit| matches!(fit, Fit::Unsure)),
    ))
}

/// The names of what `one` has that doesn't work yet with the version it
/// waits for: its mods, or its loader where there's none for that.
pub fn waits(store: &Store, one: &Installation) -> Result<Vec<String>> {
    let Some(version) = &one.wants else {
        return Ok(Vec::new());
    };
    let fetcher = Fetcher::default();
    let loader = match &one.loader {
        None => None,
        Some(loader) => match offered(&fetcher, store)?.of(loader.kind, version) {
            Some(loader) => Some(loader),
            None => return Ok(vec![loader.kind.name().to_owned()]),
        },
    };
    let all = known(&fetcher, store, one)?;
    let on: Vec<Added> = all.into_iter().filter(|added| added.on).collect();
    let (out, _) = left_out(&on, version, loader.as_ref())?;
    let names = on.into_iter().filter(|added| out.contains(&added.file));
    Ok(names.map(|added| added.name).collect())
}
