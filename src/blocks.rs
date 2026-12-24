//! The blocks an installation can be shown as. All are Frogspawn's own
//! drawings, in `data/blocks`: none of the game's art is shipped.

use frogspawn_core::installation::Installation;
use std::path::PathBuf;
use std::sync::LazyLock;

pub struct Block {
    pub id: &'static str,
    pub name: &'static str,
    /// The colour behind it.
    pub tint: u32,
    /// Its place among those given to new installations.
    order: Option<usize>,
}

/// Every block, by lines of its id, name, tint and place.
pub static BLOCKS: LazyLock<Vec<Block>> = LazyLock::new(|| {
    include_str!("../data/blocks/list.tsv")
        .lines()
        .filter_map(|line| {
            let mut parts = line.split('\t');
            Some(Block {
                id: parts.next()?,
                name: parts.next()?,
                tint: u32::from_str_radix(parts.next()?.trim_start_matches('#'), 16).ok()?,
                order: parts.next()?.parse().ok(),
            })
        })
        .collect()
});

/// The block called `id`, or the first, for one that's gone.
pub fn block(id: &str) -> &'static Block {
    BLOCKS
        .iter()
        .find(|block| block.id == id)
        .unwrap_or(&BLOCKS[0])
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

impl Block {
    /// Its picture's name among the app's assets.
    pub fn picture(&self) -> String {
        format!("blocks/{}.webp", self.id)
    }
}

/// Where Frogspawn's own files are: beside the app, or in this checkout for
/// a copy run from it.
pub fn data() -> PathBuf {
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
            assert!(data().join(block.picture()).exists(), "{}", block.id);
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
