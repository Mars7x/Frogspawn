//! The game in the window. Its block grows out of the page to fill the window
//! as it starts, and its own picture takes over from there. At the top edge a
//! bar comes down to go back to the launcher, with the game still open.

use super::grow::Origin;
use super::home::picture;
use super::{HERO_RADIUS, Launcher, Open, Page, Tab};
use crate::blocks;
use crate::holds::Change;
use crate::work::{Ask, News};
use frogspawn_core::fetch::Progress;
use frogspawn_core::installation::{self, now};
use frogspawn_core::launch::Place;
use frogspawn_core::signin::Member;
use frogspawn_sound::{May, Sense};
use frogspawn_stage::{Buffer, Event, Input, Picture, Stage};
use skaera::widgets::motion::{self, Track, ease_in_out};
use skaera::widgets::navigation::breakpoints;
use skaera::widgets::progress::FINISH;
use skaera::widgets::style::{size, space};
use skaera::widgets::{Button, ButtonSize, ProgressBar, Style};
use skaera::{
    AnyElement, Bounds, Context, CursorStyle, Div, DmaBufFrame, FocusHandle, KeyDownEvent,
    KeyUpEvent, ModifiersChangedEvent, MouseButton, Pixels, Point, PointerLockEvent, ScrollDelta,
    Window, black, canvas, div, linear_color_stop, linear_gradient, prelude::*, px, white,
};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// How near the top edge brings the bar, and how far away keeps it.
const NEAR: f32 = 46.;
const AWAY: f32 = 70.;
/// How long the block takes to fill the window.
const GROW: f32 = 0.45;
/// How long the bar takes to come down, and to go back up.
const BAR_IN: f32 = 0.24;
const BAR_OUT: f32 = 0.18;
/// How long the game's first picture takes to come in over the block.
const FIRST: f32 = 0.45;
/// How long a game may take to close by itself before it's stopped.
const PATIENCE: Duration = Duration::from_secs(20);

pub(super) struct Game {
    pub id: String,
    pub place: Place,
    /// When it was opened, in seconds since 1970.
    began: u64,
    /// When it was played the time before.
    last: u64,
    progress: Arc<Progress>,
    /// What it may use.
    may: May,
    stage: Option<Rc<Stage>>,
    /// When its display opened: from then on it's starting.
    since: Option<Instant>,
    picture: Option<Rc<RefCell<Picture>>>,
    /// How it looked as it was left for one of its menus.
    left: Option<Still>,
    /// Whether it shows no pointer, or holds it to look around.
    hidden: bool,
    locked: bool,
    /// Whether the window holds the pointer for it, or has asked to.
    holds: bool,
    /// Whether the screen is kept on for it.
    awake: bool,
    /// Whether it's what the window shows, and how far it's come.
    shown: bool,
    grown: Track,
    /// The picture it was opened from, where there is one, and where that was
    /// last seen.
    origin: Option<Origin>,
    was: Option<Bounds<Pixels>>,
    /// How far its first picture has come in.
    first: Track,
    /// When that came: it's shown once the bar has got to its end.
    came: Option<Instant>,
    bar: bool,
    /// How far the bar has come down.
    down: Track,
    focus: FocusHandle,
    /// Where it's drawn.
    area: Rc<Cell<Bounds<Pixels>>>,
    /// Whether the window filled the screen for it.
    filled: bool,
    /// What's to happen once it's closed.
    then: Then,
}

/// One of the game's pictures, which stays as it is.
#[derive(Clone)]
pub(super) struct Still(Picture);

impl PartialEq for Still {
    fn eq(&self, other: &Still) -> bool {
        self.0.number == other.0.number
    }
}

impl Still {
    /// It, filling what it's in and cropped to that.
    pub fn view(&self) -> impl IntoElement + use<> {
        let picture = self.0.clone();
        // nothing-custom: game, a picture the game drew.
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                let (wide, tall) = (picture.buffer.width as f32, picture.buffer.height as f32);
                let (across, down) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
                let scale = (across / wide.max(1.)).max(down / tall.max(1.));
                let whole = skaera::size(px(wide * scale), px(tall * scale));
                let half = skaera::point(whole.width / 2., whole.height / 2.);
                let whole = Bounds::new(bounds.center() - half, whole);
                let picture = picture.clone();
                window.paint_live(move |shapes| {
                    shapes.paint_dma_buf(whole, frame(&picture.buffer), true);
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

/// `buffer` as the window draws it.
fn frame(buffer: &Buffer) -> DmaBufFrame {
    DmaBufFrame {
        fd: buffer.fd.clone(),
        key: buffer.key,
        width: buffer.width,
        height: buffer.height,
        stride: buffer.stride,
        offset: buffer.offset,
        modifier: buffer.modifier,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Then {
    /// It wasn't asked to close.
    Nothing,
    Stay,
    Quit,
    Play(String, Place),
}

/// F11, by itself.
pub(super) fn fills(event: &KeyDownEvent) -> bool {
    let stroke = &event.keystroke;
    stroke.key == "f11" && !stroke.modifiers.modified() && !event.is_held
}

impl Game {
    /// Whether it's still to show its first picture.
    pub fn is_starting(&self) -> bool {
        self.picture.is_none()
    }

    /// Whether its first picture waits for the bar.
    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.came.is_some()
    }

    /// Whether it's over the launcher.
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    fn tell(&self, input: Input) {
        if let Some(stage) = &self.stage {
            stage.send(input);
        }
    }

    fn step(&self) -> &'static str {
        match self.since {
            _ if self.then != Then::Nothing && self.shown => "Closing",
            None if self.progress.total.load(Ordering::Relaxed) > 0 => "Getting it ready",
            None => "Checking your files",
            Some(since) if since.elapsed() < Duration::from_secs(5) => "Starting Minecraft",
            Some(_) => "Nearly there",
        }
    }
}

impl Launcher {
    /// Opens `id` at its own first screen, or shows it if it's open.
    pub(super) fn play(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let open = self.game.as_ref().filter(|game| game.id == id);
        let place = open.map_or(Place::Title, |game| game.place.clone());
        self.play_at(id, place, window, cx);
    }

    /// Opens `id` at `place`, or shows it if it went there.
    pub(super) fn play_at(
        &mut self,
        id: &str,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let animate = motion::animate(cx);
        if let Some(game) = &mut self.game {
            if game.id != id || game.place != place {
                self.show_dialog(Open::Instead(id.to_owned(), place), window, cx);
                return;
            }
            game.shown = true;
            game.grown.set(true, animate);
            window.focus(&game.focus);
            self.tell_focus(window);
            return;
        }
        let Some(one) = self.one(id).cloned() else {
            return;
        };
        if one.coming.is_some() {
            self.get_ready(id, cx);
            return;
        }
        let troubles = self.troubles(id).into_iter().map(|(file, ..)| file);
        let troubles: Vec<String> = troubles.collect();
        if !troubles.is_empty() && self.dared.get(id) != Some(&troubles) {
            self.show_dialog(Open::Trouble(id.to_owned(), place), window, cx);
            return;
        }
        // Play is for those who've signed in with an account that owns the game.
        let me = self.me();
        let Some(member) = me.member else {
            self.show_dialog(Open::Again(id.to_owned(), place), window, cx);
            return;
        };
        let progress = Arc::new(Progress::default());
        let may = May::default();
        may.set(Sense::Microphone, one.hears);
        may.set(Sense::Camera, one.sees);
        // The game's room is the window without the shadow round it: it lays
        // out its first screen by this, and not again.
        let mut room = window.viewport_size();
        let shadow = room.width - px(breakpoints::available_width(window));
        room.width -= shadow;
        room.height -= shadow;
        let scale = window.scale_factor();
        let pixels = |length: Pixels| (f32::from(length) * scale).round().max(1.) as i32;
        let last = one.played.unwrap_or(0);
        self.ask(Ask::Play {
            installation: one,
            carry: self.settings.carry,
            member: Member {
                capes: Vec::new(),
                id: member,
                name: me.name,
                skin: None,
            },
            place: place.clone(),
            size: (pixels(room.width), pixels(room.height)),
            may: may.clone(),
            progress: progress.clone(),
        });
        self.gone = None;
        let origin = self.origin(id, &place);
        let mut grown = Track::new(GROW, GROW, 0.);
        grown.set(true, animate);
        let filled = self.settings.full && !window.is_fullscreen();
        if filled {
            window.toggle_fullscreen();
        }
        let game = Game {
            filled,
            id: id.to_owned(),
            place,
            began: now(),
            last,
            progress,
            may,
            stage: None,
            since: None,
            picture: None,
            left: None,
            hidden: false,
            locked: false,
            holds: false,
            awake: false,
            shown: true,
            grown,
            was: origin.as_ref().and_then(|origin| self.origin_at(origin)),
            origin,
            first: Track::new(FIRST, FIRST, 0.),
            came: None,
            bar: false,
            down: Track::new(BAR_IN, BAR_OUT, 0.),
            focus: cx.focus_handle(),
            area: Rc::default(),
            then: Then::Nothing,
        };
        window.focus(&game.focus);
        self.game = Some(game);
        self.watch(cx);
    }

    pub(super) fn opened(&mut self, stage: Stage, window: &Window) {
        if let Some(game) = &mut self.game {
            game.stage = Some(Rc::new(stage));
            game.since = Some(Instant::now());
        }
        self.tell_focus(window);
    }

    /// Lets `id` use this, or not, from now on.
    pub(super) fn let_use(&mut self, id: &str, sense: Sense, on: bool, cx: &mut Context<Self>) {
        self.change(id, cx, |one| match sense {
            Sense::Microphone => one.hears = on,
            Sense::Camera => one.sees = on,
        });
        if let Some(game) = self.game.as_ref().filter(|game| game.id == id) {
            game.may.set(sense, on);
        }
    }

    pub(super) fn wants(&mut self, sense: Sense) {
        if self.game.is_some() && self.open.is_none() {
            self.open = Some(Open::Uses(sense));
        }
    }

    /// Tells the game whether the keyboard is its own.
    pub(super) fn tell_focus(&self, window: &Window) {
        if let Some(game) = &self.game {
            let on = game.shown && window.is_window_active() && game.focus.is_focused(window);
            game.tell(Input::Focus(on && self.open.is_none()));
        }
    }

    /// Holds the pointer while the game looks around with it, and keeps the
    /// screen on while it's played.
    pub(super) fn hold(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let covered = self.open.is_some();
        let Some(game) = &mut self.game else {
            return;
        };
        let on = game.shown && !covered && !game.is_starting() && window.is_window_active();
        if game.awake != on {
            game.awake = on;
            window.keep_screen_on(on);
        }
        let holds = on && game.locked && game.focus.is_focused(window);
        if game.holds == holds {
            return;
        }
        game.holds = holds;
        if !holds {
            // Where the game puts it: a menu opens with it in the middle.
            let middle = game.area.get().center();
            window.unlock_pointer(Some(middle), cx);
            return;
        }
        let launcher = cx.entity().downgrade();
        let held = window.lock_pointer(move |event, _, cx| {
            let _ = launcher.update(cx, |launcher, cx| {
                let Some(game) = &mut launcher.game else {
                    return;
                };
                match event {
                    PointerLockEvent::Moved { by, raw } => {
                        let far = |by: &Point<Pixels>| {
                            (f64::from(f32::from(by.x)), f64::from(f32::from(by.y)))
                        };
                        game.tell(Input::Turn {
                            by: far(by),
                            raw: far(raw),
                        });
                    }
                    PointerLockEvent::Locked => {}
                    // Asked for again the next time it's drawn.
                    PointerLockEvent::Unlocked => {
                        game.holds = false;
                        cx.notify();
                    }
                }
            });
        });
        if !held {
            log::info!("The desktop can’t hold the pointer");
        }
    }

    /// The game's next picture goes where its last one was, with nothing else
    /// of the window drawn again. Gives back any other news.
    pub(super) fn next_picture(&self, news: News, window: &mut Window) -> Option<News> {
        let shown = self.game.as_ref().and_then(|game| game.picture.as_ref());
        match (news, shown) {
            (News::Game(Event::Picture(picture)), Some(shown)) => {
                shown.replace(picture);
                window.live_on();
                None
            }
            (news, _) => Some(news),
        }
    }

    pub(super) fn game_says(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = &mut self.game else {
            return;
        };
        match event {
            Event::Picture(picture) => {
                let first = game
                    .picture
                    .replace(Rc::new(RefCell::new(picture)))
                    .is_none();
                if first {
                    game.came = Some(motion::now());
                    let id = game.id.clone();
                    let place = game.place.clone();
                    self.change(&id, cx, |one| {
                        one.played = Some(now());
                        if let Place::Server(address) = place {
                            one.joined.insert(address, now());
                        }
                    });
                    installation::sort(&mut self.all);
                    self.tell_focus(window);
                }
            }
            Event::Pointer { hidden, locked } => {
                game.hidden = hidden;
                game.locked = locked;
                game.bar &= !locked;
            }
            Event::Left(left) => game.left = left.map(Still),
            Event::Fill(on) => {
                if game.shown && window.is_fullscreen() != on {
                    window.toggle_fullscreen();
                    game.filled = on;
                }
            }
            Event::Frozen(true) => {
                if game.shown && self.open.is_none() {
                    self.open = Some(Open::Frozen);
                }
            }
            Event::Frozen(false) => {
                if self.open == Some(Open::Frozen) {
                    self.close_dialog();
                }
            }
            // Its program ends next, which is heard on its own.
            Event::Gone => {}
        }
    }

    pub(super) fn ended(
        &mut self,
        ended: Result<bool, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut game) = self.game.take() else {
            return;
        };
        if matches!(self.open, Some(Open::Leave | Open::Frozen | Open::Uses(_)))
            || matches!(self.open, Some(Open::Instead(..)))
        {
            self.close_dialog();
        }
        if game.filled && window.is_fullscreen() && !matches!(game.then, Then::Play(..)) {
            window.toggle_fullscreen();
        }
        if game.awake {
            window.keep_screen_on(false);
        }
        if game.holds {
            window.unlock_pointer(None, cx);
        }
        window.focus(&self.surface);
        // What was played is backed up, and shown as it is now.
        let one = self.one(&game.id).cloned();
        let backs_up = self.settings.back_up && game.picture.is_some();
        match one {
            Some(one) if backs_up => self.alter(&one, Change::Played(game.began)),
            Some(one) => self.look_at(&one.id),
            None => {}
        }
        let (id, place) = (game.id.clone(), game.place.clone());
        if game.picture.is_some() {
            self.played = Some((id.clone(), place.clone(), now()));
        }
        let (began, last) = (game.began, game.last);
        let then = std::mem::replace(&mut game.then, Then::Stay);
        if !matches!(then, Then::Quit | Then::Play(..)) && motion::animate(cx) {
            // Back into the page it came out of.
            (game.shown, game.bar) = (false, false);
            game.grown.set(false, true);
            self.gone = Some(game);
        }
        match then {
            Then::Quit if backs_up => self.quitting = true,
            Then::Quit => cx.quit(),
            Then::Play(next, place) => self.play_at(&next, place, window, cx),
            Then::Stay => {}
            Then::Nothing => match ended {
                Ok(true) => {}
                Ok(false) => self.look_into(id, place, began, last),
                Err(why) => self.fail("Minecraft didn’t open", why, cx),
            },
        }
    }

    /// Whether `page` is about where the game that's open went.
    pub(super) fn is_open(&self, page: &Page) -> bool {
        self.open_game()
            .is_some_and(|game| match (page, &game.place) {
                (Page::Installation(id), Place::Title) => *id == game.id,
                (Page::World(id, at), Place::World(place))
                | (Page::Server(id, at), Place::Server(place)) => *id == game.id && at == place,
                _ => false,
            })
    }

    /// The name of where the game that's open went.
    pub(super) fn open_name(&self) -> Option<String> {
        let game = self.open_game()?;
        Some(match &game.place {
            Place::Title => self.one(&game.id)?.name.clone(),
            place => {
                let spots = self.spots();
                let spot = spots
                    .iter()
                    .find(|(one, spot)| one.id == game.id && spot.place() == *place);
                match spot {
                    Some((_, spot)) => spot.name().to_owned(),
                    None => self.one(&game.id)?.name.clone(),
                }
            }
        })
    }

    /// Whether `page` is where to go back into the game that's open from.
    pub(super) fn goes_back_in(&self, page: &Page) -> bool {
        match page {
            Page::Installation(id) => self.open_game().is_some_and(|game| game.id == *id),
            _ => self.is_open(page),
        }
    }

    /// How the game `page` is about looked as it was left, if it's open.
    pub(super) fn left_at(&self, page: &Page) -> Option<Still> {
        let game = self.open_game().filter(|_| self.is_open(page))?;
        game.left.clone()
    }

    /// Whether it has been asked to close.
    pub(super) fn is_closing(&self) -> bool {
        let game = self.game.as_ref();
        game.is_some_and(|game| game.then != Then::Nothing)
    }

    /// Closes the game, from a page of the launcher.
    pub(super) fn close_from_here(&mut self) {
        self.close_game(Then::Stay);
    }

    /// Asks the game to close, and stops it if it doesn't.
    fn close_game(&mut self, then: Then) {
        let Some(game) = &mut self.game else {
            return;
        };
        let asked = game.then != Then::Nothing;
        game.then = then;
        if game.stage.is_none() || game.picture.is_none() {
            // Nothing to save yet.
            game.progress.stop.store(true, Ordering::Relaxed);
        } else if !asked {
            game.tell(Input::Close);
            let progress = game.progress.clone();
            std::thread::spawn(move || {
                std::thread::sleep(PATIENCE);
                progress.stop.store(true, Ordering::Relaxed);
            });
        }
    }

    /// Stops it at once, saved or not.
    pub(super) fn kill_game(&mut self) {
        if let Some(game) = &mut self.game {
            game.then = Then::Stay;
            game.progress.stop.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn leave(&mut self, cx: &mut Context<Self>) {
        match self.game {
            Some(_) => self.close_game(Then::Quit),
            None => cx.quit(),
        }
    }

    pub(super) fn play_instead(&mut self, id: &str, place: Place) {
        self.close_game(Then::Play(id.to_owned(), place));
    }

    pub(super) fn show_launcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(game) = &mut self.game {
            game.shown = false;
            game.bar = false;
            game.grown.set(false, motion::animate(cx));
        }
        if let Some(game) = &self.game {
            self.look_at(&game.id);
        }
        if self.tab == Tab::Screenshots {
            self.show_tab(self.tab, cx);
        }
        window.focus(&self.surface);
        self.tell_focus(window);
    }

    /// Remembers where the picture it came from is, before the page is drawn
    /// again.
    pub(super) fn follow_origin(&mut self) {
        let game = self.game.as_ref().or(self.gone.as_ref());
        let Some(origin) = game.and_then(|game| game.origin.as_ref()) else {
            return;
        };
        let (at, looks) = (self.origin_at(origin), self.looks_now(origin));
        let Some(game) = self.game.as_mut().or(self.gone.as_mut()) else {
            return;
        };
        game.was = at.or(game.was);
        if let (Some(origin), Some(looks)) = (&mut game.origin, looks) {
            origin.now_looks(looks);
        }
    }

    /// The game over everything, while it's shown or on its way.
    pub(super) fn game_view(
        &mut self,
        floating: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let home = |game: &mut Game| game.grown.sample() == (0., false);
        self.gone.take_if(home);
        let animate = motion::animate(cx);
        if let Some(game) = self.game.as_mut().or(self.gone.as_mut()) {
            game.down.set(game.bar, animate);
            if let Some(came) = game.came {
                if !animate || motion::elapsed(came).as_secs_f32() >= FINISH {
                    game.came = None;
                    game.first.set(true, animate);
                } else {
                    motion::next_frame(window);
                }
            }
        }
        let game = self.game.as_ref().or(self.gone.as_ref())?;
        let (come, moving) = game.grown.sample();
        if come == 0. && !moving {
            return None;
        }
        let (first, coming) = game.first.sample();
        let (down, sliding) = game.down.sample();
        if moving || coming || sliding {
            motion::next_frame(window);
        }
        let one = self.one(&game.id)?;
        let name = one.name.clone();
        let eased = ease_in_out(come);
        let from = game.origin.as_ref();
        let small = from.map_or(HERO_RADIUS, |origin| origin.corners());
        let large = if floating { HERO_RADIUS } else { 0. };
        let corners = small + (large - small) * eased;
        let phone = breakpoints::available_width(window) < 550.;
        // Gone once the block has taken over, and back as it goes back.
        let left = (1. - motion::stage(eased, 0., 0.5)).clamp(0., 1.);
        let left = from.filter(|_| left > 0.).and_then(|origin| {
            Some(
                self.origin_looks(origin, game.shown, phone, style)?
                    .opacity(left),
            )
        });
        let playing = game.picture.clone().map(|shown| {
            let first = ease_in_out(first);
            let playing = self.playing(game, shown, corners, window, cx);
            div().absolute().inset_0().opacity(first).child(playing)
        });
        let room = window.viewport_size();
        let across = f32::from(room.width.min(room.height)) * window.scale_factor();
        let size = blocks::size_for(across);
        let starting = (game.is_starting() || first < 1.).then(|| {
            let behind = picture(one, true, corners, size);
            self.starting(game, behind, corners, come, style, cx)
        });
        let bar = (down > 0.).then(|| {
            let back = self.button(
                "show-launcher",
                Button::new("show-launcher")
                    .size(ButtonSize::Small)
                    .label("Show launcher"),
                style,
                cx,
                Self::show_launcher,
            );
            let name = self.open_name().unwrap_or(name);
            let full = window.is_fullscreen();
            let screen = self.button(
                "full-screen",
                Button::new("full-screen")
                    .flat()
                    .size(ButtonSize::Icon)
                    .icon(if full {
                        "view-restore"
                    } else {
                        "view-fullscreen"
                    })
                    .label(if full {
                        "Leave full screen"
                    } else {
                        "Full screen"
                    }),
                style,
                cx,
                |_, window, _| window.toggle_fullscreen(),
            );
            div()
                .absolute()
                .top(px(
                    -size::header_height(false) * (1. - motion::ease_out(down))
                ))
                .left_0()
                .right_0()
                .occlude()
                .bg(style.main)
                .child(
                    self.header("game-bar", cx)
                        .start(back)
                        .title(div().truncate().child(name))
                        .end(screen),
                )
        });
        let view = div().id("game").absolute();
        let view = match (game.was, self.room()) {
            // Out of the picture that opened it, which it lies on exactly.
            (Some(was), Some(room)) => {
                // By its edges: once it's open it fills the window, even one
                // that has just become another size.
                let near = |edge: Pixels| edge * (1. - eased);
                view.left(near(was.left()))
                    .top(near(was.top()))
                    .right(near(room.size.width - was.right()))
                    .bottom(near(room.size.height - was.bottom()))
            }
            // From nothing that's seen: a little in from the window's edges.
            _ => {
                let edge = |whole: f32| px(whole * (1. - eased));
                view.top(edge(56.))
                    .left(edge(28.))
                    .right(edge(28.))
                    .bottom(edge(220.))
                    .opacity(motion::stage(come, 0., 0.3))
            }
        };
        Some(
            view.overflow_hidden()
                .rounded(px(corners))
                .occlude()
                .children(starting)
                .children(playing)
                .children(left)
                .children(bar)
                .into_any_element(),
        )
    }

    /// Its block, how far it's got, and Cancel.
    fn starting(
        &self,
        game: &Game,
        behind: Div,
        corners: f32,
        come: f32,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let step = game.step();
        let fraction = match game.since {
            _ if !game.is_starting() => 1.,
            None => game.progress.fraction() * 0.6,
            Some(since) => {
                let waited = since.elapsed().as_secs_f32();
                0.6 + 0.35 * (1. - (-waited / 6.).exp())
            }
        };
        // It stays as it was on its way back.
        let cancel = (game.then == Then::Nothing || !game.shown).then(|| {
            self.button(
                "cancel-start",
                Button::new("cancel-start")
                    .glass()
                    .size(ButtonSize::Large)
                    .label("Cancel"),
                style,
                cx,
                |launcher, window, cx| {
                    launcher.close_game(Then::Stay);
                    launcher.show_launcher(window, cx);
                },
            )
        });
        // nothing-custom: block, the game's block as it opens, shaded to read by.
        let shade = div()
            .absolute()
            .inset_0()
            .rounded(px(corners))
            .bg(linear_gradient(
                180.,
                linear_color_stop(black().opacity(0.), 0.35),
                linear_color_stop(black().opacity(0.62), 1.),
            ));
        div()
            .id("starting")
            .when(game.is_starting(), |view| view.track_focus(&game.focus))
            .absolute()
            .inset_0()
            .child(behind)
            .child(shade)
            .child(
                div()
                    .absolute()
                    .left(px(24.))
                    .right(px(24.))
                    .bottom(px(24.))
                    .opacity(motion::stage(come, 0.5, 1.).clamp(0., 1.))
                    .flex()
                    .items_end()
                    .gap(px(space::XL))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(space::S))
                            .text_color(white())
                            .child(
                                div()
                                    .id("step")
                                    .role(skaera::Role::Status)
                                    .aria_label(step)
                                    .child(step),
                            )
                            .child(
                                ProgressBar::new(fraction)
                                    .id("start-progress")
                                    .label("Opening Minecraft")
                                    .height(6.)
                                    .track(white().opacity(0.3))
                                    .fill(white())
                                    .glide("start-glide")
                                    .build(style),
                            ),
                    )
                    .children(cancel),
            )
            .into_any_element()
    }

    /// Its own picture, with the keyboard and the mouse going to it.
    fn playing(
        &self,
        game: &Game,
        shown: Rc<RefCell<Picture>>,
        corners: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(stage) = game.stage.clone() else {
            return div().into_any_element();
        };
        let scale = window.scale_factor();
        let area = game.area.clone();
        let at = {
            let area = area.clone();
            move |point: Point<Pixels>| {
                let within = point - area.get().origin;
                Input::Motion(
                    f64::from(f32::from(within.x) * scale),
                    f64::from(f32::from(within.y) * scale),
                )
            }
        };
        let settled = !game.grown.sample().1;
        let drawn = {
            let stage = stage.clone();
            // nothing-custom: game, the picture the game draws.
            canvas(
                move |bounds, _, _| area.set(bounds),
                move |bounds, (), window, _| {
                    // Not the sizes it goes through on its way.
                    if settled {
                        let pixels = |length: Pixels| (f32::from(length) * scale).round() as i32;
                        stage.send(Input::Size(
                            pixels(bounds.size.width).max(1),
                            pixels(bounds.size.height).max(1),
                        ));
                    }
                    window.paint_live(move |shapes| {
                        let shown = shown.borrow();
                        let buffer = &shown.buffer;
                        shapes.paint_dma_buf(bounds, frame(buffer), buffer.opaque);
                        stage.send(Input::Drawn(shown.number));
                    });
                },
            )
            .size_full()
        };
        let focus = game.focus.clone();
        let (pressing, letting_go, held) = (stage.clone(), stage.clone(), stage.clone());
        let (down, up, wheel) = (stage.clone(), stage.clone(), stage.clone());
        let moved = at.clone();
        // nothing-custom: game, what's behind its picture.
        div()
            .id("playing")
            .track_focus(&game.focus)
            .role(skaera::Role::Image)
            .aria_label("Minecraft")
            .size_full()
            .rounded(px(corners))
            .bg(black())
            .when(game.hidden || game.locked, |view| {
                view.cursor(CursorStyle::None)
            })
            // Every key is the game's, the launcher's own shortcuts too. But
            // for one: it's the window that fills the screen, not the game.
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if fills(event) {
                    window.toggle_fullscreen();
                    cx.stop_propagation();
                    return;
                }
                if let Some(code) = event.keycode {
                    if !event.is_held {
                        pressing.send(Input::Key(code.saturating_sub(8), true));
                    }
                    cx.stop_propagation();
                }
            })
            .on_key_up(move |event: &KeyUpEvent, _, cx| {
                if let Some(code) = event.keycode {
                    letting_go.send(Input::Key(code.saturating_sub(8), false));
                    cx.stop_propagation();
                }
            })
            .on_modifiers_changed(move |event: &ModifiersChangedEvent, _, _| {
                let on = event.modifiers;
                held.send(Input::Modifiers {
                    held: u32::from(on.shift)
                        | u32::from(on.control) << 2
                        | u32::from(on.alt) << 3
                        | u32::from(on.platform) << 6,
                    locked: u32::from(event.capslock.on) << 1,
                });
            })
            .on_mouse_move(cx.listener(
                move |launcher, event: &skaera::MouseMoveEvent, window, cx| {
                    let Some(game) = &mut launcher.game else {
                        return;
                    };
                    if window.pointer_locked() {
                        return;
                    }
                    game.tell(moved(event.position));
                    let from_top = f32::from(event.position.y - game.area.get().origin.y);
                    let near = if game.bar { AWAY } else { NEAR };
                    let bar = !game.locked && from_top <= near;
                    if game.bar != bar {
                        game.bar = bar;
                        cx.notify();
                    }
                },
            ))
            .on_any_mouse_down(cx.listener(
                move |launcher, event: &skaera::MouseDownEvent, window, _| {
                    if launcher.game.is_none() {
                        return;
                    }
                    window.focus(&focus);
                    launcher.tell_focus(window);
                    down.send(at(event.position));
                    down.send(Input::Button(button_code(event.button), true));
                },
            ))
            // Let go anywhere, or the game would hold on to it.
            .capture_any_mouse_up(move |event, _, _| {
                up.send(Input::Button(button_code(event.button), false));
            })
            .on_scroll_wheel(move |event, _, _| {
                let steps = match event.delta {
                    ScrollDelta::Lines(lines) => (lines.x, lines.y),
                    ScrollDelta::Pixels(by) => (f32::from(by.x) / 40., f32::from(by.y) / 40.),
                };
                wheel.send(Input::Scroll(f64::from(-steps.0), f64::from(-steps.1)));
            })
            .child(drawn)
            .into_any_element()
    }
}

/// A mouse button by its Linux number.
fn button_code(button: MouseButton) -> u32 {
    use skaera::NavigationDirection::{Back, Forward};
    match button {
        MouseButton::Left => 0x110,
        MouseButton::Right => 0x111,
        MouseButton::Middle => 0x112,
        MouseButton::Navigate(Back) => 0x113,
        MouseButton::Navigate(Forward) => 0x114,
    }
}
