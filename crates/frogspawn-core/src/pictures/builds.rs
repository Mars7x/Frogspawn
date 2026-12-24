//! Trees, and what's built: each made afresh, so no two are the same.

use crate::pictures::place::{Beacon, Block, Look, Metal, Place, Thing, Tree};
use crate::pictures::scene::{Chance, Feast, Layer};

type B = Block;

/// Leaves, or anything else roundish, round a middle.
fn round(
    layer: &mut Layer,
    (x, y): (i32, i32),
    (half, tall): (f32, f32),
    of: B,
    chance: &mut Chance,
) {
    for down in -(tall.ceil() as i32)..=tall as i32 {
        for along in -(half.ceil() as i32)..=half as i32 {
            let far = (along as f32 / half).powi(2) + (down as f32 / tall).powi(2);
            if far <= 1. - chance.part() * 0.22 {
                layer.add(x + along, y + down, of);
            }
        }
    }
}

fn trunk(layer: &mut Layer, x: i32, ground: i32, tall: i32, of: B) {
    for up in 1..=tall {
        layer.put(x, ground - up, of);
    }
}

fn hang(layer: &mut Layer, x: i32, y: i32, most: i32, chance: &mut Chance) {
    for down in 0..chance.from(1, most) {
        layer.add(x, y + down, B::HangingVine);
    }
}

/// How far to either side a tree needs clear.
pub(crate) fn reach(tree: Tree) -> i32 {
    match tree {
        Tree::Dark | Tree::Pale | Tree::Jungle | Tree::Iceberg | Tree::Giant => 2,
        _ => 1,
    }
}

pub(crate) fn tree(tree: Tree, layer: &mut Layer, x: i32, ground: i32, chance: &mut Chance) {
    let y = ground;
    // Its top stays in the picture.
    let most = (ground - 3).max(3);
    match tree {
        Tree::Oak => oak(layer, x, y, B::OakLeaf, chance),
        Tree::Autumn => {
            let leaf = if chance.percent(65) {
                B::AutumnLeaf
            } else {
                B::GoldLeaf
            };
            oak(layer, x, y, leaf, chance);
        }
        Tree::Swamp => {
            oak(layer, x, y, B::MangroveLeaf, chance);
            for along in [-2, 2, 3] {
                if chance.percent(65) {
                    hang(layer, x + along, y - 3, 3, chance);
                }
            }
        }
        Tree::Birch | Tree::TallBirch => {
            let more = if tree == Tree::TallBirch { 3 } else { 0 };
            let tall = (chance.from(5, 7) + more).min(most);
            trunk(layer, x, y, tall, B::Birch);
            round(layer, (x, y - tall), (1.9, 2.7), B::BirchLeaf, chance);
        }
        Tree::Spruce => {
            let tall = chance.from(7, 11).min(most);
            trunk(layer, x, y, tall - 1, B::Spruce);
            for down in 0..tall - 1 {
                let half = match down {
                    0 => 0,
                    _ => ((down % 3) as f32 + (down / 3) as f32 * 0.6)
                        .round()
                        .min(3.) as i32,
                };
                for along in -half..=half {
                    layer.add(x + along, y - tall - 1 + down, B::SpruceLeaf);
                }
            }
            snow(layer, x, y - tall - 3, y);
        }
        Tree::Giant => {
            let tall = chance.from(10, 14).min(most);
            trunk(layer, x, y, tall, B::Spruce);
            trunk(layer, x + 1, y, tall, B::Spruce);
            for down in 0..chance.from(5, 8) {
                let half = (down % 3) + down / 4;
                for along in -half..=half + 1 {
                    layer.add(x + along, y - tall - 2 + down, B::SpruceLeaf);
                }
            }
        }
        Tree::Cherry => {
            let (tall, side) = (chance.from(3, 5), chance.side());
            trunk(layer, x, y, tall, B::Cherry);
            layer.put(x + side, y - tall, B::Cherry);
            layer.put(x + 2 * side, y - tall - 1, B::Cherry);
            let half = 2.8 + chance.part() * 0.7;
            round(
                layer,
                (x + 2 * side, y - tall - 2),
                (half, 1.9),
                B::CherryLeaf,
                chance,
            );
            round(
                layer,
                (x - 2 * side, y - tall - 1),
                (2.5, 1.6),
                B::CherryLeaf,
                chance,
            );
            round(layer, (x, y - tall - 3), (2.4, 1.5), B::CherryLeaf, chance);
        }
        Tree::Dark | Tree::Pale => {
            let (leaf, tall) = match tree {
                Tree::Dark => (B::DarkLeaf, chance.from(4, 6)),
                _ => (B::PaleLeaf, chance.from(4, 6)),
            };
            trunk(layer, x, y, tall, B::DarkOak);
            trunk(layer, x + 1, y, tall, B::DarkOak);
            round(layer, (x, y - tall - 1), (4.2, 1.9), leaf, chance);
            round(layer, (x + 1, y - tall - 2), (2.8, 1.8), leaf, chance);
            if tree == Tree::Pale {
                hang(layer, x - 3, y - tall + 1, 3, chance);
                hang(layer, x + 4, y - tall + 1, 3, chance);
            }
        }
        Tree::Jungle => {
            let tall = chance.from(8, 12).min(most);
            trunk(layer, x, y, tall, B::Jungle);
            if chance.percent(50) {
                trunk(layer, x + 1, y, tall, B::Jungle);
            }
            round(layer, (x, y - tall - 1), (4., 1.7), B::JungleLeaf, chance);
            let side = 3 * chance.side();
            round(
                layer,
                (x + side, y - tall + 3),
                (1.8, 1.2),
                B::JungleLeaf,
                chance,
            );
            hang(layer, x - 1, y - tall + 1, 5, chance);
            let side = 3 * chance.side();
            round(layer, (x + side, y - 1), (1.8, 1.2), B::JungleLeaf, chance);
        }
        Tree::BambooStand => {
            for along in [0, 2] {
                let tall = chance.from(5, 10);
                trunk(layer, x + along, y, tall, B::Bamboo);
                layer.add(x + along - 1, y - tall, B::JungleLeaf);
                layer.add(x + along + 1, y - tall - 1, B::JungleLeaf);
                layer.add(x + along, y - tall - 1, B::JungleLeaf);
            }
        }
        Tree::Acacia => {
            let (side, tall) = (chance.side(), chance.from(3, 4));
            trunk(layer, x, y, tall, B::Acacia);
            layer.put(x + side, y - tall - 1, B::Acacia);
            layer.put(x + 2 * side, y - tall - 2, B::Acacia);
            flat(layer, x + 2 * side, y - tall - 3, 3, B::AcaciaLeaf);
            if chance.percent(60) {
                layer.put(x - side, y - tall, B::Acacia);
                flat(layer, x - 2 * side, y - tall - 1, 2, B::AcaciaLeaf);
            }
        }
        Tree::Mangrove => {
            let tall = chance.from(4, 6);
            for along in [-2, 0, 2] {
                layer.put(x + along, y - 1, B::Mangrove);
                layer.put(x + along / 2, y - 2, B::Mangrove);
            }
            for up in 3..=tall + 1 {
                layer.put(x, y - up, B::Mangrove);
            }
            round(layer, (x, y - tall - 2), (3.3, 2.), B::MangroveLeaf, chance);
            hang(layer, x - 3, y - tall - 1, 3, chance);
            hang(layer, x + 3, y - tall - 1, 3, chance);
        }
        Tree::RedCap => {
            let (tall, half) = (chance.from(4, 7), chance.from(2, 3));
            trunk(layer, x, y, tall, B::Stem);
            layer.fill(x - half + 1, y - tall - 2, half * 2 - 1, 1, B::RedCap);
            layer.fill(x - half, y - tall - 1, half * 2 + 1, 1, B::RedCap);
            for along in [-half, half] {
                layer.put(x + along, y - tall, B::RedCap);
                layer.put(x + along, y - tall + 1, B::RedCap);
            }
        }
        Tree::BrownCap => {
            let (tall, half) = (chance.from(3, 6), chance.from(3, 4));
            trunk(layer, x, y, tall, B::Stem);
            layer.fill(x - half, y - tall - 1, half * 2 + 1, 1, B::BrownCap);
            let less = half - chance.from(1, 2);
            layer.fill(x - less, y - tall - 2, less * 2 + 1, 1, B::BrownCap);
        }
        Tree::Cactus => {
            let tall = chance.from(2, 4);
            trunk(layer, x, y, tall, B::Cactus);
            if tall > 2 {
                let side = chance.side();
                layer.put(x + side, y - 2, B::Cactus);
                layer.put(x + side, y - 3, B::Cactus);
            }
        }
        Tree::Spike => cone(layer, x, y, chance.from(4, 12), 4, B::Ice),
        Tree::Spire => {
            let tall = chance.from(4, 10);
            for up in 0..tall {
                let half = (tall - up) / 5;
                let band = [B::Terracotta, B::PaleClay, B::Terracotta, B::DarkClay];
                let of = band[(y - up).rem_euclid(4) as usize];
                layer.fill(x - half, y - up - 1, half * 2 + 1, 1, of);
            }
        }
        Tree::Drip => cone(layer, x, y, chance.from(1, 5), 3, B::Dripstone),
        Tree::Crimson | Tree::Warped => {
            let (leaf, stem) = match tree {
                Tree::Crimson => (B::RedWart, B::RedStem),
                _ => (B::BlueWart, B::BlueStem),
            };
            let tall = chance.from(4, 8);
            trunk(layer, x, y, tall, stem);
            for along in -3i32..=3 {
                let up = 4 - along.abs().min(3);
                for row in 1..=up.min(3) {
                    layer.put(x + along, y - tall - row, leaf);
                }
                if along.abs() > 1 && chance.percent(60) {
                    layer.add(x + along, y - tall, leaf);
                }
            }
            layer.put(x + 2 * chance.side(), y - tall - 1, B::Shroomlight);
            layer.put(x + chance.from(-1, 1), y - tall - 2, B::Shroomlight);
        }
        Tree::Column => {
            let tall = chance.from(2, 9);
            trunk(layer, x, y, tall, B::Basalt);
            trunk(
                layer,
                x + 1,
                y,
                (tall - chance.from(1, 3)).max(1),
                B::Basalt,
            );
        }
        Tree::Chorus => chorus(layer, x, y, 3, chance),
        Tree::Azalea => {
            trunk(layer, x, y, 2, B::Oak);
            round(layer, (x, y - 3), (2.6, 1.5), B::OakLeaf, chance);
            layer.put(x + 1, y - 3, B::CherryLeaf);
            layer.put(x - 1, y - 4, B::CherryLeaf);
        }
        Tree::Crystals => {
            let tall = chance.from(1, 3);
            trunk(layer, x, y, tall, B::Amethyst);
            if tall > 1 {
                layer.put(x + chance.side(), y - 1, B::Amethyst);
            }
        }
        Tree::Kelp => {
            let most = layer.sea.map_or(5, |sea| (y - sea - 1).clamp(1, 7));
            trunk(layer, x, y, chance.from(1, most), B::Kelp);
        }
        Tree::Coral => {
            let of = chance.of(&[B::PinkCoral, B::BlueCoral, B::YellowCoral]);
            let of = of.unwrap_or(B::PinkCoral);
            let tall = chance.from(1, 3);
            trunk(layer, x, y, tall, of);
            layer.add(x - 1, y - tall, of);
            layer.add(x + 1, y - tall + chance.from(-1, 1), of);
        }
        Tree::Boulder => {
            let of = match layer.at(x, y) {
                B::Netherrack => B::Blackstone,
                B::Podzol => B::MossBrick,
                _ => B::Stone,
            };
            let half = 1. + chance.part() * 1.3;
            round(layer, (x, y - 1), (half, half * 0.8), of, chance);
        }
        Tree::Iceberg => {
            let Some(sea) = layer.sea else { return };
            let half = chance.from(2, 5);
            for row in 0..half {
                let wide = half - row;
                layer.fill(
                    x - wide,
                    sea - row,
                    wide * 2 + 1,
                    1,
                    if row > 1 { B::Snow } else { B::Ice },
                );
                layer.fill(
                    x - wide + 1,
                    sea + 1 + row,
                    (wide * 2 - 1).max(1),
                    1,
                    B::Ice,
                );
            }
        }
        Tree::Bones => {
            let half = chance.from(1, 2);
            for along in 0..=half {
                let tall = chance.from(2, 4);
                trunk(layer, x + along * 2, y, tall, B::Bone);
            }
            layer.fill(x, y - 3, half * 2 + 1, 1, B::Bone);
        }
    }
}

fn oak(layer: &mut Layer, x: i32, y: i32, leaf: B, chance: &mut Chance) {
    let tall = chance.from(3, 5);
    trunk(layer, x, y, tall, B::Oak);
    let size = (2.3 + chance.part(), 1.9 + chance.part() * 0.5);
    round(layer, (x, y - tall - 1), size, leaf, chance);
    if chance.percent(40) {
        let side = 2 * chance.side();
        round(layer, (x + side, y - tall), (1.7, 1.4), leaf, chance);
    }
}

fn flat(layer: &mut Layer, x: i32, y: i32, half: i32, of: B) {
    for along in -half..=half {
        layer.add(x + along, y, of);
        if along.abs() < half {
            layer.add(x + along, y - 1, of);
        }
    }
}

fn cone(layer: &mut Layer, x: i32, y: i32, tall: i32, slope: i32, of: B) {
    for up in 0..tall {
        let half = (tall - up) / slope;
        layer.fill(x - half, y - up - 1, half * 2 + 1, 1, of);
    }
}

fn chorus(layer: &mut Layer, x: i32, mut y: i32, more: i32, chance: &mut Chance) {
    for _ in 0..chance.from(1, 3) {
        y -= 1;
        layer.put(x, y, B::Chorus);
    }
    if more == 0 || chance.percent(15) {
        layer.put(x, y - 1, B::ChorusFlower);
        return;
    }
    let one = [chance.side()];
    let sides: &[i32] = if chance.percent(50) { &[-1, 1] } else { &one };
    for side in sides {
        layer.put(x + side, y, B::Chorus);
        layer.put(x + side * 2, y, B::Chorus);
        chorus(layer, x + side * 2, y, more - 1, chance);
    }
}

/// Snow on whatever of a tree is open to the sky.
fn snow(layer: &mut Layer, x: i32, from: i32, to: i32) {
    if !layer.snowy {
        return;
    }
    for along in x - 4..=x + 4 {
        for y in from..to {
            if layer.at(along, y) == B::SpruceLeaf && layer.at(along, y - 1) == B::Air {
                layer.put(along, y, B::Snow);
            }
        }
    }
}

/// Something to build, and where.
#[derive(Clone, Copy)]
pub(crate) struct Site {
    pub x: i32,
    pub ground: i32,
    pub wide: i32,
    /// On the water, not the ground.
    pub floats: bool,
    pub what: Part,
    pub look: Look,
    /// Its own chances, so it's the same wherever it goes.
    pub seed: u64,
}

#[derive(Clone, Copy)]
pub(crate) enum Part {
    House,
    Well,
    Farm,
    Church,
    Thing(Thing),
}

/// How much room something needs: across, and up.
pub(crate) fn room(thing: Thing) -> (i32, i32) {
    use Thing::*;
    match thing {
        Village(_) => (14, 12),
        Home => (9, 11),
        Camp => (12, 5),
        DesertTemple => (23, 11),
        JungleTemple => (17, 10),
        Igloo => (8, 5),
        WitchHut => (9, 11),
        Outpost => (17, 18),
        Mansion => (29, 16),
        RuinedPortal => (12, 10),
        TrailRuins | Ruins => (13, 6),
        Shipwreck => (22, 13),
        OceanRuins { .. } => (14, 9),
        Monument => (27, 10),
        Mineshaft => (21, 8),
        Stronghold => (23, 10),
        TrialChambers => (21, 10),
        AncientCity => (39, 14),
        Fortress => (31, 17),
        Bastion => (25, 14),
        Fossil => (13, 7),
        EndCity => (27, 21),
        Beacon(it) => (i32::from(it.steps) * 2 + 1, 7),
    }
}

pub(crate) fn village_part(
    look: Look,
    number: i32,
    church: &mut bool,
    chance: &mut Chance,
) -> Site {
    let what = match chance.from(0, 9) {
        _ if number == 0 => Part::House,
        0 | 1 if !*church => Part::Church,
        2 => Part::Well,
        3 | 4 => Part::Farm,
        _ => Part::House,
    };
    *church |= matches!(what, Part::Church);
    let wide = match what {
        Part::House => chance.from(2, 4) * 2 + 1,
        Part::Well => 4,
        Part::Farm => chance.from(5, 8),
        _ => 7,
    };
    site(what, wide, look, chance)
}

pub(crate) fn thing_part(thing: Thing, here: Place, chance: &mut Chance) -> Site {
    use Thing::*;
    let (most, _) = room(thing);
    let less = match thing {
        DesertTemple | JungleTemple | Monument => chance.from(0, 2) * 2,
        Fortress | Stronghold | TrialChambers | Mineshaft | AncientCity => 0,
        Mansion => chance.from(0, 2) * 4,
        Home => chance.from(0, 1) * 2,
        TrailRuins | Ruins => chance.from(0, 4),
        _ => 0,
    };
    let what = if thing == Home {
        Part::House
    } else {
        Part::Thing(thing)
    };
    let mut site = site(what, most - less, here.land().look, chance);
    // Off the shore it's sunk; on it, or at sea, it lies on the ground.
    site.floats = thing == Shipwreck && !here.is_sea() && !here.is_shore();
    site
}

fn site(what: Part, wide: i32, look: Look, chance: &mut Chance) -> Site {
    let seed = chance.from(0, i32::MAX - 1) as u64;
    Site {
        x: 0,
        ground: 0,
        wide,
        floats: false,
        what,
        look,
        seed,
    }
}

/// Walls, corners, roofs and foot of a village's houses.
fn made_of(look: Look) -> (B, B, &'static [B], B) {
    match look {
        Look::Oak => (B::Plaster, B::Oak, &[B::OakRoof], B::Cobble),
        Look::Dark => (
            B::Plaster,
            B::DarkOak,
            &[B::DarkRoof, B::GreenRoof],
            B::Cobble,
        ),
        Look::Spruce => (B::SprucePlank, B::Spruce, &[B::DarkRoof], B::Cobble),
        Look::Snowy => (B::SprucePlank, B::Spruce, &[B::SnowRoof], B::Cobble),
        Look::Cherry => (
            B::Plaster,
            B::Cherry,
            &[B::PinkRoof, B::BlueRoof],
            B::StoneBrick,
        ),
        Look::Jungle => (
            B::JunglePlank,
            B::Jungle,
            &[B::GoldRoof, B::GreenRoof],
            B::MossBrick,
        ),
        Look::Acacia => (B::AcaciaPlank, B::Acacia, &[B::AcaciaRoof], B::Clay),
        Look::Desert => (B::SandBrick, B::Sandstone, &[], B::Sandstone),
        Look::Mangrove => (B::MangrovePlank, B::Mangrove, &[B::DarkRoof], B::StoneBrick),
    }
}

impl Site {
    pub fn build(&self, layer: &mut Layer, _: &mut Chance) {
        let mut chance = Chance::new(self.seed);
        let (x, y, wide) = (self.x, self.ground, self.wide);
        match self.what {
            Part::House => house(layer, (x, y, wide), self.look, &mut chance),
            Part::Church => church(layer, (x, y), self.look, &mut chance),
            Part::Well => {
                layer.fill(x, y - 1, 4, 1, B::Cobble);
                for side in [x, x + 3] {
                    layer.fill(side, y - 3, 1, 2, B::Fence);
                }
                layer.fill(x, y - 4, 4, 1, B::Plank);
            }
            Part::Farm => {
                let crop = if chance.percent(55) {
                    B::Wheat
                } else {
                    B::Crop
                };
                layer.fill(x, y, wide, 1, B::Dirt);
                layer.fill(x, y - 1, wide, 1, crop);
                for side in [x, x + wide - 1] {
                    layer.put(side, y - 1, made_of(self.look).1);
                }
                layer.put(x + chance.from(1, wide - 2), y - 1, B::Hay);
            }
            Part::Thing(thing) => self.thing(thing, layer, &mut chance),
        }
    }

    fn thing(&self, thing: Thing, l: &mut Layer, chance: &mut Chance) {
        let (x, y, wide) = (self.x, self.ground, self.wide);
        match thing {
            Thing::Village(_) | Thing::Home => house(l, (x, y, 7), self.look, chance),
            Thing::Camp => camp(l, x, y, chance),
            Thing::DesertTemple => desert_temple(l, (x, y, wide), chance),
            Thing::JungleTemple => jungle_temple(l, (x, y, wide), chance),
            Thing::Igloo => {
                // A dome, and the way in under it.
                for (row, less) in [0, 0, 0, 1, 2].into_iter().enumerate() {
                    l.fill(x + less, y - 1 - row as i32, 7 - less * 2, 1, B::Snow);
                }
                l.fill(x + 3, y - 2, 1, 2, B::Dark);
                let side = 2 * chance.side();
                l.put(x + 3 + side, y - 3, B::Ice);
            }
            Thing::WitchHut => {
                let legs = chance.from(3, 4);
                for side in [x + 1, x + 7] {
                    trunk(l, side, y, legs, B::Oak);
                }
                let floor = y - legs - 1;
                l.fill(x, floor, 9, 1, B::SprucePlank);
                l.fill(x + 1, floor - 4, 7, 4, B::SprucePlank);
                let (window, door) = if chance.percent(50) { (3, 5) } else { (5, 3) };
                l.put(x + window, floor - 2, B::Glass);
                l.fill(x + door, floor - 2, 1, 2, B::Door);
                l.fill(x, floor - 5, 9, 1, B::DarkRoof);
                l.fill(x + 1, floor - 6, 7, 1, B::DarkRoof);
                l.put(x, floor - 1, B::RedShroom);
            }
            Thing::Outpost => outpost(l, x, y, chance),
            Thing::Mansion => mansion(l, (x, y, wide), chance),
            Thing::RuinedPortal => portal(l, x, y, chance),
            Thing::TrailRuins => ruins(
                l,
                (x, y, wide),
                &[B::MudBrick, B::Clay, B::MudBrick, B::Gravel, B::BlueTile],
                chance,
            ),
            Thing::Ruins => ruins(
                l,
                (x, y, wide),
                &[B::StoneBrick, B::MossBrick, B::Cobble],
                chance,
            ),
            Thing::OceanRuins { warm } => sunken(l, (x, y, wide), warm, chance),
            Thing::Shipwreck => ship(l, (x, y, wide), chance),
            Thing::Monument => monument(l, (x, y, wide)),
            Thing::Mineshaft => mineshaft(l, (x, y, wide), chance),
            Thing::Stronghold => stronghold(l, (x, y, wide), chance),
            Thing::TrialChambers => chambers(l, (x, y, wide), chance),
            Thing::AncientCity => city(l, (x, y, wide), chance),
            Thing::Fortress => fortress(l, (x, y, wide), chance),
            Thing::Bastion => bastion(l, (x, y, wide), chance),
            Thing::Fossil => fossil(l, (x, y, wide), chance),
            Thing::EndCity => end_city(l, x, y, chance),
            Thing::Beacon(it) => beacon(l, (x, y), it),
        }
    }
}

fn house(l: &mut Layer, (x, y, wide): (i32, i32, i32), look: Look, chance: &mut Chance) {
    let (wall, corner, roofs, foot) = made_of(look);
    let floors = if chance.percent(if wide > 5 { 50 } else { 20 }) {
        2
    } else {
        1
    };
    let tall = floors * 3 + i32::from(chance.percent(25));
    l.fill(x, y - tall - 1, wide, tall, wall);
    l.fill(x, y - 1, wide, 1, foot);
    for side in [x, x + wide - 1] {
        trunk(l, side, y, tall + 1, corner);
    }
    if floors > 1 {
        l.fill(x, y - 4, wide, 1, corner);
    }
    let middle = x + wide / 2;
    let door = if wide > 6 && chance.percent(50) {
        middle + 2 * chance.side()
    } else {
        middle
    };
    l.fill(door, y - 2, 1, 2, B::Door);
    for along in x + 1..x + wide - 1 {
        let away = (along - door).abs();
        if (wide < 6 && away == 1) || (wide > 6 && away >= 2 && away % 2 == 0) {
            l.put(along, y - 3, B::Glass);
        }
        if floors > 1 && (along - x) % 2 == 0 && along < x + wide - 2 {
            l.put(along, y - 6, B::Glass);
        }
    }
    let top = y - tall - 2;
    let Some(roof) = chance.of(roofs) else {
        // Flat, as in the desert.
        l.fill(x - 1, top, wide + 2, 1, B::Sandstone);
        for along in (x - 1..=x + wide).step_by(2) {
            l.put(along, top - 1, B::SandBrick);
        }
        if chance.percent(55) {
            l.fill(x + 1, top - 3, 3, 3, B::SandBrick);
            l.put(x + 2, top - 2, B::Glass);
        }
        return;
    };
    let ridge = if chance.percent(55) {
        // Its long side to us.
        let rows = chance.from(3, ((wide + 1) / 2).clamp(3, 4));
        for up in 0..rows {
            let less = (up - 1).max(-1);
            l.fill(x + less, top + 1 - up, wide - less * 2, 1, roof);
        }
        if wide > 5 && chance.percent(60) {
            l.put(middle, top, B::Glass);
        }
        top + 2 - rows
    } else {
        // Its gable to us.
        let rows = (wide + 3) / 2;
        for up in 0..rows {
            let (from, to) = (x - 1 + up, x + wide - up);
            l.fill(from, top + 1 - up, to - from + 1, 1, wall);
            for edge in [from, from + 1, to - 1, to] {
                l.put(edge, top + 1 - up, roof);
            }
        }
        if wide > 5 {
            l.put(middle, top, B::Glass);
        }
        top + 2 - rows
    };
    if chance.percent(60) {
        let along = x + wide - 2;
        let mut up = top;
        while l.at(along, up) != B::Air && up > ridge - 2 {
            up -= 1;
        }
        l.fill(along, up - 1, 1, 2, B::Cobble);
        l.smoke.push((along, up - 2));
    }
    match l.feast {
        Some(Feast::Pumpkins) => l.add(x + wide, y - 1, B::Jack),
        Some(Feast::Lights) => l.strings.extend((x - 1..=x + wide).map(|x| (x, top + 1))),
        Some(Feast::Birthday) | None => {}
    }
    if chance.percent(65) {
        l.add(x - 1, y - 1, B::Lantern);
    }
}

fn church(l: &mut Layer, (x, y): (i32, i32), look: Look, chance: &mut Chance) {
    let (wall, _, roofs, foot) = made_of(look);
    // On the plains it's all of cobble, with no roof but its battlements.
    let bare = look == Look::Oak || roofs.is_empty();
    let wall = if look == Look::Oak { B::Cobble } else { wall };
    let roof = chance.of(roofs).unwrap_or(B::Sandstone);
    let tall = chance.from(8, 10);
    // The tower is at either end.
    let (tower, hall) = if chance.percent(50) {
        (x, x + 4)
    } else {
        (x + 3, x)
    };
    l.fill(hall, y - 4, 3, 4, wall);
    l.put(hall + 1, y - 3, B::Glass);
    l.fill(tower, y - tall, 4, tall, wall);
    if !bare {
        l.fill(x, y - 5, 7, 1, roof);
        l.fill(hall, y - 6, 3, 1, roof);
        for side in [tower, tower + 3] {
            trunk(l, side, y, tall, foot);
        }
    }
    l.fill(tower + 1, y - tall + 2, 1, 2, B::Glass);
    l.put(tower + 2, y - 5, B::Glass);
    l.fill(tower + 1, y - 2, 1, 2, B::Door);
    if bare {
        for along in [0, 3] {
            l.put(tower + along, y - tall - 1, wall);
        }
        l.put(hall + if hall > tower { 2 } else { 0 }, y - 5, wall);
        return;
    }
    // Balconies round the top, as the taiga's have.
    if look == Look::Spruce {
        l.fill(tower - 1, y - tall + 4, 6, 1, B::Spruce);
    }
    l.fill(tower - 1, y - tall - 1, 6, 1, roof);
    l.fill(tower, y - tall - 2, 4, 1, roof);
    l.fill(tower + 1, y - tall - 3, 2, 1, roof);
}

fn camp(l: &mut Layer, x: i32, y: i32, chance: &mut Chance) {
    let of = B::Canvas;
    let (tent, fire) = if chance.percent(50) {
        (x, x + 9)
    } else {
        (x + 5, x + 2)
    };
    for up in 0..4 {
        l.fill(tent + up, y - 1 - up, 7 - up * 2, 1, of);
    }
    l.fill(tent + 2, y - 2, 3, 2, B::Dark);
    l.put(tent + 3, y - 3, of);
    l.put(fire, y - 1, B::Flame);
    l.smoke.push((fire, y - 3));
    l.put(if fire > tent { fire + 2 } else { fire - 2 }, y - 1, B::Hay);
}

fn desert_temple(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let tower = 4;
    let tall = chance.from(8, 10);
    let middle = x + wide / 2;
    for up in 0..tall {
        let of = if up % 3 == 1 {
            B::Sandstone
        } else {
            B::SandBrick
        };
        let less = up + 1;
        if wide - less * 2 > 0 {
            l.fill(x + less, y - 1 - up, wide - less * 2, 1, of);
        }
    }
    for left in [x, x + wide - tower] {
        l.fill(left, y - tall, tower, tall, B::SandBrick);
        l.fill(left, y - tall - 1, tower, 1, B::Sandstone);
        let sign = y - tall + 2;
        l.fill(left + 1, sign, 2, 3, B::Orange);
        l.fill(left + 1, sign + 1, 2, 1, B::BlueTile);
    }
    for (along, up, of) in [
        (0, 6, B::Orange),
        (-1, 5, B::Orange),
        (0, 5, B::BlueTile),
        (1, 5, B::Orange),
        (0, 4, B::Orange),
    ] {
        l.put(middle + along, y - up, of);
    }
    l.fill(middle - 1, y - 3, 3, 3, B::Dark);
}

fn jungle_temple(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let middle = x + wide / 2;
    let steps = chance.from(2, 3);
    for up in 0..9 {
        let less = up / 3 * steps;
        for along in x + less..x + wide - less {
            let of = if chance.percent(45) {
                B::MossBrick
            } else {
                B::Cobble
            };
            l.put(along, y - 1 - up, of);
        }
    }
    l.fill(middle - 1, y - 3, 3, 3, B::Dark);
    for along in [middle - 3, middle + 3] {
        l.put(along, y - 5, B::Dark);
    }
    for along in [x + 1, x + 3, x + wide - 4, x + wide - 2] {
        hang(l, along, y - 3, 1, chance);
        let mut row = y - 9;
        while l.at(along, row) == B::Air && row < y {
            row += 1;
        }
        for down in 0..chance.from(1, 4) {
            l.put(along, row + down, B::HangingVine);
        }
    }
}

fn outpost(l: &mut Layer, x: i32, y: i32, chance: &mut Chance) {
    // The tower at one side, what's camped beside it at the other.
    let (x, by) = if chance.percent(50) {
        (x, x + 12)
    } else {
        (x + 6, x)
    };
    let middle = x + 5;
    // Stone at its foot, between posts.
    l.fill(x + 2, y - 4, 7, 4, B::Cobble);
    for side in [x + 1, x + 9] {
        trunk(l, side, y, 4, B::DarkOak);
    }
    for side in [middle - 1, middle + 1] {
        l.put(side, y - 3, B::Dark);
    }
    // A narrower middle of planks, open right through.
    let deck = y - 5 - chance.from(5, 6);
    l.fill(x + 1, y - 5, 9, 1, B::DarkPlank);
    l.fill(x + 3, deck, 5, y - 5 - deck, B::DarkPlank);
    l.fill(middle - 1, y - 8, 3, 2, B::Air);
    // The deck they watch from, and its roof on four posts.
    l.fill(x, deck, 11, 1, B::DarkOak);
    for along in (0..11).step_by(2) {
        l.put(x + along, deck - 1, B::Fence);
    }
    for side in [x + 1, x + 9] {
        l.put(side, deck + 1, B::Flag);
        l.fill(side, deck - 3, 1, 3, B::DarkOak);
    }
    for (up, less) in [(4, 0), (5, 1), (6, 3)] {
        l.fill(x + less, deck - up, 11 - less * 2, 1, B::DarkRoof);
    }
    l.fill(x + 3, deck - 4, 5, 1, B::Air);
    if chance.percent(50) {
        // A cage.
        l.fill(by, y - 4, 5, 1, B::DarkOak);
        l.fill(by, y - 1, 5, 1, B::DarkOak);
        for along in 0..5 {
            let of = if along % 4 == 0 { B::DarkOak } else { B::Bars };
            l.fill(by + along, y - 3, 1, 2, of);
        }
    } else {
        for up in 0..3 {
            l.fill(by + up, y - 1 - up, 5 - up * 2, 1, B::Canvas);
        }
        l.put(by + 2, y - 1, B::Dark);
    }
}

fn mansion(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let middle = x + wide / 2;
    l.fill(x, y - 9, wide, 8, B::DarkPlank);
    l.fill(x, y - 5, wide, 1, B::DarkOak);
    l.fill(x, y - 1, wide, 1, B::Cobble);
    for along in (0..wide).step_by(4) {
        trunk(l, x + along, y, 9, B::DarkOak);
    }
    for along in (2..wide).step_by(4) {
        for up in [4, 8] {
            l.fill(x + along, y - up, 1, 2, B::Glass);
        }
    }
    l.fill(middle - 1, y - 3, 3, 3, B::Door);
    for (up, less) in [(10, -1), (11, 1), (12, 3)] {
        l.fill(x + less, y - up, wide - less * 2, 1, B::DarkRoof);
    }
    // One gable in the middle, or one at either end.
    let gables = if chance.percent(50) {
        vec![middle - 3]
    } else {
        vec![x + 3, x + wide - 10]
    };
    for left in gables {
        l.fill(left, y - 14, 7, 2, B::DarkPlank);
        l.put(left + 3, y - 13, B::Glass);
        l.fill(left - 1, y - 15, 9, 1, B::DarkRoof);
        l.fill(left + 1, y - 16, 5, 1, B::DarkRoof);
    }
}

fn portal(l: &mut Layer, x: i32, y: i32, chance: &mut Chance) {
    // A mound the Nether came through onto.
    let broken = chance.side();
    let of = |chance: &mut Chance| match chance.from(0, 11) {
        0 => B::Magma,
        1 | 2 => B::Blackstone,
        _ => B::Netherrack,
    };
    for along in 0..12 {
        for down in [0, 1] {
            if down == 0 || (1..11).contains(&along) {
                let of = of(chance);
                l.put(x + along, y + down, of);
            }
        }
        if (2..10).contains(&along) {
            let of = match chance.from(0, 3) {
                0 => B::StoneBrick,
                1 => B::MossBrick,
                _ => of(chance),
            };
            l.put(x + along, y - 1, of);
        }
    }
    // Four wide and five tall, as they're built, and one side of it fell.
    let (left, foot) = (x + 4, y - 2);
    let tall = 6;
    let gone = chance.from(2, 3);
    let mut crying = chance.from(1, 2);
    for up in 0..tall {
        for (side, along) in [(-1, 0), (1, 4)] {
            if side == broken && up >= tall - gone {
                continue;
            }
            let of = if crying > 0 && chance.percent(16) {
                crying -= 1;
                B::Crying
            } else {
                B::Obsidian
            };
            l.put(left + along, foot - up, of);
        }
    }
    l.fill(left + 1, foot, 3, 1, B::Obsidian);
    let kept = if broken < 0 { left + 2 } else { left + 1 };
    l.fill(kept, foot - tall + 1, 2, 1, B::Obsidian);
    // What stood round it, and what was left there.
    let (stone, fallen) = if broken > 0 {
        (left - 2, left + 6)
    } else {
        (left + 6, left - 2)
    };
    let tall = chance.from(2, 5);
    for up in 0..tall {
        let of = if chance.percent(40) {
            B::MossBrick
        } else {
            B::StoneBrick
        };
        l.put(stone, y - 2 - up, of);
    }
    l.put(stone, y - 2 - tall, B::Gold);
    l.put(fallen, y - 1, B::Obsidian);
    l.put(fallen + broken, y - 1, B::Chest);
    l.put(left + 2 + broken, y - 1, B::Lava);
}

fn ruins(l: &mut Layer, (x, y, wide): (i32, i32, i32), of: &[B], chance: &mut Chance) {
    let mut tall = chance.from(1, 5);
    for along in 0..wide {
        tall = (tall + chance.from(-2, 2)).clamp(0, 5);
        for up in 1..=tall {
            if let Some(of) = chance.of(of)
                && !chance.percent(6)
            {
                l.put(x + along, y - up, of);
            }
        }
    }
    let door = x + chance.from(2, wide - 4);
    l.fill(door, y - 2, 2, 2, B::Dark);
    l.fill(door - 1, y - 4, 4, 2, of[0]);
}

fn ship(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let stern = chance.side();
    let at = |along: i32| {
        if stern > 0 {
            x + along
        } else {
            x + wide - 1 - along
        }
    };
    let (side, trim, keel) = match chance.from(0, 3) {
        0 => (B::SprucePlank, B::Spruce, B::DarkPlank),
        1 => (B::JunglePlank, B::Jungle, B::DarkPlank),
        2 => (B::DarkPlank, B::DarkOak, B::DarkOak),
        _ => (B::Plank, B::Oak, B::DarkPlank),
    };
    // Its bow curves up from the keel, its stern stands high over the deck.
    let hole = chance.from(6, 13);
    let rows = [(5, 16), (4, 18), (3, 19), (2, 20), (1, 20)];
    for (up, (from, to)) in rows.into_iter().enumerate() {
        let up = up as i32;
        for along in from..=to {
            // The waist is lower than both ends.
            if up == 4 && (7..14).contains(&along) {
                continue;
            }
            let gone = (1..4).contains(&up) && (along - hole).abs() < 3 - (up - 2).abs();
            let of = match up {
                _ if gone => B::Dark,
                0 => keel,
                _ if along == from => keel,
                2 if along % 3 == 1 && along < 17 => B::Dark,
                _ => side,
            };
            l.put(at(along), y - up, of);
        }
    }
    l.fill(at(14).min(at(20)), y - 5, 7, 1, side);
    l.fill(at(16).min(at(21)), y - 6, 6, 1, side);
    l.put(at(18), y - 5, B::Dark);
    for along in [16, 18, 20] {
        l.put(at(along), y - 7, B::Fence);
    }
    for along in [8, 10, 12] {
        l.put(at(along), y - 4, B::Fence);
    }
    for along in [0, 1] {
        l.put(at(along), y - 5, trim);
    }
    // As many of its masts as still stand, bare.
    let mut masts = [(5, 9), (9, 12), (14, 10)];
    let lost = chance.from(0, 4) as usize;
    if let Some((_, tall)) = masts.get_mut(lost) {
        *tall = 6;
    }
    for (along, tall) in masts {
        for up in 4..=tall {
            l.put(at(along), y - up, trim);
        }
        if tall > 8 {
            l.fill(at(along) - 1, y - tall + 2, 3, 1, trim);
        }
    }
}

/// What's left of a hall under the sea, with one arch still up.
fn sunken(l: &mut Layer, (x, y, wide): (i32, i32, i32), warm: bool, chance: &mut Chance) {
    let of = |chance: &mut Chance| {
        let of = match warm {
            true => [B::SandBrick, B::SandBrick, B::Sandstone, B::Clay],
            false => [B::StoneBrick, B::MossBrick, B::StoneBrick, B::Cobble],
        };
        chance.of(&of).unwrap_or(B::StoneBrick)
    };
    let left = x + chance.from(1, wide - 9);
    let tall = chance.from(6, 8);
    // Piers that lean in to meet over the opening.
    for up in 1..=tall {
        for along in 0..8 {
            let edge = along.min(7 - along);
            let from = i32::from(up > 2) + i32::from(up == tall);
            let to = match tall - up {
                0 | 1 => 3,
                2 => 2,
                _ => 1 + i32::from(up < 3),
            };
            if (from..=to).contains(&edge) && !(up == tall && chance.percent(25)) {
                let of = of(chance);
                l.put(left + along, y - up, of);
            }
        }
    }
    // Stumps of its walls to either side.
    let mut high = chance.from(1, 3);
    for along in 0..wide {
        high = (high + chance.from(-1, 1)).clamp(0, 3);
        if (left..left + 8).contains(&(x + along)) {
            continue;
        }
        for up in 1..=high {
            let of = of(chance);
            l.put(x + along, y - up, of);
        }
    }
}

/// Something huge died here: its skull, and its ribs along its spine.
fn fossil(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let skull = chance.side();
    let at = |along: i32| {
        if skull < 0 {
            x + along
        } else {
            x + wide - 1 - along
        }
    };
    l.fill(at(0).min(at(4)), y - 5, 5, 5, B::Bone);
    for along in [0, 4] {
        l.put(at(along), y - 1, B::Air);
    }
    for along in [1, 3] {
        l.put(at(along), y - 3, B::Dark);
    }
    l.put(at(2), y - 1, B::Dark);
    let end = wide - 1;
    l.fill(at(5).min(at(end)), y - 4, end - 4, 1, B::Bone);
    for along in (6..=end).step_by(2) {
        let tall = if along > end - 3 { 2 } else { 3 };
        l.fill(at(along), y - 4, 1, tall + chance.from(0, 1), B::Bone);
        l.put(at(along), y - 5, B::Bone);
    }
}

fn monument(l: &mut Layer, (x, y, wide): (i32, i32, i32)) {
    let middle = x + wide / 2;
    let row = |l: &mut Layer, up: i32, half: i32, of: B| {
        l.fill(middle - half, y - up, half * 2 + 1, 1, of);
    };
    let half = wide / 2;
    // A floor on columns, then one step on another, and its top room.
    for along in (0..=half).step_by(3) {
        for side in [middle - along, middle + along] {
            l.fill(side, y - 3, 1, 3, B::Prism);
        }
    }
    row(l, 4, half, B::DarkPrism);
    row(l, 5, half - 3, B::Prism);
    row(l, 6, half - 4, B::DarkPrism);
    row(l, 7, half - 7, B::Prism);
    row(l, 8, half - 7, B::Prism);
    row(l, 9, half - 6, B::DarkPrism);
    row(l, 10, half - 9, B::Prism);
    l.fill(middle - 1, y - 3, 3, 3, B::Dark);
    for along in [3, 6, 9] {
        for side in [middle - along, middle + along] {
            l.put(side, y - 5, B::Prismarine);
        }
    }
    l.put(middle - 2, y - 8, B::Prismarine);
    l.put(middle + 2, y - 8, B::Prismarine);
    l.put(middle, y - 8, B::Gold);
}

fn mineshaft(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let floors = chance.from(1, 2);
    for floor in 0..floors {
        let y = y - floor * 5;
        // A frame every few steps, over a line of rails.
        for along in (0..wide).step_by(5) {
            l.fill(x + along, y - 3, 1, 3, B::Fence);
            l.fill(x + along - 1, y - 4, 3, 1, B::Plank);
            if chance.percent(55) {
                l.add(x + along + 1, y - 3, B::Cobweb);
            }
        }
        l.fill(x, y, wide, 1, if floor > 0 { B::Plank } else { B::Gravel });
        for along in (2..wide).step_by(5) {
            if chance.percent(60) {
                l.put(x + along, y - 4, B::Lantern);
            }
        }
        l.carts.push((x + chance.from(1, 3) * 5 + 2, y - 1));
        l.rails.push((x, y - 1, wide));
    }
}

fn stronghold(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let middle = x + wide / 2;
    for up in 1..=9 {
        for along in 0..wide {
            let wall = up > 7 || along < 2 || along >= wide - 2 || up == 1;
            if wall {
                let of = if chance.percent(28) {
                    B::MossBrick
                } else {
                    B::StoneBrick
                };
                l.put(x + along, y - up, of);
            }
        }
    }
    // The way to the End: its frame of eyes over lava, and steps up to it.
    for (up, half) in [(2, 5), (3, 4)] {
        l.fill(middle - half, y - up, half * 2 + 1, 1, B::StoneBrick);
    }
    l.fill(middle - 2, y - 2, 5, 1, B::Lava);
    l.fill(middle - 2, y - 3, 5, 1, B::Lava);
    l.fill(middle - 2, y - 4, 5, 1, B::EndPortal);
    for side in [middle - 3, middle + 3] {
        l.put(side, y - 4, B::EyeFrame);
    }
    l.put(middle + 5 * chance.side(), y - 3, B::Spawner);
    // Shelves at one end, bars at the other.
    let (books, bars) = if chance.percent(50) {
        (2, wide - 4)
    } else {
        (wide - 4, 2)
    };
    l.fill(x + books, y - 7, 2, 6, B::Books);
    l.fill(x + bars, y - 7, 2, 6, B::Bars);
    for along in [6, wide - 7] {
        l.put(x + along, y - 7, B::Lantern);
    }
}

fn chambers(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let middle = x + wide / 2;
    l.fill(x, y - 9, wide, 2, B::Tuff);
    l.fill(x, y - 1, wide, 1, B::Tuff);
    l.fill(x, y - 7, wide, 1, B::Copper);
    for along in (0..wide).step_by(5) {
        let of = if chance.percent(50) {
            B::Copper
        } else {
            B::Aged
        };
        l.fill(x + along, y - 7, 1, 6, of);
        l.fill(x + along - 1, y - 7, 3, 1, of);
    }
    for along in (2..wide).step_by(5) {
        l.fill(x + along, y - 8, 2, 1, B::Bulb);
    }
    // The spawner in the middle, and vaults either side.
    l.fill(middle - 2, y - 2, 5, 1, B::Copper);
    l.put(middle, y - 3, B::Spawner);
    l.put(middle, y - 4, B::Flame);
    for along in [3, wide - 4] {
        l.put(x + along, y - 2, B::DeepBrick);
        l.put(x + along, y - 3, B::Vault);
    }
}

fn city(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let middle = x + wide / 2;
    // The great frame, far wider than it's tall, up on steps between two
    // towers that stand over it.
    for (up, half) in [(1, 12), (2, 11)] {
        l.fill(middle - half, y - up, half * 2 + 1, 1, B::DeepBrick);
    }
    let (half, tall) = (8, 8);
    let top = y - 2 - tall;
    l.fill(middle - half, top, half * 2 + 1, tall, B::Reinforced);
    l.fill(middle - half + 1, top + 1, half * 2 - 1, tall - 2, B::Air);
    let fallen = chance.side();
    for side in [-1, 1] {
        let less = if side == fallen { chance.from(3, 5) } else { 0 };
        let left = middle + side * (half + 1) - i32::from(side < 0);
        l.fill(left, top - 3 + less, 2, tall + 3 - less, B::DeepTile);
        if less == 0 {
            l.fill(left - 1, top - 4, 4, 1, B::DeepBrick);
        }
    }
    for along in [-6, 6] {
        l.put(middle + along, y - 3, B::SoulFlame);
    }
    // Sculk hangs off the frame.
    for _ in 0..4 {
        let along = middle + chance.from(-half + 1, half - 1);
        for down in 0..chance.from(1, 2) {
            l.put(along, top + down, B::Sculk);
        }
    }
    // To one side the city's wall, with its rows of small windows and a way
    // through; to the other a hall that lost its walls but not its floors.
    let turned = chance.percent(50);
    let (wall, hall) = if turned {
        (x + wide - 7, x)
    } else {
        (x, x + wide - 7)
    };
    l.fill(wall, y - 6, 7, 6, B::DeepBrick);
    for along in [0, 2, 4, 6] {
        l.put(wall + along, y - 7, B::DeepBrick);
    }
    for along in [1, 3, 5] {
        l.put(wall + along, y - 5, B::Dark);
    }
    l.fill(wall + 2, y - 3, 3, 3, B::Dark);
    l.put(wall + 3, y - 4, B::SoulLantern);
    for (up, posts) in [(4, [0, 3, 6]), (8, [0, 3, 5])] {
        for along in posts {
            l.fill(hall + along, y - up + 1, 1, 3, B::DeepTile);
        }
        let less = if up > 4 { 2 } else { 0 };
        l.fill(hall, y - up, 7 - less, 1, B::DeepBrick);
    }
    l.put(hall + 1, y - 5, B::SoulLantern);
    // Sculk has grown over it all.
    for along in 0..wide {
        if chance.percent(35) {
            l.add(x + along, y - 1, B::Sculk);
        }
        l.put(x + along, y, B::Sculk);
    }
    for along in [4, 17, 30] {
        l.put(x + along + chance.from(0, 3), y, B::Sensor);
    }
}

fn fortress(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    let deck = chance.from(9, 11);
    l.fill(x, y - deck, wide, 3, B::NetherBrick);
    for along in (0..wide).step_by(2) {
        l.put(x + along, y - deck - 1, B::NetherBrick);
    }
    for left in [2, 14, 26] {
        l.fill(x + left, y - deck + 3, 3, deck - 3, B::NetherBrick);
        l.put(x + left - 1, y - deck + 3, B::NetherBrick);
        l.put(x + left + 3, y - deck + 3, B::NetherBrick);
    }
    let tower = x + chance.from(1, 3) * 6;
    l.fill(tower, y - deck - 6, 7, 6, B::NetherBrick);
    for along in (0..7).step_by(2) {
        l.put(tower + along, y - deck - 7, B::NetherBrick);
    }
    for along in [2, 4] {
        l.put(tower + along, y - deck - 4, B::Magma);
    }
    for along in (4..wide - 1).step_by(5) {
        l.put(x + along, y - deck + 1, B::Magma);
    }
}

fn bastion(l: &mut Layer, (x, y, wide): (i32, i32, i32), chance: &mut Chance) {
    // Two great blocks of blackstone, a bridge between, and gold inside.
    let turned = chance.side();
    let at = |along: i32| {
        if turned > 0 {
            x + along
        } else {
            x + wide - 1 - along
        }
    };
    let (high, low) = (chance.from(11, 13), chance.from(7, 9));
    let mass = |l: &mut Layer, from: i32, to: i32, tall: i32, chance: &mut Chance| {
        for along in from..=to {
            // Its top is worn, here and there right down.
            let edge = along == from || along == to;
            let gone = match (edge, along % 2 == 0) {
                (true, _) => 0,
                (_, true) => 1,
                _ => chance.from(0, 2),
            };
            for up in 1..=tall - gone {
                let of = match chance.from(0, 19) {
                    _ if edge => B::Basalt,
                    0 => B::Gilded,
                    1 | 2 => B::Basalt,
                    _ => B::Blackstone,
                };
                l.put(at(along), y - up, of);
            }
        }
        for up in (3..tall - 2).step_by(4) {
            for along in [from + 2, to - 2] {
                l.fill(at(along), y - up - 1, 1, 2, B::Dark);
            }
        }
    };
    mass(l, 0, 8, high, chance);
    mass(l, 18, wide - 1, low, chance);
    for along in 9..18 {
        l.put(at(along), y - 6, B::Blackstone);
        if along % 2 == 0 {
            l.put(at(along), y - 7, B::Blackstone);
        }
    }
    // Some of the bridge has fallen.
    l.put(at(chance.from(14, 16)), y - 6, B::Air);
    for up in 1..=9 {
        l.put(at(12), y - up, B::Basalt);
    }
    l.put(at(12), y - 10, B::Gold);
    // The hoard, over lava, through the way in.
    l.fill(at(3).min(at(5)), y - 3, 3, 3, B::Dark);
    l.fill(at(3).min(at(5)), y - 1, 3, 1, B::Lava);
    l.put(at(4), y - 2, B::Gold);
}

fn beacon(l: &mut Layer, (x, y): (i32, i32), it: Beacon) {
    let metal = match it.metal {
        Metal::Iron => B::Iron,
        Metal::Gold => B::Gold,
        Metal::Emerald => B::Emerald,
        Metal::Diamond => B::Diamond,
        Metal::Netherite => B::Netherite,
    };
    let steps = i32::from(it.steps);
    for up in 0..steps {
        l.fill(x + up, y - 1 - up, (steps - up) * 2 + 1, 1, metal);
    }
    l.put(x + steps, y - 1 - steps, B::Beacon);
    l.beams.push((x + steps, y - 1 - steps, it.beam));
}

fn end_city(l: &mut Layer, x: i32, y: i32, chance: &mut Chance) {
    let left = chance.percent(50);
    let at = |along: i32| if left { x + along } else { x + 26 - along };
    let row = |l: &mut Layer, from: i32, to: i32, y: i32, of: B| {
        l.fill(at(from).min(at(to)), y, to - from + 1, 1, of);
    };
    // A room: a floor and a roof wider than its pale walls, with banners
    // down them and a light at each corner.
    let room = |l: &mut Layer, half: i32, foot: i32| {
        let (from, to) = (6 - half, 6 + half);
        row(l, from, to, foot - 1, B::Purpur);
        for up in [2, 3] {
            row(l, from + 1, to - 1, foot - up, B::EndBrick);
        }
        for along in (from + 2..to - 1).step_by(2) {
            for up in [2, 3] {
                l.put(at(along), foot - up, B::Magenta);
            }
        }
        row(l, from, to, foot - 4, B::Purpur);
        for along in [from, to] {
            l.put(at(along), foot - 5, B::Rod);
        }
    };
    let tower = |l: &mut Layer, foot: i32, tall: i32| {
        for up in 1..=tall {
            // Ribs up its corners.
            let half = if up % 2 == 0 { 2 } else { 1 };
            row(l, 6 - half, 6 + half, foot - up, B::Purpur);
        }
        l.put(at(6), foot - tall / 2 - 1, B::Glass);
    };
    let tall = chance.from(3, 4);
    room(l, 4, y);
    tower(l, y - 4, tall);
    let second = y - 4 - tall;
    room(l, 5, second);
    tower(l, second - 4, 3);
    room(l, chance.from(3, 4), second - 7);
    // A bridge out to where the ship is moored.
    row(l, 12, 15, second - 1, B::Purpur);
    // Its hull is round, its stern high, its one mast has a nest on it.
    let deck = second - 1;
    for (down, from, to) in [(0, 16, 25), (1, 16, 25), (2, 17, 24), (3, 19, 22)] {
        row(l, from, to, deck + down, B::Purpur);
    }
    row(l, 16, 19, deck - 1, B::Purpur);
    row(l, 16, 19, deck - 2, B::Purpur);
    row(l, 16, 19, deck - 3, B::Purpur);
    l.put(at(17), deck - 2, B::Magenta);
    l.put(at(18), deck - 2, B::Glass);
    for up in 1..=8 {
        l.put(at(21), deck - up, B::Purpur);
    }
    row(l, 20, 22, deck - 7, B::Purpur);
    for along in [23, 25] {
        l.put(at(along), deck - 1, B::Rod);
    }
    // A dragon's head at its bow.
    l.put(at(26), deck, B::Obsidian);
    l.put(at(26), deck - 1, B::Obsidian);
}

/// How tall one of the End's pillars is, of ten that all differ.
fn pillar_tall(at: i32, rows: i32) -> i32 {
    const TALL: [f32; 10] = [0.3, 0.44, 0.36, 0.47, 0.27, 0.41, 0.33, 0.46, 0.38, 0.29];
    (rows as f32 * TALL[at as usize % 10]).round() as i32
}

fn pillar(l: &mut Layer, (x, y): (i32, i32), (half, tall): (i32, i32), caged: bool) {
    l.fill(x - half, y - tall, half * 2 + 1, tall + 1, B::Obsidian);
    // The crystal is on a block of bedrock.
    let top = y - tall - 1;
    l.put(x, top, B::Bedrock);
    l.put(x, top - 1, B::Crystal);
    if caged {
        let side = half.min(2);
        for along in -side..=side {
            l.add(x + along, top - 3, B::Cage);
        }
        for up in 0..3 {
            for along in [-side, side] {
                l.add(x + along, top - up, B::Bars);
            }
        }
    }
}

/// The four of the ten pillars that stand on the ring's far side.
pub(crate) fn far_pillars(l: &mut Layer, chance: &mut Chance) {
    let first = chance.from(0, 9);
    let (wide, foot) = (l.wide as f32, l.tall * 7 / 10);
    for (at, part) in [-0.335, -0.185, 0.185, 0.335].into_iter().enumerate() {
        let x = (wide * (0.5 + part)) as i32;
        let tall = pillar_tall(first + at as i32, l.tall) + 1;
        pillar(l, (x, foot), (1, tall), false);
    }
}

/// The other six, and what stands in the middle of the ring.
pub(crate) fn isle(l: &mut Layer, ground: &[i32], won: bool, chance: &mut Chance) {
    let first = chance.from(0, 9);
    let caged = chance.from(0, 2);
    let wide = l.wide as f32;
    for (at, part) in [-0.43f32, -0.24, 0.24, 0.43, -0.075, 0.075]
        .into_iter()
        .enumerate()
    {
        // The two nearest stand clear of the middle.
        let part = if at > 3 {
            part + part.signum() * 0.045
        } else {
            part
        };
        let x = (wide * (0.5 + part)) as i32;
        let y = ground.get(x as usize).copied().unwrap_or(0);
        let tall = pillar_tall(first + 4 + at as i32, l.tall);
        let at = at as i32;
        // The taller, the thicker.
        let half = if l.wide > 60 && tall * 5 > l.tall * 2 {
            2
        } else {
            1
        };
        pillar(l, (x, y), (half, tall), at == caged || at == caged + 3);
    }
    // The way out: a bowl of bedrock with a post in it, and torches on that.
    let x = l.wide / 2;
    let y = ground.get(x as usize).copied().unwrap_or(0);
    l.fill(x - 2, y, 5, 1, B::Bedrock);
    l.fill(x - 3, y - 1, 7, 1, B::Bedrock);
    if won {
        l.fill(x - 2, y - 1, 5, 1, B::EndPortal);
    }
    l.fill(x, y - 4, 1, 4, B::Bedrock);
    l.put(x - 1, y - 3, B::Torch);
    l.put(x + 1, y - 3, B::Torch);
    if won {
        l.put(x, y - 5, B::Egg);
    }
}
