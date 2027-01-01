//! The game in the window. Its block grows out of the page to fill the window
//! as it starts, and its own picture takes over from there. At the top edge a
//! bar comes down to close it, which goes back to the launcher.

use super::grow::Origin;
use super::stands::{in_middle, lit};
use super::worlds::full_picture;
use super::{HERO_RADIUS, Launcher, Open, Page, Tab};
use crate::blocks::{self, Block, block};
use crate::holds::Change;
use crate::links::{self, Leads};
use crate::work::{Ask, News, Profile};
use frogspawn_core::fetch::Progress;
use frogspawn_core::installation::{self, now};
use frogspawn_core::launch::Place;
use frogspawn_core::signin::Member;
use frogspawn_sound::{May, Sense};
use frogspawn_stage::{Buffer, Event, Input, Mode, Picture, Stage};
use skaera::widgets::collections::picture_shade;
use skaera::widgets::motion::{self, Track, ease_in_out};
use skaera::widgets::navigation::breakpoints;
use skaera::widgets::progress::FINISH;
use skaera::widgets::style::{size, space};
use skaera::widgets::{Button, ButtonSize, ProgressBar, Style, Toast};
use skaera::{
    AnyElement, Bounds, ClipboardItem, Context, CursorStyle, Div, DmaBufFrame, FocusHandle, Hsla,
    KeyDownEvent, KeyUpEvent, ModifierMasks, ModifiersChangedEvent, MouseButton, Pixels, Point,
    PointerLockEvent, ScrollDelta, Window, black, canvas, div, prelude::*, px, rgb, white,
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
/// How long a game may take to close by itself before it's asked about.
const PATIENCE: Duration = Duration::from_secs(20);

pub(super) struct Game {
    pub id: String,
    pub place: Place,
    /// When it was opened, in seconds since 1970.
    began: u64,
    /// When it was played the time before.
    last: u64,
    progress: Arc<Progress>,
    pub(super) preparing: Option<f32>,
    /// What it may use.
    may: May,
    stage: Option<Rc<Stage>>,
    /// When its display opened: from then on it's starting.
    since: Option<Instant>,
    picture: Option<Rc<RefCell<Picture>>>,
    /// The newest of its pictures that was drawn.
    drawn: Rc<Cell<u64>>,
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
    mode: Rc<Cell<Mode>>,
    /// Whether the window filled the screen for it.
    filled: bool,
    /// When whoever plays last did something that copies.
    copies: Rc<Cell<Option<Instant>>>,
    /// When they last clicked something, or pressed Enter on it.
    clicked: Rc<Cell<Option<Instant>>>,
    /// What's to happen once it's closed.
    then: Then,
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

/// How long after that what the game copies still is what they meant.
const MEANT: Duration = Duration::from_secs(1);

/// The keys that copy, with Ctrl or whatever the game or a mod wants.
fn copies(event: &KeyDownEvent) -> bool {
    ["c", "x", "insert"].contains(&&*event.keystroke.key)
}

/// Those that paste.
fn pastes(event: &KeyDownEvent) -> bool {
    let held = event.keystroke.modifiers;
    match &*event.keystroke.key {
        "v" => held.control,
        "insert" => held.shift,
        _ => false,
    }
}

/// F11, by itself.
pub(super) fn fills(event: &KeyDownEvent) -> bool {
    let stroke = &event.keystroke;
    stroke.key == "f11" && !stroke.modifiers.modified() && !event.is_held
}

fn update_mode(stage: &Stage, previous: &Cell<Mode>, size: (i32, i32), window: &Window) {
    let mode = Mode::new(size.0, size.1, window.refresh_rate());
    if previous.replace(mode) != mode {
        stage.send(Input::Mode(mode));
    }
}

impl Game {
    /// It ends without having begun, and it's known why. Whether it wasn't
    /// asked to end anyway.
    pub(super) fn wont_begin(&mut self) -> bool {
        let new = self.then == Then::Nothing;
        if new {
            self.then = Then::Stay;
        }
        new
    }

    /// Whether it's still to show its first picture.
    pub fn is_starting(&self) -> bool {
        self.picture.is_none()
    }

    #[cfg(test)]
    pub fn has_keyboard(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }

    /// They clicked: a link, or a button that copies, if they aren't looking
    /// around.
    pub(super) fn click(&self) {
        if !self.locked {
            self.copies.set(Some(Instant::now()));
            self.clicked.set(Some(Instant::now()));
        }
    }

    /// What it's told apart by.
    #[cfg(test)]
    pub fn told_by(&self) -> Arc<Progress> {
        self.progress.clone()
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

    /// Whether nothing under it is seen: it's all the way open, and so is its
    /// first picture.
    pub fn covers_all(&self) -> bool {
        self.shown && self.grown.sample() == (1., false) && self.first.sample() == (1., false)
    }

    fn tell(&self, input: Input) {
        if let Some(stage) = &self.stage {
            stage.send(input);
        }
    }

    /// What it's doing, or what's being done before it can begin.
    fn step(&self, before: Option<&'static str>) -> &'static str {
        match self.since {
            _ if self.then != Then::Nothing && self.shown => "Closing",
            None if before.is_some() => before.unwrap_or_default(),
            None if self.progress.total() > 0 => "Getting it ready",
            None => "Checking your files",
            Some(since) if since.elapsed() < Duration::from_secs(5) => "Starting Minecraft",
            Some(_) => "Nearly there",
        }
    }
}

/// Behind an installation's block while its game opens.
const GROUND: u32 = 0x0f0f0f;

/// A block so much of the way from its place on a card to the middle of the
/// window.
fn block_on_way(
    block: &'static Block,
    (size, style): (u32, &Style),
    (from, to): (Bounds<Pixels>, Bounds<Pixels>),
    part: f32,
) -> Div {
    let between = |from: Pixels, to: Pixels| from + (to - from) * part;
    let there = lit(block, size, style)
        .left(between(from.left(), to.left()))
        .top(between(from.top(), to.top()))
        .size(between(from.size.width, to.size.width));
    div().absolute().inset_0().overflow_hidden().child(there)
}

impl Launcher {
    /// Opens `id` at its own first screen.
    pub(super) fn play(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.play_at(id, Place::Title, window, cx);
    }

    /// Opens `id` at `place`: once one that was cancelled has stopped, if
    /// that's still to.
    pub(super) fn play_at(
        &mut self,
        id: &str,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let animate = motion::animate(cx);
        if let Some(game) = &self.game {
            if !game.shown {
                self.close_game(Then::Play(id.to_owned(), place), window, cx);
            }
            return;
        }
        let Some(one) = self.one(id).cloned() else {
            return;
        };
        if one.coming.is_some() {
            self.get_ready(id, cx);
            return;
        }
        if self.quitting || !self.can_change(id, cx) {
            return;
        }
        let troubles = self.troubles(id);
        let files: Vec<String> = troubles.iter().map(|(file, ..)| file.clone()).collect();
        if !troubles.is_empty() && self.dared.get(id) != Some(&files) {
            self.show_dialog(Open::Trouble(id.to_owned(), place, troubles), window, cx);
            return;
        }
        // Play is for those who've signed in with an account that owns the game.
        let me = self.me();
        let profile = if let Some(id) = me.member {
            Profile::Microsoft(Member {
                id,
                name: me.name,
                skin: None,
                capes: Vec::new(),
            })
        } else if !one.horizon && self.can_add_offline_account() {
            Profile::Offline {
                name: me.name,
                skin: me.skin,
                slim: me.slim,
            }
        } else {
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
        let mode = Mode::new(
            pixels(room.width),
            pixels(room.height),
            window.refresh_rate(),
        );
        self.ask(Ask::Play {
            installation: one,
            carry: self.settings.carry,
            profile,
            place: place.clone(),
            mode,
            may: may.clone(),
            progress: progress.clone(),
        });
        self.gone = None;
        // What it waits for is on its own screen.
        if let Some(toast) = self.under_way.remove(id) {
            self.toasts
                .update(cx, |toasts, cx| toasts.dismiss(toast, cx));
        }
        let phone = breakpoints::available_width(window) < 550.;
        let origin = self.origin(id, &place, phone);
        let mut grown = Track::new(GROW, GROW, 0.);
        grown.set(true, animate);
        let filled = self.settings.full && !window.is_fullscreen();
        if filled {
            window.toggle_fullscreen();
        }
        let game = Game {
            filled,
            copies: Rc::default(),
            clicked: Rc::default(),
            id: id.to_owned(),
            place,
            began: now(),
            last,
            progress,
            preparing: None,
            may,
            stage: None,
            since: None,
            picture: None,
            drawn: Rc::default(),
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
            mode: Rc::new(Cell::new(mode)),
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
        self.waiting.push_back(Open::Uses(sense));
    }

    /// Opens what the game asks for, once for each click: a mod may ask at any
    /// time.
    pub(super) fn follow_link(&mut self, link: &str, cx: &mut Context<Self>) {
        let Some(game) = self.game.as_ref().filter(|game| game.shown) else {
            return;
        };
        let Some(one) = self.all.iter().find(|one| one.id == game.id) else {
            return;
        };
        let clicked = game.clicked.take();
        if clicked.is_none_or(|at| at.elapsed() > MEANT) {
            return;
        }
        match links::leads(link, &one.game_folder(&self.store)) {
            Some(Leads::Page(page)) => cx.open_url(&page),
            Some(Leads::File(path)) => cx.reveal_path(&path),
            None => log::info!("A game’s link that isn’t opened: {link:?}"),
        }
    }

    /// Whether the game that's open is the one `which` was made for.
    pub(super) fn is_open(&self, which: &Arc<Progress>) -> bool {
        let game = self.game.as_ref();
        game.is_some_and(|game| Arc::ptr_eq(&game.progress, which))
    }

    /// Whether something is still being done that mustn't be left halfway.
    pub(super) fn keeps_open(&self) -> bool {
        !self.changes.is_empty() || self.jobs.iter().any(|job| job.failed.is_none())
    }

    /// Quits once every change that was asked for is made. Downloads stop: only
    /// what's being put in its place is done first.
    pub(super) fn quit_when_kept(&mut self, cx: &mut Context<Self>) {
        self.quitting = true;
        for job in &self.jobs {
            job.progress.stop.store(true, Ordering::Relaxed);
        }
        // What's quiet otherwise is what the window stays open for now.
        let mut going = self.changes.keys();
        if self.under_way.is_empty()
            && let Some(words) = going.find_map(|id| self.doing(id))
        {
            let toast = Toast::new(words).stays().closes(false);
            self.toasts.update(cx, |toasts, cx| toasts.push(toast, cx));
        }
        let asks = self.asks.clone();
        let kept = cx.background_spawn(async move { crate::work::finish(&asks) });
        cx.spawn(async move |_, cx| {
            kept.await;
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    }

    /// Tells the game whether the keyboard is its own.
    pub(super) fn tell_focus(&self, window: &Window) {
        if let Some(game) = &self.game {
            let on = game.shown && window.is_window_active() && game.focus.is_focused(window);
            let on = on && self.open.is_none();
            game.tell(Input::Focus(on));
            if on {
                game.tell(modifiers(&self.masks));
            }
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
        let game = self.game.as_ref();
        let shown = game.and_then(|game| Some((game, game.picture.as_ref()?)));
        match (news, shown) {
            (News::Game(which, Event::Picture(picture)), Some((game, shown)))
                if self.is_open(&which) =>
            {
                let old = shown.replace(picture).number;
                if let Some(stage) = &game.stage {
                    // Moving to a different display needn't resize or repaint
                    // the window. Live frames can be all that runs here.
                    update_mode(stage, &game.mode, game.mode.get().pixels(), window);
                    if old > game.drawn.get() {
                        stage.send(Input::Unseen(old));
                    }
                }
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
                    // The keyboard may be on Cancel, which goes.
                    if let (Some(game), None) = (&self.game, &self.open) {
                        window.focus(&game.focus);
                    }
                    self.tell_focus(window);
                }
            }
            Event::Pointer { hidden, locked } => {
                game.hidden = hidden;
                game.locked = locked;
                game.bar &= !locked;
            }
            Event::Copied(text) => {
                if game.shown && game.copies.get().is_some_and(|at| at.elapsed() < MEANT) {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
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
        if matches!(self.open, Some(Open::Leave | Open::Frozen | Open::Uses(_))) {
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
        self.waiting.retain(|next| !matches!(next, Open::Uses(_)));
        window.focus(&self.surface);
        // What was played is backed up, and shown as it is now.
        let one = self.one(&game.id).cloned();
        let backs_up = self.settings.back_up && game.picture.is_some();
        match one {
            Some(one) if backs_up => self.alter(&one, Change::Played(game.began)),
            Some(one) => self.look_at(&one.id),
            None => {}
        }
        if self.shots.is_some() {
            self.ask(Ask::Screenshots);
        }
        for (one, undo) in std::mem::take(&mut self.undo_after) {
            self.alter(&one, Change::Undo(undo));
        }
        let (id, place) = (game.id.clone(), game.place.clone());
        if game.picture.is_some() {
            self.played = Some((id.clone(), place.clone(), now()));
        }
        let came = game.picture.is_some();
        let (began, last, filled) = (game.began, game.last, game.filled);
        let then = std::mem::replace(&mut game.then, Then::Stay);
        if !matches!(then, Then::Quit | Then::Play(..)) && motion::animate(cx) {
            // Back into the page it came out of.
            (game.shown, game.bar) = (false, false);
            game.grown.set(false, true);
            self.gone = Some(game);
        }
        match then {
            // Once what was played is backed up.
            Then::Quit if !self.keeps_open() => cx.quit(),
            Then::Quit => self.quit_when_kept(cx),
            Then::Play(next, place) => {
                self.play_at(&next, place, window, cx);
                // The window is full for the next one, if there is one.
                match &mut self.game {
                    Some(next) => next.filled |= filled,
                    None if filled && window.is_fullscreen() => window.toggle_fullscreen(),
                    None => {}
                }
            }
            Then::Stay => {}
            Then::Nothing => match ended {
                Ok(true) if came => {}
                // The oldest say all went well even when they couldn't start.
                Ok(_) => self.look_into(id, place, began, last),
                Err(why) => self.fail("Minecraft didn’t open", why, cx),
            },
        }
    }

    /// The name of where `game` went.
    fn name_of(&self, game: &Game) -> Option<String> {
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

    /// Whether it has been asked to close.
    #[cfg(test)]
    pub(super) fn is_closing(&self) -> bool {
        let game = self.game.as_ref();
        game.is_some_and(|game| game.then != Then::Nothing)
    }

    /// Closes the game, which saves its world, and goes back to the launcher.
    pub(super) fn exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_game(Then::Stay, window, cx);
    }

    /// Asks the game to close. A large world can take long to save: whether to
    /// stop one that takes too long is for the player to say.
    fn close_game(&mut self, then: Then, window: &mut Window, cx: &mut Context<Self>) {
        // It's still to begin, after the changes that were asked for before.
        let game = self.game.as_ref();
        let waits = game.is_some_and(|game| {
            game.since.is_none() && game.picture.is_none() && self.changes.contains_key(&game.id)
        });
        let Some(game) = &mut self.game else {
            return;
        };
        let asked = game.then != Then::Nothing;
        game.then = then;
        if game.picture.is_none() {
            // Nothing to save yet.
            game.progress.stop.store(true, Ordering::Relaxed);
            if waits {
                self.ended(Ok(true), window, cx);
            }
        } else if !asked {
            game.tell(Input::Close);
            let began = game.began;
            // Asked again each time it was given longer.
            cx.spawn(async move |launcher, cx| {
                loop {
                    cx.background_executor().timer(PATIENCE).await;
                    let there = launcher.update(cx, |launcher, cx| {
                        let there = launcher.game.as_ref();
                        let there = there.is_some_and(|game| game.began == began);
                        if there && launcher.open.is_none() {
                            launcher.open = Some(Open::Frozen);
                            cx.notify();
                        }
                        there
                    });
                    if !matches!(there, Ok(true)) {
                        return;
                    }
                }
            })
            .detach();
        }
    }

    /// Stops it at once, saved or not.
    pub(super) fn kill_game(&mut self) {
        if let Some(game) = &mut self.game {
            // It may be asked for more than that: to quit, or to play another.
            if game.then == Then::Nothing {
                game.then = Then::Stay;
            }
            game.progress.stop.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.game {
            Some(_) => self.close_game(Then::Quit, window, cx),
            None => cx.quit(),
        }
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
            // It stays while it closes, to say so.
            let closes = game.then != Then::Nothing && game.shown;
            game.down.set(game.bar || closes, animate);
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
        // Gone once the block has taken over, and back as it goes back.
        let left = (1. - motion::stage(eased, 0., 0.5)).clamp(0., 1.);
        let playing = game.picture.clone().map(|shown| {
            let first = ease_in_out(first);
            let playing = self.playing(game, shown, corners, window, cx);
            div().absolute().inset_0().opacity(first).child(playing)
        });
        let room = window.viewport_size();
        let across = f32::from(room.width.min(room.height)) * window.scale_factor();
        let size = blocks::size_for(across);
        let block_there = || {
            let room = self.room().map_or(room, |room| room.size);
            let from = from.and_then(|origin| Some(origin.stand()?.at(game.was?.size)));
            let from = from.unwrap_or_else(|| in_middle(room));
            // As lit as its card is.
            let light = game.origin.as_ref().map(Self::origin_light);
            let lit = light.map_or(style.inset, |light| style.inset.blend(light));
            // nothing-custom: block, what's behind it as it fills the window.
            block_on_way(
                block(&one.block),
                (size, style),
                (from, in_middle(room)),
                eased,
            )
            .rounded(px(corners))
            .bg(lit.blend(Hsla::from(rgb(GROUND)).opacity(eased)))
        };
        let starts = game.is_starting() || first < 1.;
        let left = from.filter(|_| left > 0.).and_then(|origin| {
            let looks = self.origin_looks(origin, corners, style)?;
            // The block is there already on the way in. On the way back it
            // takes over from the game's picture.
            let back = !starts && origin.is_block();
            let block = back.then(|| div().absolute().inset_0().child(block_there()));
            let whole = div().absolute().inset_0().opacity(left);
            Some(whole.children(block).child(looks))
        });
        let starting = starts.then(|| {
            // The picture that was pressed, all the way.
            let id = game.id.clone();
            let page = match game.place.clone() {
                Place::Title => None,
                Place::World(folder) => Some(Page::World(id, folder)),
                Place::Server(address) => Some(Page::Server(id, address)),
            };
            let spot = page.is_some();
            let behind = match page.and_then(|page| self.spot(&page)) {
                Some((_, spot)) => div()
                    .size_full()
                    .debug_selector(|| "starting-picture".into())
                    .child(full_picture(&spot, corners)),
                None => block_there(),
            };
            let shade = div().absolute().inset_0().opacity(match spot {
                true => 1.,
                false => eased,
            });
            let shade = shade.child(picture_shade(corners, 0.35, 0.62));
            let behind = div().absolute().inset_0().child(behind).child(shade);
            self.starting(game, behind, come, style, cx)
        });
        let bar = (down > 0.).then(|| {
            // As it was until it's gone.
            let closing = game.then != Then::Nothing;
            let back = self.button(
                "exit",
                Button::new("exit")
                    .size(ButtonSize::Small)
                    .label(match closing {
                        true => "Closing",
                        false => "Exit to launcher",
                    })
                    .disabled(closing),
                style,
                cx,
                |launcher, window, cx| launcher.exit(window, cx),
            );
            let name = self.name_of(game).unwrap_or(name);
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
        let content = div()
            .absolute()
            .inset_0()
            .children(starting)
            .children(playing)
            .children(left)
            .children(bar.map(|bar| {
                // The rest have their own corners.
                let top = div().absolute().inset_0().overflow_hidden();
                top.rounded(px(corners)).child(bar)
            }));
        let content = match from {
            Some(origin) if game.was.is_some() => origin.spot.reveal(eased, content),
            _ => content.into_any_element(),
        };
        Some(
            view.rounded(px(corners))
                .occlude()
                .child(content)
                .into_any_element(),
        )
    }

    /// Its block, how far it's got, and Cancel.
    fn starting(
        &self,
        game: &Game,
        behind: Div,
        come: f32,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let rust = self.one(&game.id).is_some_and(|one| one.horizon);
        let step = if rust && game.then == Then::Nothing {
            match (game.since, game.preparing) {
                (Some(_), _) => "Starting Horizon",
                (_, Some(_)) => "Preparing Rust Edition",
                _ => game.step(self.doing(&game.id)),
            }
        } else {
            game.step(self.doing(&game.id))
        };
        let fraction = match game.since {
            _ if !game.is_starting() => 1.,
            None if rust => game.preparing.map_or_else(
                || game.progress.fraction() * 0.3,
                |fraction| 0.3 + fraction * 0.3,
            ),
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
                    .white()
                    .size(ButtonSize::Large)
                    .label("Cancel"),
                style,
                cx,
                |launcher, window, cx| {
                    launcher.close_game(Then::Stay, window, cx);
                    launcher.show_launcher(window, cx);
                },
            )
        });
        div()
            .id("starting")
            .when(game.is_starting(), |view| view.track_focus(&game.focus))
            .absolute()
            .inset_0()
            .child(behind)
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
        let newest = game.drawn.clone();
        let last_mode = game.mode.clone();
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
                        let size = (pixels(bounds.size.width), pixels(bounds.size.height));
                        update_mode(&stage, &last_mode, size, window);
                    }
                    window.paint_live(move |shapes| {
                        let shown = shown.borrow();
                        let buffer = &shown.buffer;
                        // A game can leave anything in the fourth byte.
                        shapes.paint_presentable_dma_buf(
                            bounds,
                            frame(buffer),
                            shown.presentation.clone(),
                        );
                        newest.set(shown.number);
                        stage.send(Input::Drawn(shown.number));
                    });
                },
            )
            .size_full()
        };
        let focus = game.focus.clone();
        let (pressing, letting_go, held) = (stage.clone(), stage.clone(), stage.clone());
        let (down, up, wheel) = (stage.clone(), stage.clone(), stage.clone());
        let (moved, scrolls) = (at.clone(), at.clone());
        let copying = game.copies.clone();
        let clicking = (!game.locked).then(|| game.clicked.clone());
        // nothing-custom: game, what's behind its picture.
        div()
            .id("playing")
            .track_focus(&game.focus)
            .role(skaera::Role::Image)
            .aria_label("Minecraft")
            .size_full()
            // Its picture has the corners too, on its way.
            .overflow_hidden()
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
                        // The game can't look by itself.
                        if pastes(event)
                            && let Some(text) = cx.read_from_clipboard().and_then(|it| it.text())
                        {
                            pressing.send(Input::Paste(text));
                        }
                        if copies(event) {
                            copying.set(Some(Instant::now()));
                        }
                        if ["enter", "space"].contains(&&*event.keystroke.key)
                            && let Some(clicked) = &clicking
                        {
                            clicked.set(Some(Instant::now()));
                        }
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
                held.send(modifiers(&event.masks));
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
                    let Some(game) = &launcher.game else {
                        return;
                    };
                    game.click();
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
            .on_scroll_wheel(move |event, window, _| {
                let (x, y) = scrolled(event.delta, event.modifiers.shift);
                // Only fingers lifted.
                if (x, y) == (0., 0.) {
                    return;
                }
                // It may not have moved since the game opened, which knows of no
                // pointer till then.
                if !window.pointer_locked() {
                    wheel.send(scrolls(event.position));
                }
                wheel.send(Input::Scroll {
                    by: (x, y),
                    wheel: matches!(event.delta, ScrollDelta::Lines(_)),
                });
            })
            .child(drawn)
            .into_any_element()
    }
}

/// How many steps of a wheel something scrolled is, across and down.
fn scrolled(by: ScrollDelta, shift: bool) -> (f64, f64) {
    /// How many lines a step scrolls, in Skaera.
    const LINES: f32 = 3.;
    /// And how many points: 10 of the desktop's, which it makes 3 of each.
    const PIXELS: f32 = 30.;
    let (x, y) = match by {
        ScrollDelta::Lines(by) => (by.x / LINES, by.y / LINES),
        ScrollDelta::Pixels(by) => (f32::from(by.x) / PIXELS, f32::from(by.y) / PIXELS),
    };
    // Shift turns it sideways for lists. In a game it's held to sneak.
    match shift {
        true => (0., f64::from(-x - y)),
        false => (f64::from(-x), f64::from(-y)),
    }
}

fn modifiers(masks: &ModifierMasks) -> Input {
    Input::Modifiers {
        held: masks.held,
        latched: masks.latched,
        locked: masks.locked,
        layout: masks.layout,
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

#[cfg(test)]
mod tests {
    use super::scrolled;
    use skaera::{ScrollDelta, point, px};

    #[test]
    fn a_step_of_a_wheel_is_one_for_the_game() {
        let lines = |x, y| ScrollDelta::Lines(point(x, y));
        assert_eq!(scrolled(lines(0., -3.), false), (0., 1.));
        assert_eq!(scrolled(lines(-3., 0.), false), (1., 0.));
        // While sneaking, too.
        assert_eq!(scrolled(lines(-3., 0.), true), (0., 1.));
        let pixels = ScrollDelta::Pixels(point(px(0.), px(15.)));
        assert_eq!(scrolled(pixels, false), (0., -0.5));
    }
}
