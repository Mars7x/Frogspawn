//! One stream of PipeWire's, by its own library, which every desktop with
//! PipeWire and Flatpak's runtime have. It's looked for as it's first needed,
//! so nothing of it is wanted to build this.

use crate::ring::{Format, Ring};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{Error, ErrorKind, Result};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

#[repr(C)]
pub struct Item {
    pub key: *const c_char,
    pub value: *const c_char,
}

/// `struct spa_dict`.
#[repr(C)]
pub struct Items {
    pub flags: u32,
    pub count: u32,
    pub items: *const Item,
}

/// `struct spa_chunk`.
#[repr(C)]
pub struct Chunk {
    pub offset: u32,
    pub size: u32,
    pub stride: i32,
    pub flags: i32,
}

/// `struct spa_data`.
#[repr(C)]
pub struct Data {
    pub kind: u32,
    pub flags: u32,
    pub fd: i64,
    pub offset: u32,
    pub size: u32,
    pub data: *mut u8,
    pub chunk: *mut Chunk,
}

/// `struct spa_buffer`.
#[repr(C)]
pub struct Inside {
    pub metas: u32,
    pub datas: u32,
    pub meta: *mut c_void,
    pub data: *mut Data,
}

/// `struct pw_buffer`.
#[repr(C)]
pub struct Buffer {
    pub buffer: *mut Inside,
    pub user: *mut c_void,
    pub size: u64,
    pub requested: u64,
    pub time: u64,
}

type Unused = Option<unsafe extern "C" fn()>;

/// `struct pw_stream_events`.
#[repr(C)]
pub struct Events {
    pub version: u32,
    pub destroy: Unused,
    pub state: Option<unsafe extern "C" fn(*mut c_void, c_int, c_int, *const c_char)>,
    pub control: Unused,
    pub io: Unused,
    pub param: Option<unsafe extern "C" fn(*mut c_void, u32, *const u32)>,
    pub add: Unused,
    pub remove: Unused,
    pub process: Option<unsafe extern "C" fn(*mut c_void)>,
    pub drained: Unused,
    pub command: Unused,
    pub trigger: Unused,
}

macro_rules! functions {
    ($($name:ident: fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        /// What's used of the library.
        #[allow(non_snake_case)]
        pub struct Library {
            $(pub $name: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*
        }

        impl Library {
            fn open() -> Option<Library> {
                // SAFETY: PipeWire's own library, whose functions are as its
                // headers have them. It's never closed.
                unsafe {
                    let library = libc::dlopen(c"libpipewire-0.3.so.0".as_ptr(), libc::RTLD_NOW);
                    if library.is_null() {
                        return None;
                    }
                    let library = Library {
                        $($name: {
                            let name = concat!(stringify!($name), "\0");
                            let found = libc::dlsym(library, name.as_ptr().cast());
                            if found.is_null() {
                                return None;
                            }
                            std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($argument),*) $(-> $result)?>(found)
                        },)*
                    };
                    (library.pw_init)(null_mut(), null_mut());
                    Some(library)
                }
            }
        }
    };
}

functions! {
    pw_init: fn(*mut c_int, *mut c_void);
    pw_properties_new_dict: fn(*const Items) -> *mut c_void;
    pw_thread_loop_new: fn(*const c_char, *const Items) -> *mut c_void;
    pw_thread_loop_get_loop: fn(*mut c_void) -> *mut c_void;
    pw_thread_loop_start: fn(*mut c_void) -> c_int;
    pw_thread_loop_stop: fn(*mut c_void);
    pw_thread_loop_destroy: fn(*mut c_void);
    pw_stream_new_simple: fn(*mut c_void, *const c_char, *mut c_void, *const Events, *mut c_void) -> *mut c_void;
    pw_stream_connect: fn(*mut c_void, c_int, u32, c_int, *const *const c_void, u32) -> c_int;
    pw_stream_destroy: fn(*mut c_void);
    pw_stream_dequeue_buffer: fn(*mut c_void) -> *mut Buffer;
    pw_stream_queue_buffer: fn(*mut c_void, *mut Buffer) -> c_int;
    pw_context_new: fn(*mut c_void, *mut c_void, usize) -> *mut c_void;
    pw_context_connect_fd: fn(*mut c_void, c_int, *mut c_void, usize) -> *mut c_void;
    pw_context_destroy: fn(*mut c_void);
    pw_core_disconnect: fn(*mut c_void) -> c_int;
    pw_stream_new: fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void;
    pw_stream_add_listener: fn(*mut c_void, *mut c_void, *const Events, *mut c_void);
    pw_stream_update_params: fn(*mut c_void, *const *const c_void, u32) -> c_int;
}

static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();

pub fn library() -> Result<&'static Library> {
    LIBRARY
        .get_or_init(Library::open)
        .as_ref()
        .ok_or_else(|| Error::new(ErrorKind::NotFound, "its library isn’t here"))
}

static EVENTS: Events = Events {
    version: 0,
    destroy: None,
    state: Some(state),
    control: None,
    io: None,
    param: None,
    add: None,
    remove: None,
    process: Some(process),
    drained: None,
    command: None,
    trigger: None,
};

/// What the callbacks get.
struct Inner {
    library: &'static Library,
    ring: Arc<Ring>,
    stream: *mut c_void,
    failed: AtomicBool,
}

/// Playing what a game plays, or hearing the microphone for it.
pub struct Stream {
    each: *mut c_void,
    inner: Box<Inner>,
}

impl Stream {
    pub fn open(name: &str, ring: Arc<Ring>, buffer: u32) -> Result<Stream> {
        let library = library()?;
        let text = |text: &str| CString::new(text.replace('\0', "")).unwrap_or_default();
        let latency = text(&format!("{}/{}", (buffer / 4).max(64), ring.format.rate));
        let name = text(name);
        let category = if ring.hears { c"Capture" } else { c"Playback" };
        let words: [(&CStr, &CStr); 8] = [
            (c"media.type", c"Audio"),
            (c"media.category", category),
            (c"media.role", c"Game"),
            (c"media.name", &name),
            (c"application.name", c"Frogspawn"),
            (c"application.id", c"io.github.Mars7x.Frogspawn"),
            (c"application.icon-name", c"io.github.Mars7x.Frogspawn"),
            (c"node.latency", &latency),
        ];
        let items = words.map(|(key, value)| Item {
            key: key.as_ptr(),
            value: value.as_ptr(),
        });
        let items = Items {
            flags: 0,
            count: items.len() as u32,
            items: items.as_ptr(),
        };
        let direction = if ring.hears { 0 } else { 1 };
        let format = format(ring.format);
        // SAFETY: as PipeWire's own examples have it. All that's passed is
        // there for the call, and `inner` stays where it is till the stream,
        // which calls back with it, is gone.
        unsafe {
            let each = (library.pw_thread_loop_new)(c"sound".as_ptr(), null());
            if each.is_null() {
                return Err(Error::last_os_error());
            }
            let mut stream = Stream {
                each,
                inner: Box::new(Inner {
                    library,
                    ring,
                    stream: null_mut(),
                    failed: AtomicBool::new(false),
                }),
            };
            let made = (library.pw_stream_new_simple)(
                (library.pw_thread_loop_get_loop)(each),
                name.as_ptr(),
                (library.pw_properties_new_dict)(&raw const items),
                &raw const EVENTS,
                (&raw mut *stream.inner).cast(),
            );
            if made.is_null() {
                return Err(Error::last_os_error());
            }
            stream.inner.stream = made;
            let format: *const c_void = format.as_ptr().cast();
            // Connected by itself, its memory in reach, and called on
            // PipeWire's own thread for sound.
            let flags = 1 | 1 << 2 | 1 << 4;
            let any = u32::MAX;
            let done =
                (library.pw_stream_connect)(made, direction, any, flags, &raw const format, 1);
            if done < 0 || (library.pw_thread_loop_start)(each) < 0 {
                return Err(Error::from_raw_os_error(-done.min(-1)));
            }
            Ok(stream)
        }
    }

    /// Whether PipeWire has gone away.
    pub fn failed(&self) -> bool {
        self.inner.failed.load(Ordering::Relaxed)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let library = self.inner.library;
        // SAFETY: stopped first, so nothing calls back any more.
        unsafe {
            (library.pw_thread_loop_stop)(self.each);
            if !self.inner.stream.is_null() {
                (library.pw_stream_destroy)(self.inner.stream);
            }
            (library.pw_thread_loop_destroy)(self.each);
        }
    }
}

/// A `Format` object, as PipeWire writes one.
fn format(format: Format) -> Vec<u64> {
    /// Kinds of values, and which of them an object like this one is.
    const ID: u32 = 3;
    const INT: u32 = 4;
    const ARRAY: u32 = 13;
    const OBJECT: u32 = 15;
    const FORMAT: u32 = 0x4_0003;
    const OFFERED: u32 = 3;
    // Left, right, behind left and right, middle, bass, and the sides, in the
    // order ALSA has them.
    const PLACES: [u32; 8] = [3, 4, 12, 13, 5, 6, 7, 8];
    const ALONE: [u32; 1] = [2];

    let kind = if format.float { 0x11b } else { 0x103 };
    let mut words = vec![0, OBJECT, FORMAT, OFFERED];
    for (key, value_kind, value) in [
        (1, ID, 1),
        (2, ID, 1),
        (0x1_0001, ID, kind),
        (0x1_0003, INT, format.rate),
        (0x1_0004, INT, format.channels),
    ] {
        words.extend([key, 0, 4, value_kind, value, 0]);
    }
    let places = match format.channels {
        1 => &ALONE[..],
        count => &PLACES[..count.min(8) as usize],
    };
    let size = places.len() as u32 * 4;
    words.extend([0x1_0005, 0, 8 + size, ARRAY, 4, ID]);
    words.extend(places);
    words.resize(words.len().next_multiple_of(2), 0);
    words[0] = words.len() as u32 * 4 - 8;
    aligned(&words)
}

/// The same words, aligned as PipeWire reads them.
pub fn aligned(words: &[u32]) -> Vec<u64> {
    let (pairs, _) = words.as_chunks::<2>();
    // Read as 32-bit words again: this is what they're aligned by.
    pairs
        .iter()
        .map(|[a, b]| {
            let ([a, b, c, d], [e, f, g, h]) = (a.to_ne_bytes(), b.to_ne_bytes());
            u64::from_ne_bytes([a, b, c, d, e, f, g, h])
        })
        .collect()
}

unsafe extern "C" fn state(data: *mut c_void, _: c_int, now: c_int, why: *const c_char) {
    // SAFETY: `data` is the `Inner` it was given, and `why` a text or nothing.
    unsafe {
        let inner = &*data.cast::<Inner>();
        // An error, or no connection.
        if now <= 0 {
            if !why.is_null() {
                log::warn!("PipeWire says: {}", CStr::from_ptr(why).to_string_lossy());
            }
            inner.failed.store(true, Ordering::Relaxed);
        }
    }
}

/// On PipeWire's thread for sound: nothing here waits, or asks for memory.
unsafe extern "C" fn process(data: *mut c_void) {
    // SAFETY: `data` is the `Inner` it was given. A buffer that's dequeued is
    // this one's till it's queued, and mapped, as was asked for.
    unsafe {
        let inner = &*data.cast::<Inner>();
        let buffer = (inner.library.pw_stream_dequeue_buffer)(inner.stream);
        if buffer.is_null() {
            return;
        }
        let part = &mut *(*(*buffer).buffer).data;
        let stride = inner.ring.format.stride();
        if part.data.is_null() || part.chunk.is_null() {
            (inner.library.pw_stream_queue_buffer)(inner.stream, buffer);
            return;
        }
        let chunk = &mut *part.chunk;
        if inner.ring.hears {
            let offset = chunk.offset.min(part.size);
            let size = chunk.size.min(part.size - offset) as usize;
            let from = part.data.add(offset as usize).cast_const();
            inner.ring.put(Some(from), (size / stride) as u32);
        } else {
            let room = part.size as usize / stride;
            let wanted = match (*buffer).requested as usize {
                0 => room,
                wanted => wanted.min(room),
            };
            let there = inner.ring.take(part.data, wanted as u32) as usize;
            // Silence after what there was.
            let rest = part.data.add(there * stride);
            std::ptr::write_bytes(rest, 0, (wanted - there) * stride);
            chunk.offset = 0;
            chunk.stride = stride as i32;
            chunk.size = (wanted * stride) as u32;
            (*buffer).size = wanted as u64;
        }
        (inner.library.pw_stream_queue_buffer)(inner.stream, buffer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_are_whole() {
        for channels in 1..=8 {
            let words = format(Format {
                float: true,
                channels,
                rate: 48_000,
            });
            let bytes = words.len() * 8;
            let size = words[0].to_ne_bytes();
            let size = u32::from_ne_bytes([size[0], size[1], size[2], size[3]]);
            assert_eq!(size as usize, bytes - 8);
        }
    }
}
