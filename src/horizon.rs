//! Rust Edition via Horizon’s launcher API. The executable belongs to the app,
//! never to an installation, a downloaded pack or an imported game folder.
#[cfg(target_os = "linux")]
mod desktop;
#[cfg(target_os = "linux")]
pub use desktop::*;

pub const VERSION: &str = include_str!("../data/horizon-version.txt").trim_ascii();
#[cfg(target_os = "ios")]
pub fn available() -> bool {
    true
}

use frogspawn_core::{
    Result,
    installation::{self, Installation},
    launch::Place,
    store::Store,
};
use std::{ffi::OsString, path::Path};

/// Construct the same Rust installation for the creation form and first launch.
/// The caller persists it using the launcher queue or during library setup.
pub fn installation(store: &Store, name: &str, all: &[Installation]) -> Result<Installation> {
    let mut one = installation::make(store, name, crate::blocks::for_rust(all), VERSION)?;
    one.horizon = true;
    Ok(one)
}

#[cfg(any(target_os = "ios", test))]
pub fn make(store: &Store, all: &[Installation]) -> Result<Installation> {
    let name = installation::free_name("Rust Edition", all);
    let one = installation(store, &name, all)?;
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
    let root = frogspawn_ios::resources().map_err(frogspawn_core::Error::Unknown)?;
    frogspawn_core::skins::unpack_resources(store, &root)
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

enum Host {
    #[cfg(target_os = "linux")]
    Desktop(i32, i32),
    #[cfg(any(target_os = "ios", test))]
    Embedded { distance: u8, local: bool },
}

/// Keep the session out of the command line. Both hosts use the same
/// installation, resource layout and quick-play validation.
fn launch_args(
    one: &Installation,
    store: &Store,
    place: &Place,
    resources: &Path,
    host: Host,
) -> std::result::Result<Vec<OsString>, &'static str> {
    if !one.horizon || one.version != VERSION || one.loader.is_some() || one.pack.is_some() {
        return Err("Horizon needs a compatible Rust Edition installation without Java mods.");
    }
    let game = one.game_folder(store);
    let mut args: Vec<OsString> = vec![
        "--resources".into(),
        resources.into(),
        "--game-dir".into(),
        game.as_os_str().into(),
        "--home".into(),
        game.join(".horizon").into(),
    ];
    match host {
        #[cfg(target_os = "linux")]
        Host::Desktop(width, height) => args.extend([
            "--width".into(),
            width.to_string().into(),
            "--height".into(),
            height.to_string().into(),
        ]),
        #[cfg(any(target_os = "ios", test))]
        Host::Embedded { distance, local } => {
            if matches!(place, Place::Server(_)) {
                return Err("Only local worlds can be opened on iPhone.");
            }
            args.extend([
                "--render-distance".into(),
                distance.clamp(2, 128).to_string().into(),
            ]);
            if local {
                args.push("--developer-single-player".into());
            }
        }
    }
    match place {
        Place::Title => {}
        Place::World(folder) if Path::new(folder).file_name() == Some(folder.as_ref()) => {
            args.extend(["--quickPlaySingleplayer".into(), folder.into()]);
        }
        Place::World(_) => return Err("The world must be in this installation."),
        Place::Server(address) => args.extend(["--quickPlayMultiplayer".into(), address.into()]),
    }
    Ok(args)
}

#[cfg(target_os = "ios")]
pub fn launch_embedded(
    store: &Store,
    one: &Installation,
    place: &Place,
    distance: u8,
    profile: frogspawn_ios::Profile,
) -> std::result::Result<(), String> {
    let host = Host::Embedded {
        distance,
        local: profile.session.is_none(),
    };
    let args = launch_args(one, store, place, &profile.resources, host)?;
    std::fs::create_dir_all(one.game_folder(store).join(".horizon")).map_err(|e| e.to_string())?;
    let world = match place {
        Place::World(name) => Some(name.as_str()),
        _ => None,
    };
    frogspawn_ios::launch(args, world, profile)
}

#[cfg(target_os = "linux")]
#[test]
fn embedded_and_desktop_launch_the_same_world() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path());
    let one = make(&store, &[]).unwrap();
    let resources = resources(&store);
    let world = Place::World("First World".into());
    let desktop = arguments(&store, &one, &world, (800, 600)).unwrap();
    let phone = |one: &Installation, place: &Place, local| {
        launch_args(
            one,
            &store,
            place,
            &resources,
            Host::Embedded {
                distance: 12,
                local,
            },
        )
    };
    let mobile = phone(&one, &world, false).unwrap();
    assert_eq!(&mobile[..6], &desktop[..6]);
    assert_eq!(&mobile[6..8], ["--render-distance", "12"]);
    assert!(mobile.ends_with(&desktop[desktop.len() - 2..]));
    assert!(!mobile.iter().any(|arg| arg == "--developer-single-player"));
    let local = phone(&one, &Place::Title, true).unwrap();
    assert!(local.iter().any(|arg| arg == "--developer-single-player"));
    assert!(phone(&one, &Place::Server("localhost".into()), false).is_err());
    assert!(phone(&one, &Place::World("../Other".into()), false).is_err());
    let mut wrong = one;
    wrong.version = "other".into();
    assert!(phone(&wrong, &world, false).is_err());
    assert!(arguments(&store, &wrong, &world, (800, 600)).is_err());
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
    use frogspawn_core::{signin::Door, skins};
    let resources = frogspawn_ios::resources()?;
    let session = if let Some(member) = account.microsoft_member() {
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
