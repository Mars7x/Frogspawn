//! What's near the player in a world, read from its save: enough for its
//! picture to show what they'd see there, and nothing they wouldn't.
//!
//! Worlds since 1.18 say the most. Older ones tell their biomes, and those
//! since 1.13 what's built there too.

use crate::Result;
use crate::nbt::{self, Value};
use crate::pictures::mobs::{self, Kind, Mob, Trick};
use crate::pictures::place::{Beacon, Metal, Place, Realm, Thing};
use crate::pictures::scene::{Feast, Scene};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The most one file or part of a world may be, unpacked.
const LIMIT: u64 = 8 << 20;
const PART: i32 = 16;
/// How many parts of the world are read, each way.
const PARTS: i32 = 6;
/// Another kind of place this close is walked to in moments, so it's shown
/// beside where the player is. Further than that it's not.
const BESIDE: f32 = 48.;
/// And this close, it's seen in the distance.
const BEYOND: f32 = 104.;
/// What's built is shown from this close: what's large, from further.
const CLOSE: f32 = 64.;
const CLOSE_LARGE: f32 = 96.;
/// The same under the ground, where nobody sees far.
const CLOSE_UNDER: f32 = 32.;
/// How far under the ground counts as being there.
const UNDER: i32 = 10;
/// A mob this close is seen.
const SEEN: f32 = 32.;
/// How far out the land came apart, before the game mended it.
const FAR_OUT: u32 = 12_550_821;
/// The most parts looked up only for what's built there.
const STARTS: usize = 48;
/// How much a part of the world can tell of: more structures and mobs than
/// the game or a farm ever puts in one.
const MOST_BUILT: usize = 64;
const MOST_REACHING: usize = 1024;
const MOST_MOBS: usize = 2000;

/// The scene round whoever played last in the world kept in `home` or, with
/// nobody there yet, where players start. Nothing where there's no land yet,
/// or it's in a form this doesn't know. The world is somewhere in `game`, and
/// the clock where it was played is `ahead` seconds before the world's own.
pub fn read(game: &Path, home: &Path, ahead: i64) -> Result<Option<Scene>> {
    read_for(game, home, ahead, None)
}

/// Show the selected player's position, or spawn for a new player.
pub fn read_for(
    game: &Path,
    home: &Path,
    ahead: i64,
    selected: Option<&str>,
) -> Result<Option<Scene>> {
    let held = crate::guard::hold(game, home)?;
    let home = held.as_ref();
    let level = unzipped(home, &home.join("level.dat"))?;
    let level = level.get("Data").unwrap_or(&level);
    let player = last_player(home, selected);
    let player = player.as_ref().or_else(|| {
        if selected.is_none() {
            level.get("Player")
        } else {
            None
        }
    });
    let Some(at) = player.and_then(Spot::of).or_else(|| Spot::start(level)) else {
        return Ok(None);
    };
    look(home, level, player, &at, ahead)
}
fn look(
    home: &Path,
    level: &Value,
    player: Option<&Value>,
    at: &Spot,
    ahead: i64,
) -> Result<Option<Scene>> {
    let mut world = World {
        home: home.to_owned(),
        folder: region(home, &at.dimension),
        files: HashMap::new(),
    };
    // No world goes further than this.
    let place = at.place.map(|at| at.clamp(-30_000_000, 30_000_000));
    let [x, y, z] = place;
    let (part_x, part_z) = (x.div_euclid(PART), z.div_euclid(PART));
    let mut parts = BTreeMap::new();
    for down in -PARTS..=PARTS {
        for along in -PARTS..=PARTS {
            // Further off, every other one says enough.
            let far = down.abs().max(along.abs()) > 3;
            if far && (down + along) % 2 != 0 {
                continue;
            }
            // One that can't be read is as good as one that isn't there.
            if let Ok(Some(part)) = world.part(part_x + along, part_z + down) {
                parts.insert((part_x + along, part_z + down), part);
            }
        }
    }
    let Some(own) = parts.get(&(part_x, part_z)) else {
        return Ok(None);
    };
    let Some(ground) = own.ground(x, z) else {
        return Ok(None);
    };
    let nether = at.dimension.ends_with("the_nether");
    let end = at.dimension.ends_with("the_end");
    let open = at.dimension.ends_with("overworld");
    let under = !nether && !end && y < ground.saturating_sub(UNDER);
    let place_at = |part: &Part, x: i32, z: i32| {
        let level = match under || nether {
            true => y,
            false => part.ground(x, z)?,
        };
        let place = Place::among(plain(part.biome(x, level, z)?), open);
        match (under, place.is_under()) {
            (true, false) => Some(Place::Caves),
            // Caves come up to the open here and there, and are no land.
            (false, true) => None,
            _ => Some(place),
        }
    };
    let mut round = Vec::new();
    for ((part_x, part_z), part) in &parts {
        for (in_x, in_z) in [(2, 2), (10, 2), (2, 10), (10, 10)] {
            let (at_x, at_z) = (part_x * PART + in_x, part_z * PART + in_z);
            if let Some(place) = place_at(part, at_x, at_z) {
                round.push(Seen {
                    place,
                    east: (at_x - x) as f32,
                    south: (at_z - z) as f32,
                });
            }
        }
    }
    let nearest = || {
        let far = |a: &&Seen, b: &&Seen| a.far().total_cmp(&b.far());
        round.iter().min_by(far).map(|seen| seen.place)
    };
    let Some(own_place) = place_at(own, x, z).or_else(nearest) else {
        return Ok(None);
    };
    let lava = nether && y < 48;
    let mut scene = around(own_place, &round);
    scene.water |= lava;
    scene.things = things(&mut world, &parts, place, ground, under, &scene);
    let sleeps = player
        .and_then(Spot::home)
        .is_some_and(|home| home.dimension == at.dimension && home.far_from(place) <= BESIDE);
    let village = |(thing, _): &(Thing, Place)| matches!(thing, Thing::Village(_));
    if sleeps
        && scene.here.realm() == Realm::Open
        && !scene.here.is_sea()
        && !scene.things.iter().any(village)
    {
        scene.things.truncate(1);
        scene.things.push((Thing::Home, scene.here));
    }
    if !under && matches!(scene.here.realm(), Realm::Open | Realm::End) {
        let lit = parts.values().flat_map(|part| &part.beacons);
        let far =
            |[at_x, _, at_z]: [i32; 3]| (at_x as f32 - x as f32).hypot(at_z as f32 - z as f32);
        let nearest = lit
            .map(|(place, beacon)| (far(*place), *beacon))
            .filter(|(far, _)| *far <= CLOSE_LARGE)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let here = scene.here;
        scene
            .things
            .extend(nearest.map(|(_, it)| (Thing::Beacon(it), here)));
    }
    scene.far_out = scene.here.realm() == Realm::Open
        && !at.dimension.ends_with("the_nether")
        && x.unsigned_abs().max(z.unsigned_abs()) >= FAR_OUT;
    let hardcore = |from: &Value| from.get("hardcore")?.number();
    let hard = level.get("difficulty_settings").and_then(hardcore);
    scene.hardcore = hard.or_else(|| hardcore(level)).is_some_and(|it| it != 0);
    let found = mobs(&world, &parts, place, player, under);
    scene.mobs = found.into_iter().map(|(_, mob)| mob).collect();
    // As of when it was last played, so its picture stays as it is.
    let played = level.get("LastPlayed").and_then(Value::number);
    scene.feast = feast(
        played
            .unwrap_or(0)
            .saturating_add(ahead.saturating_mul(1000)),
    );
    let clock = clock(home, level);
    scene.day = u32::try_from(clock.div_euclid(24000)).unwrap_or(0);
    scene.hour = clock.rem_euclid(24000) as f32;
    scene.wet = weather(home, level);
    // Another picture in another world, somewhere else in it, or on another
    // of its days.
    let mut seed = seed(home, level) as u64;
    for number in [
        i64::from(x.div_euclid(32)),
        i64::from(z.div_euclid(32)),
        i64::from(under),
        clock.div_euclid(24000),
    ] {
        seed = (seed ^ number as u64)
            .wrapping_mul(0x0100_0000_01b3)
            .rotate_left(23);
    }
    scene.seed = seed;
    Ok(Some(scene))
}

/// A kind of place, seen so many blocks to the east and south of the player.
#[derive(Clone, Copy, Debug)]
struct Seen {
    place: Place,
    east: f32,
    south: f32,
}

impl Seen {
    fn far(&self) -> f32 {
        self.east.hypot(self.south)
    }
}

/// What places a picture shows, from those round the player.
fn around(own: Place, round: &[Seen]) -> Scene {
    let is_water = |place: Place| place.is_sea() || place.is_river();
    let mut nearest: Vec<&Seen> = round.iter().collect();
    nearest.sort_by(|a, b| a.far().total_cmp(&b.far()));
    // A river is between lands: the picture is of the one it runs through.
    let here = match own.is_river() {
        true => {
            let bank = nearest.iter().find(|seen| !is_water(seen.place));
            bank.map_or(own, |seen| seen.place)
        }
        false => own,
    };
    let close = |most: f32| nearest.iter().take_while(move |seen| seen.far() <= most);
    let water = is_water(own) || close(BESIDE).any(|seen| is_water(seen.place));
    // At sea, it's land that's worth showing. On land, a shore is only where
    // the water is.
    let other =
        |place: Place| place != here && !is_water(place) && (here.is_sea() || !place.is_shore());
    let most = |least: f32, most: f32, skip: Option<Place>| {
        let mut counts: Vec<(Place, f32, usize)> = Vec::new();
        let mut all = 0;
        for seen in close(most) {
            all += 1;
            if !other(seen.place) || Some(seen.place) == skip || seen.far() < least {
                continue;
            }
            // Mountains are seen before what's low.
            let weight = if least > 0. {
                seen.place.steep().powi(2)
            } else {
                1.
            };
            match counts.iter_mut().find(|(place, ..)| *place == seen.place) {
                Some((_, sum, number)) => {
                    *sum += weight;
                    *number += 1;
                }
                None => counts.push((seen.place, weight, 1)),
            }
        }
        // A corner of something isn't worth telling of.
        counts.retain(|(_, _, number)| *number >= 3 && number * 12 >= all);
        let best = counts.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
        best.map(|(place, ..)| place)
    };
    let beside = most(0., BESIDE, None).map(|place| {
        let (mut east, mut south) = (0., 0.);
        for seen in close(BESIDE).filter(|seen| seen.place == place) {
            east += seen.east;
            south += seen.south;
        }
        // Looking north, the west is to the left; and else what's behind.
        let left = if east.abs() * 2. >= south.abs() {
            east < 0.
        } else {
            south < 0.
        };
        (place, left)
    });
    let beyond = match here.realm() {
        Realm::Open | Realm::Nether => most(BESIDE, BEYOND, beside.map(|(place, _)| place)),
        _ => None,
    };
    Scene {
        here,
        beside: beside.filter(|_| here.realm() != Realm::End),
        beyond,
        water: water && here.realm() == Realm::Open,
        things: Vec::new(),
        mobs: Vec::new(),
        day: 0,
        feast: None,
        hardcore: false,
        far_out: false,
        hour: 0.,
        wet: false,
        seed: 0,
    }
}

/// What's built close by and could be seen, the nearest first.
fn things(
    world: &mut World,
    parts: &BTreeMap<(i32, i32), Part>,
    [x, y, z]: [i32; 3],
    ground: i32,
    under: bool,
    scene: &Scene,
) -> Vec<(Thing, Place)> {
    // Each part names what reaches into it, and where that starts.
    let mut starts: HashSet<(i32, i32)> = HashSet::new();
    let mut built: Vec<Built> = Vec::new();
    for (place, part) in parts {
        starts.extend(&part.reaching);
        built.extend(part.built.iter().cloned());
        starts.remove(place);
    }
    let mut elsewhere: Vec<_> = starts
        .into_iter()
        .filter(|place| !parts.contains_key(place))
        .collect();
    let part = [x.div_euclid(PART), z.div_euclid(PART)];
    elsewhere.sort_by_key(|(x, z)| (x.abs_diff(part[0]).max(z.abs_diff(part[1])), *x, *z));
    for (x, z) in elsewhere.into_iter().take(STARTS) {
        if let Ok(Some(all)) = world.built(x, z) {
            built.extend(all);
        }
    }
    let mut seen: Vec<(f32, Thing, Place)> = Vec::new();
    // Those read for this: many can stand in one.
    let mut more: HashMap<(i32, i32), Option<Part>> = HashMap::new();
    for one in &built {
        let Some(thing) = Thing::of(plain(&one.name)) else {
            continue;
        };
        let far = one.far_from(x, z);
        let middle = [0, 2].map(|at| one.least[at].midpoint(one.most[at]));
        let key = (middle[0].div_euclid(PART), middle[1].div_euclid(PART));
        // Not all of those further off were read.
        let read = !parts.contains_key(&key) && far <= CLOSE_LARGE && more.len() < STARTS;
        if read {
            more.entry(key)
                .or_insert_with(|| world.part(key.0, key.1).ok().flatten());
        }
        let part = parts.get(&key).or(more.get(&key).and_then(Option::as_ref));
        let there = part.and_then(|part| part.ground(middle[0], middle[1]));
        let stands = part.zip(there).and_then(|(part, ground)| {
            let biome = part.biome(middle[0], ground, middle[1])?;
            Some(Place::among(
                plain(biome),
                scene.here.realm() == Realm::Open,
            ))
        });
        // It stands on land that's in the picture, or it's not in it either.
        let on = match stands {
            Some(place) if !under && scene.here.realm() == Realm::Open => {
                let same = |shown: &Place| *shown == place || (shown.is_sea() && place.is_sea());
                let beside = scene.beside.map(|(place, _)| place);
                let afloat = place.is_sea() || place.is_river() || place.is_shore();
                let shown = [Some(scene.here), beside].into_iter().flatten().find(same);
                match shown {
                    Some(shown) => shown,
                    None if thing == Thing::Shipwreck && afloat => scene.here,
                    None => continue,
                }
            }
            None if !under && scene.here.realm() == Realm::Open => continue,
            _ => scene.here,
        };
        let shown = if under {
            // Only what's about as deep, and that belongs there.
            let level = one.least[1].saturating_sub(12) <= y && y <= one.most[1].saturating_add(12);
            far <= CLOSE_UNDER && level && lies_under(thing)
        } else {
            let top = there.unwrap_or(ground);
            let out = one.most[1] >= top.saturating_sub(1) || scene.here.realm() != Realm::Open;
            far <= if is_large(thing) { CLOSE_LARGE } else { CLOSE }
                && match thing {
                    Thing::Stronghold | Thing::TrialChambers | Thing::AncientCity => false,
                    // Those stand in the open only where the land is cut away.
                    Thing::Mineshaft => one.most[1] > top && plain(&one.name).ends_with("mesa"),
                    // On the bottom, which is where the picture is then too.
                    Thing::Monument | Thing::OceanRuins { .. } => scene.here.is_sea(),
                    Thing::Shipwreck => scene.water || scene.here.is_sea(),
                    Thing::Fossil | Thing::Fortress | Thing::Bastion => true,
                    _ => out,
                }
        };
        if shown {
            seen.push((far, thing, on));
        }
    }
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut things: Vec<(Thing, Place)> = Vec::new();
    for (_, thing, on) in seen {
        if things.iter().all(|(other, _)| *other != thing) {
            things.push((thing, on));
        }
    }
    things.truncate(2);
    things
}

/// The mobs the player could see, those most worth showing first, and how far
/// off they are.
fn mobs(
    world: &World,
    parts: &BTreeMap<(i32, i32), Part>,
    [x, y, z]: [i32; 3],
    player: Option<&Value>,
    under: bool,
) -> Vec<(f32, Mob)> {
    let part = (x.div_euclid(PART), z.div_euclid(PART));
    let own = parts.get(&part);
    // Since 1.17 they're kept apart from the land.
    let mut kept = World {
        home: world.home.clone(),
        folder: world.folder.with_file_name("entities"),
        files: HashMap::new(),
    };
    let isle = own
        .and_then(|part| part.biome(x, y, z))
        .is_some_and(|it| plain(it) == "the_end");
    let reach = if isle { 9 } else { 2 };
    let mut all: Vec<(f32, Mob)> = Vec::new();
    for down in -reach..=reach {
        for along in -reach..=reach {
            let key = (part.0 + along, part.1 + down);
            let new = kept.raw(key.0, key.1).ok().flatten();
            let old = parts.get(&key).map_or(&[][..], |part| &part.mobs);
            let new = new.as_ref().map(found).unwrap_or_default();
            for one in new.iter().chain(old) {
                let [at_x, at_y, at_z] = one.place;
                let far = (at_x - x as f32).hypot(at_z - z as f32);
                let up = match under {
                    true => (at_y - y as f32).abs() <= 6.,
                    // On the ground where it is, not under it.
                    false => {
                        let spot = (at_x.floor() as i32, at_z.floor() as i32);
                        let ground = parts.get(&key).and_then(|part| part.ground(spot.0, spot.1));
                        let over = at_y - ground.unwrap_or(y) as f32;
                        let least = if one.mob.kind.swims() { -1. } else { -0.5 };
                        (least..24.).contains(&over)
                    }
                };
                let dragon = one.mob.kind.is("ender_dragon");
                if dragon || (far <= SEEN && up) {
                    all.push((far, one.mob));
                }
            }
        }
    }
    // One that's ridden is kept with whoever rides it.
    let ridden = player
        .and_then(|player| player.get("RootVehicle")?.get("Entity"))
        .and_then(Found::of);
    all.extend(ridden.map(|ridden| (0., ridden.mob)));
    // The rest are too small to be worth what they'd cover.
    all.retain(|(_, mob)| {
        mob.trick.is_some() || mob.kind.is("ender_dragon") || mob.kind.is("toast")
    });
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    // A few of a kind are as good as all of them.
    let mut kinds: HashMap<Kind, usize> = HashMap::new();
    all.retain(|(_, mob)| {
        let many = kinds.entry(mob.kind).or_default();
        *many += 1;
        *many <= 3
    });
    all.truncate(6);
    all
}

/// A mob, and where.
#[derive(Clone, Debug)]
struct Found {
    mob: Mob,
    place: [f32; 3],
}

fn found(part: &Value) -> Vec<Found> {
    match part.get("Entities") {
        Some(Value::List(all)) => {
            let all = all.iter().take(MOST_MOBS);
            all.filter_map(Found::of).collect()
        }
        _ => Vec::new(),
    }
}

/// A thing's name, without what it's from.
fn item(value: Option<&Value>) -> Option<&str> {
    let name = value?.get("id")?.text().map(plain)?;
    (name != "air").then_some(name)
}

/// Which of a kind's breeds or colours a mob is, and its marks: numbers where
/// the game has them, or their places among the names it uses now.
fn coat(name: &str, value: &Value) -> (i64, i64) {
    let number = |name: &str| value.get(name).and_then(Value::number);
    let among = |field: &str, names: &[&str]| {
        let of = value.get(field).and_then(Value::text).map(plain)?;
        names
            .iter()
            .position(|name| *name == of)
            .map(|at| at as i64)
    };
    let dyed = |default: i64| number("CollarColor").unwrap_or(default);
    let climate = || among("variant", &["temperate", "cold", "warm"]).unwrap_or(0);
    let worn = |slot: &str| {
        let worn = item(value.get("equipment").and_then(|all| all.get(slot)));
        let worn = worn.or_else(|| item(value.get("DecorItem")));
        worn.and_then(mobs::dye).map_or(14, i64::from)
    };
    match name {
        "cat" => {
            const CATS: [&str; 11] = [
                "tabby",
                "black",
                "red",
                "siamese",
                "british_shorthair",
                "calico",
                "persian",
                "ragdoll",
                "white",
                "jellie",
                "all_black",
            ];
            let of = among("variant", &CATS).or_else(|| number("CatType"));
            (of.unwrap_or(0), dyed(14))
        }
        "wolf" => {
            const WOLVES: [&str; 9] = [
                "pale", "spotted", "snowy", "black", "ashen", "rusty", "woods", "chestnut",
                "striped",
            ];
            (among("variant", &WOLVES).unwrap_or(0), dyed(14))
        }
        "horse" => {
            let of = number("Variant").unwrap_or(0);
            (of & 0xff, of >> 8 & 0xff)
        }
        "llama" => (number("Variant").unwrap_or(0), worn("body")),
        "happy_ghast" => (0, worn("body")),
        "rabbit" => (number("RabbitType").unwrap_or(0), 0),
        "fox" => (among("Type", &["red", "snow"]).unwrap_or(0), 0),
        "mooshroom" => (among("Type", &["red", "brown"]).unwrap_or(0), 0),
        "panda" => {
            let brown = |gene| among(gene, &["brown"]).is_some();
            (i64::from(brown("MainGene") && brown("HiddenGene")), 0)
        }
        "copper_golem" => {
            const AGES: [&str; 4] = ["unaffected", "exposed", "weathered", "oxidized"];
            (among("weather_state", &AGES).unwrap_or(0), 0)
        }
        "shulker" => {
            let of = number("Color").filter(|of| (0..16).contains(of));
            (of.map_or(0, |of| of + 1), 0)
        }
        "frog" | "cow" | "pig" | "chicken" => (climate(), 0),
        "villager" | "farmer_hat" | "librarian" | "zombie_villager" => {
            const WORK: [&str; 15] = [
                "none",
                "armorer",
                "butcher",
                "cartographer",
                "cleric",
                "farmer",
                "fisherman",
                "fletcher",
                "leatherworker",
                "librarian",
                "mason",
                "nitwit",
                "shepherd",
                "toolsmith",
                "weaponsmith",
            ];
            const FROM: [&str; 7] = [
                "plains", "desert", "jungle", "savanna", "snow", "swamp", "taiga",
            ];
            let data = value.get("VillagerData");
            let among = |field: &str, names: &[&str]| {
                let of = data.and_then(|data| data.get(field)?.text().map(plain));
                names.iter().position(|name| Some(*name) == of)
            };
            let work = among("profession", &WORK).unwrap_or(0);
            // These have hats drawn for them.
            let work = if matches!(WORK[work], "farmer" | "librarian") {
                0
            } else {
                work
            };
            (work as i64, among("type", &FROM).unwrap_or(0) as i64)
        }
        _ => {
            let of = ["Color", "Variant"].into_iter().find_map(number);
            (of.unwrap_or(0), 0)
        }
    }
}

/// The drawing for a mob, where one name has several.
fn drawing<'a>(name: &'a str, value: &Value) -> &'a str {
    let number = |name: &str| value.get(name).and_then(Value::number);
    let work = || {
        let of = value.get("VillagerData")?.get("profession")?;
        of.text().map(plain)
    };
    match name {
        "sheep" if number("Sheared").is_some_and(|it| it != 0) => "sheared_sheep",
        "rabbit" if number("RabbitType") == Some(99) => "killer_bunny",
        "villager" if work() == Some("farmer") => "farmer_hat",
        "villager" if work() == Some("librarian") => "librarian",
        "tropical_fish" => {
            const SMALL: [&str; 6] = ["kob", "sunstreak", "snooper", "dasher", "brinely", "spotty"];
            const LARGE: [&str; 6] = [
                "flopper",
                "stripey",
                "glitter",
                "blockfish",
                "betty",
                "clayfish",
            ];
            let of = number("Variant").unwrap_or(0);
            let shapes = if of & 0xff == 1 { LARGE } else { SMALL };
            shapes[(of >> 8 & 0xff) as usize % 6]
        }
        _ => name,
    }
}

impl Found {
    fn of(value: &Value) -> Option<Found> {
        let name = drawing(plain(value.get("id")?.text()?), value);
        let kind = Kind::of(name)?;
        let Value::List(at) = value.get("Pos")? else {
            return None;
        };
        let [Value::Double(x), Value::Double(y), Value::Double(z)] = at[..] else {
            return None;
        };
        let number = |name: &str| value.get(name).and_then(Value::number);
        let (coat, mark) =
            if value.get("id").and_then(Value::text).map(plain) == Some("tropical_fish") {
                let of = number("Variant").unwrap_or(0);
                (of >> 16 & 0xff, of >> 24 & 0xff)
            } else {
                coat(kind.name(), value)
            };
        // It's kept as it is now, or as text to be read.
        let called = value.get("CustomName").and_then(Value::text).unwrap_or("");
        // As text it's `{"text":"Toast"}`, and the name comes last.
        let called = called.trim_end_matches(['"', '}']);
        let called = called.rsplit('"').next().unwrap_or(called);
        let kind = match (name, called) {
            ("rabbit", "Toast") => Kind::of("toast").unwrap_or(kind),
            _ => kind,
        };
        let trick = match called {
            "Dinnerbone" | "Grumm" => Some(Trick::Upturned),
            "jeb_" if name == "sheep" => Some(Trick::Rainbow),
            _ => None,
        };
        let owner = value.get("Owner").or(value.get("OwnerUUID"));
        let owned = owner.is_some_and(|owner| owner.text() != Some(""));
        let yes = |name: &str| number(name).is_some_and(|it| it != 0);
        let worn = |slot: &str| item(value.get("equipment").and_then(|all| all.get(slot)));
        let dressed = worn("body")
            .or_else(|| item(value.get("DecorItem")))
            .is_some();
        let saddled = match kind.name() {
            "creeper" => yes("powered"),
            "happy_ghast" => dressed,
            _ => worn("saddle").is_some() || yes("Saddle") || value.get("SaddleItem").is_some(),
        };
        let yours = match kind.name() {
            // Theirs is a carpet, not a collar.
            "llama" => dressed || name == "trader_llama",
            _ => owned || yes("Tame"),
        };
        let size = match kind.name() {
            "slime" | "magma_cube" | "sulfur_cube" => {
                number("Size").unwrap_or(1).clamp(0, 3) as u8 + 1
            }
            _ => 2,
        };
        Some(Found {
            mob: Mob {
                kind,
                coat: (coat & 0xff) as u8,
                mark: (mark & 0xff) as u8,
                size,
                young: number("Age").is_some_and(|age| age < 0) || yes("IsBaby"),
                yours,
                saddled,
                trick,
            },
            place: [x as f32, y as f32, z as f32],
        })
    }
}

/// What day it is, where it's one that shows: the game's own days for its
/// chests, and for its pumpkins.
fn feast(played: i64) -> Option<Feast> {
    let days = u64::try_from(played).ok()? / 86_400_000;
    // Years here start in March, so that a leap day comes last.
    let day = (days + 719_468) % 146_097;
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    match day {
        // From March 1: May 17, October 31, and December 24 to 26.
        77 => Some(Feast::Birthday),
        244 => Some(Feast::Pumpkins),
        298..=300 => Some(Feast::Lights),
        _ => None,
    }
}

fn is_large(thing: Thing) -> bool {
    use Thing::*;
    matches!(
        thing,
        Mansion | Monument | Fortress | Bastion | EndCity | Village(_) | Outpost | DesertTemple
    )
}

fn lies_under(thing: Thing) -> bool {
    use Thing::*;
    matches!(
        thing,
        Mineshaft | Stronghold | TrialChambers | AncientCity | TrailRuins | Ruins
    )
}

/// Somewhere in one of a world's dimensions.
struct Spot {
    dimension: String,
    place: [i32; 3],
}

impl Spot {
    fn of(player: &Value) -> Option<Spot> {
        let dimension = match player.get("Dimension")? {
            Value::Text(name) => name.clone(),
            // Before 1.16 they were numbered.
            number => match number.number()? {
                -1 => "minecraft:the_nether".to_owned(),
                1 => "minecraft:the_end".to_owned(),
                _ => "minecraft:overworld".to_owned(),
            },
        };
        let Value::List(at) = player.get("Pos")? else {
            return None;
        };
        let [Value::Double(x), Value::Double(y), Value::Double(z)] = at[..] else {
            return None;
        };
        let place = [x, y, z].map(|at| at.floor() as i32);
        Some(Spot { dimension, place })
    }

    /// Where players start.
    fn start(level: &Value) -> Option<Spot> {
        let number = |name| i32::try_from(level.get(name)?.number()?).ok();
        let old = || Some([number("SpawnX")?, number("SpawnY")?, number("SpawnZ")?]);
        let place = level.get("spawn").and_then(Spot::ints).or_else(old)?;
        Some(Spot {
            dimension: "minecraft:overworld".to_owned(),
            place,
        })
    }

    /// Where a player comes back to: their bed.
    fn home(player: &Value) -> Option<Spot> {
        let number = |name| i32::try_from(player.get(name)?.number()?).ok();
        let old = || Some([number("SpawnX")?, number("SpawnY")?, number("SpawnZ")?]);
        let new = player.get("respawn");
        let dimension = new
            .and_then(|it| it.get("dimension"))
            .or(player.get("SpawnDimension"))
            .and_then(Value::text)
            .unwrap_or("minecraft:overworld");
        Some(Spot {
            dimension: dimension.to_owned(),
            place: new.and_then(Spot::ints).or_else(old)?,
        })
    }

    fn ints(of: &Value) -> Option<[i32; 3]> {
        match of.get("pos")? {
            Value::Ints(at) => at[..].try_into().ok(),
            _ => None,
        }
    }

    fn far_from(&self, [x, _, z]: [i32; 3]) -> f32 {
        ((self.place[0] as f32) - x as f32).hypot(self.place[2] as f32 - z as f32)
    }
}

/// Whoever's file was written last.
fn last_player(home: &Path, selected: Option<&str>) -> Option<Value> {
    let mut last: Option<(SystemTime, PathBuf)> = None;
    for folder in ["players/data", "playerdata"] {
        let files = crate::guard::files(home, &home.join(folder));
        for (path, changed) in files.into_iter().flatten() {
            if selected.is_none_or(|id| path.file_stem().is_some_and(|stem| stem == id))
                && path.extension().is_some_and(|end| end == "dat")
                && last.as_ref().is_none_or(|(before, _)| changed > *before)
            {
                last = Some((changed, path));
            }
        }
    }
    unzipped(home, &last?.1).ok()
}

/// How long the world has gone on, by its own clock.
fn clock(home: &Path, level: &Value) -> i64 {
    let clocks = unzipped(home, &home.join("data/minecraft/world_clocks.dat")).ok();
    let new = clocks.as_ref().and_then(|all| {
        let own = all.get("data")?.get("minecraft:overworld")?;
        own.get("total_ticks")?.number()
    });
    let old = || level.get("DayTime")?.number();
    new.or_else(old).unwrap_or(6000)
}

fn weather(home: &Path, level: &Value) -> bool {
    let kept = unzipped(home, &home.join("data/minecraft/weather.dat")).ok();
    let new = kept
        .as_ref()
        .and_then(|all| all.get("data")?.get("raining")?.number());
    let old = || level.get("raining")?.number();
    new.or_else(old).is_some_and(|raining| raining != 0)
}

fn seed(home: &Path, level: &Value) -> i64 {
    let kept = unzipped(home, &home.join("data/minecraft/world_gen_settings.dat")).ok();
    let new = kept
        .as_ref()
        .and_then(|all| all.get("data")?.get("seed")?.number());
    let old = || level.get("WorldGenSettings")?.get("seed")?.number();
    let oldest = || level.get("RandomSeed")?.number();
    new.or_else(old).or_else(oldest).unwrap_or(0)
}

/// Opens a file of a world's. One that's really kept somewhere else, by a
/// link, isn't the world's.
fn open(home: &Path, path: &Path) -> Result<File> {
    crate::guard::open(home, path)
}

fn unzipped(home: &Path, path: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(open(home, path)?)
        .take(LIMIT)
        .read_to_end(&mut bytes)?;
    nbt::read(&bytes)
}

/// A name without what it's from.
fn plain(name: &str) -> &str {
    let name = name.split_once(':').map_or(name, |(_, name)| name);
    name.rsplit('/').next().unwrap_or(name)
}

/// Where a dimension's land is kept.
fn region(home: &Path, dimension: &str) -> PathBuf {
    let (from, name) = dimension
        .split_once(':')
        .unwrap_or(("minecraft", dimension));
    // Names from a save go no further than the save.
    let safe = |name: &str| {
        !name
            .split('/')
            .any(|part| part.is_empty() || part.starts_with('.'))
    };
    let new = home.join("dimensions").join(from).join(name).join("region");
    if safe(from) && safe(name) && crate::guard::is_folder(home, &new) {
        return new;
    }
    match name {
        "the_nether" => home.join("DIM-1/region"),
        "the_end" => home.join("DIM1/region"),
        _ => home.join("region"),
    }
}

struct World {
    home: PathBuf,
    folder: PathBuf,
    files: HashMap<(i32, i32), Option<File>>,
}

impl World {
    fn raw(&mut self, x: i32, z: i32) -> Result<Option<Value>> {
        let key = (x.div_euclid(32), z.div_euclid(32));
        let path = self.folder.join(format!("r.{}.{}.mca", key.0, key.1));
        let home = &self.home;
        let file = self
            .files
            .entry(key)
            .or_insert_with(|| open(home, &path).ok());
        let Some(file) = file else {
            return Ok(None);
        };
        let at = (z.rem_euclid(32) * 32 + x.rem_euclid(32)) * 4;
        file.seek(SeekFrom::Start(at as u64))?;
        let mut place = [0; 4];
        file.read_exact(&mut place)?;
        let start = u64::from(u32::from_be_bytes(place) >> 8) * 4096;
        if start == 0 {
            return Ok(None);
        }
        file.seek(SeekFrom::Start(start))?;
        let mut head = [0; 5];
        file.read_exact(&mut head)?;
        let [a, b, c, d, form] = head;
        let packed = file.take(u64::from(u32::from_be_bytes([a, b, c, d])).saturating_sub(1));
        let mut bytes = Vec::new();
        match form {
            1 => flate2::read::GzDecoder::new(packed)
                .take(LIMIT)
                .read_to_end(&mut bytes)?,
            2 => flate2::read::ZlibDecoder::new(packed)
                .take(LIMIT)
                .read_to_end(&mut bytes)?,
            3 => packed.take(LIMIT).read_to_end(&mut bytes)?,
            _ => return Ok(None),
        };
        Ok(Some(nbt::read(&bytes)?))
    }

    /// A part that's all made, with its land.
    fn part(&mut self, x: i32, z: i32) -> Result<Option<Part>> {
        Ok(self.raw(x, z)?.and_then(|it| Part::of(&it)))
    }

    /// Only what's built from there: the land needn't be made yet.
    fn built(&mut self, x: i32, z: i32) -> Result<Option<Vec<Built>>> {
        Ok(self.raw(x, z)?.map(|it| Built::all(&it)))
    }
}

#[derive(Clone, Debug)]
struct Built {
    name: String,
    least: [i32; 3],
    most: [i32; 3],
}

impl Built {
    fn all(part: &Value) -> Vec<Built> {
        let starts = structures(part).and_then(|all| all.get("starts").or(all.get("Starts")));
        let Some(Value::Map(starts)) = starts else {
            return Vec::new();
        };
        let one = |(name, start): &(String, Value)| {
            let Some(Value::List(pieces)) = start.get("Children") else {
                return None;
            };
            let mut boxes = pieces.iter().filter_map(|piece| match piece.get("BB")? {
                Value::Ints(at) => <[i32; 6]>::try_from(&at[..]).ok(),
                _ => None,
            });
            let [a, b, c, d, e, f] = boxes.next()?;
            let (mut least, mut most) = ([a, b, c], [d, e, f]);
            for one in boxes {
                for at in 0..3 {
                    least[at] = least[at].min(one[at]);
                    most[at] = most[at].max(one[at + 3]);
                }
            }
            Some(Built {
                name: old_structure(name),
                least,
                most,
            })
        };
        starts.iter().filter_map(one).take(MOST_BUILT).collect()
    }

    fn far_from(&self, x: i32, z: i32) -> f32 {
        let away = |at: i32, least: i32, most: i32| {
            let out = least.saturating_sub(at).max(at.saturating_sub(most));
            out.max(0) as f32
        };
        away(x, self.least[0], self.most[0]).hypot(away(z, self.least[2], self.most[2]))
    }
}

enum Biomes {
    /// By section, since 1.18: the names there, and which is where.
    Named(HashMap<i32, (Vec<String>, Vec<i64>)>),
    /// Numbered, one for each column, or for each four blocks every way.
    Numbered(Vec<i32>),
}

fn structures(part: &Value) -> Option<&Value> {
    let old = || part.get("Level")?.get("Structures");
    part.get("structures").or_else(old)
}

/// What a structure is called now, by what it was called before 1.18.
fn old_structure(name: &str) -> String {
    // Cut like the rest: all of it's kept, for many parts at once.
    let name = name.chars().take(128).collect::<String>().to_lowercase();
    match name.as_str() {
        "endcity" => "end_city".to_owned(),
        "ocean_ruin" => "ocean_ruin_cold".to_owned(),
        _ => name,
    }
}

/// What biomes were, by number.
fn numbered(biome: i32) -> Option<&'static str> {
    const FIRST: [&str; 51] = [
        "ocean",
        "plains",
        "desert",
        "windswept_hills",
        "forest",
        "taiga",
        "swamp",
        "river",
        "nether_wastes",
        "the_end",
        "frozen_ocean",
        "frozen_river",
        "snowy_plains",
        "snowy_slopes",
        "mushroom_fields",
        "mushroom_fields",
        "beach",
        "desert",
        "forest",
        "taiga",
        "windswept_hills",
        "jungle",
        "jungle",
        "sparse_jungle",
        "deep_ocean",
        "stony_shore",
        "snowy_beach",
        "birch_forest",
        "birch_forest",
        "dark_forest",
        "snowy_taiga",
        "snowy_taiga",
        "old_growth_pine_taiga",
        "old_growth_pine_taiga",
        "windswept_forest",
        "savanna",
        "savanna_plateau",
        "badlands",
        "wooded_badlands",
        "badlands",
        "small_end_islands",
        "end_midlands",
        "end_highlands",
        "end_barrens",
        "warm_ocean",
        "lukewarm_ocean",
        "cold_ocean",
        "warm_ocean",
        "deep_lukewarm_ocean",
        "deep_cold_ocean",
        "deep_frozen_ocean",
    ];
    // The rarer kinds were 128 on from the common.
    Some(match biome {
        129 => "sunflower_plains",
        132 => "flower_forest",
        140 => "ice_spikes",
        155 | 156 => "old_growth_birch_forest",
        160 | 161 => "old_growth_spruce_taiga",
        163 | 164 => "windswept_savanna",
        165 => "eroded_badlands",
        127 => "the_void",
        168 | 169 => "bamboo_jungle",
        170 => "soul_sand_valley",
        171 => "crimson_forest",
        172 => "warped_forest",
        173 => "basalt_deltas",
        174 => "dripstone_caves",
        175 => "lush_caves",
        128..=167 => return numbered(biome - 128),
        _ => return FIRST.get(usize::try_from(biome).ok()?).copied(),
    })
}

/// A part of the world, sixteen blocks square.
struct Part {
    /// Where its sections start, in blocks.
    bottom: i32,
    /// The highest ground of each column, over `bottom`.
    ground: Vec<i32>,
    biomes: Biomes,
    built: Vec<Built>,
    /// Where whatever reaches into it starts.
    reaching: Vec<(i32, i32)>,
    /// The mobs in it, where they're kept with it.
    mobs: Vec<Found>,
    /// Those that are lit, and where.
    beacons: Vec<([i32; 3], Beacon)>,
}

impl Part {
    fn of(value: &Value) -> Option<Part> {
        if let Some(level) = value.get("Level") {
            return Part::old(value, level);
        }
        let status = value.get("status").or(value.get("Status"))?.text()?;
        if !status.ends_with("full") {
            return None;
        }
        let Value::List(sections) = value.get("sections")? else {
            return None;
        };
        let bottom = i32::try_from(value.get("yPos")?.number()?)
            .ok()?
            .checked_mul(PART)?;
        // No more of anything than the game ever has: all of it's kept, for
        // many parts at once.
        let biomes = sections.iter().take(256).filter_map(|section| {
            let y = i32::try_from(section.get("Y")?.number()?).ok()?;
            let biomes = section.get("biomes")?;
            let Value::List(names) = biomes.get("palette")? else {
                return None;
            };
            let name = |it: &Value| {
                let name = it.get("").unwrap_or(it).text().unwrap_or("");
                name.chars().take(128).collect::<String>()
            };
            let data = match biomes.get("data") {
                Some(Value::Longs(data)) => data.iter().copied().take(64).collect(),
                _ => Vec::new(),
            };
            Some((y, (names.iter().take(64).map(name).collect(), data)))
        });
        // The lower of the two is the ground: one counts leaves, the other
        // water.
        let maps = value.get("Heightmaps");
        let made = sections.iter().take(256);
        let tall = made.filter(|section| section.get("block_states").is_some());
        let tall = tall.count() as u32 * PART as u32;
        let heights = |name: &str| match maps.and_then(|maps| maps.get(name)) {
            Some(Value::Longs(data)) => Some(heights(data, tall)),
            _ => None,
        };
        let floor = heights("OCEAN_FLOOR");
        let bare = heights("MOTION_BLOCKING_NO_LEAVES");
        let ground = match (floor, bare) {
            (Some(a), Some(b)) => a.iter().zip(&b).map(|(a, b)| *a.min(b)).collect(),
            (Some(one), None) | (None, Some(one)) => one,
            (None, None) => heights("WORLD_SURFACE")?,
        };
        Some(Part {
            bottom,
            ground,
            biomes: Biomes::Named(biomes.collect()),
            built: Built::all(value),
            reaching: Part::reaching(value),
            mobs: Vec::new(),
            beacons: beacons(value),
        })
    }

    /// One from before 1.18.
    fn old(value: &Value, level: &Value) -> Option<Part> {
        let made = level.get("Status").and_then(Value::text);
        // Later forms of these were unfinished under other names.
        if made.is_some_and(|made| !["full", "fullchunk", "postprocessed"].contains(&plain(made))) {
            return None;
        }
        let biomes = match level.get("Biomes")? {
            Value::Bytes(all) => all.iter().take(256).map(|one| i32::from(*one)).collect(),
            Value::Ints(all) => all.iter().copied().take(1 << 14).collect(),
            _ => return None,
        };
        let maps = level.get("Heightmaps");
        let new = ["MOTION_BLOCKING_NO_LEAVES", "OCEAN_FLOOR", "WORLD_SURFACE"]
            .into_iter()
            .find_map(|name| maps?.get(name));
        let ground = match (new, level.get("HeightMap")) {
            (Some(Value::Longs(data)), _) => heights(data, 0),
            (_, Some(Value::Ints(all))) => all.iter().copied().take(256).collect(),
            _ => return None,
        };
        Some(Part {
            bottom: 0,
            ground,
            biomes: Biomes::Numbered(biomes),
            built: Built::all(value),
            reaching: Part::reaching(value),
            mobs: found(level),
            beacons: beacons(level),
        })
    }

    fn reaching(value: &Value) -> Vec<(i32, i32)> {
        let mut reaching = Vec::new();
        let references = structures(value).and_then(|all| all.get("References"));
        if let Some(Value::Map(all)) = references {
            for (_, places) in all {
                if let Value::Longs(places) = places {
                    let place = |at: &i64| (*at as i32, (*at >> 32) as i32);
                    reaching.extend(places.iter().take(64).map(place));
                }
                if reaching.len() > MOST_REACHING {
                    break;
                }
            }
        }
        reaching
    }

    /// The level of the ground's top block.
    fn ground(&self, x: i32, z: i32) -> Option<i32> {
        let at = z.rem_euclid(PART) * PART + x.rem_euclid(PART);
        let up = self.ground.get(at as usize)?;
        Some(self.bottom.saturating_add(up.saturating_sub(1)))
    }

    fn biome(&self, x: i32, y: i32, z: i32) -> Option<&str> {
        let quarter = |at: i32| at.rem_euclid(PART) / 4;
        let sections = match &self.biomes {
            Biomes::Named(sections) => sections,
            Biomes::Numbered(all) => {
                let at = if all.len() == 256 {
                    z.rem_euclid(PART) * PART + x.rem_euclid(PART)
                } else {
                    let up = (y / 4).clamp(0, (all.len() as i32 / 16 - 1).max(0));
                    (up * 4 + quarter(z)) * 4 + quarter(x)
                };
                return numbered(*all.get(at as usize)?);
            }
        };
        let numbers = || sections.keys().copied();
        let section = y.div_euclid(PART).clamp(numbers().min()?, numbers().max()?);
        let (names, data) = sections.get(&section)?;
        let at = (quarter(y) * 4 + quarter(z)) * 4 + quarter(x);
        let kind = match names.len() {
            0 => return None,
            1 => 0,
            many => {
                let bits = usize::BITS - (many - 1).leading_zeros();
                let each = i64::BITS / bits;
                let number = *data.get(at as usize / each as usize)? as u64;
                let kind = number >> (at as u32 % each * bits) & ((1 << bits) - 1);
                usize::try_from(kind).ok()?
            }
        };
        names.get(kind).map(String::as_str)
    }
}

/// How high each of a part's 256 columns goes, from numbers of nine bits, or
/// more in a world made taller: `tall` is how many blocks that has, if it's
/// known.
fn heights(data: &[i64], tall: u32) -> Vec<i32> {
    // Before 1.16 one could start in one number and end in the next.
    if data.len() == 36 {
        let one = |at: usize| {
            let (long, shift) = (at * 9 / 64, at * 9 % 64);
            let high = match data.get(long + 1) {
                Some(next) if shift > 64 - 9 => (*next as u64) << (64 - shift),
                _ => 0,
            };
            ((data[long] as u64 >> shift | high) & 0x1ff) as i32
        };
        return (0..256).map(one).collect();
    }
    let bits = (4..=16)
        .find(|bits| 256usize.div_ceil(64 / bits) >= data.len())
        .filter(|_| !data.is_empty());
    // Eleven and twelve bits fill as many numbers.
    let own = (u32::BITS - tall.leading_zeros()) as usize;
    let own = Some(own).filter(|own| {
        let fits = (1..=16).contains(own);
        fits && 256usize.div_ceil(64 / own) == data.len()
    });
    // Else the first that fill as many as there are, or the usual nine.
    let bits = own.unwrap_or_else(|| {
        bits.map_or(9, |first| {
            (first..=16)
                .take_while(|bits| 256usize.div_ceil(64 / bits) == data.len())
                .find(|bits| *bits == 9)
                .unwrap_or(first)
        })
    });
    let each = 64 / bits;
    let one = |at: usize| {
        let number = data.get(at / each).copied().unwrap_or(0) as u64;
        (number >> (at % each * bits) & ((1 << bits) - 1)) as i32
    };
    (0..256).map(one).collect()
}

/// The lit beacons in a part of the world.
fn beacons(part: &Value) -> Vec<([i32; 3], Beacon)> {
    let all = part.get("block_entities").or(part.get("TileEntities"));
    let Some(Value::List(all)) = all else {
        return Vec::new();
    };
    let lit = |it: &Value| {
        let name = plain(it.get("id")?.text()?);
        let number = |name| i32::try_from(it.get(name)?.number()?).ok();
        let steps = u8::try_from(number("Levels")?).ok()?.min(4);
        let place = [number("x")?, number("y")?, number("z")?];
        let is = name.eq_ignore_ascii_case("beacon") && steps > 0;
        (is && place[1].unsigned_abs() < 1 << 16).then_some((steps, place))
    };
    let one = |(steps, place): (u8, [i32; 3])| {
        let [x, y, z] = place;
        let metal = match block(part, [x, y - 1, z]).map(plain) {
            Some("gold_block") => Metal::Gold,
            Some("emerald_block") => Metal::Emerald,
            Some("diamond_block") => Metal::Diamond,
            Some("netherite_block") => Metal::Netherite,
            _ => Metal::Iron,
        };
        // Each pane of glass over it is mixed evenly into what's below.
        let mut beam = None;
        for up in 1..=PART * 24 {
            let name = block(part, [x, y + up, z]).map_or("", plain);
            let glass = name
                .strip_suffix("_stained_glass")
                .or(name.strip_suffix("_stained_glass_pane"));
            if let Some(of) = glass.and_then(mobs::dye) {
                let of = mobs::DYES[usize::from(of) % 16];
                beam = Some(beam.map_or(of, |under| mobs::mix(under, of, 0.5)));
            }
        }
        let beam = beam.unwrap_or(0xf4fbff);
        (place, Beacon { steps, metal, beam })
    };
    // Nobody has more than a few worth looking at.
    all.iter().filter_map(lit).take(8).map(one).collect()
}

/// A block's name, in a part of a world since 1.13.
fn block(part: &Value, [x, y, z]: [i32; 3]) -> Option<&str> {
    let Value::List(sections) = part.get("sections").or(part.get("Sections"))? else {
        return None;
    };
    let level = i64::from(y.div_euclid(PART));
    let own = |it: &&Value| it.get("Y").and_then(Value::number) == Some(level);
    let section = sections.iter().take(256).find(own)?;
    let states = section.get("block_states").unwrap_or(section);
    let Value::List(names) = states.get("palette").or(states.get("Palette"))? else {
        return None;
    };
    let which = match states.get("data").or(states.get("BlockStates")) {
        Some(Value::Longs(data)) if names.len() > 1 => {
            let [x, y, z] = [x, y, z].map(|it| it.rem_euclid(PART) as usize);
            let at = y * 256 + z * 16 + x;
            let bits = (usize::BITS - (names.len() - 1).leading_zeros()).max(4) as usize;
            let each = 64 / bits;
            // Before 1.16 one could start in one number and end in the next.
            let (long, shift) = match data.len() == 4096usize.div_ceil(each) {
                true => (at / each, at % each * bits),
                false => (at * bits / 64, at * bits % 64),
            };
            let low = *data.get(long)? as u64 >> shift;
            let high = match shift + bits > 64 {
                true => (*data.get(long + 1)? as u64) << (64 - shift),
                false => 0,
            };
            ((low | high) & ((1 << bits) - 1)) as usize
        }
        _ => 0,
    };
    let of = names.get(which)?;
    let of = of.get("").unwrap_or(of);
    of.text()
        .or_else(|| of.get("Name").or(of.get("id"))?.text())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Samples eight blocks apart, each of the place `of` says is there.
    fn round(of: impl Fn(f32, f32) -> Place) -> Vec<Seen> {
        let mut all = Vec::new();
        for south in -13..=13 {
            for east in -13..=13 {
                let (east, south) = (east as f32 * 8., south as f32 * 8.);
                let place = of(east, south);
                all.push(Seen { place, east, south });
            }
        }
        all
    }

    #[test]
    fn another_place_shows_only_where_its_close() {
        let split = |at: f32| {
            let all = round(|east, _| {
                if east > at {
                    Place::Cherry
                } else {
                    Place::Plains
                }
            });
            around(Place::Plains, &all)
        };
        let close = split(16.);
        assert_eq!(close.beside, Some((Place::Cherry, false)));
        let far = split(60.);
        assert_eq!((far.beside, far.beyond), (None, Some(Place::Cherry)));
        let further = split(150.);
        assert_eq!((further.beside, further.beyond), (None, None));
    }

    #[test]
    fn a_corner_of_another_place_is_left_out() {
        let all = round(|east, south| match east == 40. && south == 0. {
            true => Place::Desert,
            false => Place::Plains,
        });
        assert_eq!(around(Place::Plains, &all).beside, None);
    }

    #[test]
    fn a_river_is_water_and_not_a_place() {
        let all = round(|east, _| match east.abs() < 9. {
            true => Place::River,
            false if east < 0. => Place::Taiga,
            false => Place::Meadow,
        });
        let scene = around(Place::River, &all);
        assert!(scene.water);
        assert!(matches!(scene.here, Place::Taiga | Place::Meadow));
        assert!(scene.beside.is_some_and(|(place, _)| place != scene.here));
        let shore = round(|east, _| {
            if east > 24. {
                Place::Ocean
            } else {
                Place::Beach
            }
        });
        let scene = around(Place::Beach, &shore);
        assert_eq!(
            (scene.here, scene.beside, scene.water),
            (Place::Beach, None, true)
        );
    }

    #[test]
    fn a_part_from_an_old_world() {
        let part = |of: Vec<(&str, Value)>| {
            let of = of.into_iter().map(|(name, of)| (name.to_owned(), of));
            Value::Map(of.collect())
        };
        let mut biomes = vec![1; 256];
        biomes[2 * 16 + 5] = 2;
        let level = part(vec![
            ("Biomes", Value::Bytes(biomes)),
            ("HeightMap", Value::Ints(vec![64; 256])),
        ]);
        let part = Part::of(&part(vec![("Level", level)])).unwrap();
        assert_eq!(part.ground(5, 2), Some(63));
        assert_eq!(part.biome(5, 63, 2), Some("desert"));
        assert_eq!(part.biome(6, 63, 2), Some("plains"));
        assert_eq!(numbered(149), Some("jungle"));
        assert_eq!(numbered(255), None);
    }

    #[test]
    fn days_that_show() {
        let on = |days: i64| feast(days * 86_400_000 + 60);
        // December 24, 2026, two days on, and three.
        assert_eq!(on(20_811), Some(Feast::Lights));
        assert_eq!(on(20_813), Some(Feast::Lights));
        assert_eq!(on(20_814), None);
        assert_eq!(on(20_810), None);
        // October 31, 2026 and 2028.
        assert_eq!(on(20_757), Some(Feast::Pumpkins));
        assert_eq!(on(21_488), Some(Feast::Pumpkins));
        // May 17 of the same years.
        assert_eq!(on(20_590), Some(Feast::Birthday));
        assert_eq!(on(21_321), Some(Feast::Birthday));
        assert_eq!(on(20_591), None);
    }

    #[test]
    fn names_the_game_knows() {
        let called = |of: &str, name: &str| {
            let place = [1., 64., 1.].map(Value::Double).to_vec();
            let mob = map(vec![
                ("id", Value::Text(format!("minecraft:{of}"))),
                ("Pos", Value::List(place)),
                ("CustomName", Value::Text(name.to_owned())),
            ]);
            Found::of(&mob).unwrap().mob
        };
        for name in ["Toast", "{\"text\":\"Toast\"}", "\"Toast\""] {
            assert!(called("rabbit", name).kind.is("toast"));
        }
        assert!(called("cow", "Toast").kind.is("cow"));
        assert_eq!(called("sheep", "jeb_").trick, Some(Trick::Rainbow));
        assert_eq!(called("cow", "Grumm").trick, Some(Trick::Upturned));
        let old = called("cow", "{\"text\":\"Dinnerbone\"}");
        assert_eq!(old.trick, Some(Trick::Upturned));
    }

    fn map(of: Vec<(&str, Value)>) -> Value {
        Value::Map(
            of.into_iter()
                .map(|(name, of)| (name.to_owned(), of))
                .collect(),
        )
    }

    fn zipped(value: &Value) -> Vec<u8> {
        let mut out = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        std::io::Write::write_all(&mut out, &nbt::write(value)).unwrap();
        out.finish().unwrap()
    }

    /// A world of one part, with a village and a cow, the part's bytes
    /// passed through `change`.
    fn world(name: &str, change: impl Fn(&mut Vec<u8>)) -> PathBuf {
        let home = std::env::temp_dir().join(format!("worldart-{}-{name}", std::process::id()));
        std::fs::create_dir_all(home.join("region")).unwrap();
        let level = map(vec![
            ("SpawnX", Value::Int(4)),
            ("SpawnY", Value::Int(70)),
            ("SpawnZ", Value::Int(4)),
            ("DayTime", Value::Long(6000)),
        ]);
        std::fs::write(home.join("level.dat"), zipped(&map(vec![("Data", level)]))).unwrap();
        let piece = map(vec![("BB", Value::Ints(vec![2, 64, 2, 12, 72, 12]))]);
        let start = map(vec![("Children", Value::List(vec![piece]))]);
        let starts = map(vec![("minecraft:village_plains", start)]);
        let near = Value::Longs(vec![0, i64::MAX, i64::MIN]);
        let names = Value::List(vec![Value::Text("minecraft:plains".to_owned())]);
        let section = map(vec![
            ("Y", Value::Byte(4)),
            ("biomes", map(vec![("palette", names)])),
        ]);
        let row = 65 * (0..7).map(|at| 1i64 << (at * 9)).sum::<i64>();
        let part = map(vec![
            ("Status", Value::Text("minecraft:full".to_owned())),
            ("yPos", Value::Int(0)),
            ("sections", Value::List(vec![section])),
            (
                "Heightmaps",
                map(vec![("OCEAN_FLOOR", Value::Longs(vec![row; 37]))]),
            ),
            (
                "structures",
                map(vec![
                    ("starts", starts),
                    ("References", map(vec![("minecraft:village_plains", near)])),
                ]),
            ),
        ]);
        let mut bytes = nbt::write(&part);
        change(&mut bytes);
        let mut file = vec![0; 8192];
        file[2] = 2;
        file[3] = 1;
        file.extend((bytes.len() as u32 + 1).to_be_bytes());
        file.push(3);
        file.extend(bytes);
        std::fs::write(home.join("region/r.0.0.mca"), file).unwrap();
        home
    }

    #[test]
    fn a_world_is_read_from_its_files() {
        let home = world("whole", |_| {});
        let scene = read(&home, &home, 0).unwrap().unwrap();
        assert_eq!(scene.here, Place::Plains);
        assert_eq!(
            scene.things,
            [(
                Thing::Village(crate::pictures::place::Look::Oak),
                Place::Plains
            )]
        );
        assert_eq!(read(&home, &home, 0).unwrap().unwrap(), scene);
        std::fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn a_beacon_shines_through_its_glass() {
        let text = |of: &str| Value::Text(of.to_owned());
        let named = |of: &str| map(vec![("Name", text(of))]);
        // At 1, 64, 2: gold under it, and glass right over it and two up.
        let names = [
            "air",
            "gold_block",
            "beacon",
            "red_stained_glass",
            "white_stained_glass_pane",
        ];
        let at = |y: usize| y * 256 + 2 * 16 + 1;
        let mut data = vec![0i64; 256];
        for (y, which) in [(0, 2i64), (1, 3), (3, 4)] {
            data[at(y) / 16] |= which << (at(y) % 16 * 4);
        }
        let section = |y, names: Vec<Value>, data| {
            let states = map(vec![
                ("palette", Value::List(names)),
                ("data", Value::Longs(data)),
            ]);
            map(vec![("Y", Value::Byte(y)), ("block_states", states)])
        };
        let part = |steps| {
            let beacon = map(vec![
                ("id", text("minecraft:beacon")),
                ("x", Value::Int(1)),
                ("y", Value::Int(64)),
                ("z", Value::Int(2)),
                ("Levels", Value::Int(steps)),
            ]);
            let all = names.map(|name| text(&format!("minecraft:{name}")));
            map(vec![
                ("block_entities", Value::List(vec![beacon])),
                (
                    "sections",
                    Value::List(vec![
                        section(3, vec![named("minecraft:gold_block")], Vec::new()),
                        section(4, all.to_vec(), data.clone()),
                    ]),
                ),
            ])
        };
        let beam = mobs::mix(mobs::DYES[14], mobs::DYES[0], 0.5);
        let lit = Beacon {
            steps: 3,
            metal: Metal::Gold,
            beam,
        };
        assert_eq!(beacons(&part(3)), [([1, 64, 2], lit)]);
        assert_eq!(beacons(&part(0)), []);
        assert_eq!(
            block(&part(3), [1, 65, 2]),
            Some("minecraft:red_stained_glass")
        );
    }

    #[test]
    fn damage_gives_another_picture_or_none() {
        let mut chance = crate::pictures::scene::Chance::new(5);
        for _ in 0..1500 {
            let hits: Vec<(i32, i32)> = (0..chance.from(1, 5))
                .map(|_| (chance.from(0, 1 << 20), chance.from(0, 3)))
                .collect();
            let home = world("damaged", |bytes| {
                for (at, how) in &hits {
                    let at = *at as usize % bytes.len();
                    bytes[at] = [0, 0x7f, 0x80, 0xff][*how as usize];
                }
            });
            if let Ok(Some(scene)) = read(&home, &home, 0) {
                crate::pictures::art::paint(&scene, 90, 50, 1.);
            }
        }
        std::fs::remove_dir_all(world("damaged", |_| {})).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_world_isnt_followed() {
        let (home, other) = (world("links", |_| {}), world("linked", |_| {}));
        std::fs::remove_dir_all(home.join("region")).unwrap();
        std::os::unix::fs::symlink(other.join("region"), home.join("region")).unwrap();
        assert_eq!(read(&home, &home, 0).unwrap(), None);
        std::fs::remove_dir_all(home).unwrap();
        std::fs::remove_dir_all(other).unwrap();
    }

    #[test]
    fn heights_are_nine_bits() {
        let mut data = vec![0; 37];
        data[0] = 100 | 141 << 9;
        let all = heights(&data, 0);
        assert_eq!((all[0], all[1], all.len()), (100, 141, 256));
        // As 1.13 to 1.15 have them, with none left out between.
        let mut data = vec![0u64; 36];
        for at in 0..256 {
            let (long, shift) = (at * 9 / 64, at * 9 % 64);
            data[long] |= (at as u64 + 200) << shift;
            if shift > 55 {
                data[long + 1] |= (at as u64 + 200) >> (64 - shift);
            }
        }
        let data: Vec<i64> = data.into_iter().map(u64::cast_signed).collect();
        assert_eq!(heights(&data, 0), (200..456).collect::<Vec<_>>());
        // As a world 2500 blocks tall has them: twelve bits, five to a number.
        let mut data = vec![0i64; 52];
        for at in 0..256 {
            data[at / 5] |= (at as i64 + 2100) << (at % 5 * 12);
        }
        assert_eq!(heights(&data, 2500), (2100..2356).collect::<Vec<_>>());
    }

    /// Counted before they're looked into: they may all be nowhere.
    #[test]
    fn beacons_without_end_take_no_time() {
        let entry = |y: i64| {
            map(vec![
                ("id", Value::Text("minecraft:beacon".into())),
                ("Levels", Value::Int(4)),
                ("x", Value::Int(1)),
                ("y", Value::Int(y as _)),
                ("z", Value::Int(1)),
            ])
        };
        let far = i64::from(i32::MAX) - 383;
        let some = (0..80_000).map(|_| entry(far)).chain([entry(70)]);
        let sections = (0..250_000).map(|_| map(vec![("Y", Value::Int(300))]));
        let part = map(vec![
            ("block_entities", Value::List(some.collect())),
            ("sections", Value::List(sections.collect())),
        ]);
        let began = std::time::Instant::now();
        assert_eq!(beacons(&part).len(), 1);
        assert!(began.elapsed().as_secs() < 5);
    }

    #[test]
    fn a_part_says_only_so_much() {
        let map = |of: Vec<(String, Value)>| Value::Map(of);
        let piece = map(vec![("BB".into(), Value::Ints(vec![0, 60, 0, 9, 70, 9]))]);
        let start = map(vec![("Children".into(), Value::List(vec![piece]))]);
        let starts = (0..5000).map(|at| (format!("village_{at}"), start.clone()));
        let far = (0..5000).map(|at| (format!("village_{at}"), Value::Longs(vec![at; 100])));
        let all = map(vec![
            ("starts".into(), map(starts.collect())),
            ("References".into(), map(far.collect())),
        ]);
        let part = map(vec![("structures".into(), all)]);
        assert_eq!(Built::all(&part).len(), MOST_BUILT);
        assert!(Part::reaching(&part).len() <= MOST_REACHING + 64);
    }

    #[test]
    fn a_name_goes_no_further_than_the_save() {
        let home = std::env::temp_dir();
        let old = home.join("region");
        assert_eq!(region(&home, "minecraft:../../etc"), old);
        assert_eq!(
            region(&home, "minecraft:the_nether"),
            home.join("DIM-1/region")
        );
    }
}
