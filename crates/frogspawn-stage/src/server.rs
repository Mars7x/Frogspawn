//! The server itself: the few parts of Wayland a full-window game uses.
//!
//! What a game sends isn't trusted. A picture is only taken if it fits in the
//! memory it's in, and a request that makes no sense is left alone.

use crate::{Buffer, Desktop, Event, Input, Picture};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::collections::{HashSet, VecDeque};
use std::io::{Read, Write};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, Instant};
use wayland_protocols::wp::cursor_shape::v1::server::{
    wp_cursor_shape_device_v1 as cursor, wp_cursor_shape_manager_v1 as cursors,
};
use wayland_protocols::wp::linux_dmabuf::zv1::server::{
    zwp_linux_buffer_params_v1 as params, zwp_linux_dmabuf_feedback_v1 as feedback,
    zwp_linux_dmabuf_v1 as dmabuf,
};
use wayland_protocols::wp::pointer_constraints::zv1::server::{
    zwp_confined_pointer_v1 as confined, zwp_locked_pointer_v1 as locked,
    zwp_pointer_constraints_v1 as constraints,
};
use wayland_protocols::wp::relative_pointer::zv1::server::{
    zwp_relative_pointer_manager_v1 as relative_manager, zwp_relative_pointer_v1 as relative,
};
use wayland_protocols::wp::viewporter::server::{wp_viewport, wp_viewporter};
use wayland_protocols::xdg::decoration::zv1::server::{
    zxdg_decoration_manager_v1 as decorations, zxdg_toplevel_decoration_v1 as decoration,
};
use wayland_protocols::xdg::shell::server::{
    xdg_popup, xdg_positioner, xdg_surface, xdg_toplevel, xdg_wm_base,
};
use wayland_server::backend::{ClientData, ClientId, DisconnectReason};
use wayland_server::protocol::*;
use wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource,
};

/// The widest or tallest a picture may be.
const LARGEST: i32 = 16384;
/// How long the game waits for the window to draw before it's told to go on:
/// a window that's covered or minimised isn't drawn, and the game would stop.
const PATIENCE: Duration = Duration::from_millis(250);
/// How often the game is asked whether it's still there, and how long it may
/// take to answer before it's taken to have frozen.
const ASK: Duration = Duration::from_secs(4);
const FROZEN: Duration = Duration::from_secs(20);
/// How long it may take before it isn't told where the mouse goes any more:
/// a world can take minutes to load, and all that would pile up.
const BUSY: Duration = Duration::from_millis(500);
/// How much may wait to be read by the game. Once it's full it's cut off.
const WAITS: usize = 1 << 20;
/// How many pictures the window may have at once: more than a game draws
/// into by turns.
const SHOWN: usize = 8;
/// How many pictures the graphics card may be drawing at once, and how many
/// files of pictures a game may have open. Each takes one of the launcher's.
const DRAWING: usize = 64;
const FILES: usize = 128;
/// How often the mouse may turn before the game is asked whether it's still
/// there, however long ago that was: some mice tell of it 8000 times a second.
const MOVES: usize = 4000;
/// How many keyboards, mice and calls for the next picture a game may have
/// at once. No game has more than a few.
const DEVICES: usize = 16;
const CALLS: usize = 1024;
/// The longest text that's copied or pasted, and what text is called.
const LONGEST: usize = 1 << 20;
const TEXT: [&str; 3] = ["text/plain;charset=utf-8", "UTF8_STRING", "text/plain"];
/// How often a game may go in and out of filling the screen.
const TURNS: Duration = Duration::from_millis(250);

/// The game sees one output, filling the available pixels on the current display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mode {
    pixels: (i32, i32),
    millihertz: i32,
}

impl Mode {
    pub fn new(width: i32, height: i32, hz: Option<f32>) -> Self {
        let millihertz = hz
            .map(|hz| (hz * 1000.).round())
            .filter(|rate| (1.0..i32::MAX as f32).contains(rate))
            .unwrap_or(60_000.) as i32;
        Self {
            pixels: (width.clamp(1, LARGEST), height.clamp(1, LARGEST)),
            millihertz,
        }
    }

    pub fn pixels(self) -> (i32, i32) {
        self.pixels
    }

    fn advertise(self, output: &wl_output::WlOutput) {
        let current = wl_output::Mode::Current | wl_output::Mode::Preferred;
        output.mode(current, self.pixels.0, self.pixels.1, self.millihertz);
        if output.version() >= 2 {
            output.done();
        }
    }
}

type Events = Arc<dyn Fn(Event) + Send + Sync>;

/// A running server, to tell what the keyboard, the mouse and the window do.
/// It closes when the last copy is dropped.
#[derive(Clone)]
pub struct Stage {
    send: mpsc::Sender<Input>,
    /// Written to after each, to wake the server.
    wake: Arc<UnixStream>,
}

impl Stage {
    /// Starts a server, and returns it with the one connection to it, for the
    /// game to be given. The callback runs on the display thread and must
    /// enqueue events without blocking.
    pub fn open(
        desktop: Desktop,
        mode: Mode,
        events: impl Fn(Event) + Send + Sync + 'static,
    ) -> std::io::Result<(Stage, OwnedFd)> {
        let (ours, games) = UnixStream::pair()?;
        let (wake, woken) = UnixStream::pair()?;
        wake.set_nonblocking(true)?;
        let wake = Arc::new(wake);
        let notify = Arc::downgrade(&wake);
        woken.set_nonblocking(true)?;
        let (send, inputs) = mpsc::channel();
        let display = Display::new().map_err(std::io::Error::other)?;
        std::thread::Builder::new()
            .name("stage".to_owned())
            .spawn(move || {
                let mut state = State::new(desktop, mode, Arc::new(events));
                state.notify = notify;
                if let Err(error) = run(display, state, ours, &inputs, woken) {
                    log::error!("The game’s display stopped: {error}");
                }
            })?;
        let stage = Stage {
            send,
            wake,
        };
        Ok((stage, games.into()))
    }

    pub fn send(&self, input: Input) {
        if self.send.send(input).is_ok() {
            // Full means it's awake already.
            let _ = (&*self.wake).write(&[0]);
        }
    }
}

struct Connected(Events);

impl ClientData for Connected {
    fn initialized(&self, _: ClientId) {}

    fn disconnected(&self, _: ClientId, reason: DisconnectReason) {
        log::info!("The game let go of its display: {reason:?}");
        (self.0)(Event::Gone);
    }
}

fn run(
    mut display: Display<State>,
    mut state: State,
    game: UnixStream,
    inputs: &mpsc::Receiver<Input>,
    mut woken: UnixStream,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut handle = display.handle();
    handle.create_global::<State, wl_compositor::WlCompositor, _>(5, ());
    handle.create_global::<State, wl_subcompositor::WlSubcompositor, _>(1, ());
    handle.create_global::<State, wl_shm::WlShm, _>(1, ());
    handle.create_global::<State, wl_seat::WlSeat, _>(8, ());
    handle.create_global::<State, cursors::WpCursorShapeManagerV1, _>(1, ());
    handle.create_global::<State, wl_output::WlOutput, _>(4, ());
    handle.create_global::<State, xdg_wm_base::XdgWmBase, _>(3, ());
    handle.create_global::<State, dmabuf::ZwpLinuxDmabufV1, _>(4, ());
    handle.create_global::<State, relative_manager::ZwpRelativePointerManagerV1, _>(1, ());
    handle.create_global::<State, constraints::ZwpPointerConstraintsV1, _>(1, ());
    handle.create_global::<State, wp_viewporter::WpViewporter, _>(1, ());
    handle.create_global::<State, decorations::ZxdgDecorationManagerV1, _>(1, ());
    handle.create_global::<State, wl_data_device_manager::WlDataDeviceManager, _>(3, ());
    handle.set_default_max_buffer_size(WAITS);
    handle.insert_client(game, Arc::new(Connected(state.events.clone())))?;

    let mut junk = [0; 64];
    loop {
        display.flush_clients()?;
        {
            let backend = display.backend();
            let connection = backend.poll_fd();
            let next = state.finishing.front().filter(|_| state.takes_more());
            let picture = next.and_then(Waiting::fd);
            let mut wait = vec![
                PollFd::from_borrowed_fd(connection, PollFlags::IN),
                PollFd::new(&woken, PollFlags::IN),
            ];
            if let Some(picture) = &picture {
                // A picture's memory can be read once it's finished.
                wait.push(PollFd::new(picture, PollFlags::IN));
            }
            if let Some((copying, _)) = &state.copying {
                wait.push(PollFd::new(copying, PollFlags::IN));
            }
            let patience = Timespec {
                tv_sec: 0,
                tv_nsec: PATIENCE.as_nanos() as i64,
            };
            match poll(&mut wait, Some(&patience)) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
        while woken.read(&mut junk).is_ok_and(|read| read > 0) {}
        loop {
            match inputs.try_recv() {
                Ok(input) => state.input(input),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
            }
        }
        display.dispatch_clients(&mut state)?;
        state.hear_copied();
        state.pass_on_finished();
        state.say_changes();
        state.go_on_undrawn();
        state.ask_whether_there();
    }
}

/// What a surface has been given since it was last committed.
#[derive(Default)]
struct Pending {
    buffer: Option<Option<wl_buffer::WlBuffer>>,
    callbacks: Vec<wl_callback::WlCallback>,
}

type Surface = Mutex<Pending>;

/// A picture on its way to the window.
struct Waiting {
    number: u64,
    buffer: wl_buffer::WlBuffer,
}

/// The stage and, for direct presentation, the desktop compositor
/// must both be finished before the client gets wl_buffer.release.
struct Passed {
    picture: Waiting,
    owner: std::thread::ThreadId,
    notify: Weak<UnixStream>,
}

impl Drop for Passed {
    fn drop(&mut self) {
        self.picture.buffer.release();
        // A release on the compositor thread must also flush the server,
        // even when the game is waiting for a free buffer.
        if std::thread::current().id() != self.owner
            && let Some(wake) = self.notify.upgrade()
        {
            let _ = (&*wake).write(&[0]);
        }
    }
}

impl Waiting {
    fn fd(&self) -> Option<Arc<OwnedFd>> {
        let picture = self.buffer.data::<Option<Buffer>>()?.as_ref()?;
        Some(picture.fd.clone())
    }
}

/// A window of the game's, and whether it asked to fill the screen.
struct Opened {
    surface: wl_surface::WlSurface,
    window: (xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel),
    fills: bool,
}

struct State {
    desktop: Desktop,
    events: Events,
    start: Instant,
    mode: Mode,
    outputs: Vec<wl_output::WlOutput>,
    /// Whether the game asked to fill the screen.
    fills: bool,
    serial: u32,
    number: u64,

    /// The game's window, once it has one.
    surface: Option<wl_surface::WlSurface>,
    window: Option<(xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel)>,
    /// Those it had before, which are seen again once this one goes.
    under: Vec<Opened>,
    /// Whether it has shown a picture.
    shown: bool,

    /// What it answers through, when it was last asked and hadn't answered,
    /// and whether that's been too long.
    base: Option<xdg_wm_base::XdgWmBase>,
    asked: Instant,
    waiting: Option<Instant>,
    /// How often the mouse has turned since the game was last asked.
    turned: usize,
    frozen: bool,

    keyboards: Vec<wl_keyboard::WlKeyboard>,
    pointers: Vec<wl_pointer::WlPointer>,
    relatives: Vec<relative::ZwpRelativePointerV1>,
    lock: Option<locked::ZwpLockedPointerV1>,
    hidden: bool,
    /// Whether the game's pointer is hidden and locked, as the window knows
    /// it.
    known: (bool, bool),
    /// Whether it should fill the screen, not said yet, and what was said
    /// last and when.
    fill: Option<bool>,
    filled: Option<(bool, Instant)>,
    /// Where the mouse went while the game was busy.
    missed: Option<(f64, f64)>,
    /// The files of all pictures the game has described.
    files: Vec<Weak<OwnedFd>>,
    focused: bool,
    entered: bool,
    at: (f64, f64),
    keys: HashSet<u32>,
    /// The locked modifiers and the layout, which stay as they are without a
    /// key held.
    stays: (u32, u32),

    /// What the game copies with and hears of it from.
    boards: Vec<wl_data_device::WlDataDevice>,
    /// What it copied last, till something else was.
    copied: Option<wl_data_source::WlDataSource>,
    /// That, as it comes in.
    copying: Option<(UnixStream, Vec<u8>)>,
    /// The text on the clipboard, as far as the game knows.
    text: Option<Arc<str>>,

    /// Pictures the graphics card is still drawing.
    finishing: VecDeque<Waiting>,
    /// Those the window has, the one on screen and the one before among them.
    passed: VecDeque<Arc<Passed>>,
    notify: Weak<UnixStream>,
    callbacks: Vec<wl_callback::WlCallback>,
    drawn: Instant,
}

impl State {
    fn new(desktop: Desktop, mode: Mode, events: Events) -> State {
        State {
            desktop,
            events,
            start: Instant::now(),
            mode,
            outputs: Vec::new(),
            fills: false,
            serial: 0,
            number: 0,
            surface: None,
            window: None,
            under: Vec::new(),
            shown: false,
            base: None,
            asked: Instant::now(),
            waiting: None,
            turned: 0,
            frozen: false,
            keyboards: Vec::new(),
            pointers: Vec::new(),
            relatives: Vec::new(),
            lock: None,
            hidden: false,
            known: (false, false),
            fill: None,
            filled: None,
            missed: None,
            files: Vec::new(),
            focused: false,
            entered: false,
            at: (0., 0.),
            keys: HashSet::new(),
            stays: (0, 0),
            boards: Vec::new(),
            copied: None,
            copying: None,
            text: None,
            finishing: VecDeque::new(),
            passed: VecDeque::new(),
            notify: Weak::new(),
            callbacks: Vec::new(),
            drawn: Instant::now(),
        }
    }

    fn time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    fn tell(&self, event: Event) {
        (self.events)(event);
    }

    /// Tells the game its size: always all of the room there is.
    fn configure(&mut self) {
        let serial = self.serial();
        if let Some((surface, toplevel)) = &self.window {
            // Either way it takes the size it's given. It's only told it fills
            // the screen when it asked to: 26.3 asks out of it when it didn't,
            // and in again after, without end.
            let fills = match self.fills {
                true => xdg_toplevel::State::Fullscreen,
                false => xdg_toplevel::State::Maximized,
            };
            let states = [fills, xdg_toplevel::State::Activated];
            let states = states
                .iter()
                .flat_map(|state| u32::from(*state).to_ne_bytes())
                .collect();
            toplevel.configure(self.mode.pixels.0, self.mode.pixels.1, states);
            surface.configure(serial);
        }
    }

    /// Tells the window what's different now, however often the game changed
    /// it since.
    fn say_changes(&mut self) {
        let (hidden, locked) = (self.hidden, self.lock.is_some());
        if self.known != (hidden, locked) {
            self.known = (hidden, locked);
            self.tell(Event::Pointer { hidden, locked });
        }
        let waits = |(_, since): (_, Instant)| since.elapsed() < TURNS;
        if self.fill.is_none() || self.filled.is_some_and(waits) {
            return;
        }
        if let Some(fill) = self.fill.take()
            && self.filled.is_none_or(|(filled, _)| filled != fill)
        {
            self.filled = Some((fill, Instant::now()));
            self.tell(Event::Fill(fill));
        }
    }

    /// Whether a picture that's finished can go: to the window, or away for
    /// a newer one.
    fn takes_more(&self) -> bool {
        self.passed.len() < SHOWN || self.finishing.len() > 1
    }

    /// Keeps a picture's file open, unless the game has too many already.
    fn hold(&mut self, fd: OwnedFd) -> Option<Arc<OwnedFd>> {
        self.files.retain(|file| file.strong_count() > 0);
        if self.files.len() >= FILES {
            return None;
        }
        let fd = Arc::new(fd);
        self.files.push(Arc::downgrade(&fd));
        Some(fd)
    }

    /// Whether the game hasn't read what it's told for a while.
    fn is_busy(&self) -> bool {
        self.waiting.is_some_and(|since| since.elapsed() >= BUSY)
    }

    fn key(&mut self, key: u32, down: bool) {
        let changed = match down {
            true => self.keys.insert(key),
            false => self.keys.remove(&key),
        };
        if changed {
            let (serial, time) = (self.serial(), self.time());
            let state = match down {
                true => wl_keyboard::KeyState::Pressed,
                false => wl_keyboard::KeyState::Released,
            };
            for keyboard in &self.keyboards {
                keyboard.key(serial, time, key, state);
            }
        }
    }

    fn give_keyboard(&mut self) {
        if !self.focused || !self.shown {
            return;
        }
        let Some(surface) = self.surface.clone() else {
            return;
        };
        let serial = self.serial();
        for keyboard in &self.keyboards {
            keyboard.enter(serial, &surface, Vec::new());
            keyboard.modifiers(serial, 0, 0, self.stays.0, self.stays.1);
        }
    }

    fn take_keyboard(&mut self) {
        let serial = self.serial();
        let time = self.time();
        // Nothing stays pressed for a game that can't see it let go.
        for key in std::mem::take(&mut self.keys) {
            for keyboard in &self.keyboards {
                keyboard.key(serial, time, key, wl_keyboard::KeyState::Released);
            }
        }
        if let Some(surface) = &self.surface {
            for keyboard in &self.keyboards {
                keyboard.leave(serial, surface);
            }
        }
    }

    fn commit(&mut self, surface: &wl_surface::WlSurface) {
        let Some(mut pending) = surface
            .data::<Surface>()
            .and_then(|surface| surface.lock().ok())
        else {
            return;
        };
        let Pending { buffer, callbacks } = std::mem::take(&mut *pending);
        drop(pending);
        if self.surface.as_ref() != Some(surface) {
            // A pointer's picture or such: taken, and not shown.
            for callback in callbacks {
                callback.done(self.time());
            }
            if let Some(Some(buffer)) = buffer {
                buffer.release();
            }
            return;
        }
        let room = CALLS.saturating_sub(self.callbacks.len());
        self.callbacks.extend(callbacks.into_iter().take(room));
        let Some(Some(buffer)) = buffer else {
            return;
        };
        if !matches!(buffer.data::<Option<Buffer>>(), Some(Some(_))) {
            log::warn!("The game gave a picture that isn’t on the graphics card");
            buffer.release();
            return;
        }
        self.number += 1;
        self.finishing.push_back(Waiting {
            number: self.number,
            buffer,
        });
        if self.finishing.len() > DRAWING
            && let Some(old) = self.finishing.pop_front()
        {
            old.buffer.release();
        }
        if !self.shown {
            self.shown = true;
            self.give_keyboard();
        }
    }

    /// Pictures the graphics card has finished go to the window.
    fn pass_on_finished(&mut self) {
        while self.takes_more()
            && let Some(waiting) = self.finishing.front()
        {
            if let Some(fd) = waiting.fd() {
                let mut ready = [PollFd::new(&fd, PollFlags::IN)];
                if matches!(poll(&mut ready, Some(&Timespec::default())), Ok(0)) {
                    break;
                }
            }
            let Some(waiting) = self.finishing.pop_front() else {
                break;
            };
            // The window has enough to draw, and there's a newer one.
            if self.passed.len() >= SHOWN {
                waiting.buffer.release();
                continue;
            }
            if let Some(Some(buffer)) = waiting.buffer.data::<Option<Buffer>>() {
                let buffer = buffer.clone();
                let passed = Arc::new(Passed {
                    picture: waiting,
                    owner: std::thread::current().id(),
                    notify: self.notify.clone(),
                });
                let presentation = Arc::downgrade(&passed);
                self.tell(Event::Picture(Picture {
                    number: passed.picture.number,
                    buffer,
                    presentation,
                }));
                self.passed.push_back(passed);
            }
        }
    }

    /// Picture `number` is on screen: older ones go back to the game, but for
    /// the one before, which the graphics card may still be reading.
    fn drawn(&mut self, number: u64) {
        let third = |passed: &VecDeque<Arc<Passed>>| passed.get(2).map(|entry| entry.picture.number);
        while third(&self.passed).is_some_and(|third| third <= number) {
            self.passed.pop_front();
        }
        self.go_on();
    }

    /// Picture `number` goes back to the game at once. One that doesn't wait for
    /// the display would soon have none left to draw into.
    fn unseen(&mut self, number: u64) {
        if let Some(at) = self.passed.iter().position(|one| one.picture.number == number) {
            self.passed.remove(at);
        }
    }

    /// The game may draw its next picture.
    fn go_on(&mut self) {
        self.drawn = Instant::now();
        let time = self.time();
        for callback in self.callbacks.drain(..) {
            callback.done(time);
        }
    }

    fn go_on_undrawn(&mut self) {
        if self.drawn.elapsed() < PATIENCE {
            return;
        }
        while self.passed.len() > 2 {
            self.passed.pop_front();
        }
        self.go_on();
    }

    /// A game that has frozen doesn't answer.
    fn ask_whether_there(&mut self) {
        let Some(base) = self.base.clone().filter(|_| self.shown) else {
            return;
        };
        match self.waiting {
            None if self.asked.elapsed() >= ASK || self.turned >= MOVES => {
                self.turned = 0;
                self.asked = Instant::now();
                self.waiting = Some(self.asked);
                base.ping(self.serial());
            }
            Some(since) if !self.frozen && since.elapsed() >= FROZEN => {
                self.frozen = true;
                self.tell(Event::Frozen(true));
            }
            _ => {}
        }
    }

    fn answered(&mut self) {
        self.waiting = None;
        if std::mem::take(&mut self.frozen) {
            self.tell(Event::Frozen(false));
        }
        if let Some((x, y)) = self.missed.take() {
            self.input(Input::Motion(x, y));
        }
    }

    fn input(&mut self, input: Input) {
        let time = self.time();
        match input {
            // Keys and buttons still are.
            Input::Motion(x, y) if self.is_busy() => self.missed = Some((x, y)),
            Input::Turn { .. } | Input::Scroll { .. } if self.is_busy() => {}
            Input::Mode(mode) => {
                if self.mode != mode {
                    let resized = self.mode.pixels != mode.pixels;
                    self.mode = mode;
                    for output in &self.outputs {
                        mode.advertise(output);
                    }
                    if resized {
                        self.configure();
                    }
                }
            }
            Input::Drawn(number) => self.drawn(number),
            Input::Unseen(number) => self.unseen(number),
            Input::Focus(focused) => {
                if self.focused != focused {
                    self.focused = focused;
                    match focused {
                        true => self.give_keyboard(),
                        false => self.take_keyboard(),
                    }
                }
            }
            Input::Key(key, down) => self.key(key, down),
            Input::Modifiers {
                held,
                latched,
                locked,
                layout,
            } => {
                self.stays = (locked, layout);
                // The launcher hears that Shift is held, not that its key was
                // pressed. A game sneaks by the key.
                for (key, down) in modifier_keys(held, &self.keys) {
                    self.key(key, down);
                }
                let serial = self.serial();
                for keyboard in &self.keyboards {
                    keyboard.modifiers(serial, held, latched, locked, layout);
                }
            }
            Input::Paste(text) => self.paste(text),
            Input::Motion(x, y) => self.moved(x, y),
            Input::Turn { by, raw } => {
                self.turned += 1;
                let now = self.start.elapsed().as_micros() as u64;
                for relative in &self.relatives {
                    let (high, low) = ((now >> 32) as u32, now as u32);
                    relative.relative_motion(high, low, by.0, by.1, raw.0, raw.1);
                }
                self.pointers.iter().for_each(done);
            }
            Input::Button(button, down) => {
                // Where it's pressed, even while the game hasn't answered.
                if let Some((x, y)) = self.missed.take() {
                    self.moved(x, y);
                }
                let serial = self.serial();
                let state = match down {
                    true => wl_pointer::ButtonState::Pressed,
                    false => wl_pointer::ButtonState::Released,
                };
                for pointer in &self.pointers {
                    pointer.button(serial, time, button, state);
                    done(pointer);
                }
            }
            Input::Scroll { by: (x, y), wheel } => {
                for pointer in &self.pointers {
                    if pointer.version() >= 5 {
                        pointer.axis_source(match wheel {
                            true => wl_pointer::AxisSource::Wheel,
                            false => wl_pointer::AxisSource::Continuous,
                        });
                    }
                    for (steps, axis) in [
                        (y, wl_pointer::Axis::VerticalScroll),
                        (x, wl_pointer::Axis::HorizontalScroll),
                    ] {
                        if steps != 0. {
                            // SDL goes by these alone where there are any: none
                            // for a part of a step, or it would take it for 0.
                            let whole = steps.round();
                            if wheel && pointer.version() >= 8 {
                                pointer.axis_value120(axis, (steps * 120.).round() as i32);
                            } else if wheel && pointer.version() >= 5 && steps == whole {
                                pointer.axis_discrete(axis, whole as i32);
                            }
                            // GLFW takes 10 for one.
                            pointer.axis(time, axis, steps * 10.);
                        }
                    }
                    done(pointer);
                }
            }
            Input::Close => {
                if let Some((_, toplevel)) = &self.window {
                    toplevel.close();
                }
            }
        }
    }

    /// The pointer is at another place of the game's.
    fn moved(&mut self, x: f64, y: f64) {
        let time = self.time();
        let Some(surface) = self.surface.clone().filter(|_| self.shown) else {
            return;
        };
        self.turned += 1;
        let (dx, dy) = (x - self.at.0, y - self.at.1);
        self.at = (x, y);
        if !self.entered {
            self.entered = true;
            let serial = self.serial();
            for pointer in &self.pointers {
                pointer.enter(serial, &surface, x, y);
                // Old GLFW takes the place only from a move.
                pointer.motion(time, x, y);
                done(pointer);
            }
            return;
        }
        let now = self.start.elapsed().as_micros() as u64;
        for relative in &self.relatives {
            relative.relative_motion((now >> 32) as u32, now as u32, dx, dy, dx, dy);
        }
        for pointer in &self.pointers {
            if self.lock.is_none() {
                pointer.motion(time, x, y);
            }
            done(pointer);
        }
    }

    /// The game opened a window. It's in front of those it had.
    fn open_window(&mut self, opened: Opened) {
        if let (Some(surface), Some(window)) = (self.surface.take(), self.window.take()) {
            if self.under.len() >= DEVICES {
                self.under.remove(0);
            }
            let fills = self.fills;
            self.under.push(Opened {
                surface,
                window,
                fills,
            });
        }
        self.show_window(opened);
    }

    fn show_window(&mut self, opened: Opened) {
        self.forget_window();
        self.surface = Some(opened.surface);
        self.window = Some(opened.window);
        self.fills = opened.fills;
        self.configure();
    }

    fn surface_of(&self, toplevel: &xdg_toplevel::XdgToplevel) -> Option<wl_surface::WlSurface> {
        let front = self.window.as_ref().zip(self.surface.as_ref());
        let front = front.map(|(window, surface)| (&window.1, surface));
        let under = self.under.iter().map(|one| (&one.window.1, &one.surface));
        let mut all = front.into_iter().chain(under);
        all.find(|(window, _)| *window == toplevel)
            .map(|(_, surface)| surface.clone())
    }

    /// One of the game's windows closed. If it was the one in front, the one
    /// before is again.
    fn close_window(&mut self, surface: &wl_surface::WlSurface) {
        self.under.retain(|under| under.surface != *surface);
        if self.surface.as_ref() == Some(surface) {
            self.forget_window();
            if let Some(before) = self.under.pop() {
                self.show_window(before);
            }
        }
    }

    /// The game copied something, or takes back what it had.
    fn copy(&mut self, source: Option<wl_data_source::WlDataSource>) {
        if let Some(before) = self.copied.take()
            && Some(&before) != source.as_ref()
        {
            before.cancelled();
        }
        (self.copying, self.text) = (None, None);
        self.copied = source;
        let Some(source) = &self.copied else {
            return;
        };
        let kinds = source.data::<Kinds>().and_then(|kinds| kinds.lock().ok());
        let Some(kind) = kinds.and_then(|kinds| kinds.iter().min().copied()) else {
            return;
        };
        if let Ok((ours, games)) = UnixStream::pair()
            && ours.set_nonblocking(true).is_ok()
        {
            source.send(TEXT[kind].to_owned(), games.as_fd());
            self.copying = Some((ours, Vec::new()));
        }
    }

    /// Takes in what the game copied, as far as it's there.
    fn hear_copied(&mut self) {
        let Some((from, text)) = &mut self.copying else {
            return;
        };
        let mut some = [0; 4096];
        let whole = loop {
            match from.read(&mut some) {
                Ok(0) => break true,
                Ok(read) if text.len() + read <= LONGEST => text.extend(&some[..read]),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => return,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                _ => break false,
            }
        };
        let text = std::mem::take(text);
        self.copying = None;
        if let Some(text) = String::from_utf8(text).ok().filter(|_| whole) {
            // GLFW only pastes what it was offered, its own text too.
            self.offer(&text);
            self.tell(Event::Copied(text));
        }
    }

    /// Has `text` on the clipboard the game knows.
    fn paste(&mut self, text: String) {
        if text.len() > LONGEST || self.text.as_deref() == Some(&*text) {
            return;
        }
        self.copy(None);
        self.offer(&text);
    }

    fn offer(&mut self, text: &str) {
        let text: Arc<str> = text.into();
        for board in &self.boards {
            offer(board, &text);
        }
        self.text = Some(text);
    }

    /// The game's window is gone, though the game may open another.
    fn forget_window(&mut self) {
        self.surface = None;
        self.window = None;
        self.shown = false;
        self.entered = false;
        self.fills = false;
        // All of it goes back, or a window that's under this one would wait
        // for it once it's in front again.
        self.passed.clear();
        for waiting in self.finishing.drain(..) {
            waiting.buffer.release();
        }
        self.go_on();
    }
}

/// Which of [`TEXT`] the game has something as, by their places.
type Kinds = Mutex<HashSet<usize>>;

/// A text the game may paste. It's gone once another took its place, however
/// many of these the game holds on to.
type Offered = Weak<str>;

/// Lets the game have `text` when it asks what's on the clipboard.
fn offer(board: &wl_data_device::WlDataDevice, text: &Arc<str>) {
    let (Some(game), Some(handle)) = (board.client(), board.handle().upgrade()) else {
        return;
    };
    let offered = game.create_resource::<wl_data_offer::WlDataOffer, Offered, State>(
        &DisplayHandle::from(handle),
        board.version(),
        Arc::downgrade(text),
    );
    if let Ok(offered) = offered {
        board.data_offer(&offered);
        for kind in TEXT {
            offered.offer(kind.to_owned());
        }
        board.selection(Some(&offered));
    }
}

/// Writes `text` where the game reads it. That has to have room for all of
/// it: the game isn't waited for.
fn give(text: &str, to: OwnedFd) {
    let _ = rustix::pipe::fcntl_setpipe_size(&to, text.len().max(4096));
    let flags = rustix::fs::fcntl_getfl(&to).unwrap_or(rustix::fs::OFlags::WRONLY);
    if rustix::fs::fcntl_setfl(&to, flags | rustix::fs::OFlags::NONBLOCK).is_err() {
        return;
    }
    let mut left = text.as_bytes();
    while let Ok(written @ 1..) = rustix::io::write(&to, left) {
        left = &left[written..];
    }
}

/// The picture a game describes, if it's one that can be: a kind that was
/// offered, and no larger than the memory it's in.
fn picture(plane: Plane, width: i32, height: i32, code: u32, desktop: &Desktop) -> Option<Buffer> {
    let sizes = 1..=LARGEST;
    if !sizes.contains(&width) || !sizes.contains(&height) {
        return None;
    }
    if !desktop.formats.contains(&(code, plane.modifier)) {
        return None;
    }
    let (width, height) = (width as u32, height as u32);
    let memory = rustix::fs::seek(&plane.fd, rustix::fs::SeekFrom::End(0)).ok()?;
    let needed = u64::from(plane.offset) + u64::from(plane.stride) * u64::from(height);
    // Rows of tiles are padded out, so only memory laid out in plain rows
    // (modifier 0) can be held to its exact size.
    let least = u64::from(plane.offset) + u64::from(width) * u64::from(height) * 4;
    let fits = match plane.modifier {
        0 => plane.stride >= width.checked_mul(4)? && needed <= memory,
        _ => least <= memory,
    };
    if !fits {
        return None;
    }
    let key = rustix::fs::fstat(&plane.fd).ok()?.st_ino;
    Some(Buffer {
        fd: plane.fd,
        key,
        width,
        height,
        stride: plane.stride,
        offset: plane.offset,
        modifier: plane.modifier,
    })
}

struct Plane {
    fd: Arc<OwnedFd>,
    offset: u32,
    stride: u32,
    modifier: u64,
}

/// A game's description of a picture as it comes in: its one plane, or that
/// it has more, which aren't taken.
#[derive(Default)]
struct Described {
    plane: Option<Plane>,
    more: bool,
}

/// A global that needs nothing said when it's bound.
macro_rules! quiet_global {
    ($($interface:ty),* $(,)?) => {$(
        impl GlobalDispatch<$interface, ()> for State {
            fn bind(
                _: &mut Self,
                _: &DisplayHandle,
                _: &Client,
                resource: New<$interface>,
                _: &(),
                init: &mut DataInit<'_, Self>,
            ) {
                init.init(resource, ());
            }
        }
    )*};
}

/// What a kind of object does when it's asked something.
macro_rules! requests {
    ($interface:ty, $data:ty, |$state:pat_param, $object:pat_param, $request:pat_param, $kept:pat_param, $init:pat_param| $body:expr) => {
        impl Dispatch<$interface, $data> for State {
            fn request(
                $state: &mut Self,
                _: &Client,
                $object: &$interface,
                $request: <$interface as Resource>::Request,
                $kept: &$data,
                _: &DisplayHandle,
                $init: &mut DataInit<'_, Self>,
            ) {
                $body
            }
        }
    };
}

/// Objects whose requests change nothing here.
macro_rules! no_requests {
    ($($interface:ty: $data:ty),* $(,)?) => {
        $(requests!($interface, $data, |_, _, _, _, _| {});)*
    };
}

quiet_global!(
    cursors::WpCursorShapeManagerV1,
    wl_compositor::WlCompositor,
    wl_subcompositor::WlSubcompositor,
    xdg_wm_base::XdgWmBase,
    dmabuf::ZwpLinuxDmabufV1,
    relative_manager::ZwpRelativePointerManagerV1,
    constraints::ZwpPointerConstraintsV1,
    wp_viewporter::WpViewporter,
    decorations::ZxdgDecorationManagerV1,
    wl_data_device_manager::WlDataDeviceManager,
);

no_requests!(
    wl_region::WlRegion: (),
    wl_callback::WlCallback: (),
    wl_buffer::WlBuffer: Option<Buffer>,
    wl_subsurface::WlSubsurface: (),
    wl_touch::WlTouch: (),
    confined::ZwpConfinedPointerV1: (),
    wp_viewport::WpViewport: (),
    decoration::ZxdgToplevelDecorationV1: (),
    xdg_positioner::XdgPositioner: (),
    xdg_popup::XdgPopup: (),
    feedback::ZwpLinuxDmabufFeedbackV1: (),
);

impl GlobalDispatch<wl_shm::WlShm, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<wl_shm::WlShm>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        let shm = init.init(resource, ());
        shm.format(wl_shm::Format::Argb8888);
        shm.format(wl_shm::Format::Xrgb8888);
    }
}

impl GlobalDispatch<wl_seat::WlSeat, ()> for State {
    fn bind(
        _: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<wl_seat::WlSeat>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        let seat = init.init(resource, ());
        seat.capabilities(wl_seat::Capability::Keyboard | wl_seat::Capability::Pointer);
        if seat.version() >= 2 {
            seat.name("game".to_owned());
        }
    }
}

impl GlobalDispatch<wl_output::WlOutput, ()> for State {
    fn bind(
        state: &mut Self,
        _: &DisplayHandle,
        _: &Client,
        resource: New<wl_output::WlOutput>,
        _: &(),
        init: &mut DataInit<'_, Self>,
    ) {
        let output = init.init(resource, ());
        output.geometry(
            0,
            0,
            300,
            190,
            wl_output::Subpixel::Unknown,
            "Frogspawn".to_owned(),
            "Game".to_owned(),
            wl_output::Transform::Normal,
        );
        if output.version() >= 4 {
            output.name("GAME-1".to_owned());
        }
        if output.version() >= 2 {
            output.scale(1);
        }
        state.mode.advertise(&output);
        if state.outputs.len() < DEVICES {
            state.outputs.push(output);
        }
    }
}

requests!(wl_output::WlOutput, (), |state, output, _, _, _| {
    // Release is the only request on wl_output.
    state.outputs.retain(|bound| bound != output);
});

requests!(wl_compositor::WlCompositor, (), |_, _, request, _, init| {
    match request {
        wl_compositor::Request::CreateSurface { id } => {
            init.init(id, Surface::default());
        }
        wl_compositor::Request::CreateRegion { id } => {
            init.init(id, ());
        }
        _ => {}
    }
});

requests!(
    wl_subcompositor::WlSubcompositor,
    (),
    |_, _, request, _, init| {
        if let wl_subcompositor::Request::GetSubsurface { id, .. } = request {
            init.init(id, ());
        }
    }
);

requests!(wl_shm::WlShm, (), |_, _, request, _, init| {
    if let wl_shm::Request::CreatePool { id, .. } = request {
        init.init(id, ());
    }
});

// Pictures in plain memory are for pointers and the like, and aren't shown.
requests!(wl_shm_pool::WlShmPool, (), |_, _, request, _, init| {
    if let wl_shm_pool::Request::CreateBuffer { id, .. } = request {
        init.init(id, None::<Buffer>);
    }
});

requests!(
    wl_surface::WlSurface,
    Surface,
    |state, surface, request, pending, init| {
        match request {
            wl_surface::Request::Attach { buffer, .. } => {
                if let Ok(mut pending) = pending.lock() {
                    pending.buffer = Some(buffer);
                }
            }
            wl_surface::Request::Frame { callback } => {
                let callback = init.init(callback, ());
                // Those over it are never called.
                if let Ok(mut pending) = pending.lock()
                    && pending.callbacks.len() < CALLS
                {
                    pending.callbacks.push(callback);
                }
            }
            wl_surface::Request::Commit => state.commit(surface),
            wl_surface::Request::Destroy => state.close_window(surface),
            _ => {}
        }
    }
);

requests!(wl_seat::WlSeat, (), |state, _, request, _, init| {
    match request {
        wl_seat::Request::GetKeyboard { id } => {
            let keyboard = init.init(id, ());
            if let Some((keymap, size)) = &state.desktop.keymap {
                keyboard.keymap(wl_keyboard::KeymapFormat::XkbV1, keymap.as_fd(), *size);
            }
            if keyboard.version() >= 4 {
                keyboard.repeat_info(25, 500);
            }
            if state.keyboards.len() < DEVICES {
                state.keyboards.push(keyboard);
                state.give_keyboard();
            }
        }
        wl_seat::Request::GetPointer { id } => {
            let pointer = init.init(id, ());
            if state.pointers.len() < DEVICES {
                state.pointers.push(pointer);
                state.entered = false;
            }
        }
        wl_seat::Request::GetTouch { id } => {
            init.init(id, ());
        }
        _ => {}
    }
});

requests!(
    wl_keyboard::WlKeyboard,
    (),
    |state, keyboard, request, _, _| {
        if matches!(request, wl_keyboard::Request::Release) {
            state.keyboards.retain(|other| other != keyboard);
        }
    }
);

requests!(
    cursors::WpCursorShapeManagerV1,
    (),
    |_, _, request, _, init| {
        if let cursors::Request::GetPointer { cursor_shape_device, pointer } = request {
            init.init(cursor_shape_device, pointer);
        }
    }
);

// The game hides its pointer with a null surface. To show it again winit
// can request a named cursor, even without a cursor theme in the sandbox.
// As with cursor surfaces, the launcher supplies the actual arrow.
requests!(
    cursor::WpCursorShapeDeviceV1,
    wl_pointer::WlPointer,
    |state, _, request, pointer, _| {
        if matches!(request, cursor::Request::SetShape { .. }) && state.pointers.contains(pointer) {
            state.hidden = false;
        }
    }
);

requests!(
    wl_pointer::WlPointer,
    (),
    |state, pointer, request, _, _| {
        match request {
            wl_pointer::Request::SetCursor { surface, .. } => {
                state.hidden = surface.is_none();
            }
            wl_pointer::Request::Release => state.pointers.retain(|other| other != pointer),
            _ => {}
        }
    }
);

requests!(
    wl_data_device_manager::WlDataDeviceManager,
    (),
    |state, _, request, _, init| {
        match request {
            wl_data_device_manager::Request::CreateDataSource { id } => {
                init.init(id, Kinds::default());
            }
            wl_data_device_manager::Request::GetDataDevice { id, .. } => {
                let board = init.init(id, ());
                if state.boards.len() < DEVICES {
                    if let Some(text) = &state.text {
                        offer(&board, text);
                    }
                    state.boards.push(board);
                }
            }
            _ => {}
        }
    }
);

requests!(
    wl_data_source::WlDataSource,
    Kinds,
    |state, source, request, kinds, _| {
        match request {
            wl_data_source::Request::Offer { mime_type } => {
                if let Some(kind) = TEXT.iter().position(|kind| *kind == mime_type)
                    && let Ok(mut kinds) = kinds.lock()
                {
                    kinds.insert(kind);
                }
            }
            wl_data_source::Request::Destroy if state.copied.as_ref() == Some(source) => {
                state.copied = None;
            }
            _ => {}
        }
    }
);

requests!(
    wl_data_device::WlDataDevice,
    (),
    |state, board, request, _, _| {
        match request {
            wl_data_device::Request::SetSelection { source, .. } => state.copy(source),
            wl_data_device::Request::Release => state.boards.retain(|other| other != board),
            _ => {}
        }
    }
);

requests!(
    wl_data_offer::WlDataOffer,
    Offered,
    |_, _, request, text, _| {
        if let wl_data_offer::Request::Receive { fd, .. } = request {
            give(&text.upgrade().unwrap_or_default(), fd);
        }
    }
);

requests!(
    relative_manager::ZwpRelativePointerManagerV1,
    (),
    |state, _, request, _, init| {
        if let relative_manager::Request::GetRelativePointer { id, .. } = request {
            let relative = init.init(id, ());
            if state.relatives.len() < DEVICES {
                state.relatives.push(relative);
            }
        }
    }
);

requests!(
    relative::ZwpRelativePointerV1,
    (),
    |state, relative, _, _, _| {
        // All it can ask is to go.
        state.relatives.retain(|other| other != relative);
    }
);

requests!(
    constraints::ZwpPointerConstraintsV1,
    (),
    |state, _, request, _, init| {
        match request {
            constraints::Request::LockPointer { id, .. } => {
                let lock = init.init(id, ());
                lock.locked();
                state.lock = Some(lock);
            }
            constraints::Request::ConfinePointer { id, .. } => init.init(id, ()).confined(),
            _ => {}
        }
    }
);

requests!(
    locked::ZwpLockedPointerV1,
    (),
    |state, lock, request, _, _| {
        if matches!(request, locked::Request::Destroy) && state.lock.as_ref() == Some(lock) {
            state.lock = None;
        }
    }
);

requests!(wp_viewporter::WpViewporter, (), |_, _, request, _, init| {
    if let wp_viewporter::Request::GetViewport { id, .. } = request {
        init.init(id, ());
    }
});

requests!(
    decorations::ZxdgDecorationManagerV1,
    (),
    |state, _, request, _, init| {
        if let decorations::Request::GetToplevelDecoration { id, .. } = request {
            // The window has its frame already. A size follows, as the game waits
            // for one after this.
            init.init(id, ()).configure(decoration::Mode::ServerSide);
            state.configure();
        }
    }
);

requests!(
    xdg_wm_base::XdgWmBase,
    (),
    |state, base, request, _, init| {
        match request {
            xdg_wm_base::Request::Pong { .. } => state.answered(),
            xdg_wm_base::Request::GetXdgSurface { id, surface } => {
                state.base = Some(base.clone());
                init.init(id, surface);
            }
            xdg_wm_base::Request::CreatePositioner { id } => {
                init.init(id, ());
            }
            _ => {}
        }
    }
);

requests!(
    xdg_surface::XdgSurface,
    wl_surface::WlSurface,
    |state, xdg, request, surface, init| {
        match request {
            xdg_surface::Request::GetToplevel { id } => {
                let toplevel = init.init(id, ());
                state.open_window(Opened {
                    surface: surface.clone(),
                    window: (xdg.clone(), toplevel),
                    fills: false,
                });
            }
            xdg_surface::Request::GetPopup { id, .. } => {
                init.init(id, ());
            }
            _ => {}
        }
    }
);

requests!(
    xdg_toplevel::XdgToplevel,
    (),
    |state, toplevel, request, _, _| {
        use xdg_toplevel::Request;
        let front = state.window.as_ref().map(|(_, window)| window) == Some(toplevel);
        match request {
            // Whatever size it asks for, it has all the room there is.
            Request::SetFullscreen { .. } if front => {
                state.fills = true;
                state.fill = Some(true);
                state.configure();
            }
            Request::UnsetFullscreen if front => {
                state.fills = false;
                state.fill = Some(false);
                state.configure();
            }
            Request::SetMaximized | Request::UnsetMaximized => state.configure(),
            Request::Destroy => {
                if let Some(surface) = state.surface_of(toplevel) {
                    state.close_window(&surface);
                }
            }
            _ => {}
        }
    }
);

requests!(
    dmabuf::ZwpLinuxDmabufV1,
    (),
    |state, _, request, _, init| {
        match request {
            dmabuf::Request::CreateParams { params_id } => {
                init.init(params_id, Mutex::new(Described::default()));
            }
            dmabuf::Request::GetDefaultFeedback { id }
            | dmabuf::Request::GetSurfaceFeedback { id, .. } => {
                let answer = init.init(id, ());
                if let Err(error) = say_formats(&answer, &state.desktop) {
                    log::error!("Couldn’t tell the game which pictures to draw: {error}");
                }
            }
            _ => {}
        }
    }
);

/// Tells the game what the desktop takes, in a file it can read.
fn say_formats(
    answer: &feedback::ZwpLinuxDmabufFeedbackV1,
    desktop: &Desktop,
) -> std::io::Result<()> {
    let mut table = Vec::new();
    for (code, modifier) in &desktop.formats {
        table.extend(code.to_ne_bytes());
        table.extend([0; 4]);
        table.extend(modifier.to_ne_bytes());
    }
    let file = rustix::fs::memfd_create("formats", rustix::fs::MemfdFlags::CLOEXEC)?;
    let mut file = std::fs::File::from(file);
    file.write_all(&table)?;
    answer.format_table(file.as_fd(), table.len() as u32);
    answer.main_device(desktop.device.clone());
    answer.tranche_target_device(desktop.device.clone());
    answer.tranche_flags(feedback::TrancheFlags::empty());
    let all = 0..desktop.formats.len() as u16;
    answer.tranche_formats(all.flat_map(u16::to_ne_bytes).collect());
    answer.tranche_done();
    answer.done();
    Ok(())
}

requests!(
    params::ZwpLinuxBufferParamsV1,
    Mutex<Described>,
    |state, object, request, described, init| {
        match request {
            params::Request::Add {
                fd,
                plane_idx,
                offset,
                stride,
                modifier_hi,
                modifier_lo,
            } => {
                if let Ok(mut described) = described.lock() {
                    // None is as good as one that isn't taken.
                    let fd = state.hold(fd);
                    match (plane_idx, fd) {
                        (0, Some(fd)) => {
                            described.plane = Some(Plane {
                                fd,
                                offset,
                                stride,
                                modifier: u64::from(modifier_hi) << 32 | u64::from(modifier_lo),
                            });
                        }
                        _ => described.more = true,
                    }
                }
            }
            params::Request::CreateImmed {
                buffer_id,
                width,
                height,
                format,
                ..
            } => {
                let plane = described
                    .lock()
                    .ok()
                    .filter(|described| !described.more)
                    .and_then(|mut described| described.plane.take());
                let buffer =
                    plane.and_then(|plane| picture(plane, width, height, format, &state.desktop));
                if buffer.is_none() {
                    log::warn!("The game described a picture that can’t be shown");
                }
                init.init(buffer_id, buffer);
            }
            // The older way, which waits for an answer. The game then uses the
            // other.
            params::Request::Create { .. } => object.failed(),
            _ => {}
        }
    }
);

/// Shift, Ctrl, Alt, Super and AltGr by XKB's masks, with the Linux number of
/// the left one of each.
const MODIFIERS: [(u32, u32); 5] = [
    (1, 42),
    (1 << 2, 29),
    (1 << 3, 56),
    (1 << 6, 125),
    (1 << 7, 100),
];

/// Which of those keys to press or let go of, for `held` to be what's held.
fn modifier_keys(held: u32, keys: &HashSet<u32>) -> Vec<(u32, bool)> {
    MODIFIERS
        .into_iter()
        .map(|(mask, key)| (key, held & mask != 0))
        .filter(|(key, down)| keys.contains(key) != *down)
        .collect()
}

/// That's all for now.
fn done(pointer: &wl_pointer::WlPointer) {
    if pointer.version() >= 5 {
        pointer.frame();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XR24: u32 = u32::from_le_bytes(*b"XR24");

    fn plane(memory: usize, stride: u32, modifier: u64) -> Plane {
        let fd = rustix::fs::memfd_create("test", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        rustix::fs::ftruncate(&fd, memory as u64).unwrap();
        Plane {
            fd: Arc::new(fd),
            offset: 0,
            stride,
            modifier,
        }
    }

    fn desktop() -> Desktop {
        let mut desktop = Desktop::default();
        desktop.formats = vec![(XR24, 0), (XR24, 7)];
        desktop
    }

    #[test]
    fn a_picture_must_fit_its_memory() {
        let desktop = desktop();
        let take = |plane, width, height| picture(plane, width, height, XR24, &desktop);
        assert!(take(plane(640 * 4 * 480, 640 * 4, 0), 640, 480).is_some());
        // One row too many, rows too short, and sizes that make no sense.
        assert!(take(plane(640 * 4 * 480, 640 * 4, 0), 640, 481).is_none());
        assert!(take(plane(640 * 4 * 480, 640, 0), 640, 480).is_none());
        assert!(take(plane(1 << 20, 4, 0), 0, 480).is_none());
        assert!(take(plane(1 << 20, 4, 0), -1, 480).is_none());
        assert!(take(plane(16, u32::MAX, 7), 16384, 16384).is_none());
        // Tiles take as much at the least.
        assert!(take(plane(640 * 4 * 480, 4, 7), 640, 480).is_some());
        assert!(take(plane(640 * 4 * 479, 4, 7), 640, 480).is_none());
        // A kind that wasn't offered.
        assert!(take(plane(640 * 4 * 480, 640 * 4, 9), 640, 480).is_none());
    }

    #[test]
    fn only_so_many_files_are_held() {
        let mut state = State::new(desktop(), Mode::new(640, 480, None), Arc::new(|_| {}));
        let mut hold = || state.hold(std::io::stdin().as_fd().try_clone_to_owned().unwrap());
        let mut held: Vec<_> = (0..FILES).filter_map(|_| hold()).collect();
        assert_eq!(held.len(), FILES);
        assert!(hold().is_none());
        held.pop();
        assert!(hold().is_some());
    }

    #[test]
    fn the_window_hears_only_of_changes() {
        let (tell, told) = async_channel::unbounded();
        let mut state = State::new(desktop(), Mode::new(640, 480, None), Arc::new(move |event| {
            tell.try_send(event).unwrap();
        }));
        let heard = |state: &mut State| {
            state.say_changes();
            std::iter::from_fn(|| told.try_recv().ok()).count()
        };
        assert_eq!(heard(&mut state), 0);
        (state.hidden, state.fill) = (true, Some(true));
        assert_eq!(heard(&mut state), 2);
        state.fill = Some(true);
        assert_eq!(heard(&mut state), 0);
        // Out of it at once: that's said a little later.
        state.fill = Some(false);
        assert_eq!(heard(&mut state), 0);
        std::thread::sleep(TURNS);
        assert_eq!(heard(&mut state), 1);
    }

    #[test]
    fn a_modifier_is_a_key_too() {
        let mut keys = HashSet::from([17]);
        assert_eq!(modifier_keys(1 | 1 << 2, &keys), [(42, true), (29, true)]);
        keys.extend([42, 29]);
        assert_eq!(modifier_keys(1 | 1 << 2, &keys), []);
        assert_eq!(modifier_keys(1, &keys), [(29, false)]);
        assert_eq!(modifier_keys(1 << 7, &HashSet::new()), [(100, true)]);
        assert_eq!(modifier_keys(0, &HashSet::from([17])), []);
    }
}
