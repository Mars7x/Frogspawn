//! A small program in the place of a game, for what a real one does now and
//! then: copying, pasting and opening more than one window.

use frogspawn_stage::{Desktop, Event, Input, Stage};
use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_callback, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer,
    wl_data_source, wl_registry, wl_seat, wl_surface,
};
use wayland_client::{
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop, event_created_child,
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

struct Playing {
    stage: Stage,
    events: async_channel::Receiver<Event>,
    globals: wayland_client::globals::GlobalList,
    queue: EventQueue<Game>,
    game: Game,
}

fn play() -> Playing {
    let (tell, events) = async_channel::unbounded();
    let (stage, line) = Stage::open(Desktop::default(), (640, 480), tell).unwrap();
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
    playing.stage.send(Input::Size(800, 600));
    assert_eq!(told(&mut playing), [first.2.id().protocol_id()]);
}
