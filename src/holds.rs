//! What each installation holds, its worlds and servers, with a picture of
//! each; and the changes made to them, away from the window.

use crate::settings::Account;
use frogspawn_core::fetch::Fetcher;
use frogspawn_core::installation::{self, Installation};
use frogspawn_core::modrinth::Sort;
use frogspawn_core::mods::{self, Added, Before, Removed};
use frogspawn_core::nbt::Value;
use frogspawn_core::numbers::{self, Numbers};
use frogspawn_core::packs;
use frogspawn_core::pictures::{art, near, unseen};
use frogspawn_core::prepare::opens_worlds;
use frogspawn_core::skins::Kind;
use frogspawn_core::store::{Store, write};
use frogspawn_core::worlds::{self, Backup, Mode, Server, World};
use frogspawn_core::{Error, Result};
use image::imageops::FilterType;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// The small square picture the game makes of a world, or a server sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub front: PathBuf,
    /// A plain colour of its own to stand on.
    pub tint: u32,
}

/// A world as it is where the player was, drawn: once for where there's room,
/// and once for a card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drawn {
    pub wide: PathBuf,
    pub card: PathBuf,
}

/// How large those are, in points. They're drawn twice as fine.
pub const WIDE: (usize, usize) = (1040, 316);
pub const CARD: (usize, usize) = (288, 162);
/// Another number has every world drawn anew: for when the drawing changes.
const DRAWING: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldWorld {
    pub drawn: Option<Drawn>,
    /// How it was drawn before it was last played, since Frogspawn opened.
    pub before: Option<Drawn>,
    pub world: World,
    /// What it has to say of whoever plays it.
    pub numbers: Box<Numbers>,
    pub backups: Vec<Backup>,
    pub view: Option<View>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldServer {
    pub server: Server,
    pub view: Option<View>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    pub player: Option<String>,
    /// Whether its version can open a world as it starts.
    pub opens: bool,
    pub worlds: Vec<HeldWorld>,
    pub servers: Vec<HeldServer>,
    /// Its mods, resource packs and shaders.
    pub mods: Vec<Added>,
    /// How many screenshots it has.
    pub shots: usize,
    /// How it was before the last change to those.
    pub before: Option<Before>,
}

/// By the installation's id.
pub type AllHolds = HashMap<String, Holds>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
}

pub enum Change {
    NewWorld(String, Mode),
    AddWorld(PathBuf),
    DeleteWorld(String),
    BackUp(String),
    GoBack(String, Backup),
    Transfer(Transfer, String, Installation),
    SaveAs(String, PathBuf),
    /// Another just like it, with this name and block.
    Copy(String, &'static str),
    /// To a file for a friend, with its worlds or without.
    Send(PathBuf, bool),
    AddServer(Server),
    RemoveServer(Server),
    AddFile(PathBuf),
    Turn(Sort, String, bool),
    /// Its packs in this order, the one on top first.
    Order(Vec<String>),
    RemoveMod(Sort, String),
    /// The last change to its mods stays: no more way back.
    Keep,
    /// The game has closed: what was played since then is backed up.
    Played(u64),
    Undo(Undo),
}

impl Change {
    /// What it's called while it's under way, where a large world could make
    /// it take long.
    pub fn called(&self) -> Option<&'static str> {
        match self {
            Change::Copy(..) => Some("Copying"),
            Change::SaveAs(..) | Change::Send(..) => Some("Saving"),
            Change::Transfer(Transfer::Move, ..) => Some("Moving"),
            Change::Transfer(Transfer::Copy, ..) => Some("Copying"),
            Change::BackUp(..) | Change::Played(_) => Some("Backing up"),
            Change::GoBack(..) => Some("Going back"),
            Change::AddWorld(..) | Change::AddFile(..) => Some("Adding"),
            _ => None,
        }
    }

    /// The same, where it's to be said. Backing up after playing goes by
    /// quietly, and a copy says so on its page.
    pub fn under_way(&self) -> Option<&'static str> {
        let quiet = matches!(self, Change::Copy(..) | Change::Played(_));
        self.called().filter(|_| !quiet)
    }
}

/// How to take back what was deleted.
#[derive(Clone, Debug)]
pub enum Undo {
    /// One that was signed out, and its place among them.
    Account(Box<Account>, usize),
    /// A skin or a cape, by its id, and who wore it.
    Look(Kind, String, Vec<u8>, Vec<Account>),
    Installation(Installation, PathBuf),
    World(Installation, String, PathBuf),
    /// What the list of servers had of it, and where.
    Servers(Installation, Vec<(usize, Value)>),
    Mods(Installation, Removed),
}

/// What there is to say about a change.
#[allow(clippy::large_enum_variant)] // One at a time, and rarely.
pub enum Done {
    Quietly,
    /// What was chosen for this installation, and shown already.
    Chosen(String),
    Say(String),
    Moved {
        original: String,
        installation: String,
        folder: String,
        words: String,
    },
    /// A file of a mod, a resource pack or a shader is in.
    Added(String),
    /// Another installation is there.
    Made(Installation),
    /// One that was deleted is there again.
    Back(Installation),
    Deleted(String, Undo),
}

/// Does `work` with nothing else changing the installations `ids`: two
/// changes to one would trip over each other.
pub fn alone<T>(ids: &[&str], work: impl FnOnce() -> T) -> T {
    static ALL: Mutex<BTreeMap<String, Arc<Mutex<()>>>> = Mutex::new(BTreeMap::new());
    // In one order, so that two that wait for each other can't be.
    let ids: BTreeSet<&str> = ids.iter().copied().collect();
    let locks: Vec<_> = {
        let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
        ids.iter()
            .map(|id| all.entry((*id).to_owned()).or_default().clone())
            .collect()
    };
    let _alone: Vec<_> = locks
        .iter()
        .map(|lock| lock.lock().unwrap_or_else(PoisonError::into_inner))
        .collect();
    work()
}

pub fn change(store: &Store, one: &Installation, change: Change, keep: usize) -> Result<Done> {
    let other = match &change {
        Change::Transfer(_, _, other)
        | Change::Undo(
            Undo::Installation(other, _)
            | Undo::World(other, ..)
            | Undo::Servers(other, _)
            | Undo::Mods(other, _),
        ) => other.id.clone(),
        _ => one.id.clone(),
    };
    let ids = [&*one.id, &*other];
    alone(&ids, || changed(store, one, change, keep))
}

fn changed(store: &Store, one: &Installation, change: Change, keep: usize) -> Result<Done> {
    match change {
        Change::NewWorld(name, mode) => {
            worlds::create(store, one, &name, mode, seed(&name))?;
        }
        Change::AddWorld(file) => {
            worlds::add_file(store, one, &file)?;
        }
        Change::DeleteWorld(world) => {
            let name = name_of(store, one, &world);
            let place = worlds::delete(store, one, &world)?;
            let undo = Undo::World(one.clone(), world, place);
            return Ok(Done::Deleted(format!("“{name}” deleted"), undo));
        }
        Change::BackUp(world) => {
            worlds::back_up(store, one, &world, "Made by you", keep)?;
        }
        Change::GoBack(world, backup) => {
            worlds::go_back(store, one, &world, &backup, keep)?;
        }
        Change::Transfer(Transfer::Copy, world, other) => {
            let name = name_of(store, one, &world);
            worlds::copy_to(store, one, &world, &other)?;
            return Ok(Done::Say(format!("“{name}” copied to “{}”", other.name)));
        }
        Change::Transfer(Transfer::Move, world, other) => {
            let name = name_of(store, one, &world);
            let folder = worlds::move_to(store, one, &world, &other, keep)?;
            let words = format!("“{name}” moved to “{}”", other.name);
            return Ok(Done::Moved {
                original: world,
                installation: other.id,
                folder,
                words,
            });
        }
        Change::SaveAs(world, file) => {
            worlds::save_as(store, one, &world, &file)?;
            return Ok(Done::Say("Saved".to_owned()));
        }
        Change::Copy(name, block) => {
            return installation::copy(store, one, &name, block).map(Done::Made);
        }
        Change::Send(file, worlds) => {
            packs::send(&Fetcher::default(), store, one, worlds, &file)?;
            return Ok(Done::Say("Saved".to_owned()));
        }
        Change::AddServer(server) => worlds::add_server(store, one, &server)?,
        Change::RemoveServer(server) => {
            let was = worlds::remove_server(store, one, &server.address)?;
            let undo = Undo::Servers(one.clone(), was);
            return Ok(Done::Deleted(format!("“{}” removed", server.name), undo));
        }
        Change::AddFile(file) => {
            let file = mods::add_file(store, one, &file)?;
            let name = mod_name(store, one, &file);
            return Ok(Done::Added(format!("{name} added")));
        }
        Change::Turn(sort, file, on) => {
            mods::turn(store, one, sort, &file, on)?;
            return Ok(Done::Chosen(one.id.clone()));
        }
        Change::Order(files) => {
            mods::reorder(store, one, &files)?;
            return Ok(Done::Chosen(one.id.clone()));
        }
        Change::RemoveMod(sort, file) => {
            let name = mod_name(store, one, &file);
            let removed = mods::remove(store, one, sort, &file)?;
            let undo = Undo::Mods(one.clone(), removed);
            return Ok(Done::Deleted(format!("{name} removed"), undo));
        }
        Change::Keep => mods::keep(store, one)?,
        Change::Played(since) => {
            let played = worlds::list(store, one)
                .into_iter()
                .filter(|world| !world.fresh && world.played >= since);
            // One that can't be doesn't keep the others from it.
            let backed_up = played.map(|world| {
                worlds::back_up(store, one, &world.folder, "After playing", keep).map(|_| ())
            });
            backed_up.fold(Ok(()), Result::and)?;
        }
        Change::Undo(Undo::Installation(one, place)) => {
            installation::undelete(store, &one, &place)?;
            return Ok(Done::Back(one));
        }
        Change::Undo(Undo::World(one, world, place)) => {
            worlds::undelete(store, &one, &world, &place)?;
        }
        // Those are the window's own.
        Change::Undo(Undo::Account(..) | Undo::Look(..)) => {}
        Change::Undo(Undo::Mods(one, removed)) => mods::put_back(store, &one, &removed)?,
        Change::Undo(Undo::Servers(one, was)) => worlds::put_servers(store, &one, was)?,
    }
    Ok(Done::Quietly)
}

fn mod_name(store: &Store, one: &Installation, file: &str) -> String {
    let all = mods::list(store, one);
    let named = all.into_iter().find(|added| added.file == file);
    named.map_or(file.to_owned(), |added| added.name)
}

fn name_of(store: &Store, one: &Installation, folder: &str) -> String {
    let all = worlds::list(store, one);
    let world = all.into_iter().find(|world| world.folder == folder);
    world.map_or_else(|| folder.to_owned(), |world| world.name)
}

/// Any number will do, as long as it's another each time.
fn seed(name: &str) -> i64 {
    let mut hasher = DefaultHasher::new();
    (name, std::time::SystemTime::now(), std::process::id()).hash(&mut hasher);
    hasher.finish().cast_signed()
}

/// What's in all of these, read at the same time.
pub fn saved_player(store: &Store) -> Option<String> {
    let bytes = std::fs::read(store.settings()).ok()?;
    let settings = serde_json::from_slice::<crate::settings::Settings>(&bytes).ok()?;
    settings.account().map(Account::save_id)
}

pub fn all(store: &Store, all: Vec<Installation>, player: Option<&str>) -> AllHolds {
    std::thread::scope(|scope| {
        let read = |one: Installation| {
            scope.spawn(move || (one.id.clone(), look_for(store, &one, player)))
        };
        let reading: Vec<_> = all.into_iter().map(read).collect();
        reading
            .into_iter()
            .filter_map(|one| one.join().ok())
            .collect()
    })
}

/// What `one` holds now.
pub fn look(store: &Store, one: &Installation) -> Holds {
    look_for(store, one, saved_player(store).as_deref())
}

fn look_for(store: &Store, one: &Installation, player: Option<&str>) -> Holds {
    let views = store.previews().join(&one.id).join("views");
    let view = |png: Vec<u8>| {
        view(&png, &views)
            .inspect_err(|error| log::warn!("A picture isn’t shown: {error}"))
            .ok()
    };
    let worlds = worlds::list(store, one).into_iter().map(|world| HeldWorld {
        drawn: worlds::home(store, one, &world.folder)
            .and_then(|home| draw(&one.game_folder(store), &home, &world, &views, player))
            .inspect_err(|error| log::warn!("A world isn’t drawn: {error}"))
            .unwrap_or_default(),
        before: None,
        numbers: Box::new(numbers::read_for(store, one, &world, player)),
        backups: worlds::backups(store, one, &world.folder),
        view: world
            .picture
            .as_ref()
            .and_then(|path| worlds::contents(path).ok())
            .and_then(view),
        world,
    });
    let worlds = worlds.collect();
    let servers = worlds::servers(store, one).into_iter();
    let servers = servers.map(|server| HeldServer {
        view: server.picture.clone().and_then(view),
        server,
    });
    Holds {
        player: player.map(str::to_owned),
        opens: one.horizon || opens_worlds(store, &one.version),
        worlds,
        servers: servers.collect(),
        mods: mods::list(store, one),
        shots: crate::screenshots::count(store, one),
        before: mods::before(store, one),
    }
}

/// Draws the world in `home`, once for each time it's played. One with no land
/// to show yet has a portal to it, unless the game made a picture of it.
fn draw(
    game: &Path,
    home: &Path,
    world: &World,
    folder: &Path,
    player: Option<&str>,
) -> Result<Option<Drawn>> {
    let mut hasher = DefaultHasher::new();
    world.folder.hash(&mut hasher);
    if let Some(id) = player {
        id.hash(&mut hasher);
    }
    let whose = format!("world-{:016x}-", hasher.finish());
    let new = if world.fresh { "-new" } else { "" };
    let name = format!("{whose}{}{new}-{DRAWING}", world.played);
    let drawn = Drawn {
        wide: folder.join(format!("{name}-wide.png")),
        card: folder.join(format!("{name}-card.png")),
    };
    if drawn.wide.exists() && drawn.card.exists() {
        return Ok(Some(drawn));
    }
    let ahead = jiff::Timestamp::from_second(i64::try_from(world.played).unwrap_or(0));
    let ahead = ahead.map_or(0, |then| {
        jiff::tz::TimeZone::system().to_offset(then).seconds()
    });
    let scene = near::read_for(game, home, ahead.into(), player)?;
    if scene.is_none() && world.picture.is_some() {
        return Ok(None);
    }
    // Those from when it was played before.
    for old in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if old.file_name().to_string_lossy().starts_with(&whose) {
            let _ = std::fs::remove_file(old.path());
        }
    }
    for ((wide, tall), path) in [(WIDE, &drawn.wide), (CARD, &drawn.card)] {
        let (wide, tall) = (wide * 2, tall * 2);
        let dots = match &scene {
            Some(scene) => art::paint(scene, wide, tall, 2.),
            None => unseen::paint(hasher.finish(), wide, tall, 2.),
        };
        let bad = || Error::Damaged(world.name.clone());
        let size = |length: usize| u32::try_from(length).map_err(|_| bad());
        let picture = image::RgbaImage::from_raw(size(wide)?, size(tall)?, dots).ok_or_else(bad)?;
        let mut png = std::io::Cursor::new(Vec::new());
        picture
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|error| Error::Damaged(error.to_string()))?;
        write(path, png.get_ref())?;
    }
    Ok(Some(drawn))
}

/// Keeps a small PNG to draw, once for each there is.
fn view(png: &[u8], folder: &Path) -> Result<View> {
    view_of(png, Some(image::ImageFormat::Png), folder)
}

/// The same of a picture of any kind, as Modrinth has them.
pub fn view_of(bytes: &[u8], format: Option<image::ImageFormat>, folder: &Path) -> Result<View> {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let name = format!("{:016x}", hasher.finish());
    let front = folder.join(format!("{name}.png"));
    let bad = |error: image::ImageError| Error::Damaged(error.to_string());
    if front.exists() {
        let tint = tint(&image::open(&front).map_err(bad)?.into_rgba8());
        return Ok(View { front, tint });
    }
    let bytes = std::io::Cursor::new(bytes);
    let mut reader = match format {
        Some(format) => image::ImageReader::with_format(bytes, format),
        None => image::ImageReader::new(bytes).with_guessed_format()?,
    };
    // They're small. One that says it's far more isn't read.
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    reader.limits(limits);
    let picture = reader.decode().map_err(bad)?;
    // Drawn from here on as a small PNG, whatever it came as.
    let mut png = std::io::Cursor::new(Vec::new());
    let small = match picture.width().max(picture.height()) {
        0..=128 => picture,
        _ => picture.resize(128, 128, FilterType::CatmullRom),
    };
    let small = small.into_rgba8();
    small
        .write_to(&mut png, image::ImageFormat::Png)
        .map_err(bad)?;
    write(&front, png.get_ref())?;
    let tint = tint(&small);
    Ok(View { front, tint })
}

/// What `picture` is mostly coloured, its greys counting for little, and dark
/// enough for white words.
fn tint(picture: &image::RgbaImage) -> u32 {
    // Like with like, as mixing them all makes mud.
    let mut kinds = [([0.; 3], 0.); 64];
    for dot in picture.pixels() {
        let [r, g, b, clear] = dot.0;
        let vivid = f32::from(r.max(g).max(b) - r.min(g).min(b)) / 255. + 0.02;
        let weight = vivid * f32::from(clear);
        let kind = [r, g, b].iter().fold(0, |at, part| at * 4 + part / 64);
        let (sum, all) = &mut kinds[usize::from(kind)];
        *all += weight;
        for (sum, part) in sum.iter_mut().zip([r, g, b]) {
            *sum += f32::from(part) * weight;
        }
    }
    let (sum, all) = kinds.into_iter().fold(
        ([0.; 3], 0.),
        |most, one| if one.1 > most.1 { one } else { most },
    );
    let mean = sum.map(|sum| sum / f32::max(all, 1.));
    let light = mean[0] * 0.3 + mean[1] * 0.59 + mean[2] * 0.11;
    let scale = f32::min(105. / light.max(1.), 1.);
    let [r, g, b] = mean.map(|part| (part * scale) as u8);
    u32::from_be_bytes([0, r, g, b])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mod that's added while a pack is on its way waits for it.
    #[test]
    fn two_changes_to_one_wait_for_each_other() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (at_once, most) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let work = || {
            let now = at_once.fetch_add(1, Ordering::SeqCst) + 1;
            most.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(5));
            at_once.fetch_sub(1, Ordering::SeqCst);
        };
        std::thread::scope(|scope| {
            for ids in [["waits", "waits"], ["waits", "other"], ["other", "waits"]] {
                scope.spawn(move || (0..5).for_each(|_| alone(&ids, work)));
            }
        });
        assert_eq!(most.into_inner(), 1);
    }

    #[test]
    fn rust_edition_can_open_a_world_before_the_first_download() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let mut one =
            installation::create(&store, "Rust", "hill", crate::horizon::VERSION).unwrap();
        one.horizon = true;
        change(
            &store,
            &one,
            Change::NewWorld("Lake".into(), Mode::Survival),
            5,
        )
        .unwrap();
        let held = look(&store, &one);
        assert!(held.opens);
        assert_eq!(held.worlds.len(), 1);
    }

    #[test]
    fn a_world_deleted_and_back_again() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "1.20.1").unwrap();
        let new = Change::NewWorld("Lake".into(), Mode::Creative);
        change(&store, &one, new, 5).unwrap();
        change(&store, &one, Change::BackUp("Lake".into()), 5).unwrap();
        let held = look(&store, &one);
        assert_eq!(held.worlds[0].backups.len(), 1);
        let gone = change(&store, &one, Change::DeleteWorld("Lake".into()), 5).unwrap();
        let Done::Deleted(words, undo) = gone else {
            panic!("no way back");
        };
        assert_eq!(words, "“Lake” deleted");
        assert!(look(&store, &one).worlds.is_empty());
        change(&store, &one, Change::Undo(undo), 5).unwrap();
        assert_eq!(look(&store, &one), held);
        // One never played isn't backed up after playing.
        let done = change(&store, &one, Change::Played(0), 5).unwrap();
        assert!(matches!(done, Done::Quietly));
    }

    /// A world that hasn't been opened has a portal to it, and a damaged one says
    /// so.
    #[test]
    fn a_world_not_opened_yet_has_a_portal() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = installation::create(&store, "One", "hill", "26.4.1").unwrap();
        change(
            &store,
            &one,
            Change::NewWorld("Home".into(), Mode::Survival),
            5,
        )
        .unwrap();
        let world = look(&store, &one).worlds.remove(0);
        let drawn = world.drawn.clone().unwrap();
        assert!(drawn.card.exists() && drawn.wide.exists());
        // Another once it's played, whatever the clock says.
        let played = World {
            fresh: false,
            ..world.world.clone()
        };
        let home = worlds::home(&store, &one, &world.world.folder).unwrap();
        let after = draw(folder.path(), &home, &played, folder.path(), None).unwrap();
        assert_ne!(after.unwrap().card.file_name(), drawn.card.file_name());
        std::fs::write(home.join("level.dat"), b"no").unwrap();
        assert!(draw(folder.path(), &home, &world.world, folder.path(), None).is_err());
    }

    #[test]
    fn pictures_of_a_world() {
        let folder = tempfile::tempdir().unwrap();
        let icon = image::RgbImage::from_pixel(64, 64, image::Rgb([30, 120, 60]));
        let mut png = std::io::Cursor::new(Vec::new());
        icon.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let made = view(png.get_ref(), folder.path()).unwrap();
        assert_eq!(made.tint, 0x1e783c);
        assert_eq!(view(png.get_ref(), folder.path()).unwrap(), made);
        assert!(view(b"not a picture", folder.path()).is_err());
    }
}
