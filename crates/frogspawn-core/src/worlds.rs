//! The worlds in an installation, their backups, and its list of servers.
//!
//! The game can write anything in its own folder, links to elsewhere
//! included, so nothing here follows one. Backups are kept outside that
//! folder, where the game can't reach them.

pub mod owner;

use crate::installation::{Installation, now};
use crate::loader::{chosen, open, part};
use crate::nbt::{self, Value};
use crate::store::{ADDING, GOING_BACK, OLD, Store, inside, move_if_there, save_to, write};
use crate::{Error, Result, numbers};
use base64::Engine;
use base64::prelude::BASE64_STANDARD as BASE64;
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use std::fs::File;
use std::io::{Cursor, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError, mpsc};
use zip::write::SimpleFileOptions;

/// More than any world's description or list of servers takes.
const DESCRIPTION: u64 = 64 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Survival,
    Creative,
    Adventure,
    Spectator,
    Hardcore,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct World {
    /// Its folder's name, which the game knows it by.
    pub folder: String,
    pub name: String,
    pub mode: Mode,
    /// Seconds since 1970.
    pub played: u64,
    /// Made here, and not opened since.
    pub fresh: bool,
    /// The version it was last played in.
    pub version: Option<String>,
    /// The game's own picture of it.
    pub picture: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Backup {
    pub path: PathBuf,
    /// Seconds since 1970.
    pub made: u64,
    pub why: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub address: String,
    /// The picture it sent, as a PNG file.
    pub picture: Option<Vec<u8>>,
}

/// A folder that's really there, and not a link to another.
fn folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|about| about.is_dir())
}

/// A file's contents, unless it's a link or far too large.
pub fn contents(path: &Path) -> Result<Vec<u8>> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    crate::guard::read(folder, path, DESCRIPTION)
}

fn saves(store: &Store, one: &Installation) -> PathBuf {
    one.game_folder(store).join("saves")
}

pub fn home(store: &Store, one: &Installation, world: &str) -> Result<PathBuf> {
    let saves = saves(store, one);
    let home = saves.join(inside(world)?);
    match folder(&saves) && folder(&home) {
        true => Ok(home),
        false => Err(Error::Damaged(world.to_owned())),
    }
}

/// The worlds, the last played first.
pub fn list(store: &Store, one: &Installation) -> Vec<World> {
    let saves = saves(store, one);
    let entries = folder(&saves).then(|| std::fs::read_dir(&saves).ok());
    let mut all: Vec<World> = entries
        .flatten()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| folder(&entry.path()))
        .filter_map(|entry| describe(&entry.path(), entry.file_name().into_string().ok()?))
        .collect();
    all.sort_by(|a, b| {
        b.played
            .cmp(&a.played)
            .then_with(|| a.folder.cmp(&b.folder))
    });
    all
}

fn describe(home: &Path, folder: String) -> Option<World> {
    if folder.starts_with('.') {
        return None;
    }
    let level = description(home).ok()?;
    let data = level.get("Data")?;
    let on = |value: Option<&Value>| value.and_then(Value::number) == Some(1);
    let hard = on(data.get("hardcore"))
        || on(data
            .get("difficulty_settings")
            .and_then(|all| all.get("hardcore")));
    let mode = match data.get("GameType").and_then(Value::number) {
        _ if hard => Mode::Hardcore,
        Some(1) => Mode::Creative,
        Some(2) => Mode::Adventure,
        Some(3) => Mode::Spectator,
        _ => Mode::Survival,
    };
    let name = data.get("LevelName").and_then(Value::text);
    let played = data.get("LastPlayed").and_then(Value::number).unwrap_or(0);
    let picture = home.join("icon.png");
    let has = std::fs::symlink_metadata(&picture).is_ok_and(|about| about.is_file());
    Some(World {
        name: match name {
            Some(name) if !name.trim().is_empty() => name.to_owned(),
            _ => folder.clone(),
        },
        folder,
        mode,
        played: u64::try_from(played / 1000).unwrap_or(0),
        fresh: data.get(FRESH).is_some(),
        version: data
            .get("Version")
            .and_then(|version| version.get("Name")?.text())
            .map(str::to_owned),
        picture: has.then_some(picture),
    })
}

/// Calls every world of a copied installation a copy, to tell them from those
/// they were copied from. One that can't be read keeps its name.
pub(crate) fn call_copies(store: &Store, one: &Installation) -> Result<()> {
    for world in list(store, one) {
        let home = home(store, one, &world.folder)?;
        let mut level = description(&home)?;
        let Some(mut data) = level.get("Data").cloned() else {
            continue;
        };
        data.set("LevelName", text(&format!("{} copy", world.name)));
        level.set("Data", data);
        describe_as(&home.join("level.dat"), &level)?;
    }
    Ok(())
}

fn describe_as(path: &Path, value: &Value) -> Result<()> {
    let mut packed = GzEncoder::new(Vec::new(), Compression::default());
    packed.write_all(&nbt::write(value))?;
    write(path, &packed.finish()?)
}

fn description(home: &Path) -> Result<Value> {
    let packed = contents(&home.join("level.dat"))?;
    let mut bytes = Vec::new();
    GzDecoder::new(&*packed)
        .take(DESCRIPTION)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Damaged("level.dat".to_owned()))?;
    nbt::read(&bytes)
}

/// Marks a world made here, till the game writes its description itself.
const FRESH: &str = "FrogspawnNew";

/// Makes a world for the game to fill when it's first opened. It's described
/// as 1.20 would have: every version since brings that up to its own form.
/// Its folder's name.
pub fn create(
    store: &Store,
    one: &Installation,
    name: &str,
    mode: Mode,
    seed: i64,
) -> Result<String> {
    let saves = saves(store, one);
    std::fs::create_dir_all(&saves)?;
    if !folder(&saves) {
        return Err(Error::Damaged("saves".to_owned()));
    }
    let plain: String = name
        .chars()
        .map(|letter| match letter {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            letter if letter.is_control() => '_',
            letter => letter,
        })
        .take(60)
        .collect();
    let base = match plain.trim_matches(['.', ' ']) {
        "" => "World",
        plain => plain,
    };
    let mut count = 1;
    let folder = loop {
        let folder = match count {
            1 => base.to_owned(),
            _ => format!("{base} ({count})"),
        };
        match std::fs::create_dir(saves.join(&folder)) {
            Ok(()) => break folder,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => count += 1,
            Err(error) => return Err(error.into()),
        }
    };
    let home = saves.join(&folder);
    let put = |path: PathBuf, value: Value| describe_as(&path, &value);
    let form = form(store, &one.version);
    if let Some(number) = form {
        let settings = map(vec![
            ("data", lands("generate_structures", seed)),
            ("DataVersion", Value::Int(number)),
        ]);
        put(home.join("data/minecraft/world_gen_settings.dat"), settings)?;
    }
    let named = one.version.as_str();
    let level = map(vec![("Data", described(name, mode, seed, form, named))]);
    put(home.join("level.dat"), level)?;
    Ok(folder)
}

/// The last version of the game's data before 26.1 moved a world's files
/// around.
const MOVED_AFTER: i32 = 4671;

/// The number of `version`'s own form of a world, from 26.1 on: it asks
/// before it takes on one in the old form. Those before do so by themselves.
fn form(store: &Store, version: &str) -> Option<i32> {
    #[derive(serde::Deserialize)]
    struct Says {
        world_version: i32,
    }
    inside(version).ok()?;
    let mut jar = open(&store.version(version).join("client.jar")).ok()?;
    let says: Says = serde_json::from_slice(&part(&mut jar, "version.json").ok()?).ok()?;
    (says.world_version > MOVED_AFTER).then_some(says.world_version)
}

fn map(all: Vec<(&str, Value)>) -> Value {
    let all = all.into_iter();
    Value::Map(all.map(|(name, it)| (name.to_owned(), it)).collect())
}

fn text(words: &str) -> Value {
    Value::Text(words.to_owned())
}

/// What a world's land is made from. `structures` is what the game calls
/// having villages and so on.
fn lands(structures: &str, seed: i64) -> Value {
    let generator = |settings: &str, source: Value| {
        map(vec![
            ("type", text("minecraft:noise")),
            ("settings", text(settings)),
            ("biome_source", source),
        ])
    };
    let preset = |id: &str| {
        map(vec![
            ("type", text("minecraft:multi_noise")),
            ("preset", text(id)),
        ])
    };
    let (over, nether, end) = (
        "minecraft:overworld",
        "minecraft:the_nether",
        "minecraft:the_end",
    );
    let all = [
        (over, generator(over, preset(over))),
        (
            nether,
            generator("minecraft:nether", preset("minecraft:nether")),
        ),
        (
            end,
            generator("minecraft:end", map(vec![("type", text(end))])),
        ),
    ];
    let dimensions =
        all.map(|(id, generator)| (id, map(vec![("type", text(id)), ("generator", generator)])));
    map(vec![
        ("seed", Value::Long(seed)),
        (structures, Value::Byte(1)),
        ("bonus_chest", Value::Byte(0)),
        ("dimensions", map(dimensions.into())),
    ])
}

/// What a new world says of itself: in the form with the number `form`, or in
/// 1.20's.
fn described(name: &str, mode: Mode, seed: i64, form: Option<i32>, version: &str) -> Value {
    let hard = mode == Mode::Hardcore;
    let difficulty = match form {
        Some(_) => vec![(
            "difficulty_settings",
            map(vec![
                ("difficulty", text(if hard { "hard" } else { "normal" })),
                ("hardcore", Value::Byte(i8::from(hard))),
                ("locked", Value::Byte(0)),
            ]),
        )],
        None => vec![
            ("hardcore", Value::Byte(i8::from(hard))),
            ("Difficulty", Value::Byte(if hard { 3 } else { 2 })),
            ("DifficultyLocked", Value::Byte(0)),
            ("DayTime", Value::Long(0)),
            ("WorldGenSettings", lands("generate_features", seed)),
        ],
    };
    let (number, version) = match form {
        Some(number) => (number, version),
        None => (3463, "1.20"),
    };
    let game = match mode {
        Mode::Survival | Mode::Hardcore => 0,
        Mode::Creative => 1,
        Mode::Adventure => 2,
        Mode::Spectator => 3,
    };
    let played = i64::try_from(now()).unwrap_or(0) * 1000;
    let mut all = vec![
        (FRESH, Value::Byte(1)),
        ("LevelName", text(name)),
        ("version", Value::Int(19133)),
        ("DataVersion", Value::Int(number)),
        (
            "Version",
            map(vec![
                ("Id", Value::Int(number)),
                ("Name", text(version)),
                ("Series", text("main")),
                ("Snapshot", Value::Byte(0)),
            ]),
        ),
        ("GameType", Value::Int(game)),
        (
            "allowCommands",
            Value::Byte(i8::from(mode == Mode::Creative)),
        ),
        ("initialized", Value::Byte(0)),
        ("LastPlayed", Value::Long(played)),
        ("Time", Value::Long(0)),
        (
            "DataPacks",
            map(vec![
                ("Enabled", Value::List(vec![text("vanilla")])),
                ("Disabled", Value::List(Vec::new())),
            ]),
        ),
    ];
    all.extend(difficulty);
    map(all)
}

/// How the life in a world in the trash ended.
const DEATH: &str = "death.json";

/// Puts a world and its backups in the trash. Where it's kept there.
pub fn delete(store: &Store, one: &Installation, world: &str) -> Result<PathBuf> {
    let from = home(store, one, world)?;
    let place = store.trash_place()?;
    let backups = kept(store, one, world)?;
    std::fs::rename(&from, place.join("world"))?;
    if let Err(error) = move_if_there(&backups, &place.join("backups")) {
        // Not in the trash without a way out of it.
        std::fs::rename(place.join("world"), from)?;
        return Err(error);
    }
    if let Some(death) = numbers::forget_death(store, one, world) {
        let text = serde_json::to_vec(&death).map_err(std::io::Error::other);
        let kept = text.map_err(Error::from);
        if let Err(error) = kept.and_then(|text| write(&place.join(DEATH), &text)) {
            log::warn!("How a deleted world ended isn’t noted down: {error}");
        }
    }
    Ok(place)
}

/// Takes a world out of the trash again.
pub fn undelete(store: &Store, one: &Installation, world: &str, place: &Path) -> Result<()> {
    let saves = saves(store, one);
    let to = saves.join(inside(world)?);
    if !folder(&saves) || std::fs::symlink_metadata(&to).is_ok() {
        return Err(Error::Here);
    }
    std::fs::rename(place.join("world"), to)?;
    move_if_there(&place.join("backups"), &kept(store, one, world)?)?;
    let death = std::fs::read(place.join(DEATH)).ok();
    if let Some(death) = death.and_then(|text| serde_json::from_slice(&text).ok()) {
        numbers::remember_death(store, one, world, death);
    }
    Ok(())
}

// ---- backups

fn kept(store: &Store, one: &Installation, world: &str) -> Result<PathBuf> {
    Ok(store.backups().join(inside(&one.id)?).join(inside(world)?))
}

/// A world's backups, the newest first.
pub fn backups(store: &Store, one: &Installation, world: &str) -> Vec<Backup> {
    let files = kept(store, one, world).and_then(|folder| Ok(std::fs::read_dir(folder)?));
    let mut all: Vec<Backup> = files
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|file| {
            let path = file.path();
            let name = path.file_name()?.to_str()?.strip_suffix(".zip")?;
            let (made, why) = name.split_once(' ')?;
            Some(Backup {
                made: made.parse().ok()?,
                why: why.to_owned(),
                size: file.metadata().ok()?.len(),
                path,
            })
        })
        .collect();
    all.sort_by_key(|backup| std::cmp::Reverse(backup.made));
    all
}

/// Backs a world up, saying why, and keeps the newest `keep`.
pub fn back_up(
    store: &Store,
    one: &Installation,
    world: &str,
    why: &str,
    keep: usize,
) -> Result<Backup> {
    let from = home(store, one, world)?;
    let to = kept(store, one, world)?;
    std::fs::create_dir_all(&to)?;
    let newest = backups(store, one, world).first().map_or(0, |one| one.made);
    let made = now().max(newest + 1);
    let mut file = tempfile::NamedTempFile::new_in(&to)?;
    pack(&one.game_folder(store), &from, world, file.as_file_mut())?;
    file.as_file().sync_all()?;
    let path = to.join(format!("{made} {why}.zip"));
    file.persist(&path).map_err(|error| error.error)?;
    prune(store, one, world, keep)?;
    Ok(Backup {
        size: std::fs::metadata(&path)?.len(),
        path,
        made,
        why: why.to_owned(),
    })
}

/// Deletes all but a world's newest `keep` backups.
pub fn prune(store: &Store, one: &Installation, world: &str, keep: usize) -> Result<()> {
    for old in backups(store, one, world).iter().skip(keep.max(1)) {
        std::fs::remove_file(&old.path)?;
    }
    Ok(())
}

/// Puts a world back as a backup has it, backing it up first as it is.
pub fn go_back(
    store: &Store,
    one: &Installation,
    world: &str,
    backup: &Backup,
    keep: usize,
) -> Result<()> {
    let to = home(store, one, world)?;
    let fresh = tempfile::Builder::new()
        .prefix(GOING_BACK)
        .tempdir_in(saves(store, one))?;
    unpack(&backup.path, fresh.path())?;
    // The one gone back to may be too many, but only once it's in place.
    back_up(store, one, world, "Before going back", usize::MAX)?;
    change_places(fresh, &to)?;
    // Alive again, it can end in another way.
    let now = list(store, one).into_iter().find(|now| now.folder == world);
    if now.is_some_and(|now| numbers::read(store, one, &now).death.is_none()) {
        numbers::forget_death(store, one, world);
    }
    prune(store, one, world, keep)
}

/// Puts the world in `fresh` at `to`, and what's there in its place.
fn change_places(fresh: tempfile::TempDir, to: &Path) -> Result<()> {
    let world = fresh.path().join("world");
    // In one step, so that there's always a world there.
    if renameat_with(CWD, &world, CWD, to, RenameFlags::EXCHANGE).is_ok() {
        return Ok(());
    }
    // Not every disk can.
    let old = fresh.path().join(OLD);
    std::fs::rename(to, &old)?;
    if let Err(error) = std::fs::rename(world, to) {
        if std::fs::rename(&old, to).is_err() {
            // It isn't deleted with the rest.
            let _ = fresh.keep();
        }
        return Err(error.into());
    }
    Ok(())
}

/// Saves a world as a file another launcher or player can use.
pub fn save_as(store: &Store, one: &Installation, world: &str, to: &Path) -> Result<()> {
    let from = home(store, one, world)?;
    save_to(to, |file| pack(&one.game_folder(store), &from, world, file))
}

/// Adds the world in a file, which can come from anywhere. Its folder's name.
pub fn add_file(store: &Store, one: &Installation, file: &Path) -> Result<String> {
    let saves = saves(store, one);
    std::fs::create_dir_all(&saves)?;
    if !folder(&saves) {
        return Err(Error::Damaged("saves".to_owned()));
    }
    let fresh = tempfile::Builder::new().prefix(ADDING).tempdir_in(&saves)?;
    unpack(file, fresh.path())?;
    let from = fresh.path().join("world");
    description(&from)?;
    let name = file.file_stem().and_then(|name| name.to_str());
    let base = name
        .map(|name| name.trim_matches(['.', ' ']))
        .filter(|name| inside(name).is_ok())
        .unwrap_or("World");
    let free = (1..)
        .map(|count| match count {
            1 => base.to_owned(),
            _ => format!("{base} ({count})"),
        })
        .find(|name| std::fs::symlink_metadata(saves.join(name)).is_err())
        .unwrap_or_else(|| base.to_owned());
    std::fs::rename(from, saves.join(&free))?;
    Ok(free)
}

/// Reserve a distinct name even when only the backups of a world remain.
fn destination(
    store: &Store,
    one: &Installation,
    world: &str,
    other: &Installation,
) -> Result<(PathBuf, String)> {
    if one.id == other.id {
        return Err(Error::Damaged("Choose another installation".into()));
    }
    // It may have been deleted since it was chosen.
    crate::installation::read(store, &other.id)?;
    let to = saves(store, other);
    std::fs::create_dir_all(&to)?;
    if !folder(&to) {
        return Err(Error::Damaged("saves".to_owned()));
    }
    let taken = |name: &str| {
        std::fs::symlink_metadata(to.join(name)).is_ok()
            || kept(store, other, name).is_ok_and(|kept| kept.exists())
    };
    let free = (1..)
        .map(|count| match count {
            1 => world.to_owned(),
            _ => format!("{world} ({count})"),
        })
        .find(|name| !taken(name))
        .unwrap_or_else(|| world.to_owned());
    Ok((to, free))
}

/// Publish only a complete copy. The original and its backup history stay put.
pub fn copy_to(
    store: &Store,
    one: &Installation,
    world: &str,
    other: &Installation,
) -> Result<String> {
    let from = home(store, one, world)?;
    let (to, free) = destination(store, one, world, other)?;
    let staging = tempfile::tempdir_in(&to)?;
    crate::installation::copy_folder(&from, staging.path())?;
    description(staging.path())?;
    std::fs::rename(staging.path(), to.join(&free))?;
    Ok(free)
}

/// Moves a world and its backups to another installation, backing it up
/// first. Its folder's name there.
pub fn move_to(
    store: &Store,
    one: &Installation,
    world: &str,
    other: &Installation,
    keep: usize,
) -> Result<String> {
    let from = home(store, one, world)?;
    let (to, free) = destination(store, one, world, other)?;
    back_up(store, one, world, "Before moving", keep)?;
    let (old, backups) = (kept(store, one, world)?, kept(store, other, &free)?);
    std::fs::rename(&from, to.join(&free))?;
    if let Err(error) = move_if_there(&old, &backups) {
        // Both or neither.
        std::fs::rename(to.join(&free), from)?;
        return Err(error);
    }
    if let Some(death) = numbers::forget_death(store, one, world) {
        numbers::remember_death(store, other, &free, death);
    }
    Ok(free)
}

pub(crate) fn packing(error: zip::result::ZipError) -> Error {
    match error {
        zip::result::ZipError::Io(error) => error.into(),
        other => Error::Damaged(other.to_string()),
    }
}

/// Everything in `from`, under the name `top`. Links are left out, and the
/// lock the game holds while it plays.
fn pack(game: &Path, from: &Path, top: &str, to: &mut File) -> Result<()> {
    let mut zip = zip::ZipWriter::new(to);
    put(&mut zip, game, from, top)?;
    zip.finish().map_err(packing)?.flush()?;
    Ok(())
}

/// `path` as a zip can have it: what isn't UTF-8 is kept all the same, under
/// a name of its own.
fn in_letters(path: &Path) -> String {
    use std::fmt::Write;
    use std::os::unix::ffi::OsStrExt;
    let mut name = String::new();
    for part in path.as_os_str().as_bytes().utf8_chunks() {
        name.push_str(part.valid());
        for byte in part.invalid() {
            let _ = write!(name, "%{byte:02X}");
        }
    }
    name
}

/// How many files are packed side by side.
const AT_ONCE: usize = 4;
/// Files this large are, as a world's regions: smaller ones aren't worth
/// handing over, and larger ones take too much memory.
const PACKED_ASIDE: std::ops::Range<u64> = 64 << 10..64 << 20;

/// Puts a folder in `zip`, as [`pack`] does.
pub(crate) fn put(
    zip: &mut zip::ZipWriter<&mut File>,
    game: &Path,
    from: &Path,
    top: &str,
) -> Result<()> {
    // Most of a world is packed already.
    let options = SimpleFileOptions::default()
        .compression_level(Some(1))
        .large_file(true);
    zip.add_directory(format!("{top}/"), options)
        .map_err(packing)?;
    let aside = |name: String, file: File, size: u64| -> Result<_> {
        let mut own = zip::ZipWriter::new(Cursor::new(Vec::new()));
        own.start_file(name, options).map_err(packing)?;
        std::io::copy(&mut file.take(size), &mut own)?;
        own.finish_into_readable().map_err(packing)
    };
    let stopped = || Err(std::io::Error::other("Packing stopped").into());
    let (give, files) = mpsc::channel::<(String, File, u64)>();
    let (hand, packed) = mpsc::channel();
    let files = Mutex::new(files);
    std::thread::scope(|threads| {
        for _ in 0..AT_ONCE {
            let (files, hand) = (&files, hand.clone());
            threads.spawn(move || {
                loop {
                    let next = files.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((name, file, size)) = next else {
                        return;
                    };
                    // Told even if it fails badly: it's waited for.
                    let work = AssertUnwindSafe(|| aside(name, file, size));
                    let done = catch_unwind(work).unwrap_or_else(|_| stopped());
                    if hand.send(done).is_err() {
                        return;
                    }
                }
            });
        }
        drop(hand);
        // Theirs, so that they end when this does, whatever comes of it.
        let give = give;
        let next = || packed.recv().unwrap_or_else(|_| stopped());
        let mut away = 0;
        crate::guard::walk(game, from, &mut |path, file| {
            let name = format!("{top}/{}", in_letters(path));
            let Some(mut file) = file else {
                return zip.add_directory(name + "/", options).map_err(packing);
            };
            if path.ends_with("session.lock") {
                return Ok(());
            }
            let size = file.metadata()?.len();
            if !PACKED_ASIDE.contains(&size) {
                zip.start_file(name, options).map_err(packing)?;
                std::io::copy(&mut file, zip)?;
                return Ok(());
            }
            // No more in memory than there are at work on them.
            if away == AT_ONCE {
                zip.merge_archive(next()?).map_err(packing)?;
                away -= 1;
            }
            away += 1;
            give.send((name, file, size))
                .map_err(|_| std::io::Error::other("Packing stopped").into())
        })?;
        for _ in 0..away {
            zip.merge_archive(next()?).map_err(packing)?;
        }
        Ok(())
    })
}

/// Whether what's in `zip` fits where `to` is, with some room to spare.
pub(crate) fn fits<R: Read + std::io::Seek>(zip: &mut zip::ZipArchive<R>, to: &Path) -> Result<()> {
    let mut whole: u128 = 256 << 20;
    for at in 0..zip.len() {
        whole += u128::from(zip.by_index_raw(at).map_err(packing)?.size());
    }
    let free = rustix::fs::statvfs(to).map_err(std::io::Error::from)?;
    let free = u128::from(free.f_bavail) * u128::from(free.f_frsize);
    match whole > free {
        true => Err(Error::Full),
        false => Ok(()),
    }
}

/// Unpacks the world in `file` as `to/world`: the folder in it that holds a
/// `level.dat`, wherever that is. Nothing lands outside, and links stay out.
fn unpack(file: &Path, to: &Path) -> Result<()> {
    let mut zip = chosen(file, Error::NotAWorld)?;
    let top = zip
        .file_names()
        .flatten()
        .filter_map(|name| Some(name.strip_suffix("level.dat")?.to_owned()))
        .filter(|top| top.is_empty() || top.ends_with('/'))
        .min_by_key(|top| top.len())
        .ok_or(Error::NotAWorld)?;
    fits(&mut zip, to)?;
    let world = to.join("world");
    std::fs::create_dir(&world)?;
    for at in 0..zip.len() {
        let mut file = zip.by_index(at).map_err(packing)?;
        let name = file.name().map_err(packing)?;
        let Some(name) = name.strip_prefix(&*top).map(str::to_owned) else {
            continue;
        };
        if name.is_empty() || file.is_symlink() {
            continue;
        }
        let path = world.join(inside(name.trim_end_matches('/'))?);
        if file.is_dir() {
            std::fs::create_dir_all(path)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        // One that says it's smaller than it is stops there.
        let size = file.size();
        let copied = std::io::copy(&mut (&mut file).take(size + 1), &mut File::create(path)?)?;
        if copied != size {
            return Err(Error::Damaged(name));
        }
    }
    // All of it's on the disk before it takes the place of anything.
    #[cfg(target_os = "linux")]
    {
        rustix::fs::syncfs(File::open(to)?).map_err(std::io::Error::from)?;
    }
    #[cfg(target_os = "ios")]
    File::open(to)?.sync_all()?;
    Ok(())
}

// ---- servers

fn servers_file(store: &Store, one: &Installation) -> PathBuf {
    one.game_folder(store).join("servers.dat")
}

fn server_list(store: &Store, one: &Installation) -> Result<Value> {
    let path = servers_file(store, one);
    if std::fs::symlink_metadata(&path).is_err() {
        return Ok(Value::Map(Vec::new()));
    }
    nbt::read(&contents(&path)?)
}

/// The servers in the game's own list, in its order.
pub fn servers(store: &Store, one: &Installation) -> Vec<Server> {
    let list = server_list(store, one)
        .inspect_err(|error| log::warn!("The servers of {} can’t be read: {error}", one.id));
    let Ok(Some(Value::List(all))) = list.map(|list| list.get("servers").cloned()) else {
        return Vec::new();
    };
    let shown = |one: &&Value| one.get("hidden").and_then(Value::number) != Some(1);
    all.iter()
        .filter(shown)
        .filter_map(|one| {
            Some(Server {
                name: one.get("name")?.text()?.to_owned(),
                address: one.get("ip")?.text()?.to_owned(),
                picture: one
                    .get("icon")
                    .and_then(|icon| BASE64.decode(icon.text()?).ok()),
            })
        })
        .collect()
}

/// Adds one to the end of the game's list, which keeps all else it says.
pub fn add_server(store: &Store, one: &Installation, server: &Server) -> Result<()> {
    change_servers(store, one, |all| {
        all.push(Value::Map(vec![
            ("name".to_owned(), Value::Text(server.name.clone())),
            ("ip".to_owned(), Value::Text(server.address.clone())),
        ]));
    })
}

/// Takes one out of it. What the list had of it and where, to put back.
pub fn remove_server(
    store: &Store,
    one: &Installation,
    address: &str,
) -> Result<Vec<(usize, Value)>> {
    let mut gone = Vec::new();
    change_servers(store, one, |all| {
        let (out, stay) = std::mem::take(all)
            .into_iter()
            .enumerate()
            .partition(|(_, one)| at(one) == Some(address));
        gone = out;
        let stay: Vec<(usize, Value)> = stay;
        *all = stay.into_iter().map(|(_, one)| one).collect();
    })?;
    Ok(gone)
}

fn at(server: &Value) -> Option<&str> {
    server.get("ip").and_then(Value::text)
}

/// Puts back what was taken out, among those there are now.
pub fn put_servers(store: &Store, one: &Installation, gone: Vec<(usize, Value)>) -> Result<()> {
    change_servers(store, one, |all| {
        // Added again since: that one stays.
        let there = |all: &[Value], gone: &Value| all.iter().any(|one| at(one) == at(gone));
        let gone: Vec<_> = gone
            .into_iter()
            .filter(|(_, gone)| !there(all, gone))
            .collect();
        for (place, one) in gone {
            all.insert(place.min(all.len()), one);
        }
    })
}

fn change_servers(
    store: &Store,
    one: &Installation,
    change: impl FnOnce(&mut Vec<Value>),
) -> Result<()> {
    let mut list = server_list(store, one)?;
    let mut all = match list.get("servers") {
        Some(Value::List(all)) => all.clone(),
        _ => Vec::new(),
    };
    change(&mut all);
    list.set("servers", Value::List(all));
    write(&servers_file(store, one), &nbt::write(&list))
}

/// Whether `address` could be a server's: a name or number, and a port.
pub fn is_address(address: &str) -> bool {
    let host = match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => match port.parse::<u16>() {
            Ok(1..) => host,
            _ => return false,
        },
        _ => address,
    };
    let numbers = host.strip_prefix('[').unwrap_or(host);
    let numbers = numbers.split(']').next().unwrap_or(numbers);
    if numbers.contains(':') {
        return numbers.parse::<std::net::Ipv6Addr>().is_ok();
    }
    let plain = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && part
                .chars()
                .all(|letter| letter.is_alphanumeric() || "-_".contains(letter))
    };
    host.len() <= 253 && host.split('.').all(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::installation::create as install;
    use std::os::unix::fs::symlink;

    fn some() -> (tempfile::TempDir, Store, Installation) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = install(&store, "One", "hill", "26.4.1").unwrap();
        (folder, store, one)
    }

    #[test]
    fn what_no_world_is_in_says_so() {
        let (folder, store, one) = some();
        let file = folder.path().join("cat.zip");
        for bytes in [&b"\x89PNG and more"[..], b"", b"P"] {
            std::fs::write(&file, bytes).unwrap();
            let wrong = add_file(&store, &one, &file);
            assert!(matches!(wrong, Err(Error::NotAWorld)), "{wrong:?}");
            let wrong = crate::mods::add_file(&store, &one, &file);
            assert!(matches!(wrong, Err(Error::NotAMod)), "{wrong:?}");
        }
        // One that's packed, and was cut short, is damaged.
        std::fs::write(&file, b"PK\x03\x04").unwrap();
        let wrong = add_file(&store, &one, &file);
        assert!(matches!(wrong, Err(Error::Damaged(_))), "{wrong:?}");
    }

    #[test]
    fn a_server_comes_back_among_those_there_are() {
        let (_folder, store, one) = some();
        let server = |name: &str| Server {
            name: name.into(),
            address: format!("{name}.example"),
            picture: None,
        };
        for name in ["a", "b", "c"] {
            add_server(&store, &one, &server(name)).unwrap();
        }
        let gone = remove_server(&store, &one, "b.example").unwrap();
        add_server(&store, &one, &server("d")).unwrap();
        put_servers(&store, &one, gone.clone()).unwrap();
        // Once is enough.
        put_servers(&store, &one, gone).unwrap();
        let names: Vec<_> = servers(&store, &one)
            .into_iter()
            .map(|one| one.name)
            .collect();
        assert_eq!(names, ["a", "b", "c", "d"]);
    }

    /// What can't be done leaves all as it was.
    #[test]
    fn nothing_is_lost_where_a_step_fails() {
        let (folder, store, one) = some();
        let home = world(&store, &one, "Home", 5);
        back_up(&store, &one, "Home", "By hand", 5).unwrap();
        // A file that says it's huge: it can't be packed.
        let hollow = File::create(home.join("hollow")).unwrap();
        hollow.set_len(1 << 42).unwrap();
        let last = folder.path().join("last.zip");
        std::fs::write(&last, "last month's").unwrap();
        assert!(save_as(&store, &one, "Home", &last).is_err());
        assert_eq!(std::fs::read(&last).unwrap(), b"last month's");
        std::fs::remove_file(home.join("hollow")).unwrap();
        // Names of another time are packed too, each as its own.
        for odd in [&b"a\xff"[..], b"a\xfe"] {
            use std::os::unix::ffi::OsStrExt;
            std::fs::write(home.join(std::ffi::OsStr::from_bytes(odd)), "odd").unwrap();
        }
        save_as(&store, &one, "Home", &last).unwrap();
        assert!(std::fs::metadata(&last).unwrap().len() > 100);
        // The other's gone by now.
        let gone = install(&store, "Gone", "hill", "26.4.1").unwrap();
        crate::installation::delete(&store, &gone).unwrap();
        assert!(move_to(&store, &one, "Home", &gone, 5).is_err());
        assert!(home.exists() && !gone.folder(&store).exists());
        // Its backups can't go to the other: neither does the world.
        let other = install(&store, "Two", "hill", "26.4.1").unwrap();
        std::fs::write(store.backups().join(&other.id), "").unwrap();
        assert!(move_to(&store, &one, "Home", &other, 5).is_err());
        assert_eq!(list(&store, &one).len(), 1);
        assert!(list(&store, &other).is_empty());
        assert!(!backups(&store, &one, "Home").is_empty());
    }

    /// Large files are packed side by side, and come back as they were.
    #[test]
    fn a_large_world_is_packed_whole() {
        let (folder, store, one) = some();
        let home = world(&store, &one, "Big", 5);
        let region = |at: u32| -> Vec<u8> {
            let bytes =
                (0..(70 << 10) + at * 1000).map(|byte| (byte.wrapping_mul(at + 7) >> 5) as u8);
            bytes.collect()
        };
        for at in 0..30 {
            std::fs::write(home.join(format!("region/r.{at}.0.mca")), region(at)).unwrap();
        }
        let made = back_up(&store, &one, "Big", "Made by you", 5).unwrap();
        let to = folder.path().join("back");
        std::fs::create_dir(&to).unwrap();
        unpack(&made.path, &to).unwrap();
        for at in 0..30 {
            let back = std::fs::read(to.join(format!("world/region/r.{at}.0.mca"))).unwrap();
            assert!(back == region(at), "{at}");
        }
        assert!(to.join("world/level.dat").exists());
    }

    fn world(store: &Store, one: &Installation, folder: &str, played: i64) -> PathBuf {
        let home = saves(store, one).join(folder);
        std::fs::create_dir_all(home.join("region")).unwrap();
        let data = Value::Map(vec![
            ("LevelName".into(), Value::Text(format!("{folder}!"))),
            ("LastPlayed".into(), Value::Long(played * 1000)),
            ("GameType".into(), Value::Int(1)),
            (
                "Version".into(),
                Value::Map(vec![("Name".into(), Value::Text("26.4.1".into()))]),
            ),
        ]);
        let mut file = GzEncoder::new(
            File::create(home.join("level.dat")).unwrap(),
            Compression::fast(),
        );
        let level = Value::Map(vec![("Data".into(), data)]);
        file.write_all(&nbt::write(&level)).unwrap();
        file.finish().unwrap();
        std::fs::write(home.join("region/r.0.0.mca"), "first").unwrap();
        home
    }

    fn chunk(store: &Store, one: &Installation, folder: &str) -> String {
        let path = saves(store, one).join(folder).join("region/r.0.0.mca");
        std::fs::read_to_string(path).unwrap()
    }

    #[test]
    fn listed_as_the_game_describes_them() {
        let (_folder, store, one) = some();
        assert_eq!(list(&store, &one), []);
        world(&store, &one, "Old", 100);
        let home = world(&store, &one, "New", 200);
        symlink(&home, saves(&store, &one).join("Link")).unwrap();
        std::fs::create_dir(saves(&store, &one).join("Not a world")).unwrap();
        let all = list(&store, &one);
        let folders: Vec<_> = all.iter().map(|world| world.folder.as_str()).collect();
        assert_eq!(folders, ["New", "Old"]);
        assert_eq!(
            (all[0].name.as_str(), all[0].mode),
            ("New!", Mode::Creative)
        );
        assert_eq!(all[0].played, 200);
        assert_eq!(all[0].version.as_deref(), Some("26.4.1"));
    }

    #[test]
    fn made_for_the_game_to_fill() {
        let (_folder, store, one) = some();
        let make = |name, mode| create(&store, &one, name, mode, 7).unwrap();
        assert_eq!(
            make("Lake: north/south?", Mode::Hardcore),
            "Lake_ north_south_"
        );
        assert_eq!(make("..", Mode::Creative), "World");
        assert_eq!(make("World", Mode::Survival), "World (2)");
        let all = list(&store, &one);
        let lake = all
            .iter()
            .find(|one| one.folder.starts_with("Lake"))
            .unwrap();
        assert_eq!(lake.name, "Lake: north/south?");
        assert!(lake.fresh && lake.mode == Mode::Hardcore && lake.played > 0);
    }

    #[test]
    fn goes_back_and_keeps_a_way_forward() {
        let (folder, store, one) = some();
        let home = world(&store, &one, "Lake", 100);
        std::fs::write(folder.path().join("secret"), "secret").unwrap();
        symlink(folder.path().join("secret"), home.join("region/link")).unwrap();
        let first = back_up(&store, &one, "Lake", "Made by you", 5).unwrap();
        std::fs::write(home.join("region/r.0.0.mca"), "second").unwrap();
        std::fs::write(home.join("region/new"), "new").unwrap();

        go_back(&store, &one, "Lake", &first, 5).unwrap();
        assert_eq!(chunk(&store, &one, "Lake"), "first");
        assert!(!home.join("region/new").exists());
        assert!(!home.join("region/link").exists());
        let all = backups(&store, &one, "Lake");
        assert_eq!(all[0].why, "Before going back");
        go_back(&store, &one, "Lake", &all[0], 5).unwrap();
        assert_eq!(chunk(&store, &one, "Lake"), "second");
        // Nothing is left lying about.
        assert_eq!(std::fs::read_dir(saves(&store, &one)).unwrap().count(), 1);
    }

    #[test]
    fn keeps_so_many_even_going_back_to_the_oldest() {
        let (_folder, store, one) = some();
        world(&store, &one, "Lake", 100);
        for _ in 0..4 {
            back_up(&store, &one, "Lake", "After playing", 3).unwrap();
        }
        let all = backups(&store, &one, "Lake");
        assert_eq!(all.len(), 3);
        go_back(&store, &one, "Lake", &all[2], 3).unwrap();
        assert_eq!(backups(&store, &one, "Lake").len(), 3);
        assert_eq!(chunk(&store, &one, "Lake"), "first");
    }

    #[test]
    fn copies_are_independent_and_leave_backups_and_locks_behind() {
        let (_folder, store, one) = some();
        let mut two = install(&store, "Rust", "lake", "26.4.1").unwrap();
        two.horizon = true;
        crate::installation::save(&store, &two).unwrap();
        let source = world(&store, &one, "Lake", 100);
        world(&store, &two, "Lake", 50);
        back_up(&store, &one, "Lake", "Original", 5).unwrap();
        std::fs::write(source.join("session.lock"), "lock").unwrap();
        assert!(copy_to(&store, &one, "Lake", &one).is_err());
        let name = copy_to(&store, &one, "Lake", &two).unwrap();
        assert_eq!(name, "Lake (2)");
        let copied = home(&store, &two, &name).unwrap();
        assert!(!copied.join("session.lock").exists());
        assert_eq!(backups(&store, &one, "Lake").len(), 1);
        assert!(backups(&store, &two, &name).is_empty());
        assert_eq!(chunk(&store, &two, &name), "first");
        std::fs::write(copied.join("region/r.0.0.mca"), "second").unwrap();
        assert_eq!(chunk(&store, &one, "Lake"), "first");
        assert_eq!(chunk(&store, &two, "Lake"), "first");
        std::fs::remove_file(source.join("level.dat")).unwrap();
        assert!(copy_to(&store, &one, "Lake", &two).is_err());
        assert_eq!(std::fs::read_dir(saves(&store, &two)).unwrap().count(), 2);
    }

    #[test]
    fn moves_and_travels_as_a_file() {
        let (folder, store, one) = some();
        let two = install(&store, "Two", "lake", "26.4.1").unwrap();
        world(&store, &one, "Lake", 100);
        world(&store, &two, "Lake", 50);
        assert_eq!(move_to(&store, &one, "Lake", &two, 5).unwrap(), "Lake (2)");
        assert_eq!(list(&store, &one), []);
        assert_eq!(backups(&store, &two, "Lake (2)").len(), 1);

        let file = folder.path().join("My lake.zip");
        save_as(&store, &two, "Lake (2)", &file).unwrap();
        assert_eq!(add_file(&store, &one, &file).unwrap(), "My lake");
        assert_eq!(add_file(&store, &one, &file).unwrap(), "My lake (2)");
        assert_eq!(chunk(&store, &one, "My lake"), "first");
        let place = delete(&store, &two, "Lake (2)").unwrap();
        assert_eq!(list(&store, &two).len(), 1);
        assert!(backups(&store, &two, "Lake (2)").is_empty());
        undelete(&store, &two, "Lake (2)", &place).unwrap();
        assert_eq!(list(&store, &two).len(), 2);
        assert_eq!(backups(&store, &two, "Lake (2)").len(), 1);
    }

    #[test]
    fn a_file_cant_reach_out() {
        let (folder, store, one) = some();
        let file = folder.path().join("bad.zip");
        let mut zip = zip::ZipWriter::new(File::create(&file).unwrap());
        zip.start_file("w/level.dat", SimpleFileOptions::default())
            .unwrap();
        zip.start_file("w/../../../../out", SimpleFileOptions::default())
            .unwrap();
        zip.finish().unwrap();
        assert!(add_file(&store, &one, &file).is_err());
        assert_eq!(std::fs::read_dir(saves(&store, &one)).unwrap().count(), 0);
        for bad in ["..", "../Two", "", "/etc"] {
            assert!(back_up(&store, &one, bad, "x", 5).is_err(), "{bad}");
        }
    }

    #[test]
    fn servers_keep_what_the_game_said_of_them() {
        let (_folder, store, one) = some();
        assert_eq!(servers(&store, &one), []);
        let entry = |name: &str, hidden| {
            Value::Map(vec![
                ("name".into(), Value::Text(name.into())),
                ("ip".into(), Value::Text(format!("{name}.example"))),
                ("icon".into(), Value::Text("abc".into())),
                ("hidden".into(), Value::Byte(hidden)),
            ])
        };
        let list = Value::List(vec![entry("moss", 0), entry("typed", 1)]);
        let list = Value::Map(vec![("servers".into(), list)]);
        write(&servers_file(&store, &one), &nbt::write(&list)).unwrap();
        let fern = Server {
            name: "Fern".into(),
            address: "fern.example:25566".into(),
            picture: None,
        };
        add_server(&store, &one, &fern).unwrap();
        let names = |all: Vec<Server>| all.into_iter().map(|one| one.name).collect::<Vec<_>>();
        assert_eq!(names(servers(&store, &one)), ["moss", "Fern"]);
        remove_server(&store, &one, &fern.address).unwrap();
        assert_eq!(server_list(&store, &one).unwrap(), list);
    }

    #[test]
    fn addresses() {
        for good in [
            "play.example.net",
            "localhost:25565",
            "10.0.0.2",
            "[::1]:25565",
            "::1",
        ] {
            assert!(is_address(good), "{good}");
        }
        for bad in [
            "",
            "a b",
            "a..b",
            "--help",
            "a:0",
            "a:99999",
            "http://a.b/",
            "a:b:c",
        ] {
            assert!(!is_address(bad), "{bad}");
        }
    }
}
