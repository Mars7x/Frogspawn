//! The window, the keyboard and the mouse, by GLFW. `LinuxDisplay.java` has
//! the other half: it takes what happened from [`EVENTS`] and says it the way
//! LWJGL 2 did.

use crate::java::{self, Env, Object};
use std::collections::{BTreeMap, VecDeque};
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::os::unix::ffi::OsStringExt;
use std::sync::{Mutex, OnceLock};

/// What happened, till Java asks: a kind, and what's told of it. The kinds
/// are the ones in `LinuxDisplay.java`.
static EVENTS: Mutex<VecDeque<[i64; 4]>> = Mutex::new(VecDeque::new());
/// More than this and the game isn't listening.
const MOST: usize = 4096;

fn happened(kind: i64, told: [i64; 3]) {
    let mut events = EVENTS.lock().unwrap_or_else(|broken| broken.into_inner());
    if events.len() < MOST {
        events.push_back([kind, told[0], told[1], told[2]]);
    }
}

type Window = *mut c_void;

/// GLFW with Frogspawn's own part in front (`crates/frogspawn-glfw`), where the
/// launcher says it is.
fn library() -> usize {
    static OPENED: OnceLock<usize> = OnceLock::new();
    *OPENED.get_or_init(|| {
        let path = std::env::var_os("FROGSPAWN_GLFW").unwrap_or_default();
        let path = std::ffi::CString::new(path.into_vec()).unwrap_or_default();
        unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) as usize }
    })
}

/// Where GLFW's function `name` is. There's always one: `nInit` fails
/// without GLFW, before anything else is called.
fn find(name: &CStr) -> *mut c_void {
    let found = unsafe { libc::dlsym(library() as *mut c_void, name.as_ptr()) };
    assert!(!found.is_null(), "GLFW has no {name:?}");
    found
}

macro_rules! glfw {
    ($name:literal, fn($($kind:ty),*) $(-> $back:ty)?) => {{
        static AT: OnceLock<usize> = OnceLock::new();
        let at = *AT.get_or_init(|| find($name) as usize);
        std::mem::transmute::<usize, unsafe extern "C" fn($($kind),*) $(-> $back)?>(at)
    }};
}

const VISIBLE: c_int = 0x20004;
const DEPTH_BITS: c_int = 0x21005;
const STENCIL_BITS: c_int = 0x21006;
const CURSOR: c_int = 0x33001;
/// Tells of Num Lock too, with the keys that are held.
const LOCKS_TOO: c_int = 0x33004;
const CURSOR_NORMAL: c_int = 0x34001;
const CURSOR_HELD: c_int = 0x34003;

extern "C" fn failed(code: c_int, why: *const c_char) {
    // There's nothing to paste.
    if code == 0x10009 {
        return;
    }
    let why = unsafe { CStr::from_ptr(why) }.to_string_lossy();
    eprintln!("GLFW {code}: {why}");
}
extern "C" fn sized(_: Window, width: c_int, height: c_int) {
    happened(1, [width.into(), height.into(), 0]);
}
extern "C" fn focused(_: Window, focused: c_int) {
    happened(2, [focused.into(), 0, 0]);
}
extern "C" fn closed(_: Window) {
    happened(3, [0; 3]);
}
extern "C" fn key(_: Window, _: c_int, number: c_int, action: c_int, held: c_int) {
    // Which key each was as it was pressed, in case the layout changes.
    static PRESSED: Mutex<BTreeMap<c_int, c_int>> = Mutex::new(BTreeMap::new());
    let mut pressed = PRESSED.lock().unwrap_or_else(|broken| broken.into_inner());
    let is = match action {
        0 => pressed.remove(&number),
        _ => pressed.get(&number).copied(),
    };
    let is = is.unwrap_or_else(|| {
        // GLFW complains of those that type nothing, Shift among them.
        let name = match types(number) {
            true => unsafe {
                glfw!(c"glfwGetKeyName", fn(c_int, c_int) -> *const c_char)(-1, number)
            },
            false => std::ptr::null(),
        };
        let name = match name.is_null() {
            true => c"",
            false => unsafe { CStr::from_ptr(name) },
        };
        let is = on_pad(by_layout(number, &name.to_string_lossy()), held);
        if action != 0 {
            pressed.insert(number, is);
        }
        is
    });
    happened(4, [is.into(), action.into(), held.into()]);
}

/// Whether a key is among those that change places from one layout to another.
fn types(number: c_int) -> bool {
    ROWS.iter()
        .any(|(first, row)| (*first..first + row.len() as c_int).contains(&number))
}

/// The keys of an American keyboard, from the number of the first in each row.
const ROWS: [(c_int, &str); 4] = [
    (12, "-="),
    (16, "qwertyuiop[]"),
    (30, "asdfghjkl;'`"),
    (43, "\\zxcvbnm,./"),
];

/// The key LWJGL 2 took `number` for, which types `name`: it went by the
/// layout, so that A is where the A is. Others, the digits among them, are
/// where they'd be on an American keyboard.
fn by_layout(number: c_int, name: &str) -> c_int {
    // Those beside the letters type some of the same.
    if !types(number) {
        return number;
    }
    let place = |(first, row): (c_int, &str)| Some(first + row.find(name)? as c_int);
    match name.len() {
        1 => ROWS.into_iter().find_map(place).unwrap_or(number),
        _ => number,
    }
}

/// The number pad's keys are Home, the arrows and the like while Num Lock is
/// off, or Shift is held while it's on.
fn on_pad(number: c_int, held: c_int) -> c_int {
    const SHIFT: c_int = 1;
    const NUM_LOCK: c_int = 0x20;
    if (held & NUM_LOCK != 0) != (held & SHIFT != 0) {
        return number;
    }
    match number {
        71..=73 => number + 31,
        75 => 105,
        77 => 106,
        79..=83 => number + 28,
        _ => number,
    }
}
extern "C" fn letter(_: Window, letter: c_uint) {
    happened(5, [letter.into(), 0, 0]);
}
extern "C" fn moved(_: Window, x: f64, y: f64) {
    happened(6, [x.to_bits() as i64, y.to_bits() as i64, 0]);
}
extern "C" fn button(_: Window, button: c_int, action: c_int, _: c_int) {
    happened(7, [button.into(), action.into(), 0]);
}
extern "C" fn scrolled(_: Window, x: f64, y: f64) {
    happened(8, [x.to_bits() as i64, y.to_bits() as i64, 0]);
}
extern "C" fn entered(_: Window, inside: c_int) {
    happened(9, [inside.into(), 0, 0]);
}

/// A window that shares what's drawn with `other`, seen or not.
unsafe fn open(width: i32, height: i32, title: &CStr, other: Window, seen: bool) -> Window {
    type Open = unsafe extern "C" fn(c_int, c_int, *const c_char, *mut c_void, Window) -> Window;
    unsafe {
        let hint = glfw!(c"glfwWindowHint", fn(c_int, c_int));
        hint(VISIBLE, seen.into());
        hint(DEPTH_BITS, 24);
        hint(STENCIL_BITS, 8);
        let open: Open = std::mem::transmute(find(c"glfwCreateWindow"));
        open(width, height, title.as_ptr(), std::ptr::null_mut(), other)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nInit(env: Env, _: Object) {
    unsafe {
        if library() == 0 {
            return java::fail(env, c"There’s no GLFW");
        }
        glfw!(
            c"glfwSetErrorCallback",
            fn(extern "C" fn(c_int, *const c_char)) -> usize
        )(failed);
        if glfw!(c"glfwInit", fn() -> c_int)() == 0 {
            java::fail(env, c"There’s no display");
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nWindow(
    env: Env,
    _: Object,
    width: i32,
    height: i32,
    title: Object,
) -> i64 {
    macro_rules! listen {
        ($($name:literal $to:ident($($kind:ty),*);)*) => {
            |window: Window| { $(
                glfw!($name, fn(Window, extern "C" fn(Window, $($kind),*)) -> usize)(window, $to);
            )* }
        };
    }
    unsafe {
        let window = java::read(env, title, |title| {
            open(width, height, title, std::ptr::null_mut(), true)
        });
        if window.is_null() {
            return 0;
        }
        let listen = listen! {
            c"glfwSetFramebufferSizeCallback" sized(c_int, c_int);
            c"glfwSetWindowFocusCallback" focused(c_int);
            c"glfwSetWindowCloseCallback" closed();
            c"glfwSetKeyCallback" key(c_int, c_int, c_int, c_int);
            c"glfwSetCharCallback" letter(c_uint);
            c"glfwSetCursorPosCallback" moved(f64, f64);
            c"glfwSetMouseButtonCallback" button(c_int, c_int, c_int);
            c"glfwSetScrollCallback" scrolled(f64, f64);
            c"glfwSetCursorEnterCallback" entered(c_int);
        };
        listen(window);
        glfw!(c"glfwSetInputMode", fn(Window, c_int, c_int))(window, LOCKS_TOO, 1);
        // The size it was really given.
        glfw!(c"glfwPollEvents", fn())();
        window as i64
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nShared(
    _: Env,
    _: Object,
    other: i64,
) -> i64 {
    unsafe { open(16, 16, c"", other as Window, false) as i64 }
}

macro_rules! passed_on {
    ($($java:ident $name:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $java(_: Env, _: Object, window: i64) {
            unsafe { glfw!($name, fn(Window))(window as Window) }
        }
    )* };
}
passed_on! {
    Java_org_lwjgl_opengl_LinuxDisplay_nDestroy c"glfwDestroyWindow";
    Java_org_lwjgl_opengl_LinuxDisplay_nSwap c"glfwSwapBuffers";
    Java_org_lwjgl_opengl_LinuxDisplay_nCurrent c"glfwMakeContextCurrent";
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nIsCurrent(
    _: Env,
    _: Object,
    window: i64,
) -> u8 {
    let current = unsafe { glfw!(c"glfwGetCurrentContext", fn() -> Window)() };
    (current as i64 == window).into()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nInterval(
    _: Env,
    _: Object,
    pictures: i32,
) {
    unsafe { glfw!(c"glfwSwapInterval", fn(c_int))(pictures) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nTitle(
    env: Env,
    _: Object,
    window: i64,
    title: Object,
) {
    unsafe {
        java::read(env, title, |title| {
            glfw!(c"glfwSetWindowTitle", fn(Window, *const c_char))(
                window as Window,
                title.as_ptr(),
            )
        })
    }
}

/// Holds the pointer, to look around, or lets it go.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nGrab(
    _: Env,
    _: Object,
    window: i64,
    held: u8,
) {
    let how = match held {
        0 => CURSOR_NORMAL,
        _ => CURSOR_HELD,
    };
    unsafe {
        glfw!(c"glfwSetInputMode", fn(Window, c_int, c_int))(window as Window, CURSOR, how);
    }
}

/// The width, above the height.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nSize(
    _: Env,
    _: Object,
    window: i64,
) -> i64 {
    let (mut width, mut height) = (0, 0);
    unsafe {
        glfw!(
            c"glfwGetFramebufferSize",
            fn(Window, *mut c_int, *mut c_int)
        )(window as Window, &mut width, &mut height);
    }
    i64::from(width) << 32 | i64::from(height)
}

/// Draws the game's picture, which it put at the bottom left, as large as
/// there's room for: the first versions never hear that there's more. Returns
/// its size, the width above the height, or 0.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nFit(
    _: Env,
    _: Object,
    window: i64,
) -> i64 {
    macro_rules! gl {
        ($name:literal, fn($($kind:ty),*)) => {{
            static AT: OnceLock<usize> = OnceLock::new();
            let at = *AT.get_or_init(|| {
                glfw!(c"glfwGetProcAddress", fn(*const c_char) -> *mut c_void)($name.as_ptr())
                    as usize
            });
            std::mem::transmute::<usize, unsafe extern "C" fn($($kind),*)>(at)
        }};
    }
    const TEXTURE: u32 = 0x0DE1;
    const RGB: u32 = 0x1907;
    const EVERYTHING: u32 = 0x000F_FFFF;
    const MODELVIEW: u32 = 0x1700;
    const PROJECTION: u32 = 0x1701;
    const TEXTURED: u32 = 0x1702;
    let (mut wide, mut high) = (0, 0);
    unsafe {
        glfw!(
            c"glfwGetFramebufferSize",
            fn(Window, *mut c_int, *mut c_int)
        )(window as Window, &mut wide, &mut high);
        let mut drawn = [0; 4];
        gl!(c"glGetIntegerv", fn(u32, *mut i32))(0x0BA2, drawn.as_mut_ptr());
        let [left, bottom, width, height] = drawn;
        if (left, bottom) != (0, 0) || width <= 0 || height <= 0 {
            return 0;
        }
        let size = i64::from(width) << 32 | i64::from(height);
        if (wide, high) == (width, height) {
            return size;
        }
        let scale = (f64::from(wide) / f64::from(width)).min(f64::from(high) / f64::from(height));
        let part = |full: i32, of: i32| {
            let shown = (f64::from(of) * scale).round() as i32;
            ((full - shown) / 2, shown)
        };
        let ((left, across), (bottom, up)) = (part(wide, width), part(high, height));

        gl!(c"glPushAttrib", fn(u32))(EVERYTHING);
        let mode = gl!(c"glMatrixMode", fn(u32));
        for one in [TEXTURED, PROJECTION, MODELVIEW] {
            mode(one);
            gl!(c"glPushMatrix", fn())();
            gl!(c"glLoadIdentity", fn())();
        }
        // Depth, seeing through, fog, light, the sides that are left out,
        // and edges.
        for off in [0x0B71, 0x0BE2, 0x0BC0, 0x0B60, 0x0B50, 0x0B44, 0x0C11] {
            gl!(c"glDisable", fn(u32))(off);
        }
        let mut copy = 0;
        gl!(c"glGenTextures", fn(i32, *mut u32))(1, &mut copy);
        gl!(c"glBindTexture", fn(u32, u32))(TEXTURE, copy);
        // Smooth, and not from the other side at its edges.
        for (what, how) in [
            (0x2800, 0x2601),
            (0x2801, 0x2601),
            (0x2802, 0x812F),
            (0x2803, 0x812F),
        ] {
            gl!(c"glTexParameteri", fn(u32, u32, i32))(TEXTURE, what, how);
        }
        gl!(
            c"glCopyTexImage2D",
            fn(u32, i32, u32, i32, i32, i32, i32, i32)
        )(TEXTURE, 0, RGB, 0, 0, width, height, 0);
        gl!(c"glViewport", fn(i32, i32, i32, i32))(0, 0, wide, high);
        gl!(c"glColorMask", fn(u8, u8, u8, u8))(1, 1, 1, 1);
        gl!(c"glClearColor", fn(f32, f32, f32, f32))(0., 0., 0., 1.);
        gl!(c"glClear", fn(u32))(0x4000);
        gl!(c"glViewport", fn(i32, i32, i32, i32))(left, bottom, across, up);
        gl!(c"glEnable", fn(u32))(TEXTURE);
        gl!(c"glColor4f", fn(f32, f32, f32, f32))(1., 1., 1., 1.);
        gl!(c"glPolygonMode", fn(u32, u32))(0x0408, 0x1B02);
        // The picture's colours, and nothing of what was drawn last.
        gl!(c"glTexEnvi", fn(u32, u32, i32))(0x2300, 0x2200, 0x1E01);
        gl!(c"glBegin", fn(u32))(7);
        for (x, y) in [(0., 0.), (1., 0.), (1., 1.), (0., 1.)] {
            gl!(c"glTexCoord2f", fn(f32, f32))(x, y);
            gl!(c"glVertex2f", fn(f32, f32))(x * 2. - 1., y * 2. - 1.);
        }
        gl!(c"glEnd", fn())();
        gl!(c"glDeleteTextures", fn(i32, *const u32))(1, &copy);
        for one in [MODELVIEW, PROJECTION, TEXTURED] {
            mode(one);
            gl!(c"glPopMatrix", fn())();
        }
        gl!(c"glPopAttrib", fn())();
        size
    }
}

/// What's on the clipboard, or nothing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nPasted(
    env: Env,
    _: Object,
) -> Object {
    unsafe {
        let read = glfw!(c"glfwGetClipboardString", fn(Window) -> *const c_char);
        java::text(env, read(std::ptr::null_mut()) as isize)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nCopied(
    env: Env,
    _: Object,
    text: Object,
) {
    unsafe {
        java::read(env, text, |text| {
            glfw!(c"glfwSetClipboardString", fn(Window, *const c_char))(
                std::ptr::null_mut(),
                text.as_ptr(),
            )
        });
    }
}

/// Fills `into` with what happened since the last time, four numbers each.
/// Returns how many.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_LinuxDisplay_nPoll(
    env: Env,
    _: Object,
    into: Object,
) -> i32 {
    unsafe {
        glfw!(c"glfwPollEvents", fn())();
        let room = java::length(env, into) / 4;
        let mut events = EVENTS.lock().unwrap_or_else(|broken| broken.into_inner());
        let count = events.len().min(room);
        let told: Vec<i64> = events.drain(..count).flatten().collect();
        java::fill(env, into, &told);
        count as i32
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_GLContext_ngetFunctionAddress(
    _: Env,
    _: Object,
    name: isize,
) -> i64 {
    unsafe {
        glfw!(c"glfwGetProcAddress", fn(*const c_char) -> *mut c_void)(name as *const c_char) as i64
    }
}

/// What LWJGL asks of its native half before anything else.
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_lwjgl_DefaultSysImplementation_getJNIVersion(
    _: Env,
    _: Object,
) -> i32 {
    19
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_lwjgl_DefaultSysImplementation_getPointerSize(
    _: Env,
    _: Object,
) -> i32 {
    size_of::<usize>() as i32
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_lwjgl_DefaultSysImplementation_setDebug(_: Env, _: Object, _: u8) {}
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_lwjgl_opengl_GLContext_nLoadOpenGLLibrary(_: Env, _: Object) {}
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_lwjgl_opengl_GLContext_nUnloadOpenGLLibrary(_: Env, _: Object) {}
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_lwjgl_opengl_GLContext_resetNativeStubs(
    _: Env,
    _: Object,
    _: Object,
) {
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_BufferUtils_zeroBuffer0(
    env: Env,
    _: Object,
    buffer: Object,
    from: i64,
    size: i64,
) {
    unsafe {
        let at = java::address(env, buffer) as *mut u8;
        at.add(from as usize).write_bytes(0, size as usize);
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_BufferUtils_getBufferAddress(
    env: Env,
    _: Object,
    buffer: Object,
) -> i64 {
    unsafe { java::address(env, buffer) as i64 }
}

#[cfg(test)]
mod tests {
    use super::{by_layout, on_pad, types};

    #[test]
    fn the_number_pad_goes_by_num_lock() {
        let pad = [71, 72, 73, 75, 77, 79, 80, 81, 82, 83];
        // Home, up, page up, left, right, end, down, page down, insert, delete.
        let others = [102, 103, 104, 105, 106, 107, 108, 109, 110, 111];
        for (key, other) in pad.into_iter().zip(others) {
            assert_eq!(
                [0, 1, 0x20, 0x21].map(|held| on_pad(key, held)),
                [other, key, key, other]
            );
        }
        assert_eq!([74, 76, 78, 30].map(|key| on_pad(key, 0)), [74, 76, 78, 30]);
    }

    #[test]
    fn letters_go_by_the_layout() {
        // French: Q and A, W and Z, M and the comma change places.
        assert_eq!(by_layout(16, "a"), 30);
        assert_eq!(by_layout(30, "q"), 16);
        assert_eq!(by_layout(17, "z"), 44);
        assert_eq!(by_layout(39, "m"), 50);
        assert_eq!(by_layout(50, ","), 51);
        // German.
        assert_eq!(by_layout(21, "z"), 44);
        // Every key of an American one is itself.
        let rows = [
            (12, "-="),
            (16, "qwertyuiop[]"),
            (30, "asdfghjkl;'`"),
            (43, "\\zxcvbnm,./"),
        ];
        for (first, row) in rows {
            for (at, name) in (first..).zip(row.chars()) {
                assert_eq!(by_layout(at, &name.to_string()), at);
            }
        }
        // Accents, other alphabets, digits, and those beside the letters.
        assert_eq!(by_layout(40, "é"), 40);
        assert_eq!(by_layout(30, "ф"), 30);
        assert_eq!(by_layout(3, "é"), 3);
        assert_eq!(by_layout(83, "."), 83);
        assert_eq!(by_layout(57, ""), 57);
        assert_eq!(by_layout(28, ""), 28);
        // Backspace, Tab, Enter, Ctrl and Shift type nothing.
        assert_eq!([14, 15, 28, 29, 42, 54].map(types), [false; 6]);
    }
}
