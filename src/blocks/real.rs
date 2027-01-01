//! The game's own blocks, drawn from a version that's been downloaded: its
//! models and textures are read out of its jar, and never shipped.

use super::{BLOCKS, Block, LIST, behind};
use frogspawn_core::known;
use frogspawn_core::loader::{Jar, open, opened, part};
use frogspawn_core::prepare::{is_newest_here, newest_client};
use frogspawn_core::store::{Store, write};
use frogspawn_core::{Error, Result};
use image::codecs::png::{CompressionType, FilterType, PngEncoder};
use image::{ImageFormat, Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

const GAME: &str = "assets/minecraft/";
/// What says how each is shown in the game's lists, since 1.21.4.
const ITEMS: &str = "assets/minecraft/items/";
/// The most a texture may be across.
const LARGEST: u32 = 1024;
/// The same block again, but for what it does.
const TWINS: [&str; 2] = ["waxed_", "infested_"];
/// With nothing to see but a sign that they're there.
const UNSEEN: [&str; 5] = ["air", "barrier", "light", "structure_void", "moving_piston"];

type Point = [f32; 3];

/// One side of a part of a block, as it's seen.
struct Side {
    /// Its corner, and from there its edges across and down. Up is up, and
    /// the last towards whoever looks.
    corner: Point,
    across: Point,
    down: Point,
    /// What it shows of its texture, in parts of 16, and how far that's turned.
    shows: [f32; 4],
    turned: u64,
    texture: Arc<RgbaImage>,
    colour: [f32; 3],
}

enum Shape {
    Solid(Vec<Side>),
    /// What's flat in the game's own lists too, as a door.
    Flat(Vec<(Arc<RgbaImage>, [f32; 3])>),
}

pub struct Real {
    pub blocks: Vec<Block>,
    /// Where each is among those.
    places: HashMap<&'static str, usize>,
    /// What the game calls its mobs, by id.
    mobs: HashMap<String, String>,
    /// Its jar, read once there's something to draw that hasn't been. It's open
    /// all along, as it may be deleted meanwhile.
    jar: std::fs::File,
    files: Mutex<Option<Files>>,
    /// Where all that's drawn is kept.
    drawn: PathBuf,
}

/// What there is to say of a jar without opening it.
#[derive(Serialize, Deserialize)]
struct Listed {
    blocks: Vec<One>,
    mobs: HashMap<String, String>,
}

/// A block: its id, its name, what the game calls it, its colour and its
/// place among those given out.
type One = (String, String, String, u32, Option<usize>);

/// Another number has every list made and every block drawn anew: for when
/// that changes. So does another list of our own.
fn form() -> u64 {
    const FORM: u64 = 3;
    let mut hasher = DefaultHasher::new();
    (FORM, LIST).hash(&mut hasher);
    hasher.finish()
}

/// The game's blocks, as they look now: out of the newest version that's here,
/// or of one fetched for it where all of them are old. Nothing's fetched
/// before there's any version, and `waits` is called before that.
pub fn read(store: &Store, waits: impl FnOnce()) -> Result<Option<Real>> {
    let folder = store.shared().join("versions");
    let versions = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let versions = versions.map(|version| version.path().join("client.jar"));
    let here: Vec<PathBuf> = versions.filter(|jar| jar.exists()).collect();
    if here.is_empty() {
        return Ok(None);
    }
    // A newer version has more of them.
    let count = |path: &Path| {
        known::from(store, path, ("items", 1), || {
            let jar = open(path)?;
            let names = jar.file_names().flatten();
            Ok(names.filter(|name| name.starts_with(ITEMS)).count())
        })
    };
    let counted = here
        .into_iter()
        .filter_map(|jar| Some((count(&jar).ok()?, jar)));
    let jar = match counted.max_by_key(|(count, _)| *count) {
        Some((1.., jar)) => jar,
        _ => {
            if !is_newest_here(store) {
                waits();
            }
            newest_client(store)?
        }
    };
    from_jar(store, jar)
}

fn from_jar(store: &Store, jar: PathBuf) -> Result<Option<Real>> {
    let listed = known::from(store, &jar, ("blocks", form()), || list(&jar))?;
    let drawn = store.known().join("drawn");
    let own = format!("{:016x}", known::mark(&jar, form())?);
    // Those of another version, or as they were drawn before.
    for old in std::fs::read_dir(&drawn).into_iter().flatten().flatten() {
        if old.file_name() != *own {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    // They're there as long as Frogspawn is open.
    let blocks = listed.blocks.into_iter();
    let blocks = blocks.map(|(id, name, game, tint, order)| Block {
        id: String::leak(id),
        name: String::leak(name),
        game: String::leak(game),
        tint,
        order,
    });
    let blocks: Vec<Block> = blocks.collect();
    let places = blocks.iter().enumerate().map(|(at, one)| (one.id, at));
    let real = Real {
        places: places.collect(),
        blocks,
        mobs: listed.mobs,
        jar: std::fs::File::open(&jar)?,
        files: Mutex::new(None),
        drawn: drawn.join(own),
    };
    Ok((!real.blocks.is_empty()).then_some(real))
}

fn list(jar: &Path) -> Result<Listed> {
    let mut files = Files::of(open(jar)?);
    let words = files.json(&format!("{GAME}lang/en_us.json"));
    let words = words.ok_or_else(|| Error::Damaged("The game has no words".to_owned()))?;
    let mut named: Vec<(String, &str)> = words
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, name)| {
            // Rust Edition also uses copper items that have no placed block.
            let id = key.strip_prefix("block.minecraft.").or_else(|| {
                key.strip_prefix("item.minecraft.")
                    .filter(|id| super::is_copper(id))
            })?;
            let twin = TWINS.iter().any(|twin| id.starts_with(twin));
            let block = !id.contains('.') && !twin && !UNSEEN.contains(&id);
            block.then_some((plain(name.as_str()?), id))
        })
        .collect();
    // Those there are drawings of come first, as they do without the game.
    let place = |id: &str| BLOCKS.iter().position(|block| block.game == id);
    named.sort_by(|(name, id), (other, of)| {
        let key = |id| place(id).unwrap_or(usize::MAX);
        key(id).cmp(&key(of)).then_with(|| name.cmp(other))
    });
    let mobs = words.as_object().into_iter().flatten();
    let mobs = mobs.filter_map(|(key, name)| {
        let id = key.strip_prefix("entity.minecraft.")?;
        Some((id.to_owned(), plain(name.as_str()?)))
    });
    let mobs = mobs.collect();
    let mut blocks = Vec::new();
    let mut seen = HashSet::new();
    for (name, id) in named {
        if seen.contains(&name) {
            continue;
        }
        let Some(shape) = files.shape(id) else {
            continue;
        };
        seen.insert(name.clone());
        let ours = place(id).map(|at| &BLOCKS[at]);
        let called = match ours {
            Some(ours) => ours.id.to_owned(),
            // Ours has the name of another of theirs: snow, for one.
            None if BLOCKS.iter().any(|block| block.id == id) => format!("{id}-"),
            None => id.to_owned(),
        };
        let tint = ours.map_or_else(|| shape.colour(), |ours| ours.tint);
        let order = ours.and_then(|ours| ours.order);
        blocks.push((called, name, id.to_owned(), tint, order));
    }
    Ok(Listed { blocks, mobs })
}

/// A block's name, as Frogspawn writes names: "White wool".
fn plain(name: &str) -> String {
    let mut words = name.split(' ').enumerate().map(|(at, word)| {
        let shouted = word.len() > 1 && word.chars().all(|letter| !letter.is_lowercase());
        match at == 0 || shouted {
            true => word.to_owned(),
            false => word.to_lowercase(),
        }
    });
    let words: Vec<String> = words.by_ref().collect();
    let words = words.join(" ").replace('\'', "’");
    words.replace("Gray", "Grey").replace("gray", "grey")
}

struct Files {
    jar: Jar,
    models: HashMap<String, Option<Arc<Value>>>,
    textures: HashMap<String, Option<Arc<RgbaImage>>>,
}

/// A model with all it has from those it's made after.
#[derive(Default)]
struct Model {
    textures: HashMap<String, String>,
    parts: Vec<Value>,
    /// How it's turned in the game's lists, in degrees.
    turned: Option<Point>,
}

impl Model {
    /// The texture that `name` stands for.
    fn texture<'a>(&'a self, name: &'a str) -> &'a str {
        let mut name = name;
        // One that stands for itself would never end.
        for _ in 0..8 {
            let Some(other) = name.strip_prefix('#') else {
                break;
            };
            name = self.textures.get(other).map_or("", String::as_str);
        }
        name
    }

    /// Whether any part has room in it: two pictures crossed have none.
    fn is_solid(&self) -> bool {
        self.parts.iter().any(|part| {
            let (from, to) = (point(&part["from"]), point(&part["to"]));
            let ends = from.zip(to);
            ends.is_some_and(|(from, to)| (0..3).all(|at| from[at] != to[at]))
        })
    }
}

/// A name without whose it is.
fn bare(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

fn point(value: &Value) -> Option<Point> {
    let mut all = value.as_array()?.iter().map(|one| one.as_f64());
    let mut next = || Some(all.next()?? as f32);
    Some([next()?, next()?, next()?])
}

impl Files {
    fn of(jar: Jar) -> Files {
        Files {
            jar,
            models: HashMap::new(),
            textures: HashMap::new(),
        }
    }

    fn json(&mut self, path: &str) -> Option<Value> {
        serde_json::from_slice(&part(&mut self.jar, path).ok()?).ok()
    }

    fn one_model(&mut self, name: &str) -> Option<Arc<Value>> {
        if let Some(known) = self.models.get(name) {
            return known.clone();
        }
        let found = self
            .json(&format!("{GAME}models/{name}.json"))
            .map(Arc::new);
        self.models.insert(name.to_owned(), found.clone());
        found
    }

    fn model(&mut self, name: &str) -> Option<Model> {
        let mut model = Model::default();
        let mut name = bare(name).to_owned();
        let mut first = true;
        for _ in 0..16 {
            let Some(one) = self.one_model(&name) else {
                // The game makes up a few, which no file is there for.
                return (!first).then_some(model);
            };
            first = false;
            for (key, value) in one["textures"].as_object().into_iter().flatten() {
                let value = value.as_str().or_else(|| value["sprite"].as_str());
                let value = value.unwrap_or_default().to_owned();
                model.textures.entry(key.clone()).or_insert(value);
            }
            if model.parts.is_empty() {
                model.parts = one["elements"].as_array().cloned().unwrap_or_default();
            }
            let turned = point(&one["display"]["gui"]["rotation"]);
            model.turned = model.turned.or(turned);
            match one["parent"].as_str() {
                Some(parent) => name = bare(parent).to_owned(),
                None => break,
            }
        }
        Some(model)
    }

    fn texture(&mut self, name: &str) -> Option<Arc<RgbaImage>> {
        let name = bare(name);
        if let Some(known) = self.textures.get(name) {
            return known.clone();
        }
        let path = format!("{GAME}textures/{name}.png");
        let found = part(&mut self.jar, &path).ok().and_then(|bytes| {
            let mut reader = image::ImageReader::new(Cursor::new(bytes));
            reader.set_format(ImageFormat::Png);
            let mut limits = image::Limits::default();
            (limits.max_image_width, limits.max_image_height) = (Some(LARGEST), Some(4 * LARGEST));
            reader.limits(limits);
            let all = reader.decode().ok()?.into_rgba8();
            // One that moves has its pictures under each other.
            let (wide, tall) = all.dimensions();
            let first = image::imageops::crop_imm(&all, 0, 0, wide, tall.min(wide));
            Some(Arc::new(first.to_image()))
        });
        self.textures.insert(name.to_owned(), found.clone());
        found
    }

    /// The models a block is shown by in the game's lists, and where each is.
    fn shown_by(&mut self, id: &str) -> Option<Vec<Shown>> {
        let item = self.json(&format!("{ITEMS}{id}.json"))?;
        let mut all = Vec::new();
        gather(&item["model"], [0.; 3], 0, &mut all);
        Some(all)
    }

    fn shape(&mut self, id: &str) -> Option<Shape> {
        let shown = self.shown_by(id)?;
        if let Some(sides) = self.special(id) {
            return Some(Shape::Solid(seen(sides, None)));
        }
        let mut sides = Vec::new();
        let mut turned = None;
        for one in &shown {
            if let Some(model) = self.model(&one.model)
                && !model.parts.is_empty()
            {
                turned = turned.or(model.turned);
                self.sides(&model, one, &mut sides);
            }
        }
        // A lantern is flat in the lists, but not once it's placed.
        if sides.is_empty()
            && let Some(model) = self.model(&format!("block/{id}"))
            && model.is_solid()
        {
            turned = model.turned;
            self.sides(&model, &Shown::default(), &mut sides);
        }
        let sides = seen(sides, turned);
        if !sides.is_empty() {
            return Some(Shape::Solid(sides));
        }
        let first = shown.first()?;
        let model = self.model(&first.model)?;
        let layers = ["#layer0", "#layer1"].iter().filter_map(|layer| {
            let texture = self.texture(model.texture(layer))?;
            let number = usize::from(*layer == "#layer1");
            let colour = first.colour(&number.into());
            Some((texture, colour))
        });
        let layers: Vec<_> = layers.collect();
        (!layers.is_empty()).then_some(Shape::Flat(layers))
    }

    /// A block as it's placed, by its model's name.
    fn placed(&mut self, id: &str) -> Option<Shape> {
        let model = self.model(&format!("block/{id}"))?;
        let mut sides = Vec::new();
        self.sides(&model, &Shown::default(), &mut sides);
        let sides = seen(sides, model.turned);
        (!sides.is_empty()).then_some(Shape::Solid(sides))
    }

    fn sides(&mut self, model: &Model, shown: &Shown, sides: &mut Vec<Side>) {
        for part in &model.parts {
            let (Some(a), Some(b)) = (point(&part["from"]), point(&part["to"])) else {
                continue;
            };
            // As bright all round as from above: said this way since 26.4.
            let flat = part["shade"].as_bool() == Some(false)
                || part["shade_direction_override"].as_str() == Some("up");
            for (way, face) in part["faces"].as_object().into_iter().flatten() {
                let Some((corner, across, down, whole)) = side_of(way, a, b) else {
                    continue;
                };
                let texture = face["texture"].as_str().unwrap_or_default();
                let Some(texture) = self.texture(model.texture(texture)) else {
                    continue;
                };
                let shows = face["uv"].as_array().and_then(|all| {
                    let all: Vec<f32> = all
                        .iter()
                        .filter_map(|one| one.as_f64())
                        .map(|one| one as f32)
                        .collect();
                    <[f32; 4]>::try_from(all).ok()
                });
                let colour = shown.colour(&face["tintindex"]);
                let spin = |of: Point, about: Point| spun(of, about, &part["rotation"]);
                let about = point(&part["rotation"]["origin"]).unwrap_or([8.; 3]);
                let side = Side {
                    corner: add(spin(corner, about), shown.at),
                    across: spin(across, [0.; 3]),
                    down: spin(down, [0.; 3]),
                    shows: shows.unwrap_or(whole),
                    turned: face["rotation"].as_u64().unwrap_or(0) / 90,
                    texture,
                    colour,
                };
                sides.push(match flat {
                    true => side,
                    false => side.lit(way == "up"),
                });
            }
        }
    }

    /// Those the game draws by its code, with no model to read: chests and
    /// shulker boxes.
    fn special(&mut self, id: &str) -> Option<Vec<Side>> {
        let mut sides = Vec::new();
        if let Some(kind) = id.strip_suffix("chest") {
            let kind = kind.trim_end_matches('_');
            let texture = match kind.strip_suffix("copper") {
                Some("") => "copper".to_owned(),
                Some(age) => format!("copper_{}", age.trim_end_matches('_')),
                None if kind.is_empty() => "normal".to_owned(),
                None => kind.to_owned(),
            };
            let texture = self.texture(&format!("entity/chest/{texture}"))?;
            boxed(
                [1., 0., 1.],
                [15., 10., 15.],
                (0., 19.),
                true,
                &texture,
                &mut sides,
            );
            boxed(
                [1., 10., 1.],
                [15., 15., 15.],
                (0., 0.),
                true,
                &texture,
                &mut sides,
            );
            boxed(
                [7., 7., 0.],
                [9., 11., 1.],
                (0., 0.),
                true,
                &texture,
                &mut sides,
            );
        } else if let Some(colour) = id.strip_suffix("shulker_box") {
            let colour = colour.trim_end_matches('_');
            let texture = match colour {
                "" => "shulker".to_owned(),
                colour => format!("shulker_{colour}"),
            };
            let texture = self.texture(&format!("entity/shulker/{texture}"))?;
            boxed(
                [0., 0., 0.],
                [16., 8., 16.],
                (0., 28.),
                false,
                &texture,
                &mut sides,
            );
            boxed(
                [0., 4., 0.],
                [16., 16., 16.],
                (0., 0.),
                false,
                &texture,
                &mut sides,
            );
        }
        (!sides.is_empty()).then_some(sides)
    }
}

/// One of the models something is shown by.
#[derive(Default)]
struct Shown {
    model: String,
    at: Point,
    /// What colours its greys, by number: leaves are kept without theirs.
    colours: Vec<[f32; 3]>,
}

impl Shown {
    fn colour(&self, number: &Value) -> [f32; 3] {
        let number = number.as_u64().and_then(|at| usize::try_from(at).ok());
        let colour = number.and_then(|at| self.colours.get(at));
        colour.copied().unwrap_or([1.; 3])
    }
}

/// Grass takes its colour from where it grows. In the game's lists it's
/// greyer than this.
const GRASS: u32 = 0x7fd64a;

/// The models under one of those that say how something is shown.
fn gather(value: &Value, at: Point, depth: usize, all: &mut Vec<Shown>) {
    if depth > 8 {
        return;
    }
    let moved = point(&value["transformation"]["translation"]);
    let at = moved.map_or(at, |by| add(at, by.map(|by| by * 16.)));
    if let Some(name) = value["model"].as_str() {
        let colours = value["tints"].as_array().into_iter().flatten();
        let colours = colours.map(|tint| {
            let colour = match tint["type"].as_str().map(bare) {
                Some("constant") => tint["value"].as_i64().unwrap_or(-1) as u32,
                Some("grass") => GRASS,
                _ => u32::MAX,
            };
            let [_, parts @ ..] = colour.to_be_bytes();
            parts.map(|part| f32::from(part) / 255.)
        });
        all.push(Shown {
            model: name.to_owned(),
            at,
            colours: colours.collect(),
        });
        return;
    }
    if let Some(many) = value["models"].as_array() {
        for one in many {
            gather(one, at, depth + 1, all);
        }
        return;
    }
    // One that depends on something is shown as it most often is.
    for key in ["fallback", "on_false"] {
        if !value[key].is_null() {
            return gather(&value[key], at, depth + 1, all);
        }
    }
}

/// The side of a part from `a` to `b` that looks `way`: its corner, its edges
/// across and down, and what it shows where nothing says so.
fn side_of(way: &str, a: Point, b: Point) -> Option<(Point, Point, Point, [f32; 4])> {
    let [w, h, d] = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let (top, foot) = (16. - b[1], 16. - a[1]);
    let low = [0., -h, 0.];
    Some(match way {
        "up" => (
            [a[0], b[1], a[2]],
            [w, 0., 0.],
            [0., 0., d],
            [a[0], a[2], b[0], b[2]],
        ),
        "down" => (
            [a[0], a[1], b[2]],
            [w, 0., 0.],
            [0., 0., -d],
            [a[0], 16. - b[2], b[0], 16. - a[2]],
        ),
        "south" => (
            [a[0], b[1], b[2]],
            [w, 0., 0.],
            low,
            [a[0], top, b[0], foot],
        ),
        "north" => (
            [b[0], b[1], a[2]],
            [-w, 0., 0.],
            low,
            [16. - b[0], top, 16. - a[0], foot],
        ),
        "west" => (
            [a[0], b[1], a[2]],
            [0., 0., d],
            low,
            [a[2], top, b[2], foot],
        ),
        "east" => (
            [b[0], b[1], b[2]],
            [0., 0., -d],
            low,
            [16. - b[2], top, 16. - a[2], foot],
        ),
        _ => return None,
    })
}

/// A box as the game's code has them, its texture unfolded from (`u`, `v`) in
/// parts of 64. A chest's is upside down.
fn boxed(
    a: Point,
    b: Point,
    (u, v): (f32, f32),
    upside: bool,
    texture: &Arc<RgbaImage>,
    sides: &mut Vec<Side>,
) {
    let [w, h, d] = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let across = |left: f32, wide: f32| match upside {
        true => [left + wide, v + d + h, left, v + d],
        false => [left, v + d, left + wide, v + d + h],
    };
    let top = match upside {
        true => [u + d + w, v + d, u + d + 2. * w, v],
        false => [u + d, v, u + d + w, v + d],
    };
    let shown = [
        ("up", top),
        (
            "north",
            match upside {
                true => across(u + 2. * d + w, w),
                false => across(u + d, w),
            },
        ),
        ("east", across(u, d)),
    ];
    for (way, shows) in shown {
        let Some((corner, across, down, _)) = side_of(way, a, b) else {
            continue;
        };
        let side = Side {
            corner,
            across,
            down,
            shows: shows.map(|part| part / 4.),
            turned: 0,
            texture: texture.clone(),
            colour: [1.; 3],
        };
        sides.push(side.lit(way == "up"));
    }
}

fn add(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn turn([x, y, z]: Point, axis: char, degrees: f32) -> Point {
    let (sin, cos) = degrees.to_radians().sin_cos();
    match axis {
        'x' => [x, y * cos - z * sin, y * sin + z * cos],
        'y' => [x * cos + z * sin, y, z * cos - x * sin],
        _ => [x * cos - y * sin, x * sin + y * cos, z],
    }
}

/// `of` as a part's own turning has it.
fn spun(of: Point, about: Point, rotation: &Value) -> Point {
    let number = |key: &str| rotation[key].as_f64().unwrap_or(0.) as f32;
    let axis = rotation["axis"]
        .as_str()
        .and_then(|axis| axis.chars().next());
    let mut now = [of[0] - about[0], of[1] - about[1], of[2] - about[2]];
    match axis {
        Some(axis) => {
            let angle = number("angle");
            now = turn(now, axis, angle);
            // So that what's turned still reaches the corners.
            if rotation["rescale"].as_bool() == Some(true) {
                let more = 1. / angle.to_radians().cos().abs().max(0.1);
                let keep = match axis {
                    'x' => 0,
                    'y' => 1,
                    _ => 2,
                };
                for (at, part) in now.iter_mut().enumerate() {
                    if at != keep {
                        *part *= more;
                    }
                }
            }
        }
        None => {
            for (axis, key) in [('x', "x"), ('y', "y"), ('z', "z")] {
                now = turn(now, axis, number(key));
            }
        }
    }
    add(now, about)
}

/// How much light falls on a side, by where it looks once it's turned: from
/// above, and more from the left.
const LIT: [f32; 2] = [0.85, 0.66];

impl Side {
    /// Marks it to be shaded, by a colour that [`seen`] works out.
    fn lit(mut self, up: bool) -> Side {
        let mark = if up { 1. } else { -1. };
        self.colour = self.colour.map(|part| part * mark);
        self
    }
}

/// The sides that can be seen, turned as the game's lists have them.
fn seen(sides: Vec<Side>, turned: Option<Point>) -> Vec<Side> {
    let [x, y, z] = turned.unwrap_or([30., 225., 0.]);
    let look = |of: Point| turn(turn(turn(of, 'z', z), 'y', y), 'x', x);
    let sides = sides.into_iter().filter_map(|mut side| {
        side.corner = look(add(side.corner, [-8.; 3]));
        (side.across, side.down) = (look(side.across), look(side.down));
        let (a, b) = (side.down, side.across);
        let away = [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ];
        if side.colour.iter().any(|part| *part < 0.) {
            let light = LIT[usize::from(away[0] > 0.)];
            side.colour = side.colour.map(|part| -part * light);
        }
        (away[2] > 0.001).then_some(side)
    });
    let mut sides: Vec<Side> = sides.collect();
    // Furthest first, for those seen through.
    let near = |side: &Side| side.corner[2] + (side.across[2] + side.down[2]) / 2.;
    sides.sort_by(|a, b| near(a).total_cmp(&near(b)));
    sides
}

/// How much of a picture a block takes, across and down.
const FILLS: (f32, f32) = (0.81, 0.86);
/// A whole block's height, turned: a small one is drawn larger than it is, but
/// not by more than so much.
const WHOLE: f32 = 25.2;
const MORE: f32 = 2.;

impl Shape {
    /// The colour it has on the whole ([`behind::tint`]).
    fn colour(&self) -> u32 {
        // The mean of all its dots, and of those that have the most colour.
        let mut sums = [[0.; 4]; 2];
        let mut take = |texture: &RgbaImage, colour: [f32; 3]| {
            for pixel in texture.pixels().filter(|pixel| pixel.0[3] > 128) {
                let dot = [0, 1, 2].map(|at| f32::from(pixel.0[at]) / 255. * colour[at]);
                let most = dot[0].max(dot[1]).max(dot[2]);
                let spread = most - dot[0].min(dot[1]).min(dot[2]);
                for (sum, much) in sums.iter_mut().zip([1., spread * spread + 0.0001]) {
                    for at in 0..3 {
                        sum[at] += dot[at] * much;
                    }
                    sum[3] += much;
                }
            }
        };
        match self {
            Shape::Solid(sides) => sides
                .iter()
                .for_each(|side| take(&side.texture, side.colour)),
            Shape::Flat(all) => all
                .iter()
                .for_each(|(texture, colour)| take(texture, *colour)),
        }
        let [whole, strongest] = sums.map(|sum| {
            sum[..3].iter().fold(0, |all, part| {
                all << 8 | (part / sum[3].max(0.0001) * 255.).clamp(0., 255.) as u32
            })
        });
        behind::tint(whole, strongest)
    }

    fn draw(&self, size: u32) -> RgbaImage {
        match self {
            Shape::Solid(sides) => solid(sides, size),
            Shape::Flat(layers) => flat(layers, size),
        }
    }
}

/// A texture's colour at a point, both from 0 to 1.
fn at(texture: &RgbaImage, x: f32, y: f32) -> [f32; 4] {
    let (wide, tall) = texture.dimensions();
    let place = |part: f32, of: u32| ((part * of as f32).max(0.) as u32).min(of.saturating_sub(1));
    let pixel = texture.get_pixel_checked(place(x, wide), place(y, tall));
    pixel.map_or([0.; 4], |pixel| pixel.0.map(|part| f32::from(part) / 255.))
}

/// How many rows of a block are drawn together, and how many such strips at
/// once.
const STRIP: usize = 32;
const AT_ONCE: usize = 4;

fn solid(sides: &[Side], size: u32) -> RgbaImage {
    let corners = |side: &Side| {
        let (a, b) = (add(side.corner, side.across), add(side.corner, side.down));
        [side.corner, a, b, add(a, side.down)]
    };
    let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
    for corner in sides.iter().flat_map(corners) {
        for at in 0..2 {
            low[at] = low[at].min(corner[at]);
            high[at] = high[at].max(corner[at]);
        }
    }
    // Drawn twice as fine, for smooth edges.
    let fine = size as usize * 2;
    let room = fine as f32;
    let whole = FILLS.1 * room / WHOLE;
    let scale = (FILLS.0 * room / (high[0] - low[0]).max(0.1))
        .min(FILLS.1 * room / (high[1] - low[1]).max(0.1))
        .min(whole * MORE);
    let middle = [(low[0] + high[0]) / 2., (low[1] + high[1]) / 2.];
    // A strip at a time: a large one would take hundreds of megabytes whole.
    let strip = |first: usize, drawn: &mut [u8]| {
        let row = size as usize * 4;
        let rows = first * 2..(first + drawn.len() / row) * 2;
        let mut depth = vec![f32::MIN; fine * rows.len()];
        let mut out = vec![[0f32; 4]; fine * rows.len()];
        for clear in [false, true] {
            for side in sides {
                let x0 = (side.corner[0] - middle[0]) * scale + room / 2.;
                let y0 = room / 2. - (side.corner[1] - middle[1]) * scale;
                let (ax, ay) = (side.across[0] * scale, -side.across[1] * scale);
                let (bx, by) = (side.down[0] * scale, -side.down[1] * scale);
                let area = ax * by - ay * bx;
                if area.abs() < 0.01 {
                    continue;
                }
                let span = |from: f32, a: f32, b: f32| {
                    let ends = [from, from + a, from + b, from + a + b];
                    let low = ends.iter().copied().fold(f32::MAX, f32::min).max(0.);
                    let high = ends.iter().copied().fold(0., f32::max).min(room);
                    low as usize..high.ceil() as usize
                };
                let down = span(y0, ay, by);
                for y in down.start.max(rows.start)..down.end.min(rows.end) {
                    for x in span(x0, ax, bx) {
                        let (dx, dy) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                        let s = (dx * by - dy * bx) / area;
                        let t = (dy * ax - dx * ay) / area;
                        if !(0. ..1.).contains(&s) || !(0. ..1.).contains(&t) {
                            continue;
                        }
                        let (u, v) = match side.turned {
                            1 => (t, 1. - s),
                            2 => (1. - s, 1. - t),
                            3 => (1. - t, s),
                            _ => (s, t),
                        };
                        let [left, top, right, foot] = side.shows;
                        let u = (left + (right - left) * u) / 16.;
                        let v = (top + (foot - top) * v) / 16.;
                        let [r, g, b, a] = at(&side.texture, u, v);
                        let through = a < 0.99;
                        if a < 0.05 || through != clear {
                            continue;
                        }
                        let near = side.corner[2] + side.across[2] * s + side.down[2] * t;
                        let place = (y - rows.start) * fine + x;
                        // What lies on something is as near as that is.
                        if near < depth[place] - 0.01 {
                            continue;
                        }
                        let new = [r * side.colour[0], g * side.colour[1], b * side.colour[2]];
                        let old = &mut out[place];
                        for at in 0..3 {
                            old[at] = new[at] * a + old[at] * (1. - a);
                        }
                        old[3] = a + old[3] * (1. - a);
                        if !clear {
                            depth[place] = near;
                        }
                    }
                }
            }
        }
        for (at, drawn) in drawn.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = (at % size as usize * 2, at / size as usize * 2);
            let four = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)];
            let mut sum = [0.; 4];
            for (x, y) in four {
                for (part, of) in sum.iter_mut().zip(out[y * fine + x]) {
                    *part += of / 4.;
                }
            }
            *drawn = pixel(livelier(sum)).0;
        }
    };
    let mut picture = RgbaImage::new(size, size);
    let mut strips: Vec<_> = picture
        .chunks_mut(size as usize * 4 * STRIP)
        .enumerate()
        .collect();
    let each = strips.len().div_ceil(AT_ONCE).max(1);
    // Each has some of the middle, where there's the most to draw.
    strips.sort_by_key(|(at, _)| at % AT_ONCE);
    std::thread::scope(|scope| {
        for some in strips.chunks_mut(each) {
            let strip = &strip;
            scope.spawn(move || {
                for (at, drawn) in some {
                    strip(*at * STRIP, drawn);
                }
            });
        }
    });
    picture
}

/// How much brighter blocks are than their textures, and how much stronger
/// their colours: they're drawn small, on something bright.
const LIFT: f32 = 1.18;
const STRONGER: f32 = 1.25;

fn livelier([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    let grey = r * 0.3 + g * 0.59 + b * 0.11;
    let [r, g, b] = [r, g, b].map(|part| (grey + (part - grey) * STRONGER) * LIFT);
    [r, g, b, a]
}

/// A colour already lessened by how much is seen through it, as it's kept.
fn pixel([r, g, b, a]: [f32; 4]) -> Rgba<u8> {
    let whole = |part: f32| (part / a.max(0.001) * 255.).round().clamp(0., 255.) as u8;
    Rgba([whole(r), whole(g), whole(b), (a * 255.).round() as u8])
}

fn flat(layers: &[(Arc<RgbaImage>, [f32; 3])], size: u32) -> RgbaImage {
    // Each of its pixels as large as the next.
    let each = (size * 7 / 10 / 16).max(1);
    let wide = each * 16;
    let edge = (size - wide) / 2;
    RgbaImage::from_fn(size, size, |x, y| {
        let inside = |part: u32| part.checked_sub(edge).filter(|part| *part < wide);
        let (Some(x), Some(y)) = (inside(x), inside(y)) else {
            return Rgba([0; 4]);
        };
        let (x, y) = (
            (x as f32 + 0.5) / wide as f32,
            (y as f32 + 0.5) / wide as f32,
        );
        let mut out = [0.; 4];
        for (texture, colour) in layers {
            let [r, g, b, a] = at(texture, x, y);
            for (part, new) in out
                .iter_mut()
                .zip([r * colour[0], g * colour[1], b * colour[2], 1.])
            {
                *part = new * a + *part * (1. - a);
            }
        }
        pixel(out)
    })
}

impl Real {
    pub fn has(&self, id: &str) -> bool {
        self.places.contains_key(id)
    }

    /// The picture of the block called `id`, `size` across.
    pub fn draw(&self, id: &str, size: u32) -> Option<Vec<u8>> {
        let block = self.blocks.get(*self.places.get(id)?)?;
        self.kept(&format!("block/{}", block.game), size, || {
            let shape = self.files(|files| files.shape(block.game))?;
            packed(&shape.draw(size))
        })
    }

    /// Uses the jar, which only one can at a time.
    fn files<T>(&self, what: impl FnOnce(&mut Files) -> Option<T>) -> Option<T> {
        let mut files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        if files.is_none() {
            let jar = self.jar.try_clone().map_err(Error::from).and_then(opened);
            let unread = |error: &Error| log::warn!("The game’s blocks can’t be read: {error}");
            *files = jar.inspect_err(unread).ok().map(Files::of);
        }
        what(files.as_mut()?)
    }

    /// A picture as it was drawn before, or as `draw` does now.
    fn kept(
        &self,
        name: &str,
        size: u32,
        draw: impl FnOnce() -> Option<Vec<u8>>,
    ) -> Option<Vec<u8>> {
        // The names are the jar's, and could be of any place.
        let mut hasher = DefaultHasher::new();
        name.hash(&mut hasher);
        let file = format!("{size}-{:016x}.png", hasher.finish());
        let place = self.drawn.join(file);
        if let Ok(bytes) = std::fs::read(&place) {
            return Some(bytes);
        }
        let bytes = draw()?;
        if let Err(error) = write(&place, &bytes) {
            log::warn!("A block’s picture isn’t kept: {error}");
        }
        Some(bytes)
    }

    /// What the game calls the mob `id`.
    pub fn mob(&self, id: &str) -> Option<&str> {
        self.mobs.get(id).map(String::as_str)
    }

    /// Another of the game's pictures: a mob's egg (`egg/zombie`), a block
    /// nobody has as one (`model/cactus`) or a texture (`item/feather`).
    pub fn icon(&self, name: &str, size: u32) -> Option<Vec<u8>> {
        let (kind, id) = name.split_once('/')?;
        self.kept(name, size, || match kind {
            "egg" => {
                let one = self.files(|files| {
                    let egg = files.texture(&format!("item/{id}_spawn_egg"));
                    // Not every mob has one, nor every version one for each.
                    egg.or_else(|| files.texture("item/bone"))
                })?;
                packed(&whole(&[(one, [1.; 3])], size))
            }
            "model" => {
                let shape = self.files(|files| files.placed(id))?;
                packed(&shape.draw(size))
            }
            _ => {
                let layers: Vec<_> = self.files(|files| {
                    let of = tinted(name).into_iter();
                    of.map(|(name, colour)| Some((files.texture(name)?, colour)))
                        .collect()
                })?;
                packed(&whole(&layers, size))
            }
        })
    }
}

pub(super) fn packed(picture: &RgbaImage) -> Option<Vec<u8>> {
    let mut bytes = Cursor::new(Vec::new());
    let quickly = PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Sub);
    picture.write_with_encoder(quickly).ok()?;
    Some(bytes.into_inner())
}

/// The textures a picture is made of, with their colours: the game keeps some
/// grey.
fn tinted(name: &str) -> Vec<(&str, [f32; 3])> {
    const PLAIN: [f32; 3] = [1.; 3];
    match name {
        "item/splash_potion" => vec![
            ("item/potion_overlay", [0.9, 0.2, 0.25]),
            ("item/splash_potion", PLAIN),
        ],
        "block/vine" => vec![(name, [0.42, 0.75, 0.28])],
        // Too dark to be seen on what they're on.
        "block/wither_rose" => vec![(name, [2.2; 3])],
        _ => vec![(name, PLAIN)],
    }
}

/// Textures over each other, filling `size` as far as whole pixels go.
fn whole(layers: &[(Arc<RgbaImage>, [f32; 3])], size: u32) -> RgbaImage {
    let (wide, tall) = layers.first().map_or((1, 1), |layer| layer.0.dimensions());
    let each = (size / wide.max(tall).max(1)).max(1);
    let (left, top) = (
        size.saturating_sub(wide * each) / 2,
        size.saturating_sub(tall * each) / 2,
    );
    RgbaImage::from_fn(size, size, |x, y| {
        let of = |part: u32, edge: u32| part.checked_sub(edge).map(|part| part / each);
        let (Some(x), Some(y)) = (of(x, left), of(y, top)) else {
            return Rgba([0; 4]);
        };
        let mut out = [0.; 4];
        for (texture, colour) in layers {
            let Some(dot) = texture.get_pixel_checked(x, y) else {
                continue;
            };
            let [r, g, b, a] = dot.0.map(|part| f32::from(part) / 255.);
            let new = [r * colour[0], g * colour[1], b * colour[2], 1.];
            for (part, new) in out.iter_mut().zip(new) {
                *part = new * a + *part * (1. - a);
            }
        }
        pixel(out)
    })
}

#[cfg(test)]
mod tests;
