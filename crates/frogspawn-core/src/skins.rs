//! Skins and capes: the game's own, and those the player adds.

use crate::fetch::Fetcher;
use crate::store::{Store, write};
use crate::sum;
use crate::{Error, Result};
use std::io::Read;
use std::path::PathBuf;

/// The skins in the game's own files, each with wide arms and with slim ones.
pub const BUILT_IN: [&str; 9] = [
    "steve", "alex", "ari", "efe", "kai", "makena", "noor", "sunny", "zuri",
];

/// The game's own capes, by the name of their picture. Those since are in
/// [`LIST`].
pub const CAPES: [(&str, &str); 14] = [
    (
        "Vanilla",
        "f9a76537647989f9a0b6d001e320dac591c359e9e61a31f4ce11c88f207f0ad4",
    ),
    (
        "Migrator",
        "2340c0e03dd24a11b15a8b33c2a7e9e32abb2051b2481d0ba7defd635ca7a933",
    ),
    (
        "Common",
        "5ec930cdd2629c8771655c60eebeb867b4b6559b0e6d3bc71c40c96347fa03f0",
    ),
    (
        "Pan",
        "28de4a81688ad18b49e735a273e086c18f1e3966956123ccb574034c06f5d336",
    ),
    (
        "Cherry Blossom",
        "afd553b39358a24edfe3b8a9a939fa5fa4faa4d9a9c3d6af8eafb377fa05c2bb",
    ),
    (
        "Purple Heart",
        "cb40a92e32b57fd732a00fc325e7afb00a7ca74936ad50d8e860152e482cfbde",
    ),
    (
        "Follower’s",
        "569b7f2a1d00d26f30efe3f9ab9ac817b1e6d35f4f3cfb0324ef2d328223d350",
    ),
    (
        "15th Anniversary",
        "cd9d82ab17fd92022dbd4a86cde4c382a7540e117fae7b9a2853658505a80625",
    ),
    (
        "MCC 15th Year",
        "56c35628fe1c4d59dd52561a3d03bfa4e1a76d397c8b9c476c2f77cb6aebb1df",
    ),
    (
        "Minecon 2011",
        "953cac8b779fe41383e675ee2b86071a71658f2180f56fbce8aa315ea70e2ed6",
    ),
    (
        "Minecon 2012",
        "a2e8d97ec79100e90a75d369d1b3ba81273c4f82bc1b737e934eed4a854be1b6",
    ),
    (
        "Minecon 2013",
        "153b1a0dfcbae953cdeb6f2c2bf6bf79943239b1372780da44bcbb29273131da",
    ),
    (
        "Minecon 2015",
        "b0cc08840700447322d953a02b965f1d65a13a603bf64b17c803c21446fe1635",
    ),
    (
        "Minecon 2016",
        "e7dfea16dc83c97df01a12fabbd1216359c0cd0ea42f9999b6e97c584963e980",
    ),
];

/// Where the game's textures are, by name.
const TEXTURES: &str = "https://textures.minecraft.net/texture/";
/// No picture of either kind is near this.
const LIMIT: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Skin,
    Cape,
}

impl Kind {
    fn folder(self, store: &Store) -> PathBuf {
        store.looks().join(match self {
            Kind::Skin => "skins",
            Kind::Cape => "capes",
        })
    }
}

fn named(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The picture of a skin, if it's here.
pub fn skin(store: &Store, id: &str, slim: bool) -> Option<PathBuf> {
    place(store, id, slim).filter(|path| path.is_file())
}

/// Where the picture of a skin is, or will be.
pub fn place(store: &Store, id: &str, slim: bool) -> Option<PathBuf> {
    match BUILT_IN.contains(&id) {
        true => {
            let arms = if slim { "slim" } else { "wide" };
            let all = store.looks().join("game").join(arms);
            Some(all.join(format!("{id}.png")))
        }
        false if named(id) => Some(Kind::Skin.folder(store).join(format!("{id}.png"))),
        false => None,
    }
}

/// The picture of a cape, if it's here.
pub fn cape(store: &Store, id: &str) -> Option<PathBuf> {
    if !named(id) {
        return None;
    }
    let own = Kind::Cape.folder(store).join(format!("{id}.png"));
    let games = store.looks().join("game/capes").join(format!("{id}.png"));
    [own, games].into_iter().find(|path| path.is_file())
}

/// The size a PNG says it is.
fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    let rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    if rest.get(4..8)? != b"IHDR" {
        return None;
    }
    let number = |at: usize| Some(u32::from_be_bytes(rest.get(at..at + 4)?.try_into().ok()?));
    Some((number(8)?, number(12)?))
}

/// Keeps a skin or a cape of the player's, and gives its name.
pub fn add(store: &Store, kind: Kind, bytes: &[u8]) -> Result<String> {
    let (id, path) = kept_at(store, kind, bytes)?;
    write(&path, bytes)?;
    Ok(id)
}

/// What a picture is called and where it's kept, if it's one of `kind`.
pub fn kept_at(store: &Store, kind: Kind, bytes: &[u8]) -> Result<(String, PathBuf)> {
    let fits = bytes.len() <= LIMIT
        && matches!(
            (kind, size(bytes)),
            (Kind::Skin, Some((64, 64 | 32))) | (Kind::Cape, Some((64, 32)))
        );
    if !fits {
        return Err(match kind {
            Kind::Skin => Error::NotASkin,
            Kind::Cape => Error::NotACape,
        });
    }
    let id = sum::sum(sum::Kind::Sha256, bytes);
    let path = kind.folder(store).join(format!("{id}.png"));
    Ok((id, path))
}

/// The player's own, those added last first.
pub fn own(store: &Store, kind: Kind) -> Vec<String> {
    let Ok(folder) = std::fs::read_dir(kind.folder(store)) else {
        return Vec::new();
    };
    let mut found: Vec<_> = folder
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_suffix(".png").filter(|id| named(id))?;
            Some((entry.metadata().ok()?.modified().ok()?, id.to_owned()))
        })
        .collect();
    found.sort_by(|one, other| other.cmp(one));
    found.into_iter().map(|(_, id)| id).collect()
}

/// Lets go of one of the player's own, and gives what was in it.
pub fn remove(store: &Store, kind: Kind, id: &str) -> Result<Vec<u8>> {
    if !named(id) {
        return Err(Error::Unknown(id.to_owned()));
    }
    let path = kind.folder(store).join(format!("{id}.png"));
    let bytes = std::fs::read(&path)?;
    std::fs::remove_file(path)?;
    Ok(bytes)
}

/// Takes the game's own skins out of a version that's here. Those before 1.19.3
/// have two of them, elsewhere, and are passed over.
pub fn unpack(store: &Store) -> Result<()> {
    let there = |id: &str| skin(store, id, true).is_some() && skin(store, id, false).is_some();
    if BUILT_IN.iter().all(|id| there(id)) {
        return Ok(());
    }
    let versions = std::fs::read_dir(store.shared().join("versions"))?;
    for version in versions.flatten() {
        let Ok(jar) = std::fs::File::open(version.path().join("client.jar")) else {
            continue;
        };
        let Ok(mut jar) = zip::ZipArchive::new(jar) else {
            continue;
        };
        for arms in ["wide", "slim"] {
            for id in BUILT_IN {
                let inside = format!("assets/minecraft/textures/entity/player/{arms}/{id}.png");
                let Ok(file) = jar.by_name(&inside) else {
                    continue;
                };
                let mut bytes = Vec::new();
                file.take(LIMIT as u64).read_to_end(&mut bytes)?;
                let path = store.looks().join("game").join(arms);
                write(&path.join(format!("{id}.png")), &bytes)?;
            }
        }
        if BUILT_IN.iter().all(|id| there(id)) {
            break;
        }
    }
    Ok(())
}

/// Fetches the picture of a cape someone owns, if it isn't here yet.
pub fn fetch_cape(fetcher: &Fetcher, store: &Store, id: &str) -> Result<()> {
    if !named(id) || cape(store, id).is_some() {
        return Ok(());
    }
    let bytes = fetcher.text(&format!("{TEXTURES}{id}"))?;
    if size(&bytes) != Some((64, 32)) {
        return Err(Error::Damaged(format!("The cape {id} isn’t one.")));
    }
    let folder = store.looks().join("game/capes");
    write(&folder.join(format!("{id}.png")), &bytes)
}

/// Every cape there has been, new ones too. Mojang has no such list. Only
/// names are taken from it: the pictures come from Mojang.
const LIST: &str = "https://api.mineskin.org/v2/capes";
/// How many of its capes are taken, at the most.
const MOST: usize = 200;

/// The name and the picture's name of each cape in a `list`.
fn read_list(list: &[u8]) -> Vec<(String, String)> {
    let list: serde_json::Value = serde_json::from_slice(list).unwrap_or_default();
    let all = list["capes"].as_array().into_iter().flatten();
    let each = all.filter_map(|cape| {
        let (name, id) = (cape["alias"].as_str()?, cape["hash"].as_str()?);
        let picture = id.len() <= 64 && named(id);
        let name: String = name.chars().filter(|one| !one.is_control()).collect();
        let name = name.trim().replace('\'', "’");
        let fits = !name.is_empty() && name.chars().count() <= 40;
        (picture && fits).then(|| (name, id.to_owned()))
    });
    each.take(MOST).collect()
}

/// The game's capes whose pictures are here, by name, each with its picture's
/// name.
pub fn known_capes(store: &Store) -> Vec<(String, String)> {
    let list = std::fs::read(store.looks().join("game/capes.json")).unwrap_or_default();
    let mut all: Vec<_> = CAPES
        .map(|(name, id)| (name.to_owned(), id.to_owned()))
        .into();
    for one in read_list(&list) {
        if !all.iter().any(|(_, id)| *id == one.1) {
            all.push(one);
        }
    }
    all.retain(|(_, id)| cape(store, id).is_some());
    all
}

/// Fetches the game's capes that aren't here yet, as the list has them today.
pub fn capes(fetcher: &Fetcher, store: &Store) -> Result<()> {
    let list = fetcher.text(LIST).map(|list| (read_list(&list), list));
    let mut ids: Vec<String> = CAPES.map(|(_, id)| id.to_owned()).into();
    if let Ok((new, _)) = &list {
        ids.extend(new.iter().map(|(_, id)| id.clone()));
    }
    ids.retain(|id| cape(store, id).is_none());
    let mut fetched = Ok(());
    for some in ids.chunks(8) {
        std::thread::scope(|scope| {
            let each = some
                .iter()
                .map(|id| scope.spawn(move || fetch_cape(fetcher, store, id)));
            for one in each.collect::<Vec<_>>() {
                // One that can't be fetched doesn't keep the others.
                let one = one.join().unwrap_or(Err(Error::Stopped));
                fetched = std::mem::replace(&mut fetched, Ok(())).and(one);
            }
        });
    }
    // The last one that was one is kept for when there's no internet.
    let (new, bytes) = list?;
    if !new.is_empty() {
        write(&store.looks().join("game/capes.json"), &bytes)?;
    }
    fetched
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PNG's beginning, which is all that's looked at.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes.extend([8, 6, 0, 0, 0]);
        bytes
    }

    #[test]
    fn new_capes_come_from_the_list() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let new = "ab".repeat(32);
        let list = format!(
            r#"{{"capes": [
                {{"alias": "Builder's", "hash": "{new}"}},
                {{"alias": "Vanilla again", "hash": "{}"}},
                {{"alias": "Out", "hash": "../../settings"}},
                {{"alias": "", "hash": "{}"}},
                {{"hash": 3}}
            ]}}"#,
            CAPES[0].1,
            "cd".repeat(32),
        );
        let here = store.looks().join("game");
        write(&here.join("capes.json"), list.as_bytes()).unwrap();
        assert!(known_capes(&store).is_empty());
        for id in [&new, CAPES[0].1] {
            write(&here.join("capes").join(format!("{id}.png")), &png(64, 32)).unwrap();
        }
        let known = known_capes(&store);
        let names: Vec<_> = known.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Vanilla", "Builder’s"]);
        assert!(read_list(b"<html>").is_empty());
        assert!(crate::fetch::trusted(LIST));
    }

    #[test]
    fn only_skins_and_capes_are_kept() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let id = add(&store, Kind::Skin, &png(64, 64)).unwrap();
        assert!(skin(&store, &id, false).is_some());
        assert!(add(&store, Kind::Skin, &png(128, 128)).is_err());
        assert!(add(&store, Kind::Cape, &png(64, 64)).is_err());
        assert!(add(&store, Kind::Cape, b"GIF89a").is_err());
        assert_eq!(own(&store, Kind::Skin), [id.as_str()]);
        let bytes = remove(&store, Kind::Skin, &id).unwrap();
        assert!(own(&store, Kind::Skin).is_empty());
        assert_eq!(add(&store, Kind::Skin, &bytes).unwrap(), id);
        assert!(skin(&store, "../../settings", false).is_none());
    }
}
