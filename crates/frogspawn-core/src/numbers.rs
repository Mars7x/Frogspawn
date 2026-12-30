//! What a world has to say of whoever plays it: how long they have, how far
//! they went, and how a hardcore life ended.
//!
//! The game keeps its own count of all that since 1.7.2, in a form that
//! changed twice. All it writes can be anything, so what makes no sense counts
//! as nothing.

use crate::Result;
use crate::installation::Installation;
use crate::known;
use crate::loader::{open, part};
use crate::nbt::{self, Value};
use crate::store::{Store, write};
use crate::worlds::{self, Mode, World, contents};
use flate2::read::GzDecoder;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

/// The game's steps in a second, and in one of its days.
const STEPS: u64 = 20;
const DAY: u64 = 24_000;
/// More than any player's file takes.
const PLAYER: u64 = 64 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Numbers {
    /// Seconds played.
    pub time: u64,
    /// The world's own days gone by.
    pub days: u64,
    pub level: u64,
    /// In half hearts, till they're dead.
    pub health: Option<u32>,
    /// Centimetres gone, and of those the ones flown.
    pub travelled: u64,
    pub flown: u64,
    pub mobs: u64,
    pub mined: u64,
    /// Deaths a totem of undying kept away.
    pub avoided: u64,
    /// Those made, and how many there are: none before 1.12.
    pub advancements: Option<(usize, usize)>,
    pub placed: u64,
    /// The block placed most, and how often.
    pub most: Option<(String, u64)>,
    /// How many different ones were.
    pub kinds: usize,
    /// How a hardcore life ended.
    pub death: Option<Death>,
}

/// What somebody died of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Death {
    /// The game's own name for it, such as `attack.lava`. None if nobody was
    /// there to see it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<String>,
    /// The kind of mob that did it, such as `zombie`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// The blocks there were before 1.13, by the names they had as items: more
/// than one could go by the same. Its jars only name how each looks.
const OLD: &str = "stone grass dirt cobblestone planks sapling bedrock sand gravel gold_ore iron_ore coal_ore \
    log log2 leaves leaves2 sponge glass lapis_ore lapis_block dispenser sandstone noteblock bed \
    golden_rail detector_rail sticky_piston web tallgrass deadbush piston wool yellow_flower \
    red_flower brown_mushroom red_mushroom gold_block iron_block stone_slab brick_block tnt \
    bookshelf mossy_cobblestone obsidian torch mob_spawner oak_stairs chest diamond_ore \
    diamond_block crafting_table farmland furnace wooden_door spruce_door birch_door jungle_door \
    acacia_door dark_oak_door ladder rail stone_stairs lever stone_pressure_plate iron_door \
    wooden_pressure_plate redstone_ore redstone_torch stone_button snow_layer ice snow cactus \
    clay reeds jukebox fence spruce_fence birch_fence jungle_fence dark_oak_fence acacia_fence \
    pumpkin netherrack soul_sand glowstone lit_pumpkin cake trapdoor monster_egg stonebrick \
    brown_mushroom_block red_mushroom_block iron_bars glass_pane melon_block vine fence_gate \
    spruce_fence_gate birch_fence_gate jungle_fence_gate dark_oak_fence_gate acacia_fence_gate \
    brick_stairs stone_brick_stairs mycelium waterlily nether_brick nether_brick_fence \
    nether_brick_stairs nether_wart enchanting_table brewing_stand cauldron end_portal_frame \
    end_stone dragon_egg redstone_lamp wooden_slab sandstone_stairs emerald_ore ender_chest \
    tripwire_hook emerald_block spruce_stairs birch_stairs jungle_stairs command_block beacon \
    cobblestone_wall flower_pot wooden_button skull anvil trapped_chest \
    light_weighted_pressure_plate heavy_weighted_pressure_plate daylight_detector redstone_block \
    quartz_ore hopper quartz_block quartz_stairs activator_rail dropper stained_hardened_clay \
    barrier iron_trapdoor hay_block carpet hardened_clay coal_block packed_ice acacia_stairs \
    dark_oak_stairs slime double_plant stained_glass stained_glass_pane prismarine sea_lantern \
    red_sandstone red_sandstone_stairs stone_slab2 end_rod chorus_plant chorus_flower \
    purpur_block purpur_pillar purpur_stairs purpur_slab end_bricks grass_path \
    repeating_command_block chain_command_block magma nether_wart_block red_nether_brick \
    bone_block structure_void observer concrete concrete_powder structure_block sign banner \
    repeater comparator";

/// Whether `name` was a block's before 1.13.
fn was_block(name: &str) -> bool {
    let ends = ["_shulker_box", "_glazed_terracotta"];
    ends.iter().any(|end| name.ends_with(end)) || OLD.split_whitespace().any(|old| old == name)
}

/// What a block from before 1.13 has been called since, where it's just one.
fn renamed(name: &str) -> &str {
    match name {
        "grass" => "grass_block",
        "brick_block" => "bricks",
        "hardened_clay" => "terracotta",
        "noteblock" => "note_block",
        "web" => "cobweb",
        "waterlily" => "lily_pad",
        "lit_pumpkin" => "jack_o_lantern",
        "slime" => "slime_block",
        "magma" => "magma_block",
        "golden_rail" => "powered_rail",
        "nether_brick" => "nether_bricks",
        "melon_block" => "melon",
        name => name,
    }
}

/// What a version has, from its jar.
#[derive(Default, Serialize, Deserialize)]
struct Known {
    blocks: HashSet<String>,
    advancements: HashSet<String>,
}

/// Those read already: a jar's list takes a moment, and never changes.
static KNOWN: LazyLock<Mutex<HashMap<PathBuf, Arc<Known>>>> = LazyLock::new(Mutex::default);

fn known(store: &Store, version: &str) -> Arc<Known> {
    let path = store.version(version).join("client.jar");
    let mut all = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = all.get(&path) {
        return known.clone();
    }
    let Ok(known) = known::from(store, &path, ("version", 1), || names_in(&path)) else {
        return Arc::default();
    };
    let known = Arc::new(known);
    all.insert(path, known.clone());
    known
}

fn names_in(path: &Path) -> Result<Known> {
    let jar = open(path)?;
    let mut known = Known::default();
    for name in jar.file_names().flatten() {
        let Some(name) = name.strip_suffix(".json") else {
            continue;
        };
        if let Some(block) = name.strip_prefix("assets/minecraft/blockstates/") {
            known.blocks.insert(block.to_owned());
        }
        // They've moved, and lost an "s".
        let ways = ["data", "assets"].iter().flat_map(|top| {
            let of = |last: &str| format!("{top}/minecraft/{last}/");
            [of("advancement"), of("advancements")]
        });
        for way in ways {
            if let Some(advancement) = name.strip_prefix(&way)
                && !advancement.starts_with("recipes/")
            {
                known.advancements.insert(advancement.to_owned());
            }
        }
    }
    Ok(known)
}

/// A name without whose it is. None for one that's a mod's.
fn bare(name: &str) -> Option<&str> {
    match name.split_once([':', '.']) {
        Some(("minecraft", name)) => Some(name),
        Some(_) => None,
        None => Some(name),
    }
}

/// `CaveSpider` as it's been called since: `cave_spider`.
fn since(name: &str) -> String {
    match name {
        "PigZombie" => return "zombified_piglin".to_owned(),
        "LavaSlime" => return "magma_cube".to_owned(),
        "WitherBoss" => return "wither".to_owned(),
        "VillagerGolem" => return "iron_golem".to_owned(),
        _ => {}
    }
    let mut words = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !words.is_empty() {
            words.push('_');
        }
        words.extend(letter.to_lowercase());
    }
    words
}

/// The game's count of everything, in whichever form.
#[derive(Default)]
struct Counts {
    /// By what's counted: `play_time`, `used`.
    all: HashMap<String, HashMap<String, u64>>,
    /// Whether it's from before 1.13.
    old: bool,
}

impl Counts {
    fn read(text: &[u8]) -> Counts {
        let mut counts = Counts::default();
        let Ok(Json::Object(all)) = serde_json::from_slice(text) else {
            return counts;
        };
        if let Some(Json::Object(stats)) = all.get("stats") {
            for (kind, of) in stats {
                let kind = bare(kind).unwrap_or(kind);
                for (name, count) in of.as_object().into_iter().flatten() {
                    // A mod's keep whose they are.
                    let name = bare(name).unwrap_or(name);
                    counts.add(kind, name, count);
                }
            }
            return counts;
        }
        // Before 1.13: `stat.mineBlock.minecraft.stone`.
        counts.old = true;
        for (name, count) in &all {
            let Some(name) = name.strip_prefix("stat.") else {
                continue;
            };
            let (kind, of) = name.split_once('.').unwrap_or((name, ""));
            let (kind, of) = match kind {
                "mineBlock" => ("mined", bare(of).unwrap_or(of).to_owned()),
                "useItem" => ("used", bare(of).unwrap_or(of).to_owned()),
                "entityKilledBy" => ("killed_by", since(of)),
                "playOneMinute" => ("custom", "play_time".to_owned()),
                _ if of.is_empty() => ("custom", since(kind)),
                _ => continue,
            };
            counts.add(kind, &of, count);
        }
        counts
    }

    fn add(&mut self, kind: &str, name: &str, count: &Json) {
        let count = count.as_u64().unwrap_or(0);
        let of = self.all.entry(kind.to_owned()).or_default();
        let so_far = of.entry(name.to_owned()).or_default();
        *so_far = so_far.saturating_add(count);
    }

    fn of(&self, kind: &str, name: &str) -> u64 {
        let count = self.all.get(kind).and_then(|of| of.get(name));
        count.copied().unwrap_or(0)
    }

    fn custom(&self, name: &str) -> u64 {
        self.of("custom", name)
    }

    fn each(&self, kind: &str) -> impl Iterator<Item = (&str, u64)> {
        let all = self.all.get(kind).into_iter().flatten();
        all.map(|(name, count)| (name.as_str(), *count))
    }

    /// Seconds played.
    fn time(&self) -> u64 {
        // It was called a minute till 1.17, and never was one.
        let steps = self.custom("play_time");
        steps.max(self.custom("play_one_minute")) / STEPS
    }

    fn travelled(&self) -> u64 {
        let custom = self.each("custom");
        // Falling isn't going anywhere.
        let ways = custom.filter(|(name, _)| name.ends_with("_one_cm") && *name != "fall_one_cm");
        ways.fold(0, |all, (_, count)| all.saturating_add(count))
    }
}

/// The files a world keeps of a player, wherever this version has them.
struct Files {
    data: Option<PathBuf>,
    counts: Option<PathBuf>,
    advancements: Option<PathBuf>,
}

/// Only maintenance without an active profile may use the most recent player.
fn files(home: &Path, selected: Option<&str>) -> Files {
    let real = |path: &Path| std::fs::symlink_metadata(path).is_ok_and(|about| about.is_dir());
    let within = |names: [&str; 2]| {
        let now = home.join("players").join(names[0]);
        let place = match real(&home.join("players")) && real(&now) {
            true => now,
            false => home.join(names[1]),
        };
        real(&place).then_some(place)
    };
    let newest = |folder: &Option<PathBuf>, end: &str| {
        let entries = std::fs::read_dir(folder.as_ref()?).ok()?.flatten();
        let named = entries.filter(|entry| entry.file_name().to_string_lossy().ends_with(end));
        let dated = named.filter_map(|entry| {
            let about = entry.metadata().ok().filter(|about| about.is_file())?;
            Some((about.modified().ok()?, entry.path()))
        });
        dated.max().map(|(_, path)| path)
    };
    let data = within(["data", "playerdata"]);
    let counts = within(["stats", "stats"]);
    let advancements = within(["advancements", "advancements"]);
    if let Some(id) = selected {
        let named = |folder: Option<PathBuf>, suffix: &str| {
            if id.is_empty() || !id.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-') {
                return None;
            }
            let path = folder?.join(format!("{id}.{suffix}"));
            std::fs::symlink_metadata(&path)
                .ok()?
                .is_file()
                .then_some(path)
        };
        return Files {
            data: named(data, "dat"),
            counts: named(counts, "json"),
            advancements: named(advancements, "json"),
        };
    }
    let data = newest(&data, ".dat");
    let who = data.as_ref().and_then(|path| path.file_stem());
    let same = |folder: Option<PathBuf>| {
        let theirs = folder.as_ref().zip(who).map(|(folder, who)| {
            let mut name = who.to_owned();
            name.push(".json");
            folder.join(name)
        });
        let there = theirs.filter(|path| path.exists());
        there.or_else(|| newest(&folder, ".json"))
    };
    Files {
        counts: same(counts),
        advancements: same(advancements),
        data,
    }
}

fn unpacked(path: &Path) -> Option<Value> {
    let packed = contents(path).ok()?;
    let mut bytes = Vec::new();
    GzDecoder::new(&*packed)
        .take(PLAYER)
        .read_to_end(&mut bytes)
        .ok()?;
    nbt::read(&bytes).ok()
}

fn whole(value: Option<&Value>) -> u64 {
    let number = value.and_then(Value::number).unwrap_or(0);
    u64::try_from(number).unwrap_or(0)
}

/// What `world`, in `one`, has to say.
pub fn read(store: &Store, one: &Installation, world: &World) -> Numbers {
    read_for(store, one, world, None)
}

/// Read only this player's progress, even if another account played more recently.
pub fn read_for(
    store: &Store,
    one: &Installation,
    world: &World,
    selected: Option<&str>,
) -> Numbers {
    let Ok(home) = worlds::home(store, one, &world.folder) else {
        return Numbers::default();
    };
    let known = known(store, &one.version);
    let died = deaths(store, one).remove(&world.folder);
    for_player(&home, world.mode, &known, died, selected)
}

#[cfg(test)]
fn of(home: &Path, mode: Mode, known: &Known, died: Option<Death>) -> Numbers {
    for_player(home, mode, known, died, None)
}

fn for_player(
    home: &Path,
    mode: Mode,
    known: &Known,
    died: Option<Death>,
    selected: Option<&str>,
) -> Numbers {
    let files = files(home, selected);
    let level = unpacked(&home.join("level.dat"));
    let level = level.as_ref().and_then(|level| level.get("Data"));
    let own = files.data.as_deref().and_then(unpacked);
    // One world's only player was once a part of the world.
    let player = own.as_ref().or_else(|| {
        if selected.is_none() {
            level?.get("Player")
        } else {
            None
        }
    });
    let counts = files.counts.as_deref().and_then(|path| contents(path).ok());
    let counts = counts.map(|text| Counts::read(&text));
    let counted = counts.is_some();
    let counts = counts.unwrap_or_default();

    let clocks = home.join("data/minecraft/world_clocks.dat");
    let clocks = unpacked(&clocks);
    let clock = clocks.as_ref().and_then(|clocks| {
        let over = clocks.get("data")?.get("minecraft:overworld")?;
        over.get("total_ticks")
    });
    let clock = clock.or_else(|| level?.get("DayTime"));
    let steps = whole(level.and_then(|level| level.get("Time")));

    let health = player.and_then(|player| match player.get("Health")? {
        Value::Float(health) => Some(health.clamp(0., 1024.).ceil() as u32),
        other => u32::try_from(other.number()?).ok(),
    });
    let dead = mode == Mode::Hardcore && (counts.custom("deaths") > 0 || health == Some(0));

    // Most of what's used is no block.
    let blocks = counts.each("used").filter(|(name, count)| {
        let block = match counts.old {
            true => was_block(name),
            false => known.blocks.contains(*name),
        };
        // Wheat is a block as it grows, but it's used on cows.
        *count > 0 && block && *name != "wheat"
    });
    let blocks: Vec<(&str, u64)> = blocks.collect();
    // The same one each time, where two are used as often.
    let most = blocks
        .iter()
        .max_by(|(a, many), (b, more)| many.cmp(more).then(b.cmp(a)));

    let done = files
        .advancements
        .as_deref()
        .and_then(|path| contents(path).ok());
    let done: Option<Json> = done.and_then(|text| serde_json::from_slice(&text).ok());
    let done = done
        .as_ref()
        .and_then(Json::as_object)
        .into_iter()
        .flatten();
    let done = done.filter(|(name, how)| {
        let theirs = bare(name).is_some_and(|name| known.advancements.contains(name));
        theirs && how["done"].as_bool() == Some(true)
    });
    let all = known.advancements.len();

    Numbers {
        time: match counted {
            true => counts.time(),
            false if selected.is_none() => steps / STEPS,
            false => 0,
        },
        days: whole(clock) / DAY,
        level: whole(player.and_then(|player| player.get("XpLevel"))),
        health: health.filter(|_| !dead),
        travelled: counts.travelled(),
        flown: counts
            .custom("fly_one_cm")
            .saturating_add(counts.custom("aviate_one_cm")),
        mobs: counts.custom("mob_kills"),
        mined: counts
            .each("mined")
            .fold(0, |all, (_, count)| all.saturating_add(count)),
        avoided: counts.of("used", "totem_of_undying"),
        advancements: (all > 0).then(|| (done.count(), all)),
        placed: blocks
            .iter()
            .fold(0, |all, (_, count)| all.saturating_add(*count)),
        most: most.map(|(name, count)| {
            let name = if counts.old { renamed(name) } else { name };
            (name.to_owned(), *count)
        }),
        kinds: blocks.len(),
        death: dead.then(|| {
            // The game counts who did it, and that needs no words.
            let by = counts.each("killed_by").filter(|(_, count)| *count > 0);
            let by = by.max_by_key(|(_, count)| *count);
            let died = died.unwrap_or_default();
            Death {
                by: by.map(|(name, _)| name.to_owned()).or(died.by),
                cause: died.cause,
            }
        }),
    }
}

fn deaths_file(store: &Store, one: &Installation) -> PathBuf {
    one.folder(store).join("deaths.json")
}

/// How the hardcore lives in `one` ended, by world.
fn deaths(store: &Store, one: &Installation) -> BTreeMap<String, Death> {
    let text = std::fs::read(deaths_file(store, one)).unwrap_or_default();
    serde_json::from_slice(&text).unwrap_or_default()
}

fn put_deaths(
    store: &Store,
    one: &Installation,
    all: &BTreeMap<String, Death>,
) -> crate::Result<()> {
    let text = serde_json::to_vec_pretty(all).map_err(std::io::Error::other)?;
    write(&deaths_file(store, one), &text)
}

/// Forgets how the life in `world` ended: another can come by that name.
/// How it did, for [`remember_death`].
pub(crate) fn forget_death(store: &Store, one: &Installation, world: &str) -> Option<Death> {
    let mut all = deaths(store, one);
    let death = all.remove(world)?;
    let put = put_deaths(store, one, &all);
    put.inspect_err(|error| log::warn!("A death isn\u{2019}t forgotten: {error}"))
        .ok()?;
    Some(death)
}

pub(crate) fn remember_death(store: &Store, one: &Installation, world: &str, death: Death) {
    let mut all = deaths(store, one);
    all.insert(world.to_owned(), death);
    if let Err(error) = put_deaths(store, one, &all) {
        log::warn!("A death isn\u{2019}t remembered: {error}");
    }
}

/// The most of a log that's read, from its end.
const LOG: u64 = 4 << 20;

/// Remembers how `player` died in the hardcore worlds played since `began`:
/// the game says so once, and keeps no note of it. `words` are the game's, in
/// the language it was played in.
pub fn keep_deaths(
    store: &Store,
    one: &Installation,
    player: &str,
    words: Option<&Path>,
    began: u64,
) -> crate::Result<()> {
    let played = worlds::list(store, one).into_iter().filter(|world| {
        let hard = world.mode == Mode::Hardcore;
        hard && !world.fresh && world.played >= began
    });
    let mut all = deaths(store, one);
    let new: Vec<String> = played
        .filter(|world| !all.contains_key(&world.folder))
        .filter(|world| read(store, one, world).death.is_some())
        .map(|world| world.folder)
        .collect();
    if new.is_empty() {
        return Ok(());
    }
    let mut sayings = Vec::new();
    if let Ok(mut jar) = open(&store.version(&one.version).join("client.jar")) {
        for name in ["en_us.json", "en_us.lang", "en_US.lang"] {
            let text = part(&mut jar, &format!("assets/minecraft/lang/{name}"));
            sayings.extend(text.map(|text| said(&text)).unwrap_or_default());
        }
    }
    let text = words.and_then(|path| contents(path).ok());
    sayings.extend(text.map(|text| said(&text)).unwrap_or_default());
    let log = crate::crash::end_of(&one.folder(store).join("log.txt"), LOG).unwrap_or_default();
    let Some(cause) = last_death(&log, player, &sayings) else {
        return Ok(());
    };
    for world in new {
        let death = Death {
            cause: Some(cause.clone()),
            by: None,
        };
        all.insert(world, death);
    }
    put_deaths(store, one, &all)
}

/// The language `one` is played in, as the game has it.
pub fn language(store: &Store, one: &Installation) -> Option<String> {
    let options = contents(&one.game_folder(store).join("options.txt")).ok()?;
    let options = String::from_utf8_lossy(&options).into_owned();
    let code = options
        .lines()
        .find_map(|line| line.strip_prefix("lang:"))?;
    let plain = code
        .chars()
        .all(|letter| letter.is_ascii_alphanumeric() || letter == '_');
    (plain && !code.is_empty()).then(|| code.to_owned())
}

/// What the game says of deaths: what it calls each, and its words.
fn said(text: &[u8]) -> Vec<(String, String)> {
    let death = |name: &str| Some(name.strip_prefix("death.")?.to_owned());
    if let Ok(Json::Object(all)) = serde_json::from_slice(text) {
        let all = all.iter();
        return all
            .filter_map(|(name, words)| Some((death(name)?, words.as_str()?.to_owned())))
            .collect();
    }
    let text = String::from_utf8_lossy(text);
    let lines = text.lines().filter_map(|line| line.split_once('='));
    lines
        .filter_map(|(name, words)| Some((death(name)?, words.trim_end().to_owned())))
        .collect()
}

/// What `player` last died of, as far as `log` says.
fn last_death(log: &str, player: &str, sayings: &[(String, String)]) -> Option<String> {
    let lines = log.lines().rev().filter(|line| line.contains(player));
    lines
        .filter_map(|line| {
            // Told apart from what somebody typed, which comes after a name.
            let start = [": ", "CDATA[", "[CHAT] "].iter();
            let start = start.filter_map(|end| Some(line.rfind(end)? + end.len()));
            let start = start.max().unwrap_or(0);
            let line = line[start..].split("]]>").next()?.trim();
            // The most words that fit say the most.
            let fits = sayings
                .iter()
                .filter(|(_, words)| fits(line, words, player));
            fits.max_by_key(|(_, words)| words.len())
        })
        .map(|(name, _)| name.strip_suffix(".item").unwrap_or(name).to_owned())
        .next()
}

/// Whether `line` is `words` said of `player`, whoever else is in it.
fn fits(line: &str, words: &str, player: &str) -> bool {
    if !words.contains("%1$s") {
        return false;
    }
    let words = words.replace("%1$s", player).replace("%3$s", "%2$s");
    let mut parts = words.split("%2$s");
    let Some(mut rest) = parts.next().and_then(|first| line.strip_prefix(first)) else {
        return false;
    };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.len() > part.len() && rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) if !part.is_empty() => rest = &rest[at + part.len()..],
            _ => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Write;

    fn map(all: &[(&str, Value)]) -> Value {
        Value::Map(
            all.iter()
                .map(|(name, it)| ((*name).to_owned(), it.clone()))
                .collect(),
        )
    }

    fn pack(path: &Path, value: &Value) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut packed = GzEncoder::new(Vec::new(), Compression::fast());
        packed.write_all(&nbt::write(value)).unwrap();
        std::fs::write(path, packed.finish().unwrap()).unwrap();
    }

    fn put(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn some() -> Known {
        let set = |all: &[&str]| all.iter().map(|one| (*one).to_owned()).collect();
        Known {
            blocks: set(&["stone", "dirt"]),
            advancements: set(&["story/root", "story/mine_stone", "end/root"]),
        }
    }

    #[test]
    fn switching_players_changes_progress_without_changing_the_world() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        for (data, stats) in [("playerdata", "stats"), ("players/data", "players/stats")] {
            for (id, level) in [("aa", 12), ("bb", 4)] {
                pack(
                    &home.join(format!("{data}/{id}.dat")),
                    &map(&[("XpLevel", Value::Int(level))]),
                );
            }
            put(
                home.join(format!("{stats}/bb.json")),
                r#"{"stats":{"minecraft:custom":{"minecraft:mob_kills":7}}}"#,
            );
            let read = |id| for_player(home, Mode::Survival, &some(), None, Some(id));
            assert_eq!((read("aa").level, read("aa").mobs), (12, 0));
            assert_eq!((read("bb").level, read("bb").mobs), (4, 7));
            assert_eq!((read("cc").level, read("cc").mobs), (0, 0));
        }
    }

    #[test]
    fn a_world_of_now() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        pack(
            &home.join("level.dat"),
            &map(&[("Data", map(&[("Time", Value::Long(9))]))]),
        );
        let player = map(&[("Health", Value::Float(16.5)), ("XpLevel", Value::Int(23))]);
        pack(&home.join("players/data/a.dat"), &player);
        let clock = map(&[("total_ticks", Value::Long(50_000))]);
        let clocks = map(&[("data", map(&[("minecraft:overworld", clock)]))]);
        pack(&home.join("data/minecraft/world_clocks.dat"), &clocks);
        put(
            home.join("players/stats/a.json"),
            r#"{"stats":{"minecraft:custom":{"minecraft:play_time":144000,"minecraft:walk_one_cm":100,
                "minecraft:fall_one_cm":999,"minecraft:aviate_one_cm":50,"minecraft:mob_kills":7},
                "minecraft:used":{"minecraft:stone":5,"minecraft:dirt":3,"minecraft:bow":90,
                "minecraft:totem_of_undying":2,"amod:stone":40},
                "minecraft:mined":{"minecraft:stone":4,"amod:ore":2}},"DataVersion":5141}"#,
        );
        put(
            home.join("players/advancements/a.json"),
            r#"{"minecraft:story/root":{"done":true},"minecraft:end/root":{"done":false},
                "minecraft:recipes/a":{"done":true},"amod:story/root":{"done":true},"DataVersion":1}"#,
        );
        let numbers = of(home, Mode::Survival, &some(), None);
        let wanted = Numbers {
            time: 7200,
            days: 2,
            level: 23,
            health: Some(17),
            travelled: 150,
            flown: 50,
            mobs: 7,
            mined: 6,
            avoided: 2,
            advancements: Some((1, 3)),
            placed: 8,
            most: Some(("stone".to_owned(), 5)),
            kinds: 2,
            death: None,
        };
        assert_eq!(numbers, wanted);
    }

    #[test]
    fn a_world_of_long_ago() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        let level = map(&[
            ("DayTime", Value::Long(24_000)),
            (
                "Player",
                map(&[("XpLevel", Value::Int(4)), ("Health", Value::Short(20))]),
            ),
            ("Time", Value::Long(4000)),
        ]);
        pack(&home.join("level.dat"), &map(&[("Data", level)]));
        // Nothing counted: as long as the world has gone on.
        let numbers = of(home, Mode::Survival, &Known::default(), None);
        assert_eq!((numbers.time, numbers.days, numbers.level), (200, 1, 4));
        assert_eq!((numbers.advancements, numbers.health), (None, Some(20)));
        put(
            home.join("stats/b.json"),
            r#"{"stat.playOneMinute":2000,"stat.walkOneCm":30,"stat.mobKills":3,"stat.deaths":1,
                "stat.useItem.minecraft.dirt":2,"stat.entityKilledBy.CaveSpider":1,
                "achievement.exploreAllBiomes":{"value":0,"progress":["Forest"]}}"#,
        );
        let numbers = of(home, Mode::Hardcore, &some(), None);
        assert_eq!(
            (numbers.time, numbers.travelled, numbers.mobs),
            (100, 30, 3)
        );
        assert_eq!((numbers.placed, numbers.health), (2, None));
        assert_eq!(numbers.death.unwrap().by.as_deref(), Some("cave_spider"));
    }

    /// Whatever's there, it's read without a word.
    #[test]
    fn what_was_placed_long_ago() {
        let read = |text: &[u8]| {
            let folder = tempfile::tempdir().unwrap();
            let stats = folder.path().join("stats");
            std::fs::create_dir(&stats).unwrap();
            std::fs::write(stats.join("one.json"), text).unwrap();
            let numbers = of(folder.path(), Mode::Creative, &Known::default(), None);
            (numbers.placed, numbers.kinds, numbers.most)
        };
        let placed = read(
            br#"{"stat.useItem.minecraft.grass":9,"stat.useItem.minecraft.planks":7,
                "stat.useItem.minecraft.white_shulker_box":1,"stat.useItem.minecraft.wheat":50,
                "stat.useItem.minecraft.iron_pickaxe":90}"#,
        );
        assert_eq!(placed, (17, 3, Some(("grass_block".into(), 9))));
        // The same one by both its names, more than can be counted.
        let much = u64::MAX;
        let text = format!(r#"{{"stats":{{"used":{{"minecraft:a":{much},"a":{much}}}}}}}"#);
        assert_eq!(read(text.as_bytes()).0, 0);
        assert_eq!(Counts::read(text.as_bytes()).of("used", "a"), much);
    }

    #[test]
    fn nonsense_is_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path();
        put(home.join("level.dat"), "no");
        put(
            home.join("stats/a.json"),
            r#"{"stats":{"minecraft:custom":[1],"a":{"b":-4,"c":"d"}}}"#,
        );
        put(home.join("advancements/a.json"), "[]");
        let numbers = of(home, Mode::Survival, &Known::default(), None);
        assert_eq!(numbers, Numbers::default());
        // A link leads out of the world.
        let other = tempfile::tempdir().unwrap();
        put(other.path().join("a.json"), r#"{"stat.mobKills":3}"#);
        std::fs::remove_dir_all(home.join("stats")).unwrap();
        std::os::unix::fs::symlink(other.path(), home.join("stats")).unwrap();
        assert_eq!(of(home, Mode::Survival, &Known::default(), None).mobs, 0);
    }

    #[test]
    fn what_somebody_died_of() {
        let words =
            br#"{"death.attack.lava":"%1$s tried to swim in lava","death.attack.lava.player":
            "%1$s tried to swim in lava to escape %2$s","death.attack.mob":"%1$s was slain by %2$s",
            "death.attack.mob.item":"%1$s was slain by %2$s using %3$s",
            "death.fell.accident.generic":"%1$s fell from a high place","other":"%1$s"}"#;
        let all = said(words);
        assert_eq!(all.len(), 5);
        let of = |log: &str| last_death(log, "moss", &all);
        let event = "  <log4j:Message><![CDATA[moss tried to swim in lava]]></log4j:Message>";
        assert_eq!(of(event).as_deref(), Some("attack.lava"));
        let line = "[04:49:17] [Server thread/INFO]: moss was slain by Zombie using Stick\n\
            [04:49:18] [Server thread/INFO]: moss left the game";
        assert_eq!(of(line).as_deref(), Some("attack.mob"));
        let line =
            "[1] [Render thread/INFO]: [System] [CHAT] moss tried to swim in lava to escape Bob";
        assert_eq!(of(line).as_deref(), Some("attack.lava.player"));
        for other in [
            "[1] [Server thread/INFO]: <bob> moss fell from a high place",
            "[1] [Server thread/INFO]: mossy fell from a high place",
            "[1] [Server thread/INFO]: moss fell from a high place and lived",
        ] {
            assert_eq!(of(other), None, "{other}");
        }
        assert_eq!(said(b"death.fell.accident.vines=%1$s fell\nx=y\n").len(), 1);
    }

    /// Another world can come by the name of one that's gone.
    #[test]
    fn a_death_goes_with_its_world() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let one = crate::installation::create(&store, "One", "hill", "26.4.1").unwrap();
        let world = one.game_folder(&store).join("saves/Lake");
        std::fs::create_dir_all(&world).unwrap();
        let lava = Death {
            cause: Some("attack.lava".into()),
            by: None,
        };
        remember_death(&store, &one, "Lake", lava.clone());
        let place = worlds::delete(&store, &one, "Lake").unwrap();
        assert!(deaths(&store, &one).is_empty());
        worlds::undelete(&store, &one, "Lake", &place).unwrap();
        assert_eq!(deaths(&store, &one).get("Lake"), Some(&lava));
        let two = crate::installation::create(&store, "Two", "hill", "26.4.1").unwrap();
        worlds::move_to(&store, &one, "Lake", &two, 5).unwrap();
        assert!(deaths(&store, &one).is_empty());
        assert_eq!(deaths(&store, &two).remove("Lake"), Some(lava));
    }
}
