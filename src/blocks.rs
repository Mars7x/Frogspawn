//! The blocks an installation can be shown as. They're the game's own once a
//! version has been downloaded (`real.rs`), and till then our drawings of
//! some, in `data/blocks`: none of the game's art is shipped.

mod behind;
mod ready;
mod real;

pub use behind::SHADOW;
pub use ready::{AtOnce, prepare};

use frogspawn_core::installation::Installation;
use frogspawn_core::store::Store;
use real::Real;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};
use std::time::Instant;

pub struct Block {
    pub id: &'static str,
    pub name: &'static str,
    /// What the game calls it.
    game: &'static str,
    /// Its own colour.
    tint: u32,
    /// Its place among those given to new installations.
    order: Option<usize>,
}

const LIST: &str = include_str!("../data/blocks/list.tsv");

/// Every block there's a drawing of, by lines of its id, name, tint, place and
/// name in the game.
static BLOCKS: LazyLock<Vec<Block>> = LazyLock::new(|| {
    LIST.lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            Some(Block {
                id: parts.next()?,
                name: parts.next()?,
                tint: u32::from_str_radix(parts.next()?.trim_start_matches('#'), 16).ok()?,
                order: parts.next()?.parse().ok(),
                game: parts.next()?,
            })
        })
        .collect()
});

/// The game's own, once they're read.
static REAL: OnceLock<Real> = OnceLock::new();
/// Whether they've been looked for: till then nothing's drawn, so that no block
/// is seen to turn into another.
static LOOKED: OnceLock<()> = OnceLock::new();

/// Looks for the game's own, which takes a moment. Whoever else asks meanwhile
/// waits for them, rather than reading them too.
/// `waits` is called where they have to be fetched first: our drawings are shown
/// till then.
pub fn look(store: &Store, waits: impl Fn()) {
    static LOOKING: Mutex<()> = Mutex::new(());
    let _one = LOOKING.lock().unwrap_or_else(PoisonError::into_inner);
    let began = Instant::now();
    if cfg!(target_os = "linux") && REAL.get().is_none() {
        // Our drawings do for as long as the newest version is fetched.
        let meanwhile = || {
            let _ = LOOKED.set(());
            waits();
        };
        match real::read(store, meanwhile) {
            Ok(Some(real)) => {
                let _ = REAL.set(real);
                log::debug!("The game’s blocks read in {:?}", began.elapsed());
            }
            Ok(None) => {}
            Err(error) => log::info!("The game’s blocks aren’t here: {error}"),
        }
    }
    let _ = LOOKED.set(());
}

/// Whether the game's own are here.
pub fn are_real() -> bool {
    REAL.get().is_some()
}

/// Every block to choose from.
pub fn all() -> &'static [Block] {
    REAL.get().map_or(&BLOCKS, |real| &real.blocks)
}

/// The block called `id`, or the first, for one that's gone.
pub fn block(id: &str) -> &'static Block {
    let of = |all: &'static [Block]| all.iter().find(|block| block.id == id);
    of(all()).or_else(|| of(&BLOCKS)).unwrap_or(&all()[0])
}

/// The block for a new installation: the least used of those given out.
pub fn free(all: &[Installation]) -> &'static str {
    let used = |block: &Block| all.iter().filter(|one| one.block == block.id).count();
    BLOCKS
        .iter()
        .filter(|block| block.order.is_some())
        .min_by_key(|block| (used(block), block.order))
        .map_or(BLOCKS[0].id, |block| block.id)
}

fn is_copper(id: &str) -> bool {
    id.split('_').any(|part| part == "copper")
}

/// Use each available copper picture once for Rust Edition. A picture
/// becomes available again when the installation is removed or its icon changes.
pub fn for_rust(installations: &[Installation]) -> &'static str {
    let used: std::collections::HashSet<_> = installations
        .iter()
        .filter(|one| one.horizon)
        .map(|one| one.block.as_str())
        .collect();
    let (copper, others): (Vec<_>, Vec<_>) = all()
        .iter()
        .filter(|block| !used.contains(block.id))
        .partition(|block| is_copper(block.game));
    fastrand::choice(copper)
        .or_else(|| fastrand::choice(others))
        .or_else(|| fastrand::choice(all()))
        .map_or(BLOCKS[0].id, |block| block.id)
}

/// The name of another of the game's pictures among the app's assets, once the
/// game's are here: `item/feather`, or `egg/zombie`.
pub fn icon(name: &str) -> Option<String> {
    are_real().then(|| format!("blocks/icon/{SMALL}/{name}"))
}

/// The block the game calls `id`.
pub fn of_game(id: &str) -> Option<&'static Block> {
    all().iter().find(|block| block.game == id)
}

/// What the game calls the mob `id`.
pub fn mob(id: &str) -> Option<&'static str> {
    REAL.get()?.mob(id)
}

/// How large the game's are drawn, in pixels: where there are many, on a card,
/// in a large picture, on a wide card, and as large as a window.
pub const SMALL: u32 = 160;
pub const CARD: u32 = 400;
pub const LARGE: u32 = 800;
pub const WIDE: u32 = 1200;
const LARGER: [u32; 3] = [LARGE, WIDE, 1840];

/// How large to draw one for a place so many pixels across.
pub fn size_for(pixels: f32) -> u32 {
    let enough = |size: &u32| *size as f32 >= pixels;
    LARGER.into_iter().find(enough).unwrap_or(LARGER[2])
}

impl Block {
    /// Its picture's name among the app's assets, once it's known which.
    pub fn picture(&self, size: u32) -> Option<String> {
        match REAL.get().is_some_and(|real| real.has(self.id)) {
            true => Some(format!("blocks/real/{size}/{}", self.id)),
            false => LOOKED.get().map(|()| self.drawing()),
        }
    }

    /// The colour of the light round it, on a light card or a dark one.
    pub fn shine(&self, on_light: bool) -> u32 {
        behind::shine(self.tint, on_light)
    }

    /// The two shades behind it, from one corner to the other.
    pub fn shades(&self) -> [u32; 2] {
        behind::shades(self.tint)
    }

    fn drawing(&self) -> String {
        format!("blocks/{}.webp", self.id)
    }
}

/// The large ones drawn last, as they're kept in a file: one's asked for again
/// and again as it grows, and takes a moment to draw.
static DRAWN: Mutex<Vec<(String, u32, Vec<u8>)>> = Mutex::new(Vec::new());
const KEPT: usize = 4;

fn large(real: &Real, id: &str, size: u32) -> Option<Vec<u8>> {
    // Whoever else wants it waits for it, rather than drawing it too.
    let mut drawn = DRAWN.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = drawn.iter().position(|one| one.0 == id && one.1 == size);
    let one = match kept {
        Some(at) => drawn.remove(at),
        None => {
            let began = Instant::now();
            let one = (id.to_owned(), size, real.draw(id, size)?);
            log::debug!("{id} drawn at {size} in {:?}", began.elapsed());
            one
        }
    };
    let bytes = one.2.clone();
    drawn.insert(0, one);
    drawn.truncate(KEPT);
    Some(bytes)
}

/// The picture called that.
pub fn load(path: &str) -> std::io::Result<Vec<u8>> {
    if path == SHADOW {
        return behind::shadow().ok_or_else(|| std::io::ErrorKind::InvalidData.into());
    }
    if let Some(rest) = path.strip_prefix("blocks/icon/") {
        let drawn = rest.split_once('/').and_then(|(size, name)| {
            let size = size.parse().ok().filter(|size| *size <= LARGE)?;
            REAL.get()?.icon(name, size)
        });
        return drawn.ok_or_else(|| std::io::ErrorKind::NotFound.into());
    }
    let real = path.strip_prefix("blocks/real/").and_then(|rest| {
        let (size, id) = rest.split_once('/')?;
        let size = size.parse().ok()?;
        let real = REAL.get()?;
        match size < LARGE {
            true => real.draw(id, size),
            false => large(real, id, size),
        }
    });
    real.map_or_else(|| std::fs::read(data().join(path)), Ok)
}

/// Where Frogspawn's own files are: beside the app, or in this checkout for
/// a copy run from it.
#[cfg(target_os = "ios")]
fn data() -> PathBuf {
    std::env::current_exe()
        .expect("iOS bundle executable")
        .with_file_name("data")
}

#[cfg(target_os = "linux")]
fn data() -> PathBuf {
    let installed = PathBuf::from("/app/share/frogspawn");
    match installed.exists() {
        true => installed,
        false => PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/data")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_block_has_its_picture() {
        assert!(BLOCKS.len() > 160);
        for block in BLOCKS.iter() {
            let drawing = std::fs::read(data().join(block.drawing())).unwrap();
            let drawing = image::load_from_memory(&drawing).unwrap();
            assert_eq!(drawing.width(), CARD, "{}", block.id);
            assert_eq!(drawing.to_rgba8()[(0, 0)][3], 0, "{}", block.id);
        }
    }

    #[test]
    fn new_ones_get_the_least_used() {
        assert_eq!(free(&[]), "hill");
        assert_eq!(free(&[one("hill")]), "cherry");
    }

    #[test]
    fn rust_uses_distinct_copper_pictures_before_the_random_fallback() {
        let mut instances = Vec::new();
        let mut copper: std::collections::HashSet<_> = all()
            .iter()
            .filter(|block| block.game.contains("copper"))
            .map(|block| block.id)
            .collect();
        assert!(copper.len() >= 4);
        while !copper.is_empty() {
            let id = for_rust(&instances);
            assert!(copper.remove(id));
            instances.push(Installation {
                horizon: true,
                ..one(id)
            });
        }
        assert!(!block(for_rust(&instances)).game.contains("copper"));
        let removed = instances.pop().unwrap();
        assert_eq!(for_rust(&instances), removed.block);
    }

    fn one(block: &str) -> Installation {
        Installation {
            id: String::new(),
            name: String::new(),
            block: block.to_owned(),
            version: String::new(),
            horizon: false,
            loader: None,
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
        }
    }
}
