//! What's worked out from a jar, kept till the jar is another. Opening one of
//! the game's takes longer than all else there is to do as Frogspawn opens.

use crate::Result;
use crate::store::{Store, write};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Serialize, Deserialize)]
struct Kept<T> {
    of: u64,
    what: T,
}

/// A number for the file at `path` as it is now, which is another once it's
/// written again. `form` is another number for each way to read it.
pub fn mark(path: &Path, form: u64) -> Result<u64> {
    let about = std::fs::metadata(path)?;
    let changed = about.modified()?.duration_since(UNIX_EPOCH);
    let changed = changed.unwrap_or_default().as_nanos();
    let mut hasher = DefaultHasher::new();
    (path, about.len(), changed, form).hash(&mut hasher);
    Ok(hasher.finish())
}

/// What `make` works out from the file at `path`, as it was the last time if
/// the file is still the same. `kind` is a plain word for what that is.
pub fn from<T: Serialize + DeserializeOwned>(
    store: &Store,
    path: &Path,
    (kind, form): (&str, u64),
    make: impl FnOnce() -> Result<T>,
) -> Result<T> {
    let of = mark(path, form)?;
    let place = place(store, path, kind);
    let kept = std::fs::read(&place).ok();
    let kept = kept.and_then(|bytes| serde_json::from_slice::<Kept<T>>(&bytes).ok());
    if let Some(kept) = kept.filter(|kept| kept.of == of) {
        return Ok(kept.what);
    }
    let kept = Kept { of, what: make()? };
    let written = serde_json::to_vec(&kept)
        .map_err(std::io::Error::from)
        .map_err(crate::Error::from)
        .and_then(|bytes| write(&place, &bytes));
    if let Err(error) = written {
        log::warn!("What’s in {} isn’t kept: {error}", path.display());
    }
    Ok(kept.what)
}

fn place(store: &Store, path: &Path, kind: &str) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    let name = format!("{kind}-{:016x}.json", hasher.finish());
    store.known().join(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_worked_out_again_only_for_another_file() {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::new(folder.path());
        let file = folder.path().join("a.jar");
        let read = |form: u64, now: &str| {
            let make = || Ok(now.to_owned());
            from(&store, &file, ("words", form), make).unwrap()
        };
        assert!(from(&store, &file, ("words", 1), || Ok(1)).is_err());
        std::fs::write(&file, "one").unwrap();
        assert_eq!(read(1, "first"), "first");
        assert_eq!(read(1, "second"), "first");
        assert_eq!(read(2, "third"), "third");
        std::fs::write(&file, "longer").unwrap();
        assert_eq!(read(2, "fourth"), "fourth");
        // What was kept can be anything by now.
        std::fs::write(place(&store, &file, "words"), "{").unwrap();
        assert_eq!(read(2, "fifth"), "fifth");
        assert_eq!(read(2, "sixth"), "fifth");
    }
}
