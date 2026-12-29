//! What a game may see of the environment it's started from.
//!
//! The desktop's holds anything the user or their programs put there, keys to
//! other places among it, and a mod could read it. So a game sees only what's
//! known here to be of use to one.

use std::ffi::OsStr;

const WHOLE: [&str; 23] = [
    "DRI_PRIME",
    "FLATPAK_ID",
    "HOME",
    "LANG",
    "LANGUAGE",
    "LD_LIBRARY_PATH",
    "LD_PRELOAD",
    "LOGNAME",
    "PATH",
    "PWD",
    "SHELL",
    "TZ",
    "USER",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_CONFIG_HOME",
    "XDG_CURRENT_DESKTOP",
    "XDG_DATA_DIRS",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "XDG_SESSION_TYPE",
    "XDG_STATE_HOME",
    "container",
];

/// The graphics card's, the sound's, and Frogspawn's own.
const STARTS: [&str; 14] = [
    "ALSA_",
    "ALSOFT_",
    "EGL_",
    "FROGSPAWN_",
    "GBM_",
    "LC_",
    "LIBGL_",
    "MESA_",
    "SDL_",
    "VK_",
    "__EGL_",
    "__GLX_",
    "__GL_",
    "__NV_",
];

/// Whether a game may see the variable called `name`.
pub fn may_see(name: &OsStr) -> bool {
    name.to_str().is_some_and(|name| {
        WHOLE.contains(&name) || STARTS.iter().any(|start| name.starts_with(start))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_whats_known_is_seen() {
        for name in ["HOME", "LC_TIME", "MESA_LOADER_DRIVER_OVERRIDE", "LANG"] {
            assert!(may_see(name.as_ref()), "{name}");
        }
        for name in [
            "DBUS_SESSION_BUS_ADDRESS",
            "SSH_AUTH_SOCK",
            "MY_API_KEY",
            "HOMES",
            "XAUTHORITY",
            "",
        ] {
            assert!(!may_see(name.as_ref()), "{name}");
        }
    }
}
