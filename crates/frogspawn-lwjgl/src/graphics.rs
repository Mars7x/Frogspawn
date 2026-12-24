//! OpenGL. Nearly all of it is passed on as it is (`opengl.txt`); what's
//! here takes several texts, which OpenGL wants as a list.

use crate::java::{self, Env, Object};
use std::ffi::{CStr, c_char};

include!(concat!(env!("OUT_DIR"), "/opengl.rs"));

type Texts = *const *const c_char;

/// `count` texts one after the other, each with a zero at its end.
unsafe fn texts(count: i32, mut from: isize) -> Vec<*const c_char> {
    (0..count)
        .map(|_| {
            let text = from as *const c_char;
            from += unsafe { CStr::from_ptr(text) }.to_bytes_with_nul().len() as isize;
            text
        })
        .collect()
}

macro_rules! call {
    ($at:expr, fn($($kind:ty),*) $(-> $back:ty)?) => {
        std::mem::transmute::<isize, unsafe extern "C" fn($($kind),*) $(-> $back)?>($at)
    };
}

macro_rules! shader_source {
    ($one:ident, $many:ident) => {
        /// The one text `text`.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $one(
            _: Env,
            _: Object,
            shader: i32,
            count: i32,
            text: isize,
            length: i32,
            at: isize,
        ) {
            let text = text as *const c_char;
            unsafe { call!(at, fn(i32, i32, Texts, *const i32))(shader, count, &text, &length) }
        }

        /// `count` texts one after the other, as long as `lengths` says.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $many(
            _: Env,
            _: Object,
            shader: i32,
            count: i32,
            mut from: isize,
            lengths: *const i32,
            at: isize,
        ) {
            unsafe {
                let texts: Vec<_> = (0..count as usize)
                    .map(|text| {
                        let this = from as *const c_char;
                        from += *lengths.add(text) as isize;
                        this
                    })
                    .collect();
                call!(at, fn(i32, i32, Texts, *const i32))(shader, count, texts.as_ptr(), lengths)
            }
        }
    };
}
shader_source!(
    Java_org_lwjgl_opengl_GL20_nglShaderSource,
    Java_org_lwjgl_opengl_GL20_nglShaderSource3
);
shader_source!(
    Java_org_lwjgl_opengl_ARBShaderObjects_nglShaderSourceARB,
    Java_org_lwjgl_opengl_ARBShaderObjects_nglShaderSourceARB3
);

macro_rules! feedback_varyings {
    ($name:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            _: Env,
            _: Object,
            program: i32,
            count: i32,
            names: isize,
            mode: i32,
            at: isize,
        ) {
            unsafe {
                let names = texts(count, names);
                call!(at, fn(i32, i32, Texts, i32))(program, count, names.as_ptr(), mode)
            }
        }
    };
}
feedback_varyings!(Java_org_lwjgl_opengl_GL30_nglTransformFeedbackVaryings);
feedback_varyings!(Java_org_lwjgl_opengl_EXTTransformFeedback_nglTransformFeedbackVaryingsEXT);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn Java_org_lwjgl_opengl_GL31_nglGetUniformIndices(
    _: Env,
    _: Object,
    program: i32,
    count: i32,
    names: isize,
    into: *mut i32,
    at: isize,
) {
    unsafe {
        let names = texts(count, names);
        call!(at, fn(i32, i32, Texts, *mut i32))(program, count, names.as_ptr(), into)
    }
}

macro_rules! shader_program {
    ($name:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            _: Env,
            _: Object,
            kind: i32,
            count: i32,
            sources: isize,
            at: isize,
        ) -> i32 {
            unsafe {
                let sources = texts(count, sources);
                call!(at, fn(i32, i32, Texts) -> i32)(kind, count, sources.as_ptr())
            }
        }
    };
}
shader_program!(Java_org_lwjgl_opengl_GL41_nglCreateShaderProgramv);
shader_program!(Java_org_lwjgl_opengl_GL41_nglCreateShaderProgramv2);
