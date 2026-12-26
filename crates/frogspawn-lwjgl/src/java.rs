//! The few of Java's own functions that are used here. Their places in its
//! table are fixed: the "JNI Functions" chapter of its specification.

use std::borrow::Cow;
use std::ffi::{CStr, CString, c_char, c_void};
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
            let text = for_java(CStr::from_ptr(text as *const c_char));
            function!(env, 167, fn(*const c_char) -> Object)(env, text.as_ptr())
        },
    }
}

/// `text` as Java takes it: what's outside Unicode's first plane, such as
/// emoji, as the two halves UTF-16 has.
fn for_java(text: &CStr) -> Cow<'_, CStr> {
    let Some(letters) = text
        .to_str()
        .ok()
        .filter(|text| text.bytes().any(|byte| byte >= 0xF0))
    else {
        return Cow::Borrowed(text);
    };
    let mut written = Vec::new();
    for letter in letters.chars() {
        match letter.len_utf16() {
            1 => written.extend(letter.encode_utf8(&mut [0; 4]).bytes()),
            _ => {
                for half in letter.encode_utf16(&mut [0; 2]) {
                    let low = |shift: u16| 0x80 | (*half >> shift & 0x3F) as u8;
                    written.extend([0xE0 | (*half >> 12) as u8, low(6), low(0)]);
                }
            }
        }
    }
    CString::new(written).map_or(Cow::Borrowed(text), Cow::Owned)
}

/// The other way round.
fn from_java(text: &CStr) -> Cow<'_, CStr> {
    let bytes = text.to_bytes();
    let half = |at: usize| match bytes.get(at..at + 3) {
        Some(&[0xED, high @ 0xA0..=0xBF, low]) => {
            Some(0xD000 | u16::from(high & 0x3F) << 6 | u16::from(low & 0x3F))
        }
        _ => None,
    };
    if !(0..bytes.len()).any(|at| half(at).is_some()) {
        return Cow::Borrowed(text);
    }
    let (mut written, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let Some(first) = half(at) else {
            written.push(bytes[at]);
            at += 1;
            continue;
        };
        let halves = [first, half(at + 3).unwrap_or(0)];
        let both = char::decode_utf16(halves).next().and_then(Result::ok);
        let letter = both.unwrap_or(char::REPLACEMENT_CHARACTER);
        written.extend(letter.encode_utf8(&mut [0; 4]).bytes());
        at += if both.is_some() { 6 } else { 3 };
    }
    CString::new(written).map_or(Cow::Borrowed(text), Cow::Owned)
}

/// Lends Java's `text` to `with`.
pub unsafe fn read<T>(env: Env, text: Object, with: impl FnOnce(&CStr) -> T) -> T {
    if text.is_null() {
        return with(c"");
    }
    unsafe {
        let chars =
            function!(env, 169, fn(Object, *mut u8) -> *const c_char)(env, text, null_mut());
        let result = match chars.is_null() {
            true => with(c""),
            false => with(&from_java(CStr::from_ptr(chars))),
        };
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
        function!(env, 212, fn(Object, i32, i32, *const i64))(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emoji_go_to_java_and_back() {
        let frog = c"a \u{1F438} \u{e9}";
        let java = for_java(frog);
        assert_eq!(java.to_bytes(), b"a \xED\xA0\xBD\xED\xB0\xB8 \xC3\xA9");
        assert_eq!(&*from_java(&java), frog);
        assert!(matches!(for_java(c"caf\u{e9}"), Cow::Borrowed(_)));
        // Half of one.
        assert_eq!(&*from_java(c"\xED\xA0\xBDb"), c"\u{FFFD}b");
    }
}
