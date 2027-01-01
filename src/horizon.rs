//! Rust Edition via Horizon’s launcher API. The executable belongs to the app,
//! never to an installation, a downloaded pack or an imported game folder.
#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
pub use desktop::*;

pub const VERSION: &str = "26.4.1";
#[cfg(target_os = "ios")]
pub fn available() -> bool {
    true
}

#[cfg(any(target_os = "ios", test))]
use frogspawn_core::{
    Result,
    installation::{self, Installation},
    store::Store,
};

#[cfg(any(target_os = "ios", test))]
pub fn make(store: &Store, all: &[Installation]) -> Result<Installation> {
    let name = installation::free_name("Rust Edition", all);
    let mut one = installation::make(store, &name, crate::blocks::for_rust(all), VERSION)?;
    one.horizon = true;
    installation::save(store, &one)?;
    Ok(one)
}

/// Keep the original preview's game folder on the same volume. Never
/// replace an existing game, or recreate a library the user emptied.
#[cfg(any(target_os = "ios", test))]
pub fn prepare_library(store: &Store, preview: &std::path::Path) -> Result<()> {
    let old = preview.join("game");
    if store.installations().try_exists()? {
        return Ok(());
    }
    let one = make(store, &[])?;
    if old.is_dir() && !one.game_folder(store).try_exists()? {
        std::fs::rename(old, one.game_folder(store))?;
    }
    Ok(())
}

#[cfg(target_os = "ios")]
pub fn load_skins(store: &Store) -> Result<()> {
    let root = frogspawn_ios::resources()
        .map_err(frogspawn_core::Error::Unknown)?
        .join("assets/minecraft/textures/entity/player");
    for model in ["wide", "slim"] {
        for id in frogspawn_core::skins::BUILT_IN {
            let file = format!("{model}/{id}.png");
            let dest = store.looks().join("game").join(&file);
            if !dest.is_file() {
                frogspawn_core::store::write(&dest, &std::fs::read(root.join(&file))?)?;
            }
        }
    }
    Ok(())
}

#[test]
fn mobile_library_reopens_the_original_game_and_only_creates_rust_installations() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path().join("Frogspawn"));
    let preview = tmp.path().join("Rust Edition");
    let saves = preview.join("game/saves/Lake");
    std::fs::create_dir_all(&saves).unwrap();
    std::fs::write(saves.join("level.dat"), b"original").unwrap();
    prepare_library(&store, &preview).unwrap();
    prepare_library(&store, &preview).unwrap();
    let all = installation::list(&store).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(
        std::fs::read(all[0].game_folder(&store).join("saves/Lake/level.dat")).unwrap(),
        b"original"
    );
    let other = make(&store, &all).unwrap();
    assert_ne!(other.id, all[0].id);
    let all = installation::list(&store).unwrap();
    assert_eq!(all.len(), 2);
    assert!(
        all.iter()
            .all(|one| one.horizon && one.version == VERSION && one.loader.is_none())
    );
}
