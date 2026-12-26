//! What the kernel's `videodev2.h` has of cameras, as far as it's used here.

use libc::{c_ulong, timeval};

macro_rules! numbers {
    ($($name:ident = $letter:literal $way:literal $number:literal $of:ty;)*) => {
        $(pub const $name: u32 =
            $way << 30 | (size_of::<$of>() as u32) << 16 | ($letter as u32) << 8 | $number;)*
    };
}

// Which way it goes: 1 is to the camera, 2 from it, and 3 both.
numbers! {
    QUERYCAP = 'V' 2 0 Capability;
    ENUM_FMT = 'V' 3 2 FormatDescription;
    G_FMT = 'V' 3 4 Format;
    S_FMT = 'V' 3 5 Format;
    REQBUFS = 'V' 3 8 RequestBuffers;
    QUERYBUF = 'V' 3 9 Buffer;
    QBUF = 'V' 3 15 Buffer;
    DQBUF = 'V' 3 17 Buffer;
    STREAMON = 'V' 1 18 i32;
    STREAMOFF = 'V' 1 19 i32;
    G_PARM = 'V' 3 21 StreamParameters;
    S_PARM = 'V' 3 22 StreamParameters;
    ENUMINPUT = 'V' 3 26 Input;
    G_CTRL = 'V' 3 27 [u32; 2];
    S_CTRL = 'V' 3 28 [u32; 2];
    QUERYCTRL = 'V' 3 36 [u32; 17];
    G_INPUT = 'V' 2 38 i32;
    S_INPUT = 'V' 3 39 i32;
    TRY_FMT = 'V' 3 64 Format;
    ENUM_FRAMESIZES = 'V' 3 74 FrameSize;
    ENUM_FRAMEINTERVALS = 'V' 3 75 FrameInterval;
}

pub const CAPTURE: u32 = 1;
pub const SHARED: u32 = 1;
pub const DISCRETE: u32 = 1;
pub const NO_FIELDS: u32 = 1;
pub const INPUT_IS_CAMERA: u32 = 2;
pub const SRGB: u32 = 8;
pub const YUYV: u32 = u32::from_le_bytes(*b"YUYV");

pub const CAN_CAPTURE: u32 = 1;
pub const CAN_STREAM: u32 = 0x0400_0000;
pub const CAN_SAY_FOR_DEVICE: u32 = 0x8000_0000;
pub const CAN_SET_RATE: u32 = 0x1000;
pub const CAN_SHARE: u32 = 1;

pub const MAPPED: u32 = 1;
pub const QUEUED: u32 = 2;
pub const DONE: u32 = 4;
pub const MONOTONIC: u32 = 0x2000;

/// A name, with zeros after it.
pub fn text<const ROOM: usize>(name: &str) -> [u8; ROOM] {
    std::array::from_fn(|at| name.as_bytes().get(at).copied().unwrap_or(0))
}

/// What can be read from whatever a program gives: only numbers.
///
/// # Safety
/// Any bytes have to be fine for it.
pub unsafe trait Plain: Copy {
    fn empty() -> Self {
        // SAFETY: any bytes are fine.
        unsafe { std::mem::zeroed() }
    }
}

macro_rules! plain {
    ($($(#[$about:meta])* $name:ident $size:literal { $($field:ident: $of:ty,)* })*) => {
        $(
            $(#[$about])*
            #[derive(Clone, Copy)]
            #[repr(C)]
            pub struct $name {
                $(pub $field: $of,)*
            }
            // SAFETY: all of it is numbers.
            unsafe impl Plain for $name {}
            const _: () = assert!(size_of::<$name>() == $size);
        )*
    };
}

// SAFETY: a number.
unsafe impl Plain for i32 {}

plain! {
    Capability 104 {
        driver: [u8; 16],
        card: [u8; 32],
        bus: [u8; 32],
        version: u32,
        can: u32,
        device_can: u32,
        reserved: [u32; 3],
    }
    Input 80 {
        index: u32,
        name: [u8; 32],
        kind: u32,
        sounds: u32,
        tuner: u32,
        standards: u64,
        status: u32,
        can: u32,
        reserved: [u32; 3],
    }
    FormatDescription 64 {
        index: u32,
        kind: u32,
        flags: u32,
        description: [u8; 32],
        pixels: u32,
        code: u32,
        reserved: [u32; 3],
    }
    FrameSize 44 {
        index: u32,
        pixels: u32,
        kind: u32,
        size: [u32; 2],
        steps: [u32; 4],
        reserved: [u32; 2],
    }
    FrameInterval 52 {
        index: u32,
        pixels: u32,
        width: u32,
        height: u32,
        kind: u32,
        each: [u32; 2],
        steps: [u32; 4],
        reserved: [u32; 2],
    }
    Pixels 48 {
        width: u32,
        height: u32,
        pixels: u32,
        fields: u32,
        row: u32,
        size: u32,
        colours: u32,
        rest: [u32; 5],
    }
    Format 208 {
        kind: u32,
        // The kernel's has a pointer here, for what isn't a camera.
        gap: u32,
        picture: Pixels,
        rest: [u32; 38],
    }
    StreamParameters 204 {
        kind: u32,
        can: u32,
        mode: u32,
        each: [u32; 2],
        extended: u32,
        buffers: u32,
        reserved: [u32; 4],
        rest: [u32; 40],
    }
    RequestBuffers 20 {
        count: u32,
        kind: u32,
        memory: u32,
        can: u32,
        flags: u32,
    }
    Buffer 88 {
        index: u32,
        kind: u32,
        used: u32,
        flags: u32,
        fields: u32,
        gap: u32,
        time: timeval,
        code: [u32; 4],
        number: u32,
        memory: u32,
        // Where it's mapped from.
        from: c_ulong,
        length: u32,
        reserved: [u32; 2],
        gap_after: u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As a C program that has `videodev2.h` prints them.
    #[test]
    fn as_the_kernel_has_them() {
        let ours = [
            QUERYCAP,
            ENUMINPUT,
            G_INPUT,
            S_INPUT,
            ENUM_FMT,
            ENUM_FRAMESIZES,
            ENUM_FRAMEINTERVALS,
            G_FMT,
            TRY_FMT,
            S_FMT,
            G_PARM,
            S_PARM,
            REQBUFS,
            QUERYBUF,
            QBUF,
            DQBUF,
            STREAMON,
            STREAMOFF,
            QUERYCTRL,
            G_CTRL,
            S_CTRL,
        ];
        let kernels = [
            0x8068_5600,
            0xc050_561a,
            0x8004_5626,
            0xc004_5627,
            0xc040_5602,
            0xc02c_564a,
            0xc034_564b,
            0xc0d0_5604,
            0xc0d0_5640,
            0xc0d0_5605,
            0xc0cc_5615,
            0xc0cc_5616,
            0xc014_5608,
            0xc058_5609,
            0xc058_560f,
            0xc058_5611,
            0x4004_5612,
            0x4004_5613,
            0xc044_5624,
            0xc008_561b,
            0xc008_561c,
        ];
        assert_eq!(ours, kernels);
        assert_eq!(std::mem::offset_of!(Format, picture), 8);
        assert_eq!(std::mem::offset_of!(StreamParameters, can), 4);
        assert_eq!(std::mem::offset_of!(Buffer, time), 24);
        assert_eq!(std::mem::offset_of!(Buffer, number), 56);
        assert_eq!(std::mem::offset_of!(Buffer, from), 64);
        assert_eq!(std::mem::offset_of!(Buffer, length), 72);
    }
}
