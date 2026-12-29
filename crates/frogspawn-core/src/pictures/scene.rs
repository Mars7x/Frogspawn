//! Lays a world's picture out in blocks: the hills far off, the land behind,
//! and the land the player is on, cut through so its ground shows.

use crate::pictures::builds::{self, Site};
use crate::pictures::mobs::Mob;
use crate::pictures::place::{Block, Form, Place, Realm, Thing};

/// What a picture is of.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    /// Where the player is.
    pub here: Place,
    /// Another kind of place close enough to walk to at once, and whether
    /// it's to the left.
    pub beside: Option<(Place, bool)>,
    /// One that would be seen in the distance.
    pub beyond: Option<Place>,
    /// Water, or lava, close by.
    pub water: bool,
    /// What's built close by, the nearest first, and which of the places
    /// shown it stands in.
    pub things: Vec<(Thing, Place)>,
    /// The dragon over its isle, and mobs with names the game plays tricks
    /// on. No others are drawn.
    pub mobs: Vec<Mob>,
    /// The time of day as the game counts it: 0 is dawn, 6000 noon, and
    /// 24000 the next dawn.
    pub hour: f32,
    /// It's raining, or snowing where it's cold.
    pub wet: bool,
    /// How many days the world has seen, for its moon.
    pub day: u32,
    pub feast: Option<Feast>,
    /// Its players have one life each: its moon is red.
    pub hardcore: bool,
    /// So far out that the land came apart, as it once did there.
    pub far_out: bool,
    /// No two seeds make the same picture.
    pub seed: u64,
}

impl Scene {
    /// A frog has come to the water, as one does now and then in a swamp.
    pub(crate) fn has_frog(&self) -> bool {
        matches!(self.here, Place::Swamp | Place::Mangrove) && self.seed % 6 == 1
    }

    /// A pink sheep is about, as seldom as in the game.
    pub(crate) fn has_pink_sheep(&self) -> bool {
        self.here.land().top.form() == Form::Grass && self.seed % 611 == 5
    }
}

/// Days of the year that show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feast {
    /// The three days the game wraps its chests.
    Lights,
    Pumpkins,
    /// The game's own: May 17.
    Birthday,
}

/// Numbers that look like chance, the same ones for the same seed.
pub(crate) struct Chance(u64);

impl Chance {
    pub fn new(seed: u64) -> Chance {
        Chance(seed ^ 0x9e37_79b9_7f4a_7c15)
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut it = self.0;
        it = (it ^ (it >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        it = (it ^ (it >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        it ^ (it >> 31)
    }

    /// From 0 up to 1.
    pub fn part(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// From `least` to `most`, either included.
    pub fn from(&mut self, least: i32, most: i32) -> i32 {
        let span = (most - least).max(0) as u64 + 1;
        least + (self.next() % span) as i32
    }

    /// So many times of 100.
    pub fn percent(&mut self, of: u32) -> bool {
        self.next() % 100 < u64::from(of)
    }

    pub fn side(&mut self) -> i32 {
        if self.percent(50) { 1 } else { -1 }
    }

    pub fn of<T: Copy>(&mut self, all: &[T]) -> Option<T> {
        match all.len() {
            0 => None,
            many => Some(all[(self.next() % many as u64) as usize]),
        }
    }
}

/// Blocks in columns and rows, from the top left.
pub(crate) struct Layer {
    /// How wide a block is drawn, in pixels.
    pub block: usize,
    pub wide: i32,
    pub tall: i32,
    cells: Vec<Block>,
    /// The row each column's ground starts in.
    pub tops: Vec<i32>,
    /// How far it fades into the sky.
    pub haze: f32,
    /// The row its water starts in.
    pub sea: Option<i32>,
    /// Trees have snow on them.
    pub snowy: bool,
    pub carts: Vec<(i32, i32)>,
    /// Rails: from where, and how far.
    pub rails: Vec<(i32, i32, i32)>,
    pub feast: Option<Feast>,
    /// Where lights hang.
    pub strings: Vec<(i32, i32)>,
    /// Where smoke rises.
    pub smoke: Vec<(i32, i32)>,
    /// Beams of light into the sky: from where, and their colour.
    pub beams: Vec<(i32, i32, u32)>,
}

impl Layer {
    fn new(block: usize, width: usize, height: usize, haze: f32) -> Layer {
        let wide = width.div_ceil(block) as i32;
        let tall = height.div_ceil(block) as i32;
        Layer {
            block,
            wide,
            tall,
            cells: vec![Block::Air; (wide * tall) as usize],
            tops: vec![tall; wide as usize],
            haze,
            sea: None,
            snowy: false,
            carts: Vec::new(),
            rails: Vec::new(),
            feast: None,
            strings: Vec::new(),
            smoke: Vec::new(),
            beams: Vec::new(),
        }
    }

    pub fn at(&self, x: i32, y: i32) -> Block {
        match (0..self.wide).contains(&x) && (0..self.tall).contains(&y) {
            true => self.cells[(y * self.wide + x) as usize],
            false => Block::Air,
        }
    }

    pub fn put(&mut self, x: i32, y: i32, block: Block) {
        if (0..self.wide).contains(&x) && (0..self.tall).contains(&y) {
            self.cells[(y * self.wide + x) as usize] = block;
        }
    }

    /// Only where there's nothing.
    pub fn add(&mut self, x: i32, y: i32, block: Block) {
        if matches!(self.at(x, y), Block::Air | Block::Water) {
            self.put(x, y, block);
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, wide: i32, tall: i32, block: Block) {
        for down in 0..tall {
            for along in 0..wide {
                self.put(x + along, y + down, block);
            }
        }
    }

    /// How many blocks of ground are over this one.
    pub fn depth(&self, x: i32, y: i32) -> i32 {
        (y - self.tops[x as usize]).max(0)
    }
}

/// Everything there is to draw.
pub(crate) struct Laid {
    pub layers: Vec<Layer>,
    /// The row of pixels far water starts at, behind the near land.
    pub shore: Option<usize>,
    pub lava: bool,
    /// What of the near land is taken by what's built.
    pub taken: Vec<bool>,
}

/// A gentle line, from about -1 to 1.
fn line(chance: &mut Chance, long: f32, short: f32) -> impl Fn(i32) -> f32 + use<> {
    let turns = [chance.part() * 9., chance.part() * 9., chance.part() * 9.];
    move |x| {
        let x = x as f32;
        (x / long + turns[0]).sin() * 0.6
            + (x / short + turns[1]).sin() * 0.28
            + (x / 2.7 + turns[2]).sin() * 0.12
    }
}

pub(crate) fn lay(scene: &Scene, width: usize, height: usize, scale: f32) -> Laid {
    lay_in(scene, width, height, size_for(scene, width, height, scale))
}

/// The same, in blocks this large.
pub(crate) fn lay_in(scene: &Scene, width: usize, height: usize, block: usize) -> Laid {
    let mut chance = Chance::new(scene.seed);
    let realm = scene.here.realm();
    let sized = |of: f32| ((block as f32 * of).round() as usize).max(2);
    let far = scene.beyond.unwrap_or(scene.here);
    let behind = scene.beside.map_or(scene.here, |(place, _)| place);
    let mut layers = Vec::new();
    match realm {
        Realm::Open => {
            for (place, of, base, rise, haze) in
                [(far, 0.5, 0.56, 0.1, 0.5), (behind, 0.67, 0.65, 0.07, 0.26)]
            {
                // Nothing rises from open sea, unless there's land there.
                if !place.is_sea() && !place.is_river() {
                    let layer = Layer::new(sized(of), width, height, haze);
                    let mut layer = hills(layer, place, block, base, rise, &mut chance);
                    if scene.far_out && haze < 0.4 {
                        let left = far_side(scene);
                        far_lands(&mut layer, place, left, 0.54, &mut chance, |_| true);
                    }
                    layers.push(layer);
                }
            }
        }
        Realm::End => {
            for (of, down, haze) in [(0.5, 0.6, 0.5), (0.67, 0.42, 0.35)] {
                let layer = Layer::new(sized(of), width, height, haze);
                layers.push(islands(layer, scene.here, down, &mut chance));
            }
            if scene.here == Place::DragonIsle {
                let mut layer = Layer::new(sized(0.67), width, height, 0.42);
                builds::far_pillars(&mut layer, &mut chance);
                layers.push(layer);
            }
        }
        Realm::Nether | Realm::Under => {
            for (place, of, base, rise, haze) in [
                (far, 0.5, 0.55, 0.12, 0.6),
                (behind, 0.67, 0.68, 0.08, 0.36),
            ] {
                let layer = Layer::new(sized(of), width, height, haze);
                layers.push(hills(layer, place, block, base, rise, &mut chance));
            }
        }
    }
    let mut near = Layer::new(block, width, height, 0.);
    near.feast = scene.feast;
    let (near, taken) = self::near(scene, near, &mut chance);
    let shore = near.sea.filter(|_| realm != Realm::Under).map(|sea| {
        let row = sea as f32 - if scene.here.is_sea() { 1.6 } else { 0.9 };
        (row.max(1.) * block as f32) as usize
    });
    // A beacon there's no room for still shows over the land behind.
    let beacon = scene.things.iter().find_map(|(thing, _)| match thing {
        Thing::Beacon(beacon) => Some(beacon.beam),
        _ => None,
    });
    if let Some(of) = beacon.filter(|_| near.beams.is_empty())
        && let Some(behind) = layers.last_mut()
    {
        let x = (behind.wide as f32 * (0.3 + chance.part() * 0.45)) as i32;
        let top = behind.tops.get(x as usize).copied().unwrap_or(0);
        behind.beams.push((x, top, of));
    }
    layers.push(near);
    Laid {
        layers,
        shore,
        lava: realm == Realm::Nether,
        taken,
    }
}

/// Blocks as big as leave room for what's shown.
fn size_for(scene: &Scene, width: usize, height: usize, scale: f32) -> usize {
    let points = height as f32 / scale;
    let rows = if points < 220. { 19. } else { 25. };
    let mut block = (height as f32 / rows).round().max(4.);
    let ground = if scene.here.is_sea() { 0.55 } else { 0.62 };
    let pond = (scene.water || scene.here.is_shore()) && !scene.here.is_sea();
    let across = if pond { 0.7 } else { 0.85 };
    for (thing, _) in &scene.things {
        let (wide, tall) = builds::room(*thing);
        // All of a monument is under water.
        let ground = if *thing == Thing::Monument {
            0.27
        } else {
            ground
        };
        block = block
            .min(width as f32 * across / wide as f32)
            .min(height as f32 * ground / tall as f32);
    }
    // Thin things are drawn in sixths.
    let least = (4. * scale).max(3.);
    ((block / 2.).floor() * 2.).max(least) as usize
}

fn hills(
    mut layer: Layer,
    place: Place,
    near: usize,
    base: f32,
    rise: f32,
    chance: &mut Chance,
) -> Layer {
    let land = place.land();
    let rows = layer.tall as f32;
    let steep = place.steep();
    let wave = line(chance, 13., 5.);
    let peaks = steep > 1.6;
    let apart = chance.part() * 3.;
    let step = near as f32 * 7.5 / layer.block as f32;
    let ground: Vec<i32> = (0..layer.wide)
        .map(|x| {
            let up = if peaks {
                // One summit after another, each its own height.
                let along = x as f32 / step + apart;
                let which = along.floor() as i64;
                let tall = 0.45 + ((which * 37 + 11).rem_euclid(17)) as f32 / 26.;
                let point = 1. - (along.fract() * 2. - 1.).abs();
                point * tall * steep * 1.3 + wave(x) * 0.25
            } else {
                wave(x) * steep
            };
            ((base - rise * up) * rows).round().max(1.) as i32
        })
        .collect();
    layer.snowy = place.is_snowy();
    layer.tops.clone_from(&ground);
    let bottom = (base * rows) as i32;
    for (x, &top) in ground.iter().enumerate() {
        let x = x as i32;
        for y in top..layer.tall {
            let down = y - top;
            let kind = if place == Place::SnowyPeaks {
                let cap = 2 + (x * 7).rem_euclid(3) + (bottom - top).max(0) / 4;
                if down < cap {
                    Block::Snow
                } else {
                    Block::Stone
                }
            } else {
                ground_at(place, &land, down, y, x)
            };
            layer.put(x, y, kind);
        }
    }
    let mut x = chance.from(1, 4);
    while x < layer.wide {
        let top = ground[x as usize];
        let low = !peaks || top >= bottom;
        if let Some((tree, often)) = chance.of(land.trees)
            && low
            && chance.percent(often)
        {
            builds::tree(tree, &mut layer, x, top, chance);
        }
        x += chance.from(4, 7);
    }
    layer
}

fn ground_at(
    place: Place,
    land: &crate::pictures::place::Land,
    down: i32,
    y: i32,
    x: i32,
) -> Block {
    const BANDS: [Block; 8] = [
        Block::Terracotta,
        Block::PaleClay,
        Block::Terracotta,
        Block::DarkClay,
        Block::Terracotta,
        Block::Terracotta,
        Block::PaleClay,
        Block::RedSand,
    ];
    let banded = matches!(
        place,
        Place::Badlands | Place::ErodedBadlands | Place::WoodedBadlands
    );
    let soil =
        3 + i32::from((x as f32 * 1.7).sin() > 0.35) + i32::from((x as f32 * 0.5).sin() > 0.6);
    match down {
        0 => land.top,
        _ if banded => BANDS[y.rem_euclid(8) as usize],
        _ if down < soil => land.under,
        _ => land.rock,
    }
}

/// Islands of the End, floating far off.
fn islands(mut layer: Layer, place: Place, down: f32, chance: &mut Chance) -> Layer {
    for part in 0..(layer.wide / 60).max(1) {
        let middle = part * 60 + chance.from(4, 56).min(layer.wide - 4);
        let top = (layer.tall as f32 * down) as i32 + chance.from(-3, 4);
        let half = chance.from(5, 11);
        for along in -half..=half {
            let share = along as f32 / half as f32;
            let deep = (1. - share * share) * half as f32 * 0.45 + chance.part();
            for y in 0..deep.round() as i32 {
                layer.put(middle + along, top + y, Block::EndStone);
            }
        }
        if place == Place::EndHighlands && chance.percent(70) {
            builds::tree(
                crate::pictures::place::Tree::Chorus,
                &mut layer,
                middle,
                top,
                chance,
            );
        }
    }
    layer
}

/// The land the player is on.
fn near(scene: &Scene, mut layer: Layer, chance: &mut Chance) -> (Layer, Vec<bool>) {
    let here = scene.here;
    let realm = here.realm();
    let (wide, tall) = (layer.wide, layer.tall);
    let rows = tall as f32;
    let sea_place = here.is_sea();
    let sea = (rows * if sea_place { 0.56 } else { 0.74 }).round() as i32;
    let level = (rows * if sea_place { 0.86 } else { 0.66 }).round();
    let wet = (scene.water || sea_place || here.is_river() || here.is_shore() || scene.has_frog())
        && realm != Realm::End;
    if wet {
        layer.sea = Some(sea);
    }
    let icy = here.is_snowy();
    let largest = scene
        .things
        .iter()
        .map(|(thing, _)| builds::room(*thing).0)
        .max();
    // Beside something wide there's no room for more land.
    let beside = scene
        .beside
        .filter(|_| largest.is_none_or(|most| (most as f32) < wide as f32 * 0.55));
    let left = beside.map_or_else(|| chance.percent(50), |(_, left)| left);
    let edge = match (beside.is_some(), left) {
        (true, true) => 0.3 + chance.part() * 0.08,
        (true, false) => 0.62 + chance.part() * 0.08,
        (false, true) => 0.12,
        (false, false) => 0.88,
    };
    // Clear of what's to press at the right, and the name at the left.
    let edge = match scene.has_frog() && beside.is_none() {
        true => 0.6,
        false => edge,
    };
    let afloat = scene
        .things
        .iter()
        .any(|(thing, _)| *thing == Thing::Shipwreck)
        && !sea_place
        && !here.is_shore();
    let pool = if here.is_river() {
        0.2
    } else if afloat {
        (12.5 / wide as f32).max(0.1)
    } else {
        0.095
    };
    let wave = line(chance, 15., 6.);
    let mut places = vec![here; wide as usize];
    let mut ground = vec![0; wide as usize];
    for x in 0..wide {
        let share = x as f32 / wide as f32;
        // Where two meet, each has some of the other's.
        let mixed = (chance.part() - 0.5) * if sea_place { 0. } else { 0.07 };
        if let Some((place, _)) = beside
            && (share < edge + mixed) == left
        {
            places[x as usize] = place;
        }
        let place = places[x as usize];
        let mut row = level - wave(x) * rows * 0.055 * place.steep().min(1.8);
        if sea_place && !place.is_sea() {
            // The shore comes up out of the water.
            let far = if left { edge - share } else { share - edge };
            let up = (far * wide as f32 / 7.).clamp(0., 1.);
            row -= (rows * 0.34) * up;
        } else if wet && !sea_place {
            let away = (share - edge).abs();
            if away < pool {
                let deep = (away / pool * std::f32::consts::FRAC_PI_2).cos();
                row = row.max(sea as f32 - 1.) + rows * 0.2 * deep.powf(0.7);
            } else {
                // Only there is it under water.
                row = row.min(sea as f32 - 1.);
            }
        }
        ground[x as usize] = row.round() as i32;
    }
    let sites = sites(scene, &mut layer, &places, &mut ground, chance);
    // No cliffs right beside what's built.
    let used = |x: i32| {
        let near = |site: &Site| (site.x - 1..site.x + site.wide + 1).contains(&x);
        sites.iter().any(near)
    };
    for x in 1..wide {
        let (at, before) = (x as usize, x as usize - 1);
        let step = ground[at] - ground[before];
        if !used(x) && used(x - 1) && step.abs() > 2 {
            ground[at] = ground[before] + step.signum();
        }
    }
    layer.tops.clone_from(&ground);
    let water = match realm {
        Realm::Nether => Block::Lava,
        _ => Block::Water,
    };
    for x in 0..wide {
        let place = places[x as usize];
        let land = place.land();
        let top = ground[x as usize];
        let covered = wet && top >= sea;
        let end = if realm == Realm::End {
            let share = (x as f32 / wide as f32 - 0.5) / 0.47;
            let deep = rows * 0.24 * (1. - share * share);
            match deep > 0. {
                true => top + (deep + 1. + chance.part() * 2.) as i32,
                false => top,
            }
        } else {
            tall
        };
        for y in top..end {
            let down = y - top;
            let mut kind = ground_at(place, &land, down, y, x);
            if covered && realm == Realm::Open && !place.is_sea() && down < 4 {
                kind = if icy { Block::Gravel } else { Block::Sand };
            }
            let kind = match (kind, chance.from(0, 99)) {
                (Block::Deep, 0..=4) if place == Place::DeepDark => Block::Sculk,
                (Block::Netherrack, 0..=2) if down > 2 => Block::Magma,
                (kind, _) => kind,
            };
            layer.put(x, y, kind);
        }
        if wet {
            for y in sea..top {
                layer.put(x, y, water);
            }
            if icy && top > sea && realm == Realm::Open {
                layer.put(x, sea, Block::Ice);
            }
        }
    }
    for site in &sites {
        site.build(&mut layer, chance);
    }
    if here == Place::DragonIsle {
        let won = !scene.mobs.iter().any(|mob| mob.kind.is("ender_dragon"));
        builds::isle(&mut layer, &ground, won, chance);
    }
    let wall: Vec<bool> = match scene.far_out && realm == Realm::Open {
        true => far_lands(&mut layer, here, far_side(scene), 0.4, chance, |x| !used(x)),
        false => vec![false; wide as usize],
    };
    let used = |x: i32| used(x) || wall.get(x as usize).copied().unwrap_or(false);
    let taken = (0..wide).map(&used).collect();
    // Trees where there's room, and small things between.
    let mut x = chance.from(1, 3);
    while x < wide - 1 {
        let place = places[x as usize];
        let land = place.land();
        let top = ground[x as usize];
        let dry = !wet || top < sea || place.is_sea();
        let edge_of_end = realm == Realm::End && !(wide / 12..wide - wide / 12).contains(&x);
        let tree = chance.of(land.trees);
        let room = tree.map_or(1, |(tree, _)| builds::reach(tree));
        let clear = (x - room..=x + room + 1).all(|x| !used(x));
        match tree {
            Some((tree, often)) if dry && clear && !edge_of_end && chance.percent(often) => {
                layer.snowy = place.is_snowy();
                builds::tree(tree, &mut layer, x, top, chance);
                x += chance.from(4, 8);
            }
            _ => x += chance.from(1, 3),
        }
    }
    for x in 0..wide {
        let land = places[x as usize].land();
        let top = ground[x as usize];
        let dry = !wet || top < sea || places[x as usize].is_sea();
        if dry
            && !wall[x as usize]
            && chance.percent(42)
            && let Some(small) = chance.of(land.small)
        {
            layer.add(x, top - 1, small);
        }
    }
    if matches!(realm, Realm::Under | Realm::Nether) {
        roof(here, &mut layer, chance);
    }
    (layer, taken)
}

/// What's overhead under the ground, and what hangs from it.
fn roof(place: Place, layer: &mut Layer, chance: &mut Chance) {
    let rock = place.land().rock;
    let wave = line(chance, 8., 4.);
    let rows = layer.tall as f32;
    for x in 0..layer.wide {
        let deep = (rows * (0.1 + wave(x) * 0.07)).round().max(1.) as i32;
        for y in 0..deep {
            layer.put(x, y, rock);
        }
        match place {
            Place::LushCaves if chance.percent(30) => {
                for y in 0..chance.from(1, 4) {
                    layer.add(x, deep + y, Block::HangingVine);
                }
                if chance.percent(25) {
                    layer.add(x, deep, Block::Shroomlight);
                }
            }
            Place::Dripstone if chance.percent(38) => {
                for y in 0..chance.from(1, 4) {
                    layer.add(x, deep + y, Block::Dripstone);
                }
            }
            Place::IceCaves if chance.percent(30) => {
                for y in 0..chance.from(1, 4) {
                    layer.add(x, deep + y, Block::Ice);
                }
            }
            _ if place.realm() == Realm::Nether && chance.percent(7) => {
                layer.put(x, deep, Block::Shroomlight);
            }
            _ => {}
        }
    }
}

/// Where each thing goes, the ground levelled under it.
fn sites(
    scene: &Scene,
    layer: &mut Layer,
    places: &[Place],
    ground: &mut [i32],
    chance: &mut Chance,
) -> Vec<Site> {
    let sea = layer.sea;
    let here = scene.here;
    let land = |of: Place, ground: &[i32]| {
        let fits =
            |x: &usize| places[*x] == of && (of.is_sea() || sea.is_none_or(|sea| ground[*x] < sea));
        let first = (0..places.len()).find(fits)?;
        let last = (0..places.len()).rev().find(fits)?;
        Some((first as i32, last as i32 + 1))
    };
    let mut sites: Vec<Site> = Vec::new();
    let mut things = scene.things.clone();
    things.sort_by_key(|(thing, _)| std::cmp::Reverse(thing.weight()));
    // Nothing's built over the water, but for what sank there.
    let water: Vec<bool> = ground
        .iter()
        .map(|top| sea.is_some_and(|sea| *top >= sea))
        .collect();
    let dry =
        |x: i32, wide: i32| (x..x + wide).all(|x| !water.get(x as usize).copied().unwrap_or(false));
    let free = |sites: &[Site], x: i32, wide: i32| {
        let clear = |site: &Site| x + wide < site.x || site.x + site.wide < x;
        sites.iter().all(clear)
    };
    for (thing, on) in things {
        let Some((start, end)) = land(on, ground) else {
            continue;
        };
        if let Thing::Village(look) = thing {
            let first = sites.is_empty();
            let (from, to) = (start.max(1) + chance.from(0, 2), end.min(layer.wide - 1));
            let mut x = from;
            let mut number = 0;
            let mut church = false;
            while x < to - 4 {
                if number > 0 && layer.wide > 50 && chance.percent(42) {
                    x += chance.from(6, 8);
                }
                let part = builds::village_part(look, number, &mut church, chance);
                if x + part.wide > to {
                    break;
                }
                let wide = part.wide;
                if (first || free(&sites, x, wide)) && (on.is_sea() || dry(x, wide)) {
                    sites.push(Site { x, ..part });
                }
                x += wide + chance.from(3, 5);
                number += 1;
            }
            continue;
        }
        let part = builds::thing_part(thing, here, chance);
        let wide = part.wide;
        if part.floats && sea.is_some() {
            // On the water, which is made wide enough.
            let deepest = (0..layer.wide)
                .max_by_key(|x| ground[*x as usize])
                .unwrap_or(0);
            let x = (deepest - wide / 2).clamp(0, (layer.wide - wide).max(0));
            sites.push(Site { x, ..part });
            continue;
        }
        let room = (end - start - wide).max(0);
        let place =
            |chance: &mut Chance| start + (room as f32 * (0.15 + chance.part() * 0.7)) as i32;
        let tries: Vec<i32> = (0..40)
            .map(|_| place(chance))
            .chain(start..end - wide)
            .collect();
        let clear = |x: &&i32| free(&sites, **x, wide);
        let best = tries
            .iter()
            .find(|x| clear(x) && (on.is_sea() || dry(**x, wide)));
        let spot = best.or_else(|| tries.iter().find(clear)).copied();
        if let Some(x) = spot {
            let x = x.clamp(0, (layer.wide - wide).max(0));
            sites.push(Site { x, ..part });
        }
    }
    for site in &mut sites {
        if site.floats
            && let Some(sea) = sea
        {
            site.ground = sea + 3;
            continue;
        }
        let span = site.x.max(0) as usize..((site.x + site.wide).max(0) as usize).min(ground.len());
        let mut rows = ground[span].to_vec();
        rows.sort_unstable();
        let mut row = rows
            .get(rows.len() / 2)
            .copied()
            .unwrap_or(layer.tall * 2 / 3);
        if let Some(sea) = sea.filter(|_| !here.is_sea()) {
            row = row.min(sea - 1);
        }
        site.ground = row;
        for x in site.x - 1..=site.x + site.wide {
            if let Ok(x) = usize::try_from(x)
                && let Some(ground) = ground.get_mut(x)
            {
                *ground = row;
            }
        }
    }
    sites
}

/// Which side the wall of the Far Lands is on.
fn far_side(scene: &Scene) -> bool {
    (scene.seed >> 7).is_multiple_of(2)
}

/// Stands a sheer wall up to the top of the picture, on one side and over so
/// much of it, all shelves and tunnels. Says where it is.
fn far_lands(
    layer: &mut Layer,
    place: Place,
    left: bool,
    much: f32,
    chance: &mut Chance,
    free: impl Fn(i32) -> bool,
) -> Vec<bool> {
    let land = place.land();
    let (wide, tall) = (layer.wide, layer.tall);
    let share = |x: i32| match left {
        true => x as f32 / wide as f32,
        false => 1. - (x + 1) as f32 / wide as f32,
    };
    let wall: Vec<bool> = (0..wide).map(|x| share(x) < much && free(x)).collect();
    // Of all of the wall, what's hollow: long low tunnels, one over another.
    let mut hollow = vec![false; (wide * tall) as usize];
    let mut row = chance.from(1, 2);
    while row < tall {
        let mut x = -chance.from(0, 6);
        while x < wide {
            let (long, high) = (chance.from(4, 12), chance.from(1, 3));
            for along in 0..long {
                // Rounder at their ends.
                let less = i32::from(along == 0 || along == long - 1);
                for down in less..high {
                    let (x, y) = (x + along, row + down);
                    if (0..wide).contains(&x) && (0..tall).contains(&y) {
                        hollow[(y * wide + x) as usize] = true;
                    }
                }
            }
            x += long + chance.from(2, 6);
        }
        row += chance.from(4, 5);
    }
    for x in (0..wide).filter(|x| wall[*x as usize]) {
        let foot = layer.tops[x as usize].min(layer.sea.unwrap_or(tall));
        let mut down = 9;
        for y in 0..foot.max(0) {
            if hollow[(y * wide + x) as usize] && y < foot - 1 {
                down = 0;
                continue;
            }
            let kind = match down {
                0 => land.top,
                1 | 2 => land.under,
                _ => land.rock,
            };
            layer.put(x, y, kind);
            down += 1;
        }
    }
    wall
}

/// Whether a block hides what's behind it.
pub(crate) fn is_whole(block: Block) -> bool {
    block != Block::Air && !block.form().is_small() && block.form() != Form::Water
}
