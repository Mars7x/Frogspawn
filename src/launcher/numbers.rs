//! The card beside what was played last: what a world has to say of whoever
//! plays it, and what's in an installation.

use super::Launcher;
use crate::blocks;
use crate::holds::Holds;
use frogspawn_core::installation::Installation;
use frogspawn_core::modrinth::Sort;
use frogspawn_core::mods::Added;
use frogspawn_core::numbers::{Death, Numbers};
use frogspawn_core::worlds::Mode;
use skaera::widgets::Style;
use skaera::widgets::motion::Places;
use skaera::widgets::style::{radius, space, text};
use skaera::{
    AnyElement, App, Div, ElementId, FontWeight, ObjectFit, Role, SharedString, Stateful, Window,
    div, img, prelude::*, px,
};
use std::borrow::Cow;

/// The room round what's on the card, and between its rows.
const ROOM: f32 = 18.;
/// A picture's tile, and how round it is.
const TILE: f32 = 34.;
const TILE_CORNERS: f32 = 10.;
/// The large number, beside the picture and under it.
const LARGE: f32 = 52.;
const LESS: f32 = 40.;
/// How wide it may be, on the narrowest card.
const LONGEST: f32 = 200.;
/// Narrower than this, four tiles beside each other have no room for words.
pub(super) const FOUR: f32 = 420.;

/// One thing a card says.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fact {
    /// A picture of the game's, by its name in [`blocks::icon`], or a block's
    /// (`block:oak_planks`).
    icon: String,
    name: String,
    value: String,
}

fn fact(icon: &str, name: &str, value: String) -> Fact {
    Fact {
        icon: icon.to_owned(),
        name: name.to_owned(),
        value,
    }
}

/// All a card says.
#[derive(Debug, PartialEq, Eq)]
struct Said {
    number: String,
    words: Cow<'static, str>,
    facts: Vec<Fact>,
}

/// "8,420", and "1.2M" once there's no room for all of it.
fn count(number: u64) -> String {
    let short = |of: u64, letter: &str| {
        // Never more than there is.
        let tenths = number / (of / 10);
        match (tenths / 10, tenths % 10) {
            (whole, 0) | (whole @ 100.., _) => format!("{whole}{letter}"),
            (whole, tenth) => format!("{whole}.{tenth}{letter}"),
        }
    };
    match number {
        1_000_000_000.. => short(1_000_000_000, "B"),
        1_000_000.. => short(1_000_000, "M"),
        100_000.. => short(1000, "K"),
        1000.. => format!("{},{:03}", number / 1000, number % 1000),
        _ => number.to_string(),
    }
}

/// So many seconds in the largest unit that has some.
fn time(seconds: u64) -> (String, &'static str) {
    match (seconds / 60, seconds / 3600) {
        (1, _) => ("1".to_owned(), "minute"),
        (minutes, 0) => (count(minutes), "minutes"),
        (_, 1) => ("1".to_owned(), "hour"),
        (_, hours) => (count(hours), "hours"),
    }
}

fn played(seconds: u64) -> Fact {
    let (number, unit) = time(seconds);
    fact("item/clock_00", "Played", format!("{number} {unit}"))
}

/// So many centimetres, said as people say how far they went.
fn far(centimetres: u64) -> String {
    match centimetres / 100 {
        metres @ ..1000 => format!("{metres} m"),
        metres @ ..10_000 => format!("{:.1} km", (metres / 100) as f64 / 10.).replace(".0", ""),
        metres => format!("{} km", count(metres / 1000)),
    }
}

/// Half hearts as whole ones: "8½".
fn hearts(half: u32) -> String {
    match (half / 2, half % 2) {
        (0, 1) => "½".to_owned(),
        (whole, 0) => whole.to_string(),
        (whole, _) => format!("{whole}½"),
    }
}

/// What a world that's played in `mode` says.
fn said(mode: Mode, numbers: &Numbers) -> Said {
    let level = fact("item/experience_bottle", "Level", count(numbers.level));
    let mobs = fact("item/iron_sword", "Mobs defeated", count(numbers.mobs));
    match mode {
        Mode::Hardcore => {
            let first = match (&numbers.death, numbers.health) {
                (Some(death), _) => killer(death),
                (None, Some(half)) => {
                    let heart = "gui/sprites/hud/heart/hardcore_full";
                    Some(fact(heart, "Health", hearts(half)))
                }
                (None, None) => None,
            };
            let avoided = count(numbers.avoided);
            Said {
                number: count(numbers.days),
                words: if numbers.days == 1 {
                    "day survived"
                } else {
                    "days survived"
                }
                .into(),
                facts: vec![
                    first.unwrap_or_else(|| played(numbers.time)),
                    level,
                    fact("item/totem_of_undying", "Deaths avoided", avoided),
                    mobs,
                ],
            }
        }
        Mode::Creative => {
            let most = numbers.most.as_ref().and_then(|(id, times)| {
                let name = blocks::of_game(id)?.name;
                Some(fact(&format!("block:{id}"), name, count(*times)))
            });
            let mined = || fact("item/iron_pickaxe", "Blocks broken", count(numbers.mined));
            Said {
                number: count(numbers.placed),
                words: if numbers.placed == 1 {
                    "block placed"
                } else {
                    "blocks placed"
                }
                .into(),
                facts: vec![
                    most.unwrap_or_else(mined),
                    fact("block:bricks", "Block types", count(numbers.kinds as u64)),
                    fact("item/elytra", "Flown", far(numbers.flown)),
                    played(numbers.time),
                ],
            }
        }
        Mode::Survival | Mode::Adventure | Mode::Spectator => {
            let (number, unit) = time(numbers.time);
            // There were none before 1.12.
            let last = match numbers.advancements {
                Some((done, all)) => fact(
                    "item/nether_star",
                    "Advancements",
                    format!("{done} of {all}"),
                ),
                None => fact("item/iron_pickaxe", "Blocks mined", count(numbers.mined)),
            };
            Said {
                number,
                words: match unit {
                    "minute" => "minute played",
                    "minutes" => "minutes played",
                    "hour" => "hour played",
                    _ => "hours played",
                }
                .into(),
                facts: vec![
                    level,
                    fact("item/diamond_boots", "Travelled", far(numbers.travelled)),
                    mobs,
                    last,
                ],
            }
        }
    }
}

/// What an installation says: its version, what runs its mods, and what's in
/// it, with so many screenshots.
fn inside(one: &Installation, holds: &Holds, shots: usize) -> Said {
    let number = |of: usize| count(of as u64);
    let sum = |of: fn(&Numbers) -> u64| {
        let each = holds.worlds.iter().map(|held| of(&held.numbers));
        each.fold(0, u64::saturating_add)
    };
    let first = match &one.loader {
        Some(_) => {
            let on = |added: &&Added| added.on && added.sort == Sort::Mod;
            let mods = holds.mods.iter().filter(on).count();
            fact("item/redstone", "Mods", number(mods))
        }
        None => fact(
            "item/iron_sword",
            "Mobs defeated",
            count(sum(|all| all.mobs)),
        ),
    };
    // A server doesn't say how long somebody has played there.
    let time = match sum(|all| all.time) {
        0 => fact("item/compass_00", "Servers", number(holds.servers.len())),
        time => played(time),
    };
    Said {
        number: one.version.clone(),
        words: match &one.loader {
            Some(loader) => format!("{} {}", loader.kind.name(), loader.version).into(),
            None => "Minecraft".into(),
        },
        facts: vec![
            first,
            fact("item/map", "Worlds", number(holds.worlds.len())),
            time,
            fact("item/spyglass", "Screenshots", number(shots)),
        ],
    }
}

/// What somebody died of, by the game's names for it: what it's called here,
/// and its picture. One that starts as another does comes before it.
const CAUSES: [(&str, &str, &str); 52] = [
    ("lava", "Lava", "item/lava_bucket"),
    ("hotFloor", "Magma block", "block:magma_block"),
    ("inFire", "Fire", "block/fire_0"),
    ("onFire", "Fire", "block/fire_0"),
    ("fallingBlock", "Falling block", "block:gravel"),
    (
        "fallingStalactite",
        "Falling stalactite",
        "block/pointed_dripstone_down_tip",
    ),
    ("fall", "Falling", "item/feather"),
    ("accident.ladder", "Falling", "block/ladder"),
    ("accident.other_climbable", "Falling", "block/ladder"),
    (
        "accident.scaffolding",
        "Falling",
        "model/scaffolding_stable",
    ),
    ("accident.vines", "Falling", "block/vine"),
    ("accident.weeping_vines", "Falling", "block/weeping_vines"),
    ("accident.twisting_vines", "Falling", "block/twisting_vines"),
    ("accident", "Falling", "item/feather"),
    ("killer", "Falling", "item/feather"),
    ("assist", "Falling", "item/feather"),
    ("finish", "Falling", "item/feather"),
    ("drown", "Drowning", "gui/sprites/hud/air"),
    ("dryout", "Dehydration", "block/dead_bush"),
    ("explosion", "Explosion", "block:tnt"),
    ("badRespawnPoint", "Bed or anchor", "model/red_bed_head"),
    ("starve", "Starvation", "gui/sprites/hud/food_full"),
    ("cactus", "Cactus", "model/cactus"),
    ("sweetBerryBush", "Sweet berries", "item/sweet_berries"),
    ("inWall", "Suffocation", "block:sand"),
    ("cramming", "A crowd", "egg/zombie"),
    ("freeze", "Freezing", "gui/sprites/hud/heart/frozen_full"),
    ("outOfWorld", "The void", "item/ender_pearl"),
    ("outsideBorder", "World border", "item/barrier"),
    ("lightningBolt", "Lightning", "model/lightning_rod"),
    ("anvil", "Falling anvil", "model/anvil"),
    ("stalagmite", "Stalagmite", "block/pointed_dripstone_up_tip"),
    ("fireworks", "Firework", "item/firework_rocket"),
    ("flyIntoWall", "Flying into a wall", "item/elytra"),
    ("magic", "Magic", "item/splash_potion"),
    ("even_more_magic", "Magic", "item/splash_potion"),
    ("indirectMagic", "Magic", "item/splash_potion"),
    ("dragonBreath", "Dragon’s breath", "item/dragon_breath"),
    ("witherSkull", "Wither skull", "egg/wither"),
    ("wither", "Withering", "block/wither_rose"),
    ("sulfurCubeHot", "Hot sulfur", "block/potent_sulfur"),
    ("arrow", "Arrow", "item/arrow"),
    ("fireball", "Fireball", "item/fire_charge"),
    ("trident", "Trident", "item/trident"),
    ("thrown", "Something thrown", "item/snowball"),
    ("mace_smash", "Mace", "item/mace"),
    ("spear", "Spear", "item/iron_spear"),
    ("sting", "Sting", "item/honeycomb"),
    ("thorns", "Thorns", "item/iron_chestplate"),
    ("sonic_boom", "Sonic boom", "model/sculk_shrieker"),
    ("player", "Another player", "head.svg"),
    ("mob", "A mob", "item/bone"),
];

/// Who or what ended a hardcore life, if that's known. A killer with a name
/// shows its egg, whatever it did it with.
fn killer(death: &Death) -> Option<Fact> {
    let by = |icon: &str, name: &str| Some(fact(icon, "Killed by", name.to_owned()));
    match death.by.as_deref() {
        Some("player") => return by("head.svg", "Another player"),
        Some(mob) if let Some(name) = blocks::mob(mob) => return by(&format!("egg/{mob}"), name),
        _ => {}
    }
    let cause = death.cause.as_deref()?;
    let cause = cause
        .strip_prefix("attack.")
        .or_else(|| cause.strip_prefix("fell."))?;
    let mut all = CAUSES.iter();
    let known = all.find(|(id, ..)| {
        let rest = cause.strip_prefix(id);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    });
    match known {
        Some((_, name, icon)) => by(icon, name),
        None => by("item/bone", "Unknown"),
    }
}

impl Fact {
    /// Its picture, once there are any, `size` across.
    fn picture(&self, size: f32) -> Option<AnyElement> {
        let block = self.icon.strip_prefix("block:");
        let picture: SharedString = match block {
            _ if self.icon == crate::HEAD => crate::HEAD.into(),
            Some(id) => blocks::of_game(id)?.picture(blocks::SMALL)?.into(),
            None => blocks::icon(&self.icon)?.into(),
        };
        // One with depth has room round it in its own picture.
        let deep = block.is_some() || self.icon.starts_with("model/");
        let size = if deep { size * 1.24 } else { size };
        Some(
            img(picture)
                .size(px(size))
                .flex_none()
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
        )
    }
}

/// The number on a card, and its words: under it, or beside it on a phone.
fn heading(number: String, words: String, beside: bool, style: &Style) -> Div {
    let line = if beside { LESS } else { LARGE };
    // A version can be a long word: "26.4-snapshot-3".
    let size = line.min(LONGEST / (number.chars().count() as f32 * 0.58));
    // nothing-custom: number, a number larger than any title.
    let large = div()
        .text_size(px(size))
        .line_height(px(line))
        .whitespace_nowrap()
        .font_weight(FontWeight::SEMIBOLD)
        .child(number);
    let words = div()
        .text_size(text::BODY.px())
        .line_height(text::BODY.line_px())
        .text_color(style.muted)
        .child(words);
    let both = div().flex();
    match beside {
        true => both.items_baseline().gap(px(space::S)),
        false => both.flex_col().gap(px(4.)),
    }
    .child(large)
    .child(words)
}

/// A card to read, as tall as what's beside it, or as it needs to be.
fn frame(label: String, tall: Option<f32>, style: &Style) -> Stateful<Div> {
    // nothing-custom: number, a card with nothing to press.
    let card = div()
        .id("numbers")
        .debug_selector(|| "numbers".into())
        .w_full()
        .rounded(px(radius::SURFACE))
        .bg(style.inset)
        .flex()
        .flex_col()
        .justify_between()
        .role(Role::Group)
        .aria_label(label);
    match tall {
        Some(tall) => card.h(px(tall)).p(px(ROOM)),
        None => card.p(px(16.)).gap(px(14.)),
    }
}

impl Launcher {
    /// What a world has to say, `tall` beside its picture, or under it in so
    /// much `width`.
    pub(super) fn numbers_card(
        mode: Mode,
        numbers: &Numbers,
        tall: Option<f32>,
        width: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        Self::card(said(mode, numbers), tall, width, style, window, cx)
    }

    /// The same for what's in `one`.
    pub(super) fn inside_card(
        &self,
        one: &Installation,
        tall: Option<f32>,
        width: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let holds = self.holds_of(&one.id);
        // The page of them knows best, once it has looked.
        let shots = match &self.shots {
            Some(shots) => shots.iter().filter(|shot| shot.of == one.id).count(),
            None => holds.shots,
        };
        Self::card(inside(one, holds, shots), tall, width, style, window, cx)
    }

    fn card(
        said: Said,
        tall: Option<f32>,
        width: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let mut label = format!("{} {}", said.number, said.words);
        for fact in &said.facts {
            label.push_str(&format!(", {}: {}", fact.name, fact.value));
        }
        let head = heading(said.number, said.words.into_owned(), tall.is_none(), style);
        let card = frame(label, tall, style).child(head);
        if tall.is_some() {
            let rows = said.facts.iter().map(|fact| row(fact, style));
            return card.child(div().flex().flex_col().gap(px(ROOM)).children(rows));
        }
        let across = if width < FOUR { 2 } else { 4 };
        let places = Places::new("tiles", across, window, cx);
        let tiles = said.facts.iter().map(|fact| {
            let tile = tile(fact, style);
            places.holds(ElementId::Name(fact.name.clone().into()), tile)
        });
        let mut tiles = tiles.collect::<Vec<_>>().into_iter();
        let mut lines = div().flex().flex_col().gap(px(7.));
        while tiles.len() > 0 {
            let line = div().flex().gap(px(7.));
            lines = lines.child(line.children(tiles.by_ref().take(across)));
        }
        card.child(lines)
    }
}

/// A picture, its name and its value at the end.
fn row(fact: &Fact, style: &Style) -> Div {
    // All of it is there, a little smaller, where it's long.
    let long = fact.name.chars().count() + fact.value.chars().count() > 19;
    let value = if long { text::SECONDARY } else { text::BODY };
    // nothing-custom: number, a picture on a tile, and a number.
    div()
        .flex()
        .items_center()
        .gap(px(9.))
        .child(
            div()
                .flex_none()
                .size(px(TILE))
                .rounded(px(TILE_CORNERS))
                .bg(style.fill)
                .flex()
                .items_center()
                .justify_center()
                .children(fact.picture(22.)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(value.px())
                .text_color(style.muted)
                .child(fact.name.clone()),
        )
        .child(
            div()
                .flex_none()
                .text_size(value.px())
                .font_weight(FontWeight::SEMIBOLD)
                .child(fact.value.clone()),
        )
}

/// The same for a phone: one of a few beside each other.
fn tile(fact: &Fact, style: &Style) -> Div {
    let long = fact.value.chars().count() > 11;
    let value = if long { text::SECONDARY } else { text::BODY };
    // nothing-custom: number, a picture and a number on a tile.
    div()
        .flex_1()
        .min_w_0()
        .rounded(px(TILE_CORNERS + 2.))
        .bg(style.fill)
        .py(px(space::M))
        .px(px(4.))
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .h(px(26.))
                .mb(px(6.))
                .flex()
                .items_center()
                .children(fact.picture(22.)),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(value.px())
                .line_height(text::BODY.line_px())
                .font_weight(FontWeight::SEMIBOLD)
                .child(fact.value.clone()),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(text::CAPTION.px())
                .line_height(text::CAPTION.line_px())
                .text_color(style.muted)
                .child(fact.name.clone()),
        )
}

/// Every picture there is for a fact, for a test to look at.
#[cfg(test)]
pub fn icons() -> Vec<String> {
    let numbers = Numbers {
        health: Some(1),
        advancements: Some((1, 1)),
        ..Numbers::default()
    };
    let old = Numbers::default();
    let modes = [Mode::Survival, Mode::Hardcore, Mode::Creative];
    let facts = modes.iter().flat_map(|mode| said(*mode, &numbers).facts);
    let facts = facts.chain(said(Mode::Survival, &old).facts);
    let facts = facts.chain(tests::insides().into_iter().flat_map(|said| said.facts));
    let causes = CAUSES.iter().map(|(.., icon)| (*icon).to_owned());
    let mut all: Vec<String> = facts.map(|fact| fact.icon).chain(causes).collect();
    all.retain(|icon| icon != crate::HEAD);
    all.sort_unstable();
    all.dedup();
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::holds::{HeldServer, HeldWorld};
    use frogspawn_core::loader::{Kind, Loader};
    use frogspawn_core::worlds::{Server, World};

    fn names(said: &Said) -> Vec<(&str, &str)> {
        let all = said.facts.iter();
        all.map(|fact| (fact.name.as_str(), fact.value.as_str()))
            .collect()
    }

    #[test]
    fn numbers_are_said_as_people_say_them() {
        let counts = [
            (0, "0"),
            (318, "318"),
            (8420, "8,420"),
            (99_999, "99,999"),
            (100_000, "100K"),
            (1_260_000, "1.2M"),
            (999_999_999, "999M"),
            (3_000_000_000, "3B"),
        ];
        for (number, words) in counts {
            assert_eq!(count(number), words);
        }
        for (metres, words) in [
            (0, "0 m"),
            (999, "999 m"),
            (1000, "1 km"),
            (3870, "3.8 km"),
            (38_900, "38 km"),
        ] {
            assert_eq!(far(metres * 100), words);
        }
        assert_eq!([0, 1, 16, 17].map(hearts), ["0", "½", "8", "8½"]);
        let times = [0, 60, 3599, 3600, 43_200].map(|seconds| {
            let (number, unit) = time(seconds);
            format!("{number} {unit}")
        });
        assert_eq!(
            times,
            ["0 minutes", "1 minute", "59 minutes", "1 hour", "12 hours"]
        );
    }

    #[test]
    fn each_way_to_play_says_its_own() {
        let mut numbers = Numbers {
            time: 43_200,
            days: 214,
            level: 27,
            health: Some(17),
            travelled: 3_800_000,
            mobs: 318,
            avoided: 2,
            advancements: Some((41, 127)),
            mined: 9,
            ..Numbers::default()
        };
        let survival = said(Mode::Survival, &numbers);
        assert_eq!(
            (survival.number.as_str(), survival.words.as_ref()),
            ("12", "hours played")
        );
        let wanted = [
            ("Level", "27"),
            ("Travelled", "38 km"),
            ("Mobs defeated", "318"),
            ("Advancements", "41 of 127"),
        ];
        assert_eq!(names(&survival), wanted);
        numbers.advancements = None;
        assert_eq!(
            names(&said(Mode::Adventure, &numbers))[3],
            ("Blocks mined", "9")
        );
        let hard = said(Mode::Hardcore, &numbers);
        assert_eq!(
            (hard.number.as_str(), hard.words.as_ref()),
            ("214", "days survived")
        );
        assert_eq!(names(&hard)[0], ("Health", "8½"));
        // Nobody saw it: how long they had, then.
        numbers.death = Some(Death::default());
        assert_eq!(
            names(&said(Mode::Hardcore, &numbers))[0],
            ("Played", "12 hours")
        );
        assert_eq!(said(Mode::Creative, &numbers).facts.len(), 4);
    }

    /// An installation with `kind` to run its mods, and what's in it.
    fn made(kind: Option<Kind>, worlds: usize, servers: usize) -> (Installation, Holds) {
        let one = Installation {
            id: "mine".into(),
            name: "Mine".into(),
            block: "grass".into(),
            version: "26.4.1".into(),
            horizon: false,
            loader: kind.map(|kind| Loader {
                kind,
                version: "0.17.2".into(),
            }),
            pack: None,
            shared: None,
            sent: None,
            coming: None,
            wants: None,
            memory: 4,
            hears: false,
            sees: false,
            created: 0,
            played: None,
            joined: Default::default(),
            added: Default::default(),
        };
        let world = HeldWorld {
            drawn: None,
            before: None,
            world: World {
                folder: "Pond".into(),
                name: "Pond".into(),
                mode: Mode::Survival,
                played: 0,
                fresh: false,
                version: None,
                picture: None,
            },
            numbers: Box::default(),
            backups: Vec::new(),
            view: None,
        };
        let server = HeldServer {
            server: Server {
                name: "Friends".into(),
                address: "example.org".into(),
                picture: None,
            },
            view: None,
        };
        let holds = Holds {
            worlds: vec![world; worlds],
            servers: vec![server; servers],
            ..Holds::default()
        };
        (one, holds)
    }

    /// One with mods and one without, played and not.
    pub fn insides() -> Vec<Said> {
        let kinds = [Some(Kind::Fabric), None].into_iter();
        let all = kinds.flat_map(|kind| [(kind, 0), (kind, 60)]);
        all.map(|(kind, time)| {
            let (one, mut holds) = made(kind, 1, 1);
            holds.worlds[0].numbers.time = time;
            inside(&one, &holds, 0)
        })
        .collect()
    }

    #[test]
    fn an_installation_says_whats_in_it() {
        let added = |sort, on| Added {
            sort,
            file: "one.jar".into(),
            name: "One".into(),
            on,
            sha1: String::new(),
            size: 0,
            from: None,
            helper: false,
            packed: false,
        };
        let (one, mut holds) = made(Some(Kind::Fabric), 2, 1);
        holds.mods = vec![
            added(Sort::Mod, true),
            added(Sort::Mod, true),
            added(Sort::Mod, false),
            added(Sort::Textures, true),
        ];
        for held in &mut holds.worlds {
            held.numbers.time = 7200;
            held.numbers.mobs = 320;
        }
        let modded = inside(&one, &holds, 23);
        let head = (modded.number.as_str(), modded.words.as_ref());
        assert_eq!(head, ("26.4.1", "Fabric 0.17.2"));
        let wanted = [
            ("Mods", "2"),
            ("Worlds", "2"),
            ("Played", "4 hours"),
            ("Screenshots", "23"),
        ];
        assert_eq!(names(&modded), wanted);
        let (one, _) = made(None, 0, 0);
        let plain = inside(&one, &holds, 0);
        assert_eq!(plain.words, "Minecraft");
        assert_eq!(names(&plain)[0], ("Mobs defeated", "640"));
        // Only ever on servers, which don't say how long.
        let (one, holds) = made(None, 0, 3);
        assert_eq!(names(&inside(&one, &holds, 0))[2], ("Servers", "3"));
    }

    #[test]
    fn every_death_has_its_picture() {
        let of = |cause: &str| {
            let death = Death {
                cause: Some(cause.to_owned()),
                by: None,
            };
            killer(&death).map(|fact| (fact.value, fact.icon)).unwrap()
        };
        for (cause, name) in [
            ("attack.lava.player", "Lava"),
            ("attack.fall", "Falling"),
            ("attack.fallingBlock.player", "Falling block"),
            ("attack.fallingStalactite", "Falling stalactite"),
            ("fell.accident.generic", "Falling"),
            ("fell.finish.item", "Falling"),
            ("attack.fireball", "Fireball"),
            ("attack.fireworks.item", "Firework"),
            ("attack.wither.player", "Withering"),
            ("attack.witherSkull", "Wither skull"),
            ("attack.badRespawnPoint.message", "Bed or anchor"),
            ("attack.magic", "Magic"),
            ("attack.generic", "Unknown"),
            ("attack.ofAMod", "Unknown"),
        ] {
            assert_eq!(of(cause).0, name, "{cause}");
        }
        assert_eq!(of("fell.accident.vines").1, "block/vine");
    }
}
