use std::{
    fs,
    path::{Path, PathBuf},
};

const VERSION: &str = include_str!("../../../data/horizon-version.txt").trim_ascii();
const SCHEMA: u64 = 7;
const OUTPUT: u64 = 6;

fn ready(root: &Path) -> bool {
    let read = |file: &str| {
        fs::read(root.join(file))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    };
    read("horizon-resources.json").is_some_and(|m| m["minecraft"] == VERSION && m["schema"] == SCHEMA)
        && read("horizon-prepare.json").is_some_and(|m| m["output_version"] == OUTPUT)
        && [
            "items.json",
            "gameplay-facts.json",
            "facts.json",
            "assets/minecraft/sounds.json",
        ]
        .iter()
        .all(|name| {
            root.join(name)
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0)
        })
}

pub fn find(bundle: &Path, documents: &Path) -> Result<PathBuf, String> {
    let candidates = [
        bundle.to_owned(),
        documents.join("resources"),
        cache(documents),
    ];
    candidates.into_iter().find(|dir| ready(dir)).ok_or_else(||
        "Rust Edition needs compatible game data. Install the personal Frogspawn preview and try again.".into())
}

fn cache(documents: &Path) -> PathBuf {
    documents
        .parent()
        .expect("iOS container")
        .join("Library/Caches/Frogspawn")
        .join(format!("{VERSION}-{SCHEMA}-{OUTPUT}"))
}

/// Publish only a complete copy, so an interrupted setup can be retried.
/// The bundle remains usable even when iOS can't spare space for the cache.
pub fn preserve(
    bundle: &Path,
    documents: &Path,
    clone_tree: impl FnOnce(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    let dest = cache(documents);
    if !ready(bundle) || ready(&dest) {
        return Ok(());
    }
    fs::create_dir_all(dest.parent().unwrap())?;
    let staging = dest.with_extension("partial");
    if staging.try_exists()? {
        fs::remove_dir_all(&staging)?;
    }
    if let Err(error) = clone_tree(bundle, &staging) {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    if !ready(&staging) {
        fs::remove_dir_all(&staging)?;
        return Err(std::io::Error::other("Incomplete resource data"));
    }
    if dest.try_exists()? {
        fs::remove_dir_all(&dest)?;
    }
    fs::rename(staging, dest)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(path: &Path) -> std::io::Result<()> {
        fs::create_dir_all(path.join("assets/minecraft"))?;
        fs::write(
            path.join("horizon-resources.json"),
            br#"{"minecraft":"26.4.1","schema":7}"#,
        )?;
        fs::write(
            path.join("horizon-prepare.json"),
            br#"{"output_version":6}"#,
        )?;
        for file in [
            "items.json",
            "facts.json",
            "gameplay-facts.json",
            "assets/minecraft/sounds.json",
        ] {
            fs::write(path.join(file), b"{}")?;
        }
        Ok(())
    }

    #[test]
    fn retry_then_update_without_bundled_resources() {
        let temp = tempfile::tempdir().unwrap();
        let docs = temp.path().join("Documents");
        let bundle = temp.path().join("GameData");
        fixture(&bundle).unwrap();
        assert!(preserve(&bundle, &docs, |_, partial| fs::create_dir(partial)).is_err());
        assert!(!cache(&docs).exists());
        assert_eq!(find(&bundle, &docs).unwrap(), bundle);
        preserve(&bundle, &docs, |_, partial| fixture(partial)).unwrap();
        preserve(&bundle, &docs, |_, _| panic!("already installed")).unwrap();
        fs::remove_dir_all(&bundle).unwrap();
        assert_eq!(find(&bundle, &docs).unwrap(), cache(&docs));
        fs::write(cache(&docs).join("facts.json"), b"").unwrap();
        assert!(find(&bundle, &docs).is_err());
        fixture(&docs.join("resources")).unwrap();
        assert_eq!(find(&bundle, &docs).unwrap(), docs.join("resources"));
    }
}
