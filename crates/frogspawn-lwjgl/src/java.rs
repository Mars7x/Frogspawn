//! The few of Java's own functions that are used here. Their places in its
//! table are fixed: the "JNI Functions" chapter of its specification.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::null_mut;

/// Something of Java's.
pub type Object = *mut c_void;
/// The thread Java is calling from.
pub type Env = *const *const [*const c_void; 233];

macro_rules! function {
    ($env:expr, $place:literal, fn($($kind:ty),*) $(-> $back:ty)?) => {
        std::mem::transmute::<*const c_void, unsafe extern "system" fn(Env, $($kind),*) $(-> $back)?>(
            (**$env)[$place],
        )
    };
}

/// `text` as Java's.
pub unsafe fn text(env: Env, text: isize) -> Object {
    match text {
        0 => null_mut(),
        text => unsafe {
            function!(env, 167, fn(*const c_char) -> Object)(env, text as *const c_char)
        },
    }
}

/// Lends Java's `text` to `with`.
pub unsafe fn read<T>(env: Env, text: Object, with: impl FnOnce(&CStr) -> T) -> T {
    unsafe {
        let chars =
            function!(env, 169, fn(Object, *mut u8) -> *const c_char)(env, text, null_mut());
        let result = with(match chars.is_null() {
            true => c"",
            false => CStr::from_ptr(chars),
        });
        if !chars.is_null() {
            function!(env, 170, fn(Object, *const c_char))(env, text, chars);
        }
        result
    }
}

/// The memory at `at` as one of Java's buffers: `before` where that's the
/// same, so that a new one isn't made each time.
pub unsafe fn buffer(env: Env, at: isize, size: isize, before: Object) -> Object {
    unsafe {
        if at == 0 {
            return null_mut();
        }
        if !before.is_null()
            && address(env, before) == at
            && function!(env, 231, fn(Object) -> i64)(env, before) == size as i64
        {
            return before;
        }
        function!(env, 229, fn(isize, i64) -> Object)(env, at, size as i64)
    }
}

/// Where the memory of a buffer of Java's is.
pub unsafe fn address(env: Env, buffer: Object) -> isize {
    unsafe { function!(env, 230, fn(Object) -> isize)(env, buffer) }
}

/// Fills Java's `array` of numbers from its start.
pub unsafe fn fill(env: Env, array: Object, from: &[i64]) {
    unsafe {
        function!(env, 214, fn(Object, i32, i32, *const i64))(
            env,
            array,
            0,
            from.len() as i32,
            from.as_ptr(),
        );
    }
}

pub unsafe fn length(env: Env, array: Object) -> usize {
    unsafe { function!(env, 171, fn(Object) -> i32)(env, array) as usize }
}

/// Fails with `why`, once Java has the word again.
pub unsafe fn fail(env: Env, why: &CStr) {
    unsafe {
        let class = function!(env, 6, fn(*const c_char) -> Object)(
            env,
            c"org/lwjgl/LWJGLException".as_ptr(),
        );
        if !class.is_null() {
            function!(env, 14, fn(Object, *const c_char) -> i32)(env, class, why.as_ptr());
        }
    }
}
