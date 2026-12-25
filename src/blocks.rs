//! The blocks an installation can be shown as. They're the game's own once a
//! version has been downloaded (`real.rs`), and till then our drawings of
//! some, in `data/blocks`: none of the game's art is shipped.

mod behind;
mod real;

use frogspawn_core::installation::Installation;
use frogspawn_core::store::Store;
use real::Real;
use std::path::PathBuf;
use std::sync::{LazyLock, OnceLock};

pub struct Block {
    pub id: &'static str,
    pub name: &'static str,
    /// What the game calls it.
    game: &'static str,
    /// What colour it stands on: brighter than this is.
    tint: u32,
    /// Its place among those given to new installations.
    order: Option<usize>,
}

/// Every block there's a drawing of, by lines of its id, name, tint, place and
/// name in the game.
static BLOCKS: LazyLock<Vec<Block>> = LazyLock::new(|| {
    include_str!("../data/blocks/list.tsv")
        .lines()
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

/// Looks for the game's own, which takes a moment.
pub fn look(store: &Store) {
    if REAL.get().is_none() {
        match real::read(store) {
            Ok(Some(real)) => {
                let _ = REAL.set(real);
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

/// How large the game's are drawn, for where they fill a card and where
/// there are many.
const LARGE: u32 = 400;
const SMALL: u32 = 160;

impl Block {
    /// Its picture's name among the app's assets, once it's known which.
    pub fn picture(&self, small: bool) -> Option<String> {
        let size = if small { SMALL } else { LARGE };
        match REAL.get().is_some_and(|real| real.has(self.id)) {
            true => Some(format!("blocks/real/{size}/{}", self.id)),
            false => LOOKED.get().map(|()| self.drawing()),
        }
    }

    /// The name of what's behind it, where it stands for the installation
    /// called `of`.
    pub fn behind(&self, of: &str, wide: bool) -> String {
        behind::name(self.tint, of, wide)
    }

    /// The colour behind it.
    pub fn colour(&self) -> u32 {
        behind::bright(self.tint)
    }

    fn drawing(&self) -> String {
        format!("blocks/{}.webp", self.id)
    }
}

/// The picture called that.
pub fn load(path: &str) -> std::io::Result<Vec<u8>> {
    if let Some(rest) = path.strip_prefix("blocks/behind/") {
        return behind::load(rest).ok_or_else(|| std::io::ErrorKind::NotFound.into());
    }
    let real = path.strip_prefix("blocks/real/").and_then(|rest| {
        let (size, id) = rest.split_once('/')?;
        REAL.get()?.draw(id, size.parse().ok()?)
    });
    real.map_or_else(|| std::fs::read(data().join(path)), Ok)
}

/// Where Frogspawn's own files are: beside the app, or in this checkout for
/// a copy run from it.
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
            assert!(data().join(block.drawing()).exists(), "{}", block.id);
        }
    }

    #[test]
    fn new_ones_get_the_least_used() {
        assert_eq!(free(&[]), "hill");
        let one = |block: &str| Installation {
            id: String::new(),
            name: String::new(),
            block: block.to_owned(),
            version: String::new(),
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
        };
        assert_eq!(free(&[one("hill")]), "cherry");
    }
}
