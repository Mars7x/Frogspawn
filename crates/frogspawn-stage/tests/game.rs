//! A small program in the place of a game, for what a real one does now and
//! then: copying, pasting, opening more than one window and drawing as fast as
//! it can.

use frogspawn_stage::{Desktop, Event, Input, Mode, Stage};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_output, wl_pointer, wl_registry, wl_seat, wl_surface,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
};
use wayland_protocols::wp::cursor_shape::v1::client::{
    wp_cursor_shape_device_v1::{Shape, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::WpCursorShapeManagerV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_buffer_params_v1 as params, zwp_linux_dmabuf_v1 as dmabuf,
};
use wayland_protocols::xdg::shell::client::{xdg_surface, xdg_toplevel, xdg_wm_base};

const TEXT: &str = "text/plain;charset=utf-8";

#[derive(Default)]
struct Game {
    copied: &'static str,
    /// Whether something else was copied since.
    lost: bool,
    offer: Option<wl_data_offer::WlDataOffer>,
    /// Which windows were told their size.
    told: Vec<xdg_toplevel::XdgToplevel>,
    /// How often it was told to draw again.
    draws: usize,
    modes: Vec<(i32, i32, i32)>,
    output_done: usize,
    /// The pictures it can draw into.
    free: Vec<wl_buffer::WlBuffer>,
    /// What it's told of scrolling: whole steps, and how far.
    steps: Vec<i32>,
    scrolled: Vec<f64>,
}

impl Dispatch<wl_output::WlOutput, ()> for Game {
    fn event(
        game: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_output::Event::Mode { width, height, refresh, .. } => {
                game.modes.push((width, height, refresh));
            }
            wl_output::Event::Done => game.output_done += 1,
            _ => {}
        }
    }
}

#[test]
fn display_changes_are_published_once_even_without_resizing() {
    let mut playing = play();
    let output: wl_output::WlOutput = playing.globals.bind(&playing.queue.handle(), 3..=4, ()).unwrap();
    playing.listen();
    assert_eq!(playing.game.modes, [(640, 480, 119_880)]);
    for rate in [Some(144.), Some(144.), None, Some(f32::NAN), Some(-1.)] {
        playing.stage.send(Input::Mode(Mode::new(640, 480, rate)));
    }
    playing.stage.send(Input::Mode(Mode::new(800, 600, Some(59.94))));
    playing.listen();
    assert_eq!(playing.game.modes, [
        (640, 480, 119_880), (640, 480, 144_000), (640, 480, 60_000), (800, 600, 59_940)
    ]);
    assert_eq!(playing.game.output_done, 4);
    output.release();
    playing.listen();
    playing.stage.send(Input::Mode(Mode::new(800, 600, Some(90.))));
    playing.listen();
    assert_eq!(playing.game.output_done, 4);
}

impl Dispatch<wl_buffer::WlBuffer, ()> for Game {
    fn event(
        game: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_buffer::Event::Release = event {
            game.free.push(buffer.clone());
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Game {
    fn event(
        game: &mut Self,
        _: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_pointer::Event::AxisDiscrete { discrete, .. } => game.steps.push(discrete),
            wl_pointer::Event::AxisValue120 { value120, .. } => game.steps.push(value120),
            wl_pointer::Event::Axis { value, .. } => game.scrolled.push(value),
            _ => {}
        }
    }
}

impl Dispatch<wl_callback::WlCallback, ()> for Game {
    fn event(
        game: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        game.draws += 1;
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Game {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_data_source::WlDataSource, ()> for Game {
    fn event(
        game: &mut Self,
        _: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                assert_eq!(mime_type, TEXT);
                let mut to = std::fs::File::from(fd);
                to.write_all(game.copied.as_bytes()).unwrap();
            }
            wl_data_source::Event::Cancelled => game.lost = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_data_device::WlDataDevice, ()> for Game {
    fn event(
        game: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Selection { id } = event {
            game.offer = id;
        }
    }

    event_created_child!(Game, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

impl Dispatch<xdg_toplevel::XdgToplevel, ()> for Game {
    fn event(
        game: &mut Self,
        window: &xdg_toplevel::XdgToplevel,
        event: xdg_toplevel::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let xdg_toplevel::Event::Configure { .. } = event {
            game.told.push(window.clone());
        }
    }
}

delegate_noop!(Game: wl_compositor::WlCompositor);
delegate_noop!(Game: wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(Game: ignore wl_seat::WlSeat);
delegate_noop!(Game: ignore wl_surface::WlSurface);
delegate_noop!(Game: ignore wl_data_offer::WlDataOffer);
delegate_noop!(Game: ignore xdg_wm_base::XdgWmBase);
delegate_noop!(Game: ignore xdg_surface::XdgSurface);
delegate_noop!(Game: ignore dmabuf::ZwpLinuxDmabufV1);
delegate_noop!(Game: ignore params::ZwpLinuxBufferParamsV1);
delegate_noop!(Game: ignore WpCursorShapeManagerV1);
delegate_noop!(Game: ignore WpCursorShapeDeviceV1);

struct Playing {
    stage: Stage,
    events: async_channel::Receiver<Event>,
    globals: wayland_client::globals::GlobalList,
    queue: EventQueue<Game>,
    game: Game,
}

fn play() -> Playing {
    play_on(Desktop::default())
}

fn play_on(desktop: Desktop) -> Playing {
    let (tell, events) = async_channel::unbounded();
    let (stage, line) = Stage::open(desktop, Mode::new(640, 480, Some(119.88)), move |event| {
        let _ = tell.try_send(event);
    }).unwrap();
    let connection = Connection::from_socket(UnixStream::from(line)).unwrap();
    let (globals, queue) = registry_queue_init::<Game>(&connection).unwrap();
    Playing {
        stage,
        events,
        globals,
        queue,
        game: Game::default(),
    }
}

impl Playing {
    /// Hears all there is to hear.
    fn listen(&mut self) {
        for _ in 0..2 {
            self.queue.roundtrip(&mut self.game).unwrap();
        }
    }

    fn pasted(&mut self) -> String {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let offer = self.game.offer.as_ref().unwrap();
        offer.receive(TEXT.to_owned(), theirs.as_fd());
        self.listen();
        drop(theirs);
        let mut text = String::new();
        ours.read_to_string(&mut text).unwrap();
        text
    }
}

#[test]
fn a_game_copies_and_pastes() {
    let mut playing = play();
    let handle = playing.queue.handle();
    let globals = &playing.globals;
    let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=5, ()).unwrap();
    let manager: wl_data_device_manager::WlDataDeviceManager =
        globals.bind(&handle, 1..=3, ()).unwrap();
    let board = manager.get_data_device(&seat, &handle, ());
    playing.listen();
    assert!(playing.game.offer.is_none());

    playing
        .stage
        .send(Input::Paste("mc.example.org".to_owned()));
    playing.listen();
    assert_eq!(playing.pasted(), "mc.example.org");

    playing.game.copied = "/tp 1 64 é";
    let source = manager.create_data_source(&handle, ());
    source.offer(TEXT.to_owned());
    board.set_selection(Some(&source), 1);
    playing.listen();
    let copied = playing.events.recv_blocking().unwrap();
    assert!(matches!(copied, Event::Copied(text) if text == "/tp 1 64 é"));

    playing.listen();
    assert_eq!(playing.pasted(), "/tp 1 64 é");

    // Its own is still what it has when that comes back.
    playing.stage.send(Input::Paste("/tp 1 64 é".to_owned()));
    playing.listen();
    assert!(!playing.game.lost);
    playing.stage.send(Input::Paste("x".repeat(500_000)));
    playing.listen();
    assert!(playing.game.lost);
}

#[test]
fn a_named_cursor_restores_the_pointer_after_gameplay() {
    let mut playing = play();
    let handle = playing.queue.handle();
    let seat: wl_seat::WlSeat = playing.globals.bind(&handle, 1..=8, ()).unwrap();
    let pointer = seat.get_pointer(&handle, ());
    let manager: WpCursorShapeManagerV1 = playing.globals.bind(&handle, 1..=1, ()).unwrap();
    let device = manager.get_pointer(&pointer, &handle, ());
    for shape in [Shape::Default, Shape::Pointer] {
        pointer.set_cursor(1, None, 0, 0);
        playing.listen();
        assert!(matches!(playing.events.try_recv(), Ok(Event::Pointer { hidden: true, locked: false })));
        device.set_shape(1, shape);
        playing.listen();
        assert!(matches!(playing.events.try_recv(), Ok(Event::Pointer { hidden: false, locked: false })));
    }
}

/// A game that hears of whole steps goes by those alone: a touchpad's parts of
/// one would be none.
#[test]
fn a_touchpad_scrolls_in_parts_of_a_step() {
    for (version, step) in [(5, 1), (8, 120)] {
        let mut playing = play();
        let handle = playing.queue.handle();
        let seat = playing.globals.bind(&handle, version..=version, ());
        let seat: wl_seat::WlSeat = seat.unwrap();
        seat.get_pointer(&handle, ());
        playing.listen();
        let mut scroll = |down, wheel| {
            let by = (0., down);
            playing.stage.send(Input::Scroll { by, wheel });
            playing.listen();
            let game = &mut playing.game;
            (
                std::mem::take(&mut game.steps),
                std::mem::take(&mut game.scrolled),
            )
        };
        assert_eq!(scroll(1., true), (vec![step], vec![10.]));
        assert_eq!(scroll(-2., true), (vec![-2 * step], vec![-20.]));
        assert_eq!(scroll(0.5, false), (vec![], vec![5.]));
        assert_eq!(scroll(3., false), (vec![], vec![30.]));
    }
}

#[test]
fn a_window_is_back_once_the_one_over_it_closes() {
    let mut playing = play();
    let handle = playing.queue.handle();
    let globals = &playing.globals;
    let compositor: wl_compositor::WlCompositor = globals.bind(&handle, 1..=5, ()).unwrap();
    let base: xdg_wm_base::XdgWmBase = globals.bind(&handle, 1..=3, ()).unwrap();
    let open = || {
        let surface = compositor.create_surface(&handle, ());
        let role = base.get_xdg_surface(&surface, &handle, ());
        let window = role.get_toplevel(&handle, ());
        (surface, role, window)
    };
    let close = |(surface, role, window): (
        wl_surface::WlSurface,
        xdg_surface::XdgSurface,
        xdg_toplevel::XdgToplevel,
    )| {
        window.destroy();
        role.destroy();
        surface.destroy();
    };
    let first = open();
    // It waits to be told to draw again as another opens over it.
    first.0.frame(&handle, ());
    first.0.commit();
    let (second, third) = (open(), open());
    playing.listen();
    assert_eq!(playing.game.draws, 1);
    let told = |playing: &mut Playing| -> Vec<u32> {
        playing.listen();
        let told = std::mem::take(&mut playing.game.told);
        told.iter().map(|one| one.id().protocol_id()).collect()
    };
    told(&mut playing);
    // One that isn't in front goes, and nothing's different.
    close(second);
    assert_eq!(told(&mut playing), []);
    close(third);
    assert_eq!(told(&mut playing), [first.2.id().protocol_id()]);
    playing.stage.send(Input::Mode(Mode::new(800, 600, Some(119.88))));
    assert_eq!(told(&mut playing), [first.2.id().protocol_id()]);
}

/// A game that doesn't wait for the display draws many pictures for each that's
/// shown, into the few it has.
#[test]
fn a_game_that_does_not_wait_never_runs_out_of_pictures() {
    let (mut playing, surface, _role, _window) = with_pictures();
    let (mut shown, mut drawn) = (0, 0);
    for turn in 1..=40 {
        let next = playing.game.free.pop();
        let next = next.unwrap_or_else(|| panic!("none left for picture {turn}"));
        surface.attach(Some(&next), 0, 0);
        surface.commit();
        playing.listen();
        // What the window does with it.
        while let Ok(event) = playing.events.try_recv() {
            if let Event::Picture(picture) = event {
                if shown > drawn {
                    playing.stage.send(Input::Unseen(shown));
                }
                shown = picture.number;
            }
        }
        if turn % 10 == 0 {
            drawn = shown;
            playing.stage.send(Input::Drawn(shown));
        }
        playing.listen();
    }
    assert_eq!(shown, 40);
}

fn with_pictures() -> (Playing, wl_surface::WlSurface, xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel) {
    const KIND: u32 = u32::from_le_bytes(*b"XR24");
    let mut desktop = Desktop::default();
    desktop.formats.push((KIND, 0));
    let mut playing = play_on(desktop);
    let handle = playing.queue.handle();
    let globals = &playing.globals;
    let compositor: wl_compositor::WlCompositor = globals.bind(&handle, 1..=5, ()).unwrap();
    let base: xdg_wm_base::XdgWmBase = globals.bind(&handle, 1..=3, ()).unwrap();
    let pictures: dmabuf::ZwpLinuxDmabufV1 = globals.bind(&handle, 4..=4, ()).unwrap();
    let surface = compositor.create_surface(&handle, ());
    let role = base.get_xdg_surface(&surface, &handle, ());
    let _window = role.get_toplevel(&handle, ());
    // Mesa has four.
    for _ in 0..4 {
        // Any memory will do, as nothing looks at it.
        let memory = rustix::fs::memfd_create("picture", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
        rustix::fs::ftruncate(&memory, 64 * 64 * 4).unwrap();
        let described = pictures.create_params(&handle, ());
        described.add(memory.as_fd(), 0, 0, 64 * 4, 0, 0);
        let flags = params::Flags::empty();
        let buffer = described.create_immed(64, 64, KIND, flags, &handle, ());
        playing.game.free.push(buffer);
    }
    (playing, surface, role, _window)
}

#[test]
fn desktop_release_must_precede_reuse_even_after_the_game_window_closes() {
    let (mut playing, surface, role, window) = with_pictures();
    let first = playing.game.free.pop().unwrap();
    surface.attach(Some(&first), 0, 0);
    surface.commit();
    playing.listen();
    let picture = std::iter::from_fn(|| playing.events.try_recv().ok()).find_map(|event| match event {
        Event::Picture(picture) => Some(picture),
        _ => None,
    }).unwrap();
    let desktop = picture.presentation.upgrade().unwrap();
    playing.stage.send(Input::Drawn(picture.number));
    window.destroy();
    role.destroy();
    surface.destroy();
    playing.listen();
    assert!(!playing.game.free.contains(&first));
    drop(desktop);
    playing.listen();
    assert!(picture.presentation.upgrade().is_none());
    assert_eq!(playing.game.free.iter().filter(|buffer| **buffer == first).count(), 1);
}

#[test]
fn recycling_respects_both_the_previous_draw_and_desktop_release() {
    for busy in [false, true] {
        let (mut playing, surface, _role, _window) = with_pictures();
        let first = playing.game.free.pop().unwrap();
        let second = playing.game.free.pop().unwrap();
        let show = |playing: &mut Playing, buffer| {
            surface.attach(Some(buffer), 0, 0);
            surface.commit();
            playing.listen();
            let picture = std::iter::from_fn(|| playing.events.try_recv().ok())
                .find_map(|event| match event {
                    Event::Picture(picture) => Some(picture),
                    _ => None,
                })
                .unwrap();
            playing.stage.send(Input::Drawn(picture.number));
            playing.listen();
            picture
        };
        let old = show(&mut playing, &first);
        let reader = busy.then(|| old.presentation.upgrade().unwrap());
        let current = show(&mut playing, &second);
        assert!(!playing.game.free.contains(&first));
        let third = playing.game.free.pop().unwrap();
        show(&mut playing, &third);
        assert_eq!(playing.game.free.contains(&first), !busy);
        drop(reader);
        playing.listen();
        assert!(old.presentation.upgrade().is_none());
        assert!(current.presentation.upgrade().is_some());
        assert!(playing.game.free.contains(&first));
        assert!(!playing.game.free.contains(&second));
    }
}
