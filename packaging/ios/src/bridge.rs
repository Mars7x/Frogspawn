use std::{
    ffi::{CStr, CString, c_char},
    fs,
    path::{Path, PathBuf},
};

unsafe extern "C" {
    fn frogspawn_load_progress() -> f32;
    fn frogspawn_documents() -> *const c_char;
    fn frogspawn_launch(
        argc: i32,
        args: *const *const c_char,
        folder: *const c_char,
        session: *const c_char,
        skin: *const c_char,
        cape: *const c_char,
        slim: i32,
        done: extern "C" fn(i32, i32),
    ) -> i32;
    fn frogspawn_running() -> i32;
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

fn bundle() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map(|path| path.with_file_name("GameData"))
        .map_err(|e| e.to_string())
}

pub fn resources() -> Result<PathBuf, String> {
    crate::data::find(&bundle()?, &documents())
}

/// Run once on the worker. APFS shares the bundled files' data blocks.
pub fn preserve_resources() -> Result<(), String> {
    crate::data::preserve(&bundle()?, &documents(), |source, target| {
        use std::os::unix::ffi::OsStrExt;
        let source = CString::new(source.as_os_str().as_bytes())?;
        let target = CString::new(target.as_os_str().as_bytes())?;
        unsafe extern "C" {
            fn clonefile(from: *const c_char, to: *const c_char, flags: u32) -> i32;
        }
        // SAFETY: local NUL-terminated paths remain alive for the synchronous call.
        if unsafe { clonefile(source.as_ptr(), target.as_ptr(), 0) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    })
    .map_err(|e| e.to_string())
}

pub struct Profile {
    pub resources: PathBuf,
    pub session: Option<String>,
    pub skin: Option<PathBuf>,
    pub cape: Option<PathBuf>,
    pub slim: bool,
}

static RETURN: std::sync::OnceLock<Box<dyn Fn(i32, i32) + Send + Sync>> =
    std::sync::OnceLock::new();
pub fn on_return(callback: impl Fn(i32, i32) + Send + Sync + 'static) {
    let _ = RETURN.set(Box::new(callback));
}
extern "C" fn returned(fps: i32, thermal: i32) {
    if let Some(callback) = RETURN.get() {
        callback(fps, thermal);
    }
}
pub fn running() -> bool {
    // SAFETY: queried on the UIKit thread.
    unsafe { frogspawn_running() != 0 }
}

pub fn launch(
    game: &Path,
    world: Option<String>,
    distance: u8,
    profile: Profile,
) -> Result<(), String> {
    let data = profile.resources;
    let home = game.join(".horizon");
    fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let mut args = vec![
        "--resources".to_owned(),
        data.display().to_string(),
        "--game-dir".into(),
        game.display().to_string(),
        "--home".into(),
        home.display().to_string(),
        "--render-distance".into(),
        distance.clamp(2, 128).to_string(),
    ];
    if profile.session.is_none() {
        args.push("--developer-single-player".into());
    }
    let cstr = |value: String| CString::new(value).map_err(|e| e.to_string());
    let folder = cstr(world.clone().unwrap_or_default())?;
    let session = cstr(profile.session.unwrap_or_default())?;
    let skin = cstr(profile.skin.unwrap_or_default().display().to_string())?;
    let cape = cstr(profile.cape.unwrap_or_default().display().to_string())?;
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
    if unsafe {
        frogspawn_launch(
            pointers.len() as i32,
            pointers.as_ptr(),
            folder.as_ptr(),
            session.as_ptr(),
            skin.as_ptr(),
            cape.as_ptr(),
            profile.slim.into(),
            returned,
        )
    } == 0
    {
        return Err("Couldn’t start the game. Return to Frogspawn and try again.".into());
    }
    Ok(())
}

unsafe extern "C" {
    fn frogspawn_read_accounts(
        receive: extern "C" fn(*mut Vec<u8>, *const u8, usize),
        context: *mut Vec<u8>,
    ) -> i32;
    fn frogspawn_save_accounts(bytes: *const u8, length: usize) -> i32;
}

pub fn read_accounts() -> Result<Vec<u8>, String> {
    extern "C" fn receive(context: *mut Vec<u8>, bytes: *const u8, length: usize) {
        // SAFETY: synchronous callback with a nonempty NSData and the caller's exclusive buffer.
        unsafe { (*context).extend_from_slice(std::slice::from_raw_parts(bytes, length)) }
    }
    let mut data = Vec::new();
    // SAFETY: the bridge never retains the context after returning.
    match unsafe { frogspawn_read_accounts(receive, &mut data) } {
        0 => Ok(data),
        code => Err(format!("Couldn’t read Keychain ({code})")),
    }
}

pub fn save_accounts(data: &[u8]) -> Result<(), String> {
    // SAFETY: the bridge copies the slice synchronously. Empty means delete.
    match unsafe { frogspawn_save_accounts(data.as_ptr(), data.len()) } {
        0 => Ok(()),
        code => Err(format!("Couldn’t update Keychain ({code})")),
    }
}

/// Only accepted while the launch cover still owns interaction.
pub fn cancel() -> bool {
    unsafe extern "C" {
        fn frogspawn_cancel_launch() -> i32;
    }
    // SAFETY: called synchronously from a UIKit input event on the main thread.
    unsafe { frogspawn_cancel_launch() != 0 }
}
