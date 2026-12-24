//! A piece of a world's land, read from its save.
//!
//! The forms known are those since 1.18. The land of an older world isn't read:
//! [`read`] finds nothing there.

use crate::nbt::{self, Value};
use crate::{Error, Result};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// The most one part of a world may be, unpacked: far more than one is.
const PART_LIMIT: u64 = 64 << 20;
/// A part of a world is so many blocks across.
const PART: i32 = 16;
/// How far under the middle's ground is read, and over it.
const UNDER: i32 = 40;
const OVER: i32 = 56;

/// What a block is: "oak_log" with its axis, say.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Block {
    /// With what it's from: "minecraft:oak_log".
    pub name: String,
    pub how: Vec<(String, String)>,
}

impl Block {
    pub fn is_air(&self) -> bool {
        matches!(
            self.name.trim_start_matches("minecraft:"),
            "air" | "cave_air" | "void_air"
        )
    }
}

/// The blocks round one place.
pub struct Land {
    /// How many there are each way: to the east, up, and to the south.
    pub size: [usize; 3],
    /// The kinds there are. The first is air.
    pub kinds: Vec<Block>,
    /// Each block's kind.
    blocks: Vec<u16>,
    /// The kinds of country, and which each column is in.
    pub countries: Vec<String>,
    country: Vec<u8>,
}

impl Land {
    pub fn at(&self, [x, y, z]: [usize; 3]) -> u16 {
        let [wide, tall, deep] = self.size;
        match x < wide && y < tall && z < deep {
            true => self.blocks[(y * deep + z) * wide + x],
            false => 0,
        }
    }

    pub fn country(&self, x: usize, z: usize) -> usize {
        self.country[z * self.size[0] + x].into()
    }
}

/// The land `across` blocks wide in the world kept in `home`, round where
/// `player` was last or, with nobody there yet, where players start. Nothing
/// where there's none yet, or it's in a form this doesn't know.
pub fn read(home: &Path, across: usize) -> Result<Option<Land>> {
    match middle(home)? {
        Some(middle) => read_round(home, middle, across),
        None => Ok(None),
    }
}

/// The same, round a place east and south of the world's middle.
pub fn read_round(
    home: &Path,
    [middle_x, middle_z]: [i32; 2],
    across: usize,
) -> Result<Option<Land>> {
    let half = (across / 2) as i32;
    let (west, north) = (middle_x - half, middle_z - half);
    let mut parts = HashMap::new();
    for z in north.div_euclid(PART)..=(north + across as i32 - 1).div_euclid(PART) {
        for x in west.div_euclid(PART)..=(west + across as i32 - 1).div_euclid(PART) {
            if let Some(part) = part(home, x, z)? {
                parts.insert((x, z), part);
            }
        }
    }
    let ground = parts
        .get(&(middle_x.div_euclid(PART), middle_z.div_euclid(PART)))
        .and_then(|part| part.top(middle_x.rem_euclid(PART), middle_z.rem_euclid(PART)));
    let Some(ground) = ground else {
        return Ok(None);
    };
    let floor = ground - UNDER;
    let tall = (UNDER + OVER) as usize;
    let mut kinds = vec![Block {
        name: "minecraft:air".to_owned(),
        how: Vec::new(),
    }];
    let mut known: HashMap<Block, u16> = HashMap::new();
    let mut countries: Vec<String> = Vec::new();
    let mut blocks = vec![0; across * across * tall];
    let mut country = vec![0; across * across];
    for z in 0..across {
        for x in 0..across {
            let (at_x, at_z) = (west + x as i32, north + z as i32);
            let key = (at_x.div_euclid(PART), at_z.div_euclid(PART));
            let Some(part) = parts.get(&key) else {
                continue;
            };
            let (in_x, in_z) = (at_x.rem_euclid(PART), at_z.rem_euclid(PART));
            let name = part.country([in_x, ground, in_z]).unwrap_or("");
            let at = countries.iter().position(|one| one == name);
            let at = at.unwrap_or_else(|| {
                countries.push(name.to_owned());
                countries.len() - 1
            });
            country[z * across + x] = u8::try_from(at).unwrap_or(0);
            for y in 0..tall {
                let Some(block) = part.block([in_x, floor + y as i32, in_z]) else {
                    continue;
                };
                if block.is_air() {
                    continue;
                }
                let kind = match known.get(block) {
                    Some(kind) => *kind,
                    None => {
                        let Ok(kind) = u16::try_from(kinds.len()) else {
                            continue;
                        };
                        kinds.push(block.clone());
                        known.insert(block.clone(), kind);
                        kind
                    }
                };
                blocks[(y * across + z) * across + x] = kind;
            }
        }
    }
    Ok(Some(Land {
        size: [across, tall, across],
        kinds,
        blocks,
        countries,
        country,
    }))
}

/// Where the last player to play is, if that's above ground, or the start.
fn middle(home: &Path) -> Result<Option<[i32; 2]>> {
    let mut players = Vec::new();
    for folder in ["players/data", "playerdata"] {
        let files = std::fs::read_dir(home.join(folder));
        for file in files.into_iter().flatten().flatten() {
            let path = file.path();
            if path.extension().is_some_and(|end| end == "dat")
                && let Ok(changed) = file.metadata().and_then(|it| it.modified())
            {
                players.push((changed, path));
            }
        }
    }
    players.sort();
    let level = unzipped(&home.join("level.dat"))?;
    let level = level.get("Data").unwrap_or(&level);
    let last = players.pop().and_then(|(_, path)| unzipped(&path).ok());
    let place = last.as_ref().or(level.get("Player")).and_then(|player| {
        let there = player.get("Dimension")?.text()?;
        let Value::List(at) = player.get("Pos")? else {
            return None;
        };
        match at[..] {
            [Value::Double(x), _, Value::Double(z)] if there == "minecraft:overworld" => {
                Some([x.floor() as i32, z.floor() as i32])
            }
            _ => None,
        }
    });
    let number = |name| level.get(name)?.number()?.try_into().ok();
    let start = || match level.get("spawn")?.get("pos")? {
        Value::Ints(at) if at.len() == 3 => Some([at[0], at[2]]),
        _ => None,
    };
    Ok(place
        .or_else(start)
        .or_else(|| Some([number("SpawnX")?, number("SpawnZ")?])))
}

fn unzipped(path: &Path) -> Result<Value> {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(File::open(path)?)
        .take(PART_LIMIT)
        .read_to_end(&mut bytes)?;
    nbt::read(&bytes)
}

fn damaged() -> Error {
    Error::Damaged("a world".to_owned())
}

/// A part of the world, sixteen blocks square, in layers as tall.
struct Part(HashMap<i32, Layer>);

struct Layer {
    kinds: Vec<Block>,
    blocks: Vec<i64>,
    countries: Vec<String>,
    country: Vec<i64>,
}

impl Part {
    fn block(&self, [x, y, z]: [i32; 3]) -> Option<&Block> {
        let layer = self.0.get(&y.div_euclid(PART))?;
        let at = (y.rem_euclid(PART) * PART + z) * PART + x;
        layer
            .kinds
            .get(packed(&layer.blocks, layer.kinds.len(), 4, at as usize)?)
    }

    fn country(&self, [x, y, z]: [i32; 3]) -> Option<&str> {
        let layer = self.0.get(&y.div_euclid(PART))?;
        let at = (y.rem_euclid(PART) / 4 * 4 + z / 4) * 4 + x / 4;
        let at = packed(&layer.country, layer.countries.len(), 1, at as usize)?;
        layer.countries.get(at).map(String::as_str)
    }

    /// The highest block of a column.
    fn top(&self, x: i32, z: i32) -> Option<i32> {
        let highest = self.0.keys().max()? * PART + PART - 1;
        let lowest = self.0.keys().min()? * PART;
        let solid = |y: &i32| {
            let block = self.block([x, *y, z]);
            block.is_some_and(|block| !block.is_air())
        };
        (lowest..=highest).rev().find(solid)
    }
}

/// Which of `count` kinds is at `at`: as few bits each as tell them apart,
/// but `least`, none going over from one number to the next.
fn packed(numbers: &[i64], count: usize, least: u32, at: usize) -> Option<usize> {
    if count <= 1 {
        return Some(0);
    }
    let bits = (usize::BITS - (count - 1).leading_zeros()).max(least);
    let each = (i64::BITS / bits) as usize;
    let number = *numbers.get(at / each)? as u64;
    let kind = number >> ((at % each) as u32 * bits) & ((1 << bits) - 1);
    usize::try_from(kind).ok()
}

fn part(home: &Path, x: i32, z: i32) -> Result<Option<Part>> {
    let name = format!("r.{}.{}.mca", x.div_euclid(32), z.div_euclid(32));
    let folders = ["dimensions/minecraft/overworld/region", "region"];
    let mut paths = folders.iter().map(|folder| home.join(folder).join(&name));
    let Some(path) = paths.find(|path: &PathBuf| path.is_file()) else {
        return Ok(None);
    };
    let mut file = File::open(path)?;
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
            .take(PART_LIMIT)
            .read_to_end(&mut bytes)?,
        2 => flate2::read::ZlibDecoder::new(packed)
            .take(PART_LIMIT)
            .read_to_end(&mut bytes)?,
        3 => packed.take(PART_LIMIT).read_to_end(&mut bytes)?,
        _ => return Ok(None),
    };
    let part = nbt::read(&bytes)?;
    let done = part
        .get("status")
        .or(part.get("Status"))
        .and_then(Value::text);
    if !done.is_some_and(|status| status.ends_with("full")) {
        return Ok(None);
    }
    let Some(Value::List(sections)) = part.get("sections") else {
        return Ok(None);
    };
    let layers = sections.iter().filter_map(|section| {
        let y = section.get("Y")?.number()?.try_into().ok()?;
        Some((y, layer(section)?))
    });
    let layers: HashMap<_, _> = layers.collect();
    match layers.is_empty() {
        true => Err(damaged()),
        false => Ok(Some(Part(layers))),
    }
}

/// A name by itself or, among others with more to say, wrapped up without a
/// key.
fn plain(name: &Value) -> String {
    let name = name.get("").unwrap_or(name);
    name.text().unwrap_or("").to_owned()
}

fn layer(section: &Value) -> Option<Layer> {
    let numbers = |of: Option<&Value>| match of.and_then(|of| of.get("data")) {
        Some(Value::Longs(all)) => all.clone(),
        _ => Vec::new(),
    };
    let palette = |of: Option<&Value>| match of.and_then(|of| of.get("palette")) {
        Some(Value::List(all)) => all.clone(),
        _ => Vec::new(),
    };
    let states = section.get("block_states");
    let biomes = section.get("biomes");
    let kinds = palette(states).into_iter().map(|kind| {
        let how = match kind.get("properties").or(kind.get("Properties")) {
            Some(Value::Map(how)) => how
                .iter()
                .filter_map(|(name, is)| Some((name.clone(), is.text()?.to_owned())))
                .collect(),
            _ => Vec::new(),
        };
        let name = kind.get("id").or(kind.get("Name")).unwrap_or(&kind);
        Block {
            name: plain(name),
            how,
        }
    });
    let countries = palette(biomes);
    let countries = countries.iter().map(plain);
    Some(Layer {
        kinds: kinds.collect(),
        blocks: numbers(states),
        countries: countries.collect(),
        country: numbers(biomes),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unpacks() {
        // Five kinds take three bits, but blocks never fewer than four.
        let numbers = [0x4321, 0x5];
        assert_eq!(packed(&numbers, 5, 4, 0), Some(1));
        assert_eq!(packed(&numbers, 5, 4, 3), Some(4));
        assert_eq!(packed(&numbers, 6, 4, 16), Some(5));
        assert_eq!(packed(&numbers, 1, 4, 900), Some(0));
        assert_eq!(packed(&numbers, 5, 4, 32), None);
    }

    #[test]
    fn nothing_to_read() {
        let home = tempfile::tempdir().unwrap();
        assert!(read(home.path(), 32).is_err());
    }
}
