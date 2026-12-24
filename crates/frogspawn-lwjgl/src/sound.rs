//! OpenAL, for sound. Most of it is passed on as it is (`openal.txt`).

use crate::java::{self, Env, Object};
use std::ffi::{CStr, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicIsize, Ordering};

include!(concat!(env!("OUT_DIR"), "/openal.rs"));

/// The library itself. It stays till the game ends: a stream may still be
/// playing when Java says it's done.
fn library() -> *mut c_void {
    static OPENED: OnceLock<usize> = OnceLock::new();
    let open = || unsafe { libc::dlopen(c"libopenal.so.1".as_ptr(), libc::RTLD_NOW) } as usize;
    *OPENED.get_or_init(open) as *mut c_void
}

/// Does nothing, where OpenAL doesn't have a function. Its arguments and
/// what it gives back fit any of them.
extern "C" fn nothing() -> isize {
    0
}

/// Where the function `name` is, kept in `at`.
fn find(at: &AtomicIsize, name: &CStr) -> isize {
    match at.load(Ordering::Relaxed) {
        0 => {
            let found = match library() {
                library if library.is_null() => 0,
                library => unsafe { libc::dlsym(library, name.as_ptr()) as isize },
            };
            let found = match found {
                0 => nothing as extern "C" fn() -> isize as usize as isize,
                found => found,
            };
            at.store(found, Ordering::Relaxed);
            found
        }
        found => found,
    }
}

macro_rules! call {
    ($name:literal, fn($($kind:ty),*) $(-> $back:ty)?) => {{
        static AT: AtomicIsize = AtomicIsize::new(0);
        std::mem::transmute::<isize, unsafe extern "C" fn($($kind),*) $(-> $back)?>(find(&AT, $name))
    }};
}

/// LWJGL tries the places it knows, one by one; there's one here.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_openal_AL_nCreate(env: Env, _: Object, _: Object) {
    if library().is_null() {
        unsafe { java::fail(env, c"There’s no OpenAL") }
    }
}
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_openal_AL_nCreateDefault(env: Env, class: Object) {
    unsafe { Java_org_lwjgl_openal_AL_nCreate(env, class, std::ptr::null_mut()) }
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_lwjgl_openal_AL_nDestroy(_: Env, _: Object) {}
#[unsafe(no_mangle)]
pub extern "system" fn Java_org_lwjgl_openal_AL_resetNativeStubs(_: Env, _: Object, _: Object) {}

/// Java is told here if a class can't be used. All can.
macro_rules! there {
    ($($name:ident)*) => {
        $(#[unsafe(no_mangle)] pub extern "system" fn $name(_: Env, _: Object) {})*
    };
}
there! {
    Java_org_lwjgl_openal_AL10_initNativeStubs
    Java_org_lwjgl_openal_AL11_initNativeStubs
    Java_org_lwjgl_openal_ALC10_initNativeStubs
    Java_org_lwjgl_openal_ALC11_initNativeStubs
    Java_org_lwjgl_openal_EFX10_initNativeStubs
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_openal_ALC10_nalcGetString(
    env: Env,
    _: Object,
    device: isize,
    what: i32,
) -> Object {
    unsafe {
        let text = call!(c"alcGetString", fn(isize, i32) -> isize)(device, what);
        let length = match text {
            0 => 0,
            text => libc::strlen(text as *const _),
        };
        java::buffer(env, text, length as isize, std::ptr::null_mut())
    }
}

/// OpenAL answers in one byte, and Java reads four.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_openal_ALC10_nalcMakeContextCurrent(
    _: Env,
    _: Object,
    context: isize,
) -> i32 {
    unsafe { call!(c"alcMakeContextCurrent", fn(isize) -> u8)(context).into() }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_openal_AL10_nalIsExtensionPresent(
    env: Env,
    _: Object,
    name: Object,
) -> u8 {
    unsafe {
        java::read(env, name, |name| {
            call!(c"alIsExtensionPresent", fn(*const i8) -> u8)(name.as_ptr().cast())
        })
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_openal_AL10_nalGetEnumValue(
    env: Env,
    _: Object,
    name: Object,
) -> i32 {
    unsafe {
        java::read(env, name, |name| {
            call!(c"alGetEnumValue", fn(*const i8) -> i32)(name.as_ptr().cast())
        })
    }
}

/// Functions that make or free several, called for one.
macro_rules! one {
    ($($make:ident $made:literal, $free:ident $freed:literal;)*) => {
        $(
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $make(_: Env, _: Object, count: i32) -> i32 {
                let mut one = 0;
                unsafe { call!($made, fn(i32, *mut i32))(count.min(1), &mut one) };
                one
            }
            #[unsafe(no_mangle)]
            pub unsafe extern "system" fn $free(_: Env, _: Object, count: i32, one: i32) {
                unsafe { call!($freed, fn(i32, *const i32))(count.min(1), &one) }
            }
        )*
    };
}
one! {
    Java_org_lwjgl_openal_AL10_nalGenSources2 c"alGenSources",
    Java_org_lwjgl_openal_AL10_nalDeleteSources2 c"alDeleteSources";
    Java_org_lwjgl_openal_AL10_nalGenBuffers2 c"alGenBuffers",
    Java_org_lwjgl_openal_AL10_nalDeleteBuffers2 c"alDeleteBuffers";
    Java_org_lwjgl_openal_EFX10_nalGenAuxiliaryEffectSlots2 c"alGenAuxiliaryEffectSlots",
    Java_org_lwjgl_openal_EFX10_nalDeleteAuxiliaryEffectSlots2 c"alDeleteAuxiliaryEffectSlots";
    Java_org_lwjgl_openal_EFX10_nalGenEffects2 c"alGenEffects",
    Java_org_lwjgl_openal_EFX10_nalDeleteEffects2 c"alDeleteEffects";
    Java_org_lwjgl_openal_EFX10_nalGenFilters2 c"alGenFilters",
    Java_org_lwjgl_openal_EFX10_nalDeleteFilters2 c"alDeleteFilters";
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_openal_AL10_nalSourceQueueBuffers2(
    _: Env,
    _: Object,
    source: i32,
    count: i32,
    one: i32,
) {
    unsafe { call!(c"alSourceQueueBuffers", fn(i32, i32, *const i32))(source, count.min(1), &one) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_openal_AL10_nalSourceUnqueueBuffers2(
    _: Env,
    _: Object,
    source: i32,
    count: i32,
) -> i32 {
    let mut one = 0;
    let count = count.min(1);
    unsafe { call!(c"alSourceUnqueueBuffers", fn(i32, i32, *mut i32))(source, count, &mut one) };
    one
}
