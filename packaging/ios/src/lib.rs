#![cfg(target_os = "ios")]
#![allow(unsafe_code)]
//! The framework needs the UIKit main thread after the current event has returned.
use std::{
    ffi::{CStr, CString, c_char},
    fs,
    path::{Path, PathBuf},
};

unsafe extern "C" {
    fn frogspawn_load_progress() -> f32;
    fn frogspawn_documents() -> *const c_char;
    fn frogspawn_launch(argc: i32, args: *const *const c_char) -> i32;
}

/// None if UIKit interrupted the launch before the runtime took ownership.
pub fn progress() -> Option<f32> {
    // SAFETY: the bridge returns an atomic value without accessing the scene.
    let value = unsafe { frogspawn_load_progress() };
    (value >= 0.).then_some(value)
}

pub fn documents() -> PathBuf {
    // SAFETY: the bridge keeps the NSString alive for the entire app lifetime.
    unsafe {
        PathBuf::from(
            CStr::from_ptr({
                let ptr = frogspawn_documents();
                assert!(!ptr.is_null(), "No Documents directory");
                ptr
            })
            .to_string_lossy()
            .into_owned(),
        )
    }
}

fn ready(root: &Path) -> bool {
    let read = |file: &str| {
        fs::read(root.join(file))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    };
    read("horizon-resources.json").is_some_and(|m| m["minecraft"] == "26.4.1" && m["schema"] == 7)
        && read("horizon-prepare.json").is_some_and(|m| m["output_version"] == 6)
        && root.join("items.json").is_file()
}

pub fn resources() -> Result<PathBuf, String> {
    let bundled = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("GameData");
    [bundled, documents().join("resources")]
        .into_iter()
        .find(|dir| ready(dir))
        .ok_or_else(|| "Game data is missing. Install the personal Frogspawn preview.".into())
}

pub fn launch(game: &Path, world: Option<String>, distance: u8) -> Result<(), String> {
    let data = resources()?;
    let home = game.join(".horizon");
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let mut args = vec![
        "--resources".to_owned(),
        data.display().to_string(),
        "--game-dir".into(),
        game.display().to_string(),
        "--home".into(),
        home.display().to_string(),
        "--developer-single-player".into(),
        "--render-distance".into(),
        distance.clamp(2, 128).to_string(),
    ];
    if let Some(name) = world {
        args.extend(["--quickPlaySingleplayer".into(), name]);
    }
    let strings = args
        .into_iter()
        .map(CString::new)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    let pointers: Vec<_> = strings.iter().map(|s| s.as_ptr()).collect();
    // SAFETY: called on UIKit's main thread. The bridge copies all strings before returning.
    if unsafe { frogspawn_launch(pointers.len() as i32, pointers.as_ptr()) } == 0 {
        return Err("Couldn’t start the game. Return to Frogspawn and try again.".into());
    }
    Ok(())
}
