//! Skins and capes: the game's own skins, the capes an account owns, and those
//! the player adds.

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

/// Remote texture keys can omit leading zeros. Keep locally generated
/// file names on their stricter, fixed-length policy.
pub(crate) fn texture_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The picture of a cape, if it's here.
pub fn cape(store: &Store, id: &str) -> Option<PathBuf> {
    if !texture_id(id) {
        return None;
    }
    let game = store.looks().join("game/capes").join(format!("{id}.png"));
    if game.is_file() {
        return Some(game);
    }
    is_own(store, Kind::Cape, id).then(|| Kind::Cape.folder(store).join(format!("{id}.png")))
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

/// Whether the player added the picture called `id`.
pub fn is_own(store: &Store, kind: Kind, id: &str) -> bool {
    named(id) && kind.folder(store).join(format!("{id}.png")).is_file()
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

/// Both archives and prepared Rust Edition assets use these texture paths.
/// Older archives may lack some models. Keep any already found in another source.
fn load_builtin(
    store: &Store,
    mut read: impl FnMut(&str) -> Result<Option<Vec<u8>>>,
) -> Result<()> {
    for (arms, slim) in [("wide", false), ("slim", true)] {
        for id in BUILT_IN {
            let path = place(store, id, slim).expect("built-in skin");
            if !path.is_file()
                && let Some(bytes) = read(&format!(
                    "assets/minecraft/textures/entity/player/{arms}/{id}.png"
                ))?
            {
                write(&path, &bytes)?;
            }
        }
    }
    Ok(())
}

/// Read built-in skins from an unpacked Minecraft resource directory.
pub fn unpack_resources(store: &Store, root: &std::path::Path) -> Result<()> {
    load_builtin(store, |name| Ok(Some(std::fs::read(root.join(name))?)))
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
        load_builtin(store, |name| {
            let Ok(file) = jar.by_name(name) else {
                return Ok(None);
            };
            let mut bytes = Vec::new();
            file.take(LIMIT as u64).read_to_end(&mut bytes)?;
            Ok(Some(bytes))
        })?;
        if BUILT_IN.iter().all(|id| there(id)) {
            break;
        }
    }
    Ok(())
}

// Do not permanently cache a truncated transfer with a valid PNG header.
fn complete_cape(data: &[u8]) -> bool {
    size(data) == Some((64, 32)) && data.ends_with(b"\0\0\0\0IEND\xaeB`\x82")
}

/// Fetches the picture of a cape someone owns, if it isn't here yet.
pub fn fetch_cape(fetcher: &Fetcher, store: &Store, id: &str) -> Result<()> {
    if !texture_id(id) {
        return Err(Error::Damaged("Invalid cape texture name".into()));
    }
    if let Some(path) = cape(store, id)
        && let Ok(data) = std::fs::read(path)
        && complete_cape(&data)
    {
        return Ok(());
    }
    let bytes = fetcher.text(&format!("{TEXTURES}{id}"))?;
    if !complete_cape(&bytes) {
        return Err(Error::Damaged(format!("The cape {id} isn’t one.")));
    }
    let folder = store.looks().join("game/capes");
    write(&folder.join(format!("{id}.png")), &bytes)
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
    fn remote_cape_keys_and_truncated_cache_entries() {
        let store = Store::new(tempfile::tempdir().unwrap().path());
        let short = "a".repeat(63);
        assert!(texture_id(&short));
        assert!(!named(&short));
        assert!(cape(&store, "../cape").is_none());
        for id in ["", ".", "abc?foo", "/a", &"b".repeat(65)] {
            assert!(!texture_id(id));
        }
        let mut data = png(64, 32);
        assert!(!complete_cape(&data));
        data.extend(b"\0\0\0\0IEND\xaeB`\x82");
        assert!(complete_cape(&data));
    }

    #[test]
    fn bundled_skins_fill_in_missing_archive_models() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let root = folder.path().join("resources");
        for model in ["wide", "slim"] {
            for id in BUILT_IN {
                let file = format!("assets/minecraft/textures/entity/player/{model}/{id}.png");
                write(&root.join(file), model.as_bytes()).unwrap();
            }
        }
        load_builtin(&store, |name| {
            Ok(name.contains("/wide/").then(|| b"archive".to_vec()))
        })
        .unwrap();
        unpack_resources(&store, &root).unwrap();
        for id in BUILT_IN {
            assert_eq!(
                std::fs::read(skin(&store, id, false).unwrap()).unwrap(),
                b"archive"
            );
            assert_eq!(
                std::fs::read(skin(&store, id, true).unwrap()).unwrap(),
                b"slim"
            );
        }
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
        assert!(is_own(&store, Kind::Skin, &id) && !is_own(&store, Kind::Cape, &id));
        let bytes = remove(&store, Kind::Skin, &id).unwrap();
        assert!(own(&store, Kind::Skin).is_empty());
        assert_eq!(add(&store, Kind::Skin, &bytes).unwrap(), id);
        assert!(skin(&store, "../../settings", false).is_none());
    }
}
