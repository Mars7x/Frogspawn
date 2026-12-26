//! Stands in front of GLFW, the library versions of the game from 1.13 on open
//! their window with, for the few things that differ inside Frogspawn's window.
//! Java looks each function up here first and then in GLFW, which this is
//! linked to. What each is given is as GLFW's own says.

#![allow(non_snake_case, clippy::missing_safety_doc)]

mod windows;

use libc::{RTLD_NEXT, c_int, c_uint, c_void, dlsym};
use std::ffi::CStr;
use windows::{Letter, Size, WINDOWS};

/// GLFW's own `name`, which has to be a function of type `F`. It has all that
/// are asked for here.
unsafe fn real<F: Copy>(name: &CStr) -> F {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    unsafe {
        let found = dlsym(RTLD_NEXT, name.as_ptr());
        assert!(!found.is_null(), "GLFW has no {name:?}");
        std::mem::transmute_copy(&found)
    }
}

// Wayland has no answer for these, and the game stops at GLFW's error.

#[unsafe(no_mangle)]
pub extern "C" fn glfwSetWindowIcon(_: *mut c_void, _: c_int, _: *const c_void) {}

#[unsafe(no_mangle)]
pub extern "C" fn glfwSetWindowPos(_: *mut c_void, _: c_int, _: c_int) {}

#[unsafe(no_mangle)]
pub extern "C" fn glfwFocusWindow(_: *mut c_void) {}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn glfwGetWindowPos(_: *mut c_void, x: *mut c_int, y: *mut c_int) {
    for at in [x, y] {
        if !at.is_null() {
            unsafe { *at = 0 };
        }
    }
}

// The launcher's window decides the size. When the game asks for one, it's told
// the size it really has, or it draws and clicks in the wrong place.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn glfwSetWindowSizeCallback(
    window: *mut c_void,
    callback: Option<Size>,
) -> Option<Size> {
    WINDOWS.lock().hears_size(window, callback);
    type Set = unsafe extern "C" fn(*mut c_void, Option<Size>) -> Option<Size>;
    unsafe { real::<Set>(c"glfwSetWindowSizeCallback")(window, callback) }
}

#[unsafe(no_mangle)]
pub extern "C" fn glfwSetWindowSize(window: *mut c_void, _: c_int, _: c_int) {
    WINDOWS.lock().tell_size(window);
}

#[unsafe(no_mangle)]
pub extern "C" fn glfwSetWindowMonitor(
    window: *mut c_void,
    _: *mut c_void,
    _: c_int,
    _: c_int,
    _: c_int,
    _: c_int,
    _: c_int,
) {
    WINDOWS.lock().tell_size(window);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn glfwPollEvents() {
    type Get = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int);
    unsafe {
        real::<unsafe extern "C" fn()>(c"glfwPollEvents")();
        // The game may ask for things here as it's told: nothing's locked then.
        loop {
            let next = WINDOWS.lock().next_to_tell();
            let Some((window, told)) = next else { break };
            let (mut width, mut height) = (0, 0);
            real::<Get>(c"glfwGetWindowSize")(window, &mut width, &mut height);
            told(window, width, height);
        }
        WINDOWS.lock().all_told();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn glfwDestroyWindow(window: *mut c_void) {
    WINDOWS.lock().forget(window);
    unsafe { real::<unsafe extern "C" fn(*mut c_void)>(c"glfwDestroyWindow")(window) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn glfwTerminate() {
    WINDOWS.lock().forget_all();
    unsafe { real::<unsafe extern "C" fn()>(c"glfwTerminate")() }
}

/// Under X11 a key held with Ctrl or Alt types nothing. Here GLFW says what it
/// would have typed and that they're held, and the game only looks at the first:
/// Ctrl+A would write an "a".
unsafe extern "C" fn letter(window: *mut c_void, letter: c_uint, held: c_int) {
    const CONTROL: c_int = 2;
    const ALT: c_int = 4;
    let typed = WINDOWS.lock().typed(window);
    if let Some(typed) = typed.filter(|_| held & (CONTROL | ALT) == 0) {
        unsafe { typed(window, letter, held) };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn glfwSetCharModsCallback(
    window: *mut c_void,
    callback: Option<Letter>,
) -> Option<Letter> {
    type Set = unsafe extern "C" fn(*mut c_void, Option<Letter>) -> Option<Letter>;
    let before = WINDOWS.lock().hears_letters(window, callback);
    unsafe {
        let set = real::<Set>(c"glfwSetCharModsCallback");
        match before {
            Ok(before) => {
                set(window, callback.map(|_| letter as Letter));
                before
            }
            // There are more than are kept.
            Err(()) => set(window, callback),
        }
    }
}

/// No title bar of its own.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn glfwInit() -> c_int {
    const WAYLAND_LIBDECOR: c_int = 0x0005_3001;
    const WAYLAND_DISABLE_LIBDECOR: c_int = 0x0003_8002;
    unsafe {
        let hint = real::<unsafe extern "C" fn(c_int, c_int)>(c"glfwInitHint");
        hint(WAYLAND_LIBDECOR, WAYLAND_DISABLE_LIBDECOR);
        real::<unsafe extern "C" fn() -> c_int>(c"glfwInit")()
    }
}
