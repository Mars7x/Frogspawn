//! What ALSA's `pcm_ioplug.h` has of a device that's a program's own, as far as
//! it's used here.

use libc::{c_char, c_int, c_long, c_uint, c_ulong, c_ushort, c_void, pollfd};

/// Version 1.0.2 of how it's made.
pub const VERSION: c_uint = 0x01_0002;
/// It's told times that only go forwards, and where it is up to the boundary.
pub const MONOTONIC: c_uint = 1 << 1;
pub const TO_BOUNDARY: c_uint = 1 << 2;

pub const HEARS: c_int = 1;
pub const FLOAT: c_int = 14;
pub const SIXTEEN_BITS: c_int = 2;
/// Both have the channels side by side: shared memory, or handed over.
pub const SHARED: c_int = 0;
pub const HANDED: c_int = 3;

/// What can be said of a device before it's opened.
pub mod limit {
    use super::c_int;

    pub const ACCESS: c_int = 0;
    pub const FORMAT: c_int = 1;
    pub const CHANNELS: c_int = 2;
    pub const RATE: c_int = 3;
    pub const PERIOD_BYTES: c_int = 4;
    pub const BUFFER_BYTES: c_int = 5;
    pub const PERIODS: c_int = 6;
}

/// Whatever is ALSA's own.
pub type Its = c_void;

#[repr(C)]
pub struct Device {
    pub version: c_uint,
    pub name: *const c_char,
    pub flags: c_uint,
    pub poll_fd: c_int,
    pub poll_events: c_uint,
    pub mmap_rw: c_uint,
    pub callback: *const Callbacks,
    pub private_data: *mut c_void,
    pub pcm: *mut Its,
    pub stream: c_int,
    pub state: c_int,
    /// How far the program has come. ALSA changes it as it likes.
    pub appl_ptr: c_ulong,
    pub hw_ptr: c_ulong,
    pub nonblock: c_int,
    pub access: c_int,
    pub format: c_int,
    pub channels: c_uint,
    pub rate: c_uint,
    pub period_size: c_ulong,
    pub buffer_size: c_ulong,
}
const _: () = assert!(size_of::<Device>() == 120);

/// Where a channel's samples are, in bits.
#[repr(C)]
pub struct Area {
    pub at: *mut u8,
    pub first: c_uint,
    pub step: c_uint,
}

type Plain = unsafe extern "C" fn(*mut Device) -> c_int;
type WithParameters = unsafe extern "C" fn(*mut Device, *mut Its) -> c_int;

#[repr(C)]
pub struct Callbacks {
    pub start: Plain,
    pub stop: Plain,
    pub pointer: unsafe extern "C" fn(*mut Device) -> c_long,
    pub transfer: unsafe extern "C" fn(*mut Device, *const Area, c_ulong, c_ulong) -> c_long,
    pub close: Plain,
    pub hw_params: WithParameters,
    pub hw_free: Plain,
    pub sw_params: WithParameters,
    pub prepare: Plain,
    /// `drain`, `pause`, `resume`, `poll_descriptors_count` and
    /// `poll_descriptors`: as ALSA does them.
    pub left: [Option<Plain>; 5],
    pub poll_revents:
        unsafe extern "C" fn(*mut Device, *mut pollfd, c_uint, *mut c_ushort) -> c_int,
    /// `dump`, `delay`, `query_chmaps`, `get_chmap` and `set_chmap`.
    pub left_too: [Option<Plain>; 5],
}
const _: () = assert!(size_of::<Callbacks>() == 20 * size_of::<usize>());

unsafe extern "C" {
    pub fn snd_pcm_ioplug_create(
        device: *mut Device,
        name: *const c_char,
        stream: c_int,
        mode: c_int,
    ) -> c_int;
    pub fn snd_pcm_ioplug_delete(device: *mut Device) -> c_int;
    pub fn snd_pcm_ioplug_reinit_status(device: *mut Device) -> c_int;
    pub fn snd_pcm_ioplug_set_param_minmax(
        device: *mut Device,
        which: c_int,
        least: c_uint,
        most: c_uint,
    ) -> c_int;
    pub fn snd_pcm_ioplug_set_param_list(
        device: *mut Device,
        which: c_int,
        count: c_uint,
        list: *const c_uint,
    ) -> c_int;
    pub fn snd_pcm_sw_params_get_boundary(params: *const Its, value: *mut c_ulong) -> c_int;
    pub fn snd_pcm_sw_params_get_avail_min(params: *const Its, value: *mut c_ulong) -> c_int;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::offset_of;

    /// As a C program that has ALSA's own header prints them.
    #[test]
    fn as_alsa_has_them() {
        let ours = [
            offset_of!(Device, name),
            offset_of!(Device, flags),
            offset_of!(Device, poll_fd),
            offset_of!(Device, callback),
            offset_of!(Device, private_data),
            offset_of!(Device, pcm),
            offset_of!(Device, stream),
            offset_of!(Device, appl_ptr),
            offset_of!(Device, hw_ptr),
            offset_of!(Device, format),
            offset_of!(Device, channels),
            offset_of!(Device, rate),
            offset_of!(Device, buffer_size),
        ];
        assert_eq!(ours, [8, 16, 20, 32, 40, 48, 56, 64, 72, 88, 92, 96, 112]);
        assert_eq!(offset_of!(Callbacks, left), 9 * 8);
        assert_eq!(offset_of!(Callbacks, poll_revents), 14 * 8);
    }
}
