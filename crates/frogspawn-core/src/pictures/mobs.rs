//! Mobs, drawn from shapes of our own in `mobs.txt`, made in sixteenths of a
//! block with their feet at the bottom.

use std::collections::HashMap;
use std::sync::OnceLock;

type Colour = u32;

/// The sixteen dyes, by the numbers the game has for them.
pub(crate) const DYES: [Colour; 16] = [
    0xf4f5f2, 0xf09a3c, 0xc75ac0, 0x6fb6e0, 0xf5cf45, 0x86c93a, 0xf29ab8, 0x555962, 0xa2a49f,
    0x2b98a0, 0x8a45b5, 0x4350a8, 0x80543a, 0x62793a, 0xb23a36, 0x2b2b34,
];
const DARK: Colour = 0x1a1240;
const LIGHT: Colour = 0xfff6d8;

/// Draws a rectangle: how far forward and up, how wide and tall, and its
/// colour. Those that shine are said to.
pub(crate) type Pen<'a> = &'a mut dyn FnMut([f32; 4], Colour, bool);

/// Where a mob is at home.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Ground,
    Air,
    Water,
}

/// One of the kinds of mob there's a drawing of.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Kind(u16);

impl std::fmt::Debug for Kind {
    fn fmt(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        out.write_str(self.name())
    }
}

/// How a shape is coloured.
#[derive(Clone, Debug)]
enum Hue {
    Plain(Colour),
    /// By the coat, or else the marks. Nothing is none, or a dye.
    Coat(bool, Vec<Option<Colour>>),
    Dye(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Box,
    Head,
    Plain,
    Shines,
    Legs,
    Collar,
    Saddle,
}

#[derive(Clone, Debug)]
struct Part {
    shape: Shape,
    at: [i32; 4],
    hue: Hue,
}

#[derive(Debug)]
struct Drawing {
    name: &'static str,
    way: Way,
    size: i32,
    /// How far it reaches to either side.
    half: i32,
    tall: i32,
    parts: Vec<Part>,
}

struct Book {
    all: Vec<Drawing>,
    names: HashMap<&'static str, Kind>,
}

fn book() -> &'static Book {
    static BOOK: OnceLock<Book> = OnceLock::new();
    BOOK.get_or_init(|| read(include_str!("mobs.txt")))
}

/// The drawings as they're written: what each one says itself, before those
/// it's like.
#[derive(Clone, Default)]
struct Draft {
    names: Vec<&'static str>,
    lines: Vec<Line>,
    hues: HashMap<&'static str, Hue>,
    way: Option<Way>,
    size: i32,
}

#[derive(Clone)]
enum Line {
    Like(&'static str),
    Shape(Shape, [i32; 4], &'static str),
    Art(i32, i32, Vec<&'static str>),
}

/// Reads the drawings. They're part of the program, so what's wrong in them
/// is left out here, and found by the tests.
fn read(text: &'static str) -> Book {
    let mut shared = Draft::default();
    let mut drafts: Vec<Draft> = Vec::new();
    for line in text.lines() {
        let draft = drafts.last_mut().unwrap_or(&mut shared);
        if let Some(row) = line.strip_prefix('|') {
            if let Some(Line::Art(_, _, rows)) = draft.lines.last_mut() {
                rows.push(row);
            }
            continue;
        }
        let mut words = line.split_whitespace();
        let Some(first) = words.next() else { continue };
        let words: Vec<&'static str> = words.collect();
        let number = |at: usize| words.get(at).and_then(|it| it.parse::<i32>().ok());
        let shape = match first {
            "=" => {
                drafts.push(Draft {
                    names: words,
                    size: 1,
                    ..Draft::default()
                });
                continue;
            }
            "var" | "var2" => {
                if let Some((name, of)) = words.split_first() {
                    let marks = first == "var2";
                    let hue = match of {
                        ["dye"] => Hue::Dye(marks),
                        _ => Hue::Coat(marks, of.iter().map(|of| hex(of)).collect()),
                    };
                    draft.hues.insert(name, hue);
                }
                continue;
            }
            "way" => {
                draft.way = match words.first() {
                    Some(&"air") => Some(Way::Air),
                    Some(&"water") => Some(Way::Water),
                    _ => None,
                };
                continue;
            }
            "size" => {
                draft.size = number(0).unwrap_or(1);
                continue;
            }
            "like" => {
                draft.lines.extend(words.first().map(|it| Line::Like(it)));
                continue;
            }
            "art" => {
                if let (Some(x), Some(y)) = (number(0), number(1)) {
                    draft.lines.push(Line::Art(x, y, Vec::new()));
                }
                continue;
            }
            "b" => Shape::Box,
            "h" => Shape::Head,
            "r" => Shape::Plain,
            "l" => Shape::Shines,
            "g" => Shape::Legs,
            "c" => Shape::Collar,
            "s" => Shape::Saddle,
            _ => continue,
        };
        let at = match shape {
            // Legs reach the ground.
            Shape::Legs => [number(0), Some(0), number(1), number(2)],
            _ => [number(0), number(1), number(2), number(3)],
        };
        if let [Some(x), Some(y), Some(wide), Some(tall)] = at {
            let of = match shape {
                Shape::Collar => "-",
                _ => words.last().copied().unwrap_or("-"),
            };
            draft.lines.push(Line::Shape(shape, [x, y, wide, tall], of));
        }
    }
    let mut book = Book {
        all: Vec::new(),
        names: HashMap::new(),
    };
    for draft in &drafts {
        let mut hues = shared.hues.clone();
        gather(draft, &drafts, &mut hues, 0);
        let mut parts = Vec::new();
        flatten(draft, &drafts, &hues, &mut parts, 0);
        // What's only on some, or on their backs, isn't in their way.
        let edges = parts.iter().filter(|part| part.shape != Shape::Saddle);
        let half = edges.clone().map(|part| {
            let far = if part.shape == Shape::Legs { 3 } else { 0 };
            (-part.at[0]).max(part.at[0] + part.at[2] + far)
        });
        let tall = edges.map(|part| part.at[1] + part.at[3]).max();
        let kind = Kind(book.all.len() as u16);
        for name in &draft.names {
            book.names.insert(name, kind);
        }
        book.all.push(Drawing {
            name: draft.names.first().copied().unwrap_or(""),
            way: draft.way.unwrap_or(Way::Ground),
            size: draft.size,
            half: half.max().unwrap_or(0),
            tall: tall.unwrap_or(0),
            parts,
        });
    }
    book
}

fn hex(text: &str) -> Option<Colour> {
    Colour::from_str_radix(text, 16)
        .ok()
        .filter(|_| text.len() == 6)
}

fn named<'a>(name: &str, drafts: &'a [Draft]) -> Option<&'a Draft> {
    drafts.iter().find(|draft| draft.names.contains(&name))
}

/// Its colours, over those of what it's like.
fn gather(draft: &Draft, drafts: &[Draft], hues: &mut HashMap<&'static str, Hue>, deep: usize) {
    for line in &draft.lines {
        if let Line::Like(name) = line
            && let Some(like) = named(name, drafts)
            && deep < 4
        {
            gather(like, drafts, hues, deep + 1);
        }
    }
    hues.extend(draft.hues.iter().map(|(name, hue)| (*name, hue.clone())));
}

fn flatten(
    draft: &Draft,
    drafts: &[Draft],
    hues: &HashMap<&'static str, Hue>,
    parts: &mut Vec<Part>,
    deep: usize,
) {
    let hue = |name: &str| match hues.get(name) {
        Some(hue) => Some(hue.clone()),
        None => hex(name).map(Hue::Plain),
    };
    for line in &draft.lines {
        match line {
            Line::Like(name) => {
                if let Some(like) = named(name, drafts).filter(|_| deep < 4) {
                    flatten(like, drafts, hues, parts, deep + 1);
                }
            }
            Line::Shape(shape, at, of) => {
                let of = match shape {
                    Shape::Collar => Some(Hue::Dye(true)),
                    _ => hue(of),
                };
                parts.extend(of.map(|hue| Part {
                    shape: *shape,
                    at: *at,
                    hue,
                }));
            }
            Line::Art(x, y, rows) => {
                for (down, row) in rows.iter().enumerate() {
                    let y = y + (rows.len() - 1 - down) as i32;
                    // One piece for each run of a colour.
                    let mut from = 0;
                    while from < row.len() {
                        let Some(of) = row.get(from..=from) else {
                            break;
                        };
                        let rest = row[from..].bytes();
                        let run = rest.take_while(|it| *it == of.as_bytes()[0]).count();
                        if !matches!(of, "." | " ") {
                            parts.extend(hue(of).map(|hue| Part {
                                shape: Shape::Plain,
                                at: [x + from as i32, y, run as i32, 1],
                                hue,
                            }));
                        }
                        from += run;
                    }
                }
            }
        }
    }
}

/// Drawings that are only part of others, or of a player.
const PARTS: [&str; 4] = ["illager_face", "fish_small", "fish_large", "person"];

impl Kind {
    /// A mob by its name without what it's from, the oldest names too.
    /// Nothing for one that's not known.
    pub fn of(name: &str) -> Option<Kind> {
        let name = name.to_lowercase();
        let kind = book().names.get(name.as_str()).copied();
        kind.filter(|_| !PARTS.contains(&name.as_str()))
    }

    /// Every kind, and those that come in shapes of their own.
    pub fn all() -> impl Iterator<Item = Kind> {
        (0..book().all.len() as u16)
            .map(Kind)
            .filter(|kind| !PARTS.contains(&kind.name()))
    }

    pub fn name(self) -> &'static str {
        self.drawing().map_or("", |it| it.name)
    }

    fn drawing(self) -> Option<&'static Drawing> {
        book().all.get(usize::from(self.0))
    }

    pub(crate) fn is(self, name: &str) -> bool {
        self.name() == name
    }

    pub(crate) fn way(self) -> Way {
        self.drawing().map_or(Way::Ground, |it| it.way)
    }

    /// Too large to stand among the rest.
    pub(crate) fn is_huge(self) -> bool {
        ["ender_dragon", "ghast", "happy_ghast"].contains(&self.name())
    }

    /// Lives in the water, or drowned in it.
    pub(crate) fn swims(self) -> bool {
        self.way() == Way::Water || self.is("drowned")
    }
}

/// What the game does to mobs with certain names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trick {
    /// "Dinnerbone", or "Grumm".
    Upturned,
    /// A sheep called "jeb_".
    Rainbow,
}

/// One mob near the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mob {
    pub kind: Kind,
    /// Which of its breeds or colours it is.
    pub coat: u8,
    /// Its marks, its collar's dye or where it's from.
    pub mark: u8,
    /// In halves: a small slime is 1, any other mob 2.
    pub size: u8,
    pub young: bool,
    /// The player tamed it.
    pub yours: bool,
    /// It has a saddle on, or for a creeper, lightning struck it.
    pub saddled: bool,
    pub trick: Option<Trick>,
}

pub(crate) fn mix(a: Colour, b: Colour, much: f32) -> Colour {
    [16, 8, 0].into_iter().fold(0, |all, at| {
        let (a, b) = ((a >> at & 255) as f32, (b >> at & 255) as f32);
        all | ((a + (b - a) * much).round() as Colour) << at
    })
}

/// A box, lit from above and shaded behind, with a little grain.
pub(crate) fn solid([x, y, wide, tall]: [i32; 4], of: Colour, pen: Pen) {
    let mut put = |at: [i32; 4], of: Colour| pen(at.map(|it| it as f32), of, false);
    put([x, y, wide, tall], of);
    // Those as large as houses need less of it.
    let step = if wide * tall > 1200 { 2 } else { 1 };
    for up in (y..y + tall).step_by(step) {
        for along in (x..x + wide).step_by(step) {
            let grain = ((along * 73 + up * 151 + along * up * 37) ^ (along << 3)).rem_euclid(11);
            if grain < 2 {
                let to = if grain == 1 { LIGHT } else { DARK };
                let step = step as i32;
                let across = step.min(x + wide - along);
                let high = step.min(y + tall - up);
                put([along, up, across, high], mix(of, to, 0.07));
            }
        }
    }
    put([x, y, 1, tall], mix(of, DARK, 0.16));
    if tall > 3 {
        put([x, y, wide, 1], mix(of, DARK, 0.16));
    }
    put([x, y + tall - 1, wide, 1], mix(of, LIGHT, 0.2));
}

impl Mob {
    pub fn new(kind: Kind) -> Mob {
        Mob {
            kind,
            coat: 0,
            mark: 14,
            size: 2,
            young: false,
            yours: false,
            saddled: false,
            trick: None,
        }
    }

    fn scale(&self) -> f32 {
        let size = self.kind.drawing().map_or(1, |it| it.size) as f32;
        let young = if self.young { 0.5 } else { 1. };
        size * young * f32::from(self.size.clamp(1, 4)) / 2.
    }

    /// How far it reaches to either side, in sixteenths.
    pub(crate) fn half(&self) -> f32 {
        self.kind.drawing().map_or(8, |it| it.half) as f32 * self.scale()
    }

    pub(crate) fn tall(&self) -> f32 {
        self.kind.drawing().map_or(16, |it| it.tall) as f32 * self.scale()
    }

    pub(crate) fn draw(&self, pen: Pen) {
        let Some(drawing) = self.kind.drawing() else {
            return;
        };
        let (scale, tall) = (self.scale(), drawing.tall as f32);
        let upturned = self.trick == Some(Trick::Upturned);
        let mut pen = |[x, y, wide, high]: [f32; 4], of: Colour, lit: bool| {
            let y = if upturned { tall - y - high } else { y };
            pen([x, y, wide, high].map(|it| it * scale), of, lit);
        };
        for part in &drawing.parts {
            self.part(part, &mut pen);
        }
    }

    fn colour(&self, hue: &Hue) -> Option<Colour> {
        let of = |marks: bool| usize::from(if marks { self.mark } else { self.coat });
        match hue {
            Hue::Plain(of) => Some(*of),
            Hue::Dye(marks) => Some(DYES[of(*marks) % 16]),
            Hue::Coat(marks, all) => all.get(of(*marks) % all.len().max(1)).copied().flatten(),
        }
    }

    fn part(&self, part: &Part, pen: Pen) {
        let ([x, y, wide, tall], shape) = (part.at, part.shape);
        let saddled = self.saddled;
        if (shape == Shape::Collar && !self.yours) || (shape == Shape::Saddle && !saddled) {
            return;
        }
        let Some(of) = self.colour(&part.hue) else {
            return;
        };
        let mut put = |at: [i32; 4], of: Colour, lit: bool| pen(at.map(|it| it as f32), of, lit);
        // Wool of every colour, for the one sheep that has it.
        if self.trick == Some(Trick::Rainbow) && matches!(part.hue, Hue::Dye(false)) {
            for along in x..x + wide {
                let of = DYES[[14, 1, 4, 5, 3, 10][(along.rem_euclid(18) / 3) as usize]];
                put([along, y, 1, tall], of, false);
            }
            if shape == Shape::Head {
                put([x - 1, y - 1, 1, tall], DARK, false);
            }
            return;
        }
        match shape {
            Shape::Box | Shape::Saddle => solid(part.at, of, pen),
            Shape::Head => {
                // Its shade falls on what's behind it, not on the air.
                let behind = i32::from(x > -3);
                let shade = mix(of, DARK, 0.4);
                put([x - behind, y - 1, wide + behind, tall], shade, false);
                solid(part.at, of, pen);
            }
            Shape::Legs => {
                put([x + 3, 0, wide, tall], mix(of, DARK, 0.36), false);
                put([x, 0, wide, tall], of, false);
                put([x, 0, 1, tall], mix(of, DARK, 0.16), false);
            }
            Shape::Plain | Shape::Collar => put(part.at, of, false),
            Shape::Shines => put(part.at, of, true),
        }
    }
}

/// A carpet or harness by its dye's name.
pub(crate) fn dye(name: &str) -> Option<u8> {
    const NAMES: [&str; 16] = [
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black",
    ];
    debug_assert_eq!(NAMES.len(), DYES.len());
    // The longest that fits: "light_blue" before "blue".
    let fits = |of: &&str| {
        name.strip_prefix(*of)
            .is_some_and(|it| it.starts_with('_') || it.is_empty())
    };
    NAMES.iter().position(fits).map(|at| at as u8)
}

/// Somebody else, far off at night.
pub(crate) fn stranger(pen: Pen) {
    let dark = 0x1c2236;
    for at in [
        [-4., 0., 8., 12.],
        [-4., 12., 8., 12.],
        [-7., 12., 3., 12.],
        [4., 12., 3., 12.],
        [-4., 24., 8., 8.],
    ] {
        pen(at, dark, false);
    }
    pen([-3., 27., 2., 2.], 0xffffff, true);
    pen([1., 27., 2., 2.], 0xffffff, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_drawing_is_whole() {
        let mut names = Vec::new();
        for line in include_str!("mobs.txt").lines() {
            let words: Vec<_> = line.split_whitespace().collect();
            let known = [
                "=", "#", "way", "size", "var", "var2", "like", "art", "b", "h", "r", "l", "g",
                "c", "s",
            ];
            let right =
                line.starts_with('|') || words.first().is_none_or(|first| known.contains(first));
            assert!(right, "{line}");
            if let Some(("=", rest)) = words.split_first().map(|(a, b)| (*a, b)) {
                names.extend(rest.iter().map(|it| (*it).to_owned()));
            }
            if let ["like", name] = words[..] {
                assert!(book().names.contains_key(name), "{line}");
            }
        }
        let many = names.len();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), many);
    }

    #[test]
    fn every_mob_draws_something_in_every_colour() {
        for kind in Kind::all() {
            for number in 0..=255 {
                let mob = Mob {
                    coat: number,
                    mark: number.wrapping_mul(7),
                    young: number % 2 == 1,
                    yours: number % 3 == 0,
                    saddled: number % 5 == 0,
                    size: number,
                    trick: (number % 7 == 0).then_some(Trick::Upturned),
                    ..Mob::new(kind)
                };
                let mut many = 0;
                mob.draw(&mut |[x, _, wide, high], _, _| {
                    assert!(wide > 0. && high > 0., "{kind:?}");
                    assert!(x + wide <= mob.half() + 14., "{kind:?}");
                    many += 1;
                });
                assert!(many > 5, "{kind:?}");
                assert!(mob.tall() > 0.);
            }
        }
    }

    #[test]
    fn mobs_go_by_their_old_names_too() {
        let name = |name: &str| Kind::of(name).map(Kind::name);
        assert_eq!(name("PigZombie"), Some("zombified_piglin"));
        assert_eq!(name("VillagerGolem"), Some("iron_golem"));
        assert_eq!(name("person"), None);
        assert_eq!(name("chest_minecart"), None);
    }

    #[test]
    fn every_mob_in_the_game_is_here() {
        for name in "allay armadillo armor_stand axolotl bat bee blaze bogged breeze camel \
            camel_husk cat cave_spider chicken cod copper_golem cow creaking creeper dolphin \
            donkey drowned elder_guardian ender_dragon enderman endermite evoker fox frog \
            frostbite ghast giant glow_squid goat guardian happy_ghast hoglin horse husk \
            illusioner iron_golem llama magma_cube mannequin mooshroom mule nautilus ocelot \
            panda parched parrot phantom pig piglin piglin_brute pillager polar_bear pufferfish \
            rabbit ravager salmon sheep shulker silverfish skeleton skeleton_horse slime sniffer \
            snow_golem spider squid stray strider sulfur_cube tadpole trader_llama turtle vex \
            villager vindicator wandering_trader warden witch wither wither_skeleton wolf zoglin \
            zombie zombie_horse zombie_nautilus zombie_villager zombified_piglin"
            .split_whitespace()
        {
            assert!(Kind::of(name).is_some(), "{name}");
        }
    }
}
