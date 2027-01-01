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

/// Horizon's Microsoft session format. The refresh token stays in Frogspawn.
pub fn session(player: &frogspawn_core::launch::Player) -> serde_json::Value {
    serde_json::json!({
        "name": player.name,
        "uuid": player.id,
        "access_token": player.token,
        "user_type": "msa"
    })
}

/// Horizon binds the process to one game directory, account and texture cache.
#[cfg(any(target_os = "ios", test))]
#[derive(PartialEq, Eq)]
pub struct Runtime {
    installation: String,
    member: Option<String>,
    skin: String,
    cape: Option<String>,
    slim: bool,
    distance: u8,
}

#[cfg(any(target_os = "ios", test))]
impl Runtime {
    pub fn new(id: &str, account: &crate::settings::Account, distance: u8) -> Self {
        Self {
            installation: id.to_owned(),
            member: account.member.clone(),
            skin: account.skin.clone(),
            cape: account.cape.clone(),
            slim: account.slim,
            distance,
        }
    }
}

#[cfg(target_os = "ios")]
pub fn prepare_game(
    store: &Store,
    account: &crate::settings::Account,
) -> std::result::Result<frogspawn_ios::Profile, String> {
    use frogspawn_core::{
        signin::{Door, Member},
        skins,
    };
    let resources = frogspawn_ios::resources()?;
    let session = if let Some(id) = &account.member {
        let member = Member {
            id: id.clone(),
            name: account.name.clone(),
            skin: None,
            capes: Vec::new(),
        };
        let player = Door::open()
            .player(store, &member)
            .map_err(|e| e.to_string())?;
        Some(session(&player).to_string())
    } else {
        None
    };
    Ok(frogspawn_ios::Profile {
        resources,
        session,
        skin: skins::skin(store, &account.skin, account.slim),
        cape: account
            .cape
            .as_deref()
            .and_then(|id| skins::cape(store, id)),
        slim: account.slim,
    })
}

#[test]
fn embedded_game_only_reuses_the_same_installation_player_and_appearance() {
    let mut who = crate::settings::Account::default();
    let runtime = Runtime::new("a", &who, 8);
    assert!(runtime == Runtime::new("a", &who, 8));
    assert!(runtime != Runtime::new("b", &who, 8));
    assert!(runtime != Runtime::new("a", &who, 16));
    who.slim = !who.slim;
    assert!(runtime != Runtime::new("a", &who, 8));
    who.slim = !who.slim;
    who.member = Some("other".into());
    assert!(runtime != Runtime::new("a", &who, 8));
}
