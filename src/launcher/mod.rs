//! The window: a page to play from, each installation's own page, and the
//! game itself, which fills the window when it's played.
//!
//! This part is what the window knows and what changes it. What it looks
//! like is in `home`, `page` (an installation's), `dialogs` and `game`.

mod crash;
mod dialogs;
mod downloads;
#[cfg(target_os = "linux")]
mod game;
mod grow;
mod home;
#[cfg(target_os = "ios")]
mod ios;
mod loading;
mod looks;
mod mods;
mod numbers;
mod page;
mod pictures;
pub mod settings;
mod share;
mod signin;
mod skins;
mod stands;
#[cfg(test)]
mod tests;
mod trouble;
mod waits;
mod worlds;

use crate::blocks::free;
use crate::finds::{About, Newer, Reach, Sent, Task};
use crate::holds::{AllHolds, Change, Done, Transfer, Undo, View};
use crate::screenshots::Screenshot;
use crate::settings::Settings;
use crate::work::{Ask, News, Wanted};
use async_channel::{Receiver, Sender};
use crash::Crashed;
use frogspawn_core::Error;
use frogspawn_core::fetch::Progress;
use frogspawn_core::installation::{self, Installation, free_name};
use frogspawn_core::launch::Place;
use frogspawn_core::loader::{Kind, Loader, Offered};
use frogspawn_core::modrinth::Sort;
use frogspawn_core::mods::Added;
use frogspawn_core::storage::Storage;
use frogspawn_core::store::Store;
use frogspawn_core::version::is_snapshot;
use frogspawn_core::worlds::{Backup, Mode, Server, is_address};
#[cfg(target_os = "linux")]
use frogspawn_sound::Sense;
#[cfg(target_os = "linux")]
use game::Game;
use grow::Places;
use mods::{Arrived, Finds, Job};
#[cfg(test)]
pub use numbers::icons;
pub use signin::Step;
use signin::{First, Signing};
use skaera::widgets::focus::{FocusPlace, Ring};
use skaera::widgets::motion::{self, Presence, layer};
use skaera::widgets::navigation::SwipeState;
use skaera::widgets::navigation::breakpoints;
use skaera::widgets::style::{radius, text};
use skaera::widgets::toast::{ToastAction, ToastId};
use skaera::widgets::{
    Button, LazyRows, NavigationView, ScrollBar, ScrolledWindow, Style, TextInput, TextInputEvent,
    Toast, ToastOverlay, Toasts, window,
};
use skaera::{
    AnyElement, App, Context, Div, ElementId, Entity, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, ModifierMasks, ModifiersChangedEvent, ScrollHandle, SharedString, Stateful,
    UniformListScrollHandle, Window, div, kept, prelude::*, px,
};
use skins::{Drawn, Figure};
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// The pages the header's tabs show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tab {
    Play,
    Screenshots,
    Skins,
}

/// A page over the one to play from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Page {
    /// By its id.
    Installation(String),
    /// Its installation's id and its folder.
    World(String, String),
    /// Its installation's id and its address.
    Server(String, String),
    /// Where mods for the installation are found.
    Browse(String),
    /// Where mod packs are.
    Packs,
    /// One mod or pack, for an installation: its project on Modrinth, or its
    /// file.
    Project(Option<String>, String),
}

/// What an installation's page shows under its picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pane {
    Mods,
    Looks,
    Holds,
    Settings,
}

/// What a world can be when it's made.
const MODES: [Mode; 3] = [Mode::Survival, Mode::Creative, Mode::Hardcore];

/// The dialog that's open.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Open {
    /// The kinds of new installation there are.
    Add,
    NewInstallation,
    NewHorizon,
    /// Another version, or another mod loader, for an installation.
    Version(String),
    Loader(String),
    /// Something new can't be used with something that's there.
    Clash {
        release_id: Option<String>,
        of: String,
        project: String,
        sort: Sort,
        name: String,
        with: Box<Added>,
    },
    /// An installation's name and block, by its id.
    Edit(String),
    NewWorld,
    AddServer,
    /// A world, by its installation and folder, back to one of its backups.
    GoBack(String, String, Backup),
    TransferWorld(Transfer, String, String),
    Microsoft,
    OfflineAccount,
    /// Microsoft signed them out: this is played once they're back.
    Again(String, Place),
    /// The window was closed with a game open.
    #[cfg(target_os = "linux")]
    Leave,
    /// The game that was open stopped by itself.
    Crashed,
    /// What it said as it did.
    Report,
    /// The game doesn't answer.
    #[cfg(target_os = "linux")]
    Frozen,
    /// Whether the open game may use this.
    #[cfg(target_os = "linux")]
    Uses(Sense),
    /// An installation to send, by its id.
    Send(String),
    /// What a friend sent is newer than what's here.
    Newer(Box<Sent>),
    /// Some of its mods won't work, asked before it's played.
    /// With what's wrong, by file, name and why.
    Trouble(String, Place, Vec<(String, String, String)>),
    /// A screenshot, large.
    Screenshot(PathBuf),
    Shortcuts,
    About,
    Settings,
}

/// The versions there are to choose from.
enum Versions {
    Asked,
    Known(Vec<String>),
    Unknown(String),
}

/// The newest finished one.
fn newest(versions: &[String]) -> Option<String> {
    versions.iter().find(|id| !is_snapshot(id)).cloned()
}

/// A version and a loader, the files of the mods that won't work with them,
/// and those nobody can tell of.
struct LeftOut {
    of: String,
    version: String,
    loader: Option<Loader>,
    files: Vec<String>,
    unsure: Vec<String>,
}

/// How many deletions whose messages wait to be shown can be taken back.
const UNDOS: usize = 50;

#[derive(Default)]
struct PendingChange {
    called: Option<&'static str>,
    copies_installation: bool,
    destination: Option<String>,
}

pub struct Launcher {
    #[cfg(target_os = "ios")]
    starting: Option<ios::Launch>,
    #[cfg(target_os = "ios")]
    runtime: Option<crate::horizon::Runtime>,
    /// How much news there has been.
    heard: u64,
    store: Store,
    horizon_available: bool,
    settings: Settings,
    asks: Sender<Ask>,
    /// The installations, the last played first.
    all: Vec<Installation>,
    versions: Versions,
    /// How far those being downloaded have got, by id, and why others stopped.
    getting: HashMap<String, Arc<Progress>>,
    stopped: HashMap<String, String>,
    tab: Tab,
    /// The screenshots, the newest first, once they're known, and the
    /// installation whose alone are shown.
    shots: Option<Vec<Screenshot>>,
    shots_of: Option<String>,
    shot_order: Vec<usize>,
    viewer_at: usize,
    shots_rows: LazyRows,
    page_rows: LazyRows,
    found_rows: LazyRows,
    shots_scroll: Scroller,
    shots_focus: FocusHandle,
    /// The one the keyboard is on.
    shots_at: usize,
    shot_columns: usize,
    viewer: skaera::widgets::picture::PictureView,
    film: skaera::widgets::filmstrip::Filmstrip,
    shot_pages: skaera::widgets::PagerState,
    shot_menu: Option<pictures::Target>,
    shot_popup: Option<pictures::ViewerPopup>,
    shot_bounds: std::rc::Rc<std::cell::RefCell<HashMap<usize, skaera::Bounds<skaera::Pixels>>>>,
    /// The pages open over the one to play from, the one shown last.
    pages: Vec<Page>,
    pane: Pane,
    /// The page left, while they move, and whether it was under the new one.
    left: Option<Left>,
    /// Where the keyboard was on what each of them opened over.
    were: Vec<Option<FocusPlace>>,
    /// What the keyboard is on next, once the page shown is drawn.
    next: Option<Next>,
    /// Whether the first page is yet to say what the keyboard starts on.
    starts: Cell<bool>,
    /// The pictures that pages grow out of.
    places: Places,
    holds: AllHolds,
    /// Whether those are read, which the first page comes with.
    read: bool,
    /// What's downloading, and what couldn't be.
    jobs: Vec<Job>,
    /// What was just put in: its bar goes to its end first.
    arrived: Vec<Arrived>,
    last_job: u64,
    finds: Finds,
    words: Entity<TextInput>,
    /// Pictures from Modrinth, by address: nothing till they're here.
    pictures: HashMap<String, Option<View>>,
    abouts: HashMap<String, Option<Result<About, String>>>,
    /// What's newer for each installation, once it's known.
    newer: HashMap<String, Option<Newer>>,
    /// What the mods of the installation in a dialog go with, and the
    /// loaders there are.
    reach: Option<Result<(Reach, Offered), String>>,
    /// What a version and a loader would leave out.
    left_out: Option<LeftOut>,
    kind: Kind,
    figure: Entity<Figure>,
    drawn: Drawn,
    own_skins: Vec<String>,
    own_capes: Vec<String>,
    verified: bool,
    signing: Signing,
    first: First,
    /// Stops the signing in that's under way.
    signs: Option<Arc<Progress>>,
    /// What takes back the last thing deleted, while its message shows.
    undo: VecDeque<(ToastId, Undo)>,
    /// What says that a change to an installation is under way.
    under_way: HashMap<String, ToastId>,
    /// What was taken back while its installation was played, till it isn’t.
    undo_after: Vec<(Installation, Undo)>,
    /// What others see of each account's cape while another's asked for, by
    /// who it is.
    capes_seen: HashMap<String, skins::Seen>,
    cape_watch: Option<skaera::Task<()>>,
    checking_capes: std::collections::HashSet<String>,
    /// Why the last game stopped, and what's played once a change that may
    /// mend it is made.
    crashed: Option<Crashed>,
    then_play: Option<(u64, String, Place)>,
    /// Dialogs that show themselves, once nothing else is in the way.
    waiting: VecDeque<Open>,
    /// Whether [`Launcher::watch`] is at it.
    watching: Cell<bool>,
    /// Whether the window is as narrow as a phone's.
    phone: bool,
    /// The mods each was played with though they won't work, by file.
    dared: HashMap<String, Vec<String>>,
    /// What those waiting for a version still wait for.
    waits: HashMap<String, Vec<String>>,
    /// Whether the worlds go to a friend too.
    with_worlds: bool,
    /// Whether the version chosen is for a copy, and what's done with that
    /// once it's made.
    on_copy: bool,
    /// Those a copy is being made of, and what's to be changed in the copy.
    copying: HashMap<String, Option<(String, Task)>>,
    /// The changes to each installation that are still to be made, in order.
    changes: HashMap<String, VecDeque<PendingChange>>,
    /// How many of its choices each installation is still to keep.
    choosing: HashMap<String, usize>,
    /// The page of the settings that's shown, and how large everything is.
    settings_page: usize,
    kept: Option<(Storage, u64)>,
    /// Closing as soon as what was played is backed up.
    quitting: bool,
    swipe: SwipeState,
    #[cfg(target_os = "linux")]
    game: Option<Game>,
    /// The one that's closed, on its way back into the page.
    #[cfg(target_os = "linux")]
    gone: Option<Game>,
    /// What was played last since the launcher opened, and when it closed.
    played: Option<(String, Place, u64)>,
    open: Option<Open>,
    dialog: Presence<Open>,
    /// What's typed and chosen in a dialog.
    name: Entity<TextInput>,
    search: Entity<TextInput>,
    address: Entity<TextInput>,
    address_refused: Option<&'static str>,
    mode: Mode,
    /// The installation chosen in a dialog, or a new one.
    with: Option<String>,
    version: Option<String>,
    block: &'static str,
    refused: Option<&'static str>,
    toasts: Entity<Toasts>,
    /// Num Lock and the like, for a game that begins later.
    masks: ModifierMasks,
    ring: Ring,
    surface: FocusHandle,
    home_scroll: Scroller,
    page_scroll: Scroller,
    spot_scroll: Scroller,
    browse_scroll: Scroller,
    skins_scroll: Scroller,
    settings_scroll: Scroller,
    versions_scroll: Scroller,
    versions_rows: LazyRows,
    report_scroll: Scroller,
    downloads_scroll: Scroller,
    blocks_scroll: UniformListScrollHandle,
    blocks_bar: ScrollBar,
    look_menu: Option<skins::Removal>,
    skins_grid: skins::Choices,
    capes_grid: skins::Choices,
    blocks_focus: FocusHandle,
}

impl Launcher {
    pub fn new(
        store: Store,
        asks: Sender<Ask>,
        news: Receiver<News>,
        holds: Option<AllHolds>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Those with their name over them say it to a screen reader alone.
        let field = |name: &'static str, over: bool, cx: &mut Context<Self>| {
            let hint = if over { "" } else { name };
            let field = cx.new(|cx| TextInput::new("", hint, cx).label(name));
            cx.observe(&field, |_, _, cx| cx.notify()).detach();
            field
        };
        let name = field("Name", true, cx);
        cx.subscribe_in(&name, window, |launcher, _, event, window, cx| {
            match event {
                TextInputEvent::Submitted => launcher.agree(window, cx),
                TextInputEvent::Cancelled => launcher.close_dialog(),
                _ => launcher.refused = None,
            }
            cx.notify();
        })
        .detach();
        let search = field("Search blocks", false, cx);
        cx.subscribe(&search, |launcher, field, event, cx| {
            if matches!(event, TextInputEvent::Cancelled) {
                match field.read(cx).text().is_empty() {
                    true => launcher.close_dialog(),
                    false => field.update(cx, |field, cx| field.clear(cx)),
                }
            }
            cx.notify();
        })
        .detach();
        let words = field("Search Modrinth", false, cx);
        cx.subscribe_in(&words, window, |launcher, _, event, window, cx| {
            match event {
                TextInputEvent::Submitted => launcher.seek(false, cx),
                TextInputEvent::Cancelled => {
                    match launcher.words.read(cx).text().is_empty() {
                        true => launcher.back(window),
                        false => launcher.words.update(cx, |words, cx| words.clear(cx)),
                    }
                    launcher.seek(false, cx);
                }
                _ => launcher.seek(true, cx),
            }
            cx.notify();
        })
        .detach();
        let address = field("Address", true, cx);
        cx.subscribe_in(&address, window, |launcher, _, event, window, cx| {
            match event {
                TextInputEvent::Submitted => launcher.agree(window, cx),
                TextInputEvent::Cancelled => launcher.close_dialog(),
                _ => launcher.address_refused = None,
            }
            cx.notify();
        })
        .detach();
        cx.spawn_in(window, async move |launcher, cx| {
            while let Ok(news) = news.recv().await {
                let heard = launcher.update_in(cx, |launcher, window, cx| {
                    // Reopening Screenshots refreshes the directory in the background.
                    // An identical result should not invalidate every page mid-transition.
                    if let News::Screenshots(shots) = &news
                        && launcher.shots.as_ref() == Some(shots)
                    {
                        return;
                    }
                    #[cfg(target_os = "linux")]
                    let Some(news) = launcher.next_picture(news, window) else {
                        return;
                    };
                    {
                        launcher.hear(news, window, cx);
                        cx.notify();
                    }
                });
                if heard.is_err() {
                    return;
                }
            }
        })
        .detach();
        #[cfg(target_os = "linux")]
        {
            let launcher = cx.entity().downgrade();
            window.on_window_should_close(cx, move |_, cx| {
                launcher
                    .update(cx, |launcher, cx| {
                        cx.notify();
                        launcher.may_close(cx)
                    })
                    .unwrap_or(true)
            });
            cx.observe_window_activation(window, |launcher, window, _| launcher.tell_focus(window))
                .detach();
        }
        let ring = Ring::default();
        ring.follow_focus(true);
        let surface = cx.focus_handle();
        window.focus(&surface);
        let mut launcher = Launcher {
            #[cfg(target_os = "ios")]
            starting: None,
            #[cfg(target_os = "ios")]
            runtime: None,
            settings: Settings::read(&store),
            all: Vec::new(),
            versions: Versions::Asked,
            asks,
            getting: HashMap::new(),
            stopped: HashMap::new(),
            tab: Tab::Play,
            shots: None,
            shots_of: None,
            shot_order: Vec::new(),
            viewer_at: 0,
            shots_rows: LazyRows::default(),
            page_rows: LazyRows::default(),
            found_rows: LazyRows::default(),
            shots_scroll: Scroller::default(),
            shots_focus: cx.focus_handle().tab_stop(true),
            shots_at: 0,
            shot_columns: 2,
            viewer: Default::default(),
            film: Default::default(),
            shot_pages: Default::default(),
            shot_menu: None,
            shot_popup: None,
            shot_bounds: Default::default(),
            pages: Vec::new(),
            pane: Pane::Holds,
            left: None,
            were: Vec::new(),
            next: None,
            starts: Cell::new(true),
            places: Places::default(),
            heard: 0,
            holds: AllHolds::new(),
            read: false,
            jobs: Vec::new(),
            arrived: Vec::new(),
            last_job: 0,
            finds: Finds::default(),
            words,
            pictures: HashMap::new(),
            abouts: HashMap::new(),
            newer: HashMap::new(),
            reach: None,
            left_out: None,
            kind: Kind::Fabric,
            figure: cx.new(Figure::new),
            drawn: Drawn::default(),
            own_skins: Vec::new(),
            own_capes: Vec::new(),
            verified: frogspawn_core::signin::verified_here(&store),
            signing: Signing::Not,
            first: First::default(),
            signs: None,
            undo: VecDeque::new(),
            undo_after: Vec::new(),
            crashed: None,
            then_play: None,
            waiting: VecDeque::new(),
            watching: Cell::new(false),
            phone: false,
            capes_seen: HashMap::new(),
            cape_watch: None,
            checking_capes: Default::default(),
            dared: HashMap::new(),
            waits: HashMap::new(),
            with_worlds: false,
            on_copy: false,
            copying: HashMap::new(),
            changes: HashMap::new(),
            under_way: HashMap::new(),
            choosing: HashMap::new(),
            settings_page: 0,
            kept: None,
            quitting: false,
            swipe: SwipeState::default(),
            #[cfg(target_os = "linux")]
            game: None,
            #[cfg(target_os = "linux")]
            gone: None,
            played: None,
            open: None,
            dialog: Presence::default(),
            name,
            search,
            address,
            address_refused: None,
            mode: Mode::Survival,
            with: None,
            version: None,
            block: "",
            refused: None,
            masks: ModifierMasks::default(),
            toasts: cx.new(|_| Toasts::new(Duration::from_secs(6))),
            ring,
            surface,
            home_scroll: Scroller::default(),
            page_scroll: Scroller::default(),
            spot_scroll: Scroller::default(),
            browse_scroll: Scroller::default(),
            skins_scroll: Scroller::default(),
            settings_scroll: Scroller::default(),
            versions_scroll: Scroller::default(),
            versions_rows: LazyRows::default(),
            report_scroll: Scroller::default(),
            downloads_scroll: Scroller::default(),
            blocks_scroll: UniformListScrollHandle::new(),
            blocks_bar: ScrollBar::default(),
            look_menu: None,
            skins_grid: skins::Choices::new(cx),
            capes_grid: skins::Choices::new(cx),
            blocks_focus: cx.focus_handle().tab_stop(true),
            horizon_available: crate::horizon::available(),
            store,
        };
        #[cfg(target_os = "ios")]
        if launcher.settings.accounts.is_empty() {
            launcher
                .settings
                .accounts
                .push(crate::settings::Account::default());
            launcher.settings.me = 0;
        }
        match crate::installations(&launcher.store) {
            Ok(all) => launcher.all = all,
            Err(error) => launcher.fail("Your installations can’t be read", error, cx),
        }
        settings::limit(&launcher.settings);
        Style::follow_window(window, cx);
        cx.observe_window_appearance(window, |_, window, cx| Style::follow_window(window, cx))
            .detach();
        cx.observe_global::<Style>(|_, cx| cx.notify()).detach();
        #[cfg(target_os = "linux")]
        launcher.ask(Ask::Versions);
        if let Some(holds) = holds {
            launcher.hear(News::Holds(holds), window, cx);
        }
        launcher.ask_looks();
        launcher.refresh_capes();
        for one in &launcher.all {
            launcher.look_whether_ready(&one.id);
        }
        let ids = launcher.settings.accounts.iter();
        launcher.ask(Ask::Tidy(
            ids.filter_map(|one| one.member.clone()).collect(),
        ));
        launcher
    }

    /// The settings, kept.
    fn keep_settings(&self) {
        let kept = Ask::Keep(self.store.settings(), self.settings.written());
        self.ask(kept);
    }

    fn ask(&self, ask: Ask) {
        let _ = self.asks.try_send(ask);
    }

    fn fail(&self, what: impl Into<SharedString>, why: impl ToString, cx: &mut Context<Self>) {
        let why = why.to_string();
        let full = why == Error::Full.to_string();
        let mut toast = Toast::new(what).detail(why).failed().stays();
        // There's room to be made there.
        if full {
            toast = toast.action("storage", "Storage");
        }
        self.toasts.update(cx, |toasts, cx| toasts.queue(toast, cx));
    }

    fn one(&self, id: &str) -> Option<&Installation> {
        self.all.iter().find(|one| one.id == id)
    }

    /// The game that's open, once it shows itself: until then the page it was
    /// opened from stays as it was, for Cancel to go back to.
    #[cfg(target_os = "linux")]
    fn open_game(&self) -> Option<&Game> {
        self.game.as_ref().filter(|game| !game.is_starting())
    }

    /// Whether `id` is the game that's open.
    #[cfg(target_os = "linux")]
    fn plays(&self, id: &str) -> bool {
        self.game.as_ref().is_some_and(|game| game.id == id)
    }

    /// The oldest of the changes to `id` is over: which it was.
    fn changed(&mut self, id: &str) -> Option<PendingChange> {
        let going = self.changes.get_mut(id)?;
        let done = going.pop_front();
        if going.is_empty() {
            self.changes.remove(id);
        }
        done
    }

    /// Whether `id` can be changed now: it isn't open, or being changed.
    fn free(&self, id: &str) -> bool {
        !self.plays(id) && !self.busy(id)
    }

    /// The same, and says so if it can't.
    fn can_change(&self, id: &str, cx: &mut Context<Self>) -> bool {
        // Deleted meanwhile.
        let Some(name) = self.one(id).map(|one| &one.name) else {
            return false;
        };
        let words = if self.plays(id) {
            format!("Close {name} first")
        } else if self.busy(id) || self.getting.contains_key(id) {
            format!("{name} is still being changed")
        } else {
            return true;
        };
        self.say(words, cx);
        false
    }

    /// Shows a dialog nobody asked for: at once, or once nothing else is
    /// open.
    fn show_next(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.waiting.push_back(open);
        self.show_waiting(window, cx);
    }

    fn show_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.open.is_some() {
            return;
        }
        // What the game asks for is asked while it's played, and the rest
        // once it isn't.
        #[cfg(target_os = "linux")]
        let plays = self.game.is_some();
        #[cfg(target_os = "ios")]
        let next = Some(0);
        #[cfg(target_os = "linux")]
        let next = self
            .waiting
            .iter()
            .position(|next| matches!(next, Open::Uses(_)) == plays);
        if let Some(next) = next.and_then(|at| self.waiting.remove(at)) {
            self.show_dialog(next, window, cx);
        }
    }

    /// A change to the installation `id`, kept.
    fn change(&mut self, id: &str, cx: &mut Context<Self>, change: impl FnOnce(&mut Installation)) {
        let Some(one) = self.all.iter_mut().find(|one| one.id == id) else {
            return;
        };
        change(one);
        let one = one.clone();
        self.keep(&one, cx);
    }

    fn keep(&mut self, one: &Installation, cx: &mut Context<Self>) {
        match installation::written(&self.store, one) {
            Ok((path, bytes)) => self.ask(Ask::Keep(path, bytes)),
            Err(error) => self.fail("That couldn’t be saved", error, cx),
        }
    }

    /// For [`Launcher::still`], where all of it is made at once.
    fn same(&self, style: &Style) -> Still {
        (self.heard, style.clone(), 0)
    }

    /// Where it has a long list, of which only what's near in what `scroll`
    /// scrolls is made.
    fn same_near(&self, scroll: &Scroller, style: &Style) -> Still {
        (self.heard, style.clone(), scroll.about())
    }

    /// A part of a page that `build` makes: only when it has to be, as it's
    /// drawn from a recording while the page scrolls and it's the `same`.
    fn still(
        cx: &Context<Self>,
        id: &'static str,
        same: Still,
        build: impl FnOnce(&mut Self, &Style, &mut Window, &mut Context<Self>) -> AnyElement + 'static,
    ) -> AnyElement {
        let launcher = cx.entity();
        let style = same.1.clone();
        kept(id, same, move |window, cx| {
            launcher.update(cx, |launcher, cx| build(launcher, &style, window, cx))
        })
        .fits()
        .w_full()
        .flex_none()
        .into_any_element()
    }

    /// A row of a long list in a [`Launcher::still`], likewise.
    fn still_in<K: PartialEq + 'static>(
        cx: &Context<Self>,
        id: impl Into<ElementId>,
        same: K,
        style: &Style,
        build: impl FnOnce(&Self, &Style, &mut Context<Self>) -> AnyElement + 'static,
    ) -> AnyElement {
        let (launcher, style) = (cx.entity(), style.clone());
        kept(id, same, move |_, cx| {
            launcher.update(cx, |launcher, cx| build(launcher, &style, cx))
        })
        .fits()
        .w_full()
        .flex_none()
        .into_any_element()
    }

    fn hear(&mut self, news: News, window: &mut Window, cx: &mut Context<Self>) {
        // Only a page of them, which is in a dialog, waits for these.
        if matches!(news, News::Blocks) && self.open.is_none() {
            return;
        }
        self.heard += 1;
        match news {
            News::Blocks => {}
            News::Versions(Ok(versions)) => {
                if self.version.is_none() {
                    self.version = newest(&versions);
                }
                self.versions = Versions::Known(versions);
            }
            News::Versions(Err(why)) => self.versions = Versions::Unknown(why),
            News::Ready(id, done) => self.got_ready(id, done, window, cx),
            News::Waits(id, version, names) => self.waited(id, &version, names, window, cx),
            News::Sent(Ok(sent)) => self.got_sent(sent, window, cx),
            News::Sent(Err(why)) => self.fail("It couldn’t be opened", why, cx),
            News::Crash(id, crash) => self.explain(&id, crash, window, cx),
            News::Storage(kept, free) => self.kept = Some((kept, free)),
            #[cfg(target_os = "ios")]
            News::Returned(fps, thermal) => {
                if fps > 0 {
                    let state = match thermal {
                        0 => "nominal",
                        1 => "fair",
                        2 => "serious",
                        3 => "critical",
                        _ => "unknown",
                    };
                    let toast = Toast::new(format!("{fps} FPS average"))
                        .detail(format!("Thermal state at exit: {state}"));
                    self.toasts.update(cx, |toasts, cx| toasts.queue(toast, cx));
                }
                if let Some(id) = self.returned(window, cx) {
                    self.look_at(&id);
                    self.ask(Ask::Screenshots);
                }
                cx.notify();
            }
            #[cfg(target_os = "ios")]
            News::Launch(ticket, one, account, profile) => {
                self.prepared(ticket, one, account, profile, cx);
            }
            #[cfg(target_os = "linux")]
            News::Preparing(which, fraction) => {
                if self.is_open(&which)
                    && let Some(game) = self.game.as_mut()
                {
                    game.preparing = Some(fraction);
                }
            }
            #[cfg(target_os = "linux")]
            News::Opened(which, stage) if self.is_open(&which) => self.opened(stage, window),
            #[cfg(target_os = "linux")]
            News::Wants(which, sense) if self.is_open(&which) => self.wants(sense),
            #[cfg(target_os = "linux")]
            News::Link(which, link) if self.is_open(&which) => self.follow_link(&link, cx),
            #[cfg(target_os = "linux")]
            News::Game(which, event) if self.is_open(&which) => {
                self.game_says(event, window, cx);
            }
            // Of a game that's over: another may be open by now.
            #[cfg(target_os = "linux")]
            News::Opened(..) | News::Wants(..) | News::Link(..) | News::Game(..) => {}
            #[cfg(target_os = "linux")]
            News::Ended(which, ended) => {
                // One that was cancelled before it began is gone already.
                if self.is_open(&which) {
                    self.ended(ended, window, cx);
                }
            }
            News::Screenshots(shots) => {
                if self.shots.as_ref() != Some(&shots) {
                    self.film.reset();
                    if let Some(Open::Screenshot(path)) = &self.open
                        && !shots.iter().any(|shot| &shot.path == path)
                    {
                        self.close_dialog();
                    }
                }
                if !self
                    .all
                    .iter()
                    .any(|one| Some(&one.id) == self.shots_of.as_ref())
                {
                    self.shots_of = None;
                }
                self.shots = Some(shots);
                self.index_shots();
            }
            News::Holds(mut holds) => {
                for id in self.choosing.keys() {
                    if let (Some(held), Some(shown)) = (holds.get_mut(id), self.holds.get(id)) {
                        held.mods.clone_from(&shown.mods);
                    }
                }
                let icons = holds.values().flat_map(|holds| &holds.mods);
                let icons = icons.filter_map(|added| added.from.as_ref()?.icon.clone());
                let icons: Vec<String> = icons.collect();
                self.want_pictures(icons);
                self.hold_all(holds);
            }
            News::Found(search, results) => self.found(&search, results, cx),
            News::About(key, about) => self.heard_about(key, about),
            News::Picture(url, Some(view)) => {
                self.pictures.insert(url, Some(view));
            }
            // It's asked for again the next time it's to be shown.
            News::Picture(url, None) => {
                self.pictures.remove(&url);
            }
            News::Stands(now) => self.stands(now),
            News::Tasked(number, outcome) => self.tasked(number, outcome, window, cx),
            News::Made(number, one) => self.made(number, one, window),
            News::Newer(id, Ok(newer)) => {
                self.newer.insert(id, Some(newer));
            }
            // Asked again the next time its page is opened.
            News::Newer(id, Err(_)) => {
                self.newer.remove(&id);
            }
            News::Reach(id, reach) => {
                if matches!(&self.open, Some(Open::Version(of) | Open::Loader(of)) if *of == id) {
                    self.reach = Some(reach);
                    self.weigh();
                }
            }
            News::LeftOut(of, version, loader, out) => {
                // Another may have been chosen since.
                let open = matches!(&self.open,
                    Some(Open::Version(id) | Open::Loader(id)) if *id == of);
                if open && self.moves_to() == Some((version.clone(), loader.clone())) {
                    match out {
                        Ok((files, unsure)) => {
                            self.left_out = Some(LeftOut {
                                of,
                                version,
                                loader,
                                files,
                                unsure,
                            });
                        }
                        Err(why) => self.fail("What works with it isn’t known", why, cx),
                    }
                }
            }
            News::SignIn(of, step) => self.signing_says(&of, step, window, cx),
            #[cfg(target_os = "linux")]
            News::SignedOut => self.signed_out(),
            News::Capes(id, capes) => {
                self.checking_capes.remove(&id);
                if let Some(capes) = capes {
                    self.received_capes(&id, capes, cx);
                }
            }
            News::Looks(skins, capes) => {
                (self.own_skins, self.own_capes) = (skins, capes);
                self.drawn.try_again();
                self.draw_looks(cx);
                self.figure.update(cx, |figure, cx| figure.look_again(cx));
                self.dress(cx);
            }
            News::Shown(kind, member, shown) => {
                if kind == frogspawn_core::skins::Kind::Cape {
                    self.cape_told(&member, shown.is_ok(), cx);
                }
                if let Err(why) = shown {
                    let what = match kind {
                        frogspawn_core::skins::Kind::Skin => "Others still see your old skin",
                        frogspawn_core::skins::Kind::Cape => "Others still see your old cape",
                    };
                    self.fail(what, why, cx);
                }
            }
            News::UnderWay(id, words) => {
                // Its game says so itself, as it waits to begin.
                let words = words.filter(|_| !self.plays(&id));
                let toast = words.map(|words| Toast::new(words).stays().closes(false));
                let was = self.under_way.remove(&id);
                let now = self.toasts.update(cx, |toasts, cx| {
                    if let Some(was) = was {
                        toasts.dismiss(was, cx);
                    }
                    toast.map(|toast| toasts.queue(toast, cx))
                });
                self.under_way.extend(now.map(|now| (id, now)));
            }
            News::LookAdded(kind, added) => self.look_added(kind, added, cx),
            News::Changed(of, Ok(done)) => {
                self.changed(&of);
                match done {
                    Done::Quietly => {}
                    Done::Chosen(id) => {
                        if let Some(left) = self.choosing.get_mut(&id) {
                            *left -= 1;
                            if *left == 0 {
                                self.choosing.remove(&id);
                                self.look_whether_ready(&id);
                            }
                        }
                    }
                    Done::Say(words) => self.say(words, cx),
                    Done::Moved {
                        original,
                        installation,
                        folder,
                        words,
                    } => {
                        let page = Page::World(of.clone(), original);
                        if self.pages.last() == Some(&page) {
                            self.back_for_good(&page, window);
                            self.go(Page::World(installation, folder), window, cx);
                        }
                        self.say(words, cx);
                    }
                    Done::Added(words) => {
                        self.say(words, cx);
                        // Modrinth may know it.
                        self.look_for_newer(&of);
                        self.look_whether_ready(&of);
                    }
                    Done::Made(one) => self.copied(&of, one, window, cx),
                    Done::Back(one) => {
                        self.all.push(one);
                        installation::sort(&mut self.all);
                    }
                    Done::Deleted(words, undo) => {
                        self.deleted(words, undo, cx);
                        self.look_whether_ready(&of);
                    }
                }
            }
            News::Changed(of, Err(why)) => {
                if self
                    .changed(&of)
                    .is_some_and(|change| change.copies_installation)
                {
                    self.copying.remove(&of);
                }
                // What’s shown may not be so.
                for id in std::mem::take(&mut self.choosing).into_keys() {
                    self.look_at(&id);
                }
                self.fail("That didn’t work", why, cx);
            }
            News::NotKept(why) => self.fail("That couldn’t be saved", why, cx),
            News::NotDeleted(one, why) => {
                self.changed(&one.id);
                let id = one.id.clone();
                self.all.push(one);
                installation::sort(&mut self.all);
                self.look_at(&id);
                self.fail("It couldn’t be deleted", why, cx);
            }
        }
    }

    /// Downloads all `id` needs, telling how far it's got as it goes.
    fn get_ready(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(one) = self.one(id).cloned() else {
            return;
        };
        if one.horizon {
            return;
        }
        self.stopped.remove(id);
        // Still being made from a pack: that goes on.
        if one.coming.is_some() {
            let name = one.name.clone();
            self.begin_pack(None, Wanted::Rest(one), name, cx);
            return;
        }
        let progress = Arc::new(Progress::default());
        self.getting.insert(one.id.clone(), progress.clone());
        self.ask(Ask::GetReady(one, progress));
        self.watch(cx);
    }

    /// Draws what's under way a few times a second, till it's done.
    fn watch(&self, cx: &mut Context<Self>) {
        if self.watching.replace(true) {
            return;
        }
        cx.spawn(async move |launcher, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(200))
                    .await;
                let going = launcher.update(cx, |launcher, cx| {
                    launcher.settle(cx);
                    cx.notify();
                    let going = !launcher.getting.is_empty()
                        || !launcher.arrived.is_empty()
                        || launcher.jobs.iter().any(|job| job.failed.is_none());
                    #[cfg(target_os = "linux")]
                    let going = going || launcher.game.as_ref().is_some_and(Game::is_starting);
                    launcher.watching.set(going);
                    going
                });
                if !matches!(going, Ok(true)) {
                    return;
                }
            }
        })
        .detach();
    }

    /// What's held from now on. A world whose picture is another by now remembers
    /// the one it had, to be seen till the new one can be: there'd be none between.
    fn hold_all(&mut self, holds: AllHolds) {
        self.read = true;
        let player = self.save_id();
        for (id, mut holds) in holds {
            // A read started before switching accounts may finish afterwards.
            if !holds.worlds.is_empty() && holds.player != player {
                self.look_at(&id);
                continue;
            }
            let had = self.holds.remove(&id).map(|had| had.worlds);
            for was in had.unwrap_or_default() {
                let mut worlds = holds.worlds.iter_mut();
                let now = worlds.find(|now| now.world.folder == was.world.folder);
                if let Some(now) = now {
                    now.before = match now.drawn == was.drawn {
                        true => was.before,
                        false => was.drawn,
                    };
                }
            }
            self.holds.insert(id, holds);
        }
    }

    fn save_id(&self) -> Option<String> {
        self.settings
            .account()
            .map(crate::settings::Account::save_id)
    }

    fn refresh_player(&mut self) {
        let player = self.save_id();
        let mut reload = Vec::new();
        for one in &self.all {
            if let Some(held) = self.holds.get_mut(&one.id)
                && !held.worlds.is_empty()
                && held.player != player
            {
                held.player.clone_from(&player);
                for world in &mut held.worlds {
                    *world.numbers = Default::default();
                    world.drawn = None;
                    world.before = None;
                }
                reload.push(one.clone());
            }
        }
        if !reload.is_empty() {
            self.heard += 1;
            self.ask(Ask::Look(reload, player));
        }
    }

    /// What `id` holds, looked at again.
    fn look_at(&self, id: &str) {
        if let Some(one) = self.one(id) {
            self.ask(Ask::Look(vec![one.clone()], self.save_id()));
        }
    }

    /// Opens `page` over the one shown.
    fn go(&mut self, page: Page, window: &mut Window, cx: &App) {
        if self.pages.last() == Some(&page) {
            return;
        }
        self.left = Some(Left {
            page: self.pages.last().cloned(),
            at: self.pages.len(),
            under: true,
            since: motion::now(),
        });
        self.next = self.main_control(&page).map(Next::To);
        match &page {
            Page::Installation(id) => {
                self.pane = Pane::Mods;
                if !self.newer.contains_key(id) {
                    self.look_for_newer(&id.clone());
                }
                self.page_scroll.to_top();
            }
            Page::Browse(_) | Page::Packs => {}
            Page::Project(_, key) => {
                // Asked again, if it couldn’t be told the last time.
                if matches!(self.abouts.get(key), Some(Some(Err(_)))) {
                    self.abouts.remove(key);
                }
                self.spot_scroll.to_top();
            }
            _ => self.spot_scroll.to_top(),
        }
        self.pages.push(page);
        self.were.push(self.ring.place(window, cx));
        window.focus(&self.surface);
    }

    /// What `page` is for, which the keyboard starts on.
    fn main_control(&self, page: &Page) -> Option<&'static str> {
        match page {
            Page::Installation(id) => (!self.getting.contains_key(id)).then_some("play-this"),
            Page::World(id, _) | Page::Server(id, _) => {
                (!self.getting.contains_key(id)).then_some("play-its")
            }
            _ => None,
        }
    }

    /// Back to the page under the one shown.
    fn back(&mut self, window: &mut Window) {
        if let Some(was) = self.pages.pop() {
            self.left = Some(Left {
                page: Some(was),
                at: self.pages.len() + 1,
                under: false,
                since: motion::now(),
            });
            self.next = self.were.pop().flatten().map(Next::Back);
            window.focus(&self.surface);
        }
    }

    /// Back from `page`, which is no more: it isn't under another either.
    fn back_for_good(&mut self, page: &Page, window: &mut Window) {
        self.back(window);
        let mut were = std::mem::take(&mut self.were).into_iter();
        self.pages.retain(|one| {
            let was = were.next().flatten();
            let stays = one != page;
            if stays {
                self.were.push(was);
            }
            stays
        });
    }

    /// Back to the page to play from.
    fn go_home(&mut self, window: &mut Window) {
        self.back(window);
        self.pages.clear();
        self.were.clear();
    }

    /// Says something was deleted, and how to take that back.
    fn deleted(&mut self, words: impl Into<SharedString>, undo: Undo, cx: &mut Context<Self>) {
        let toast = Toast::new(words).action("undo", "Undo");
        let id = self.toasts.update(cx, |toasts, cx| toasts.queue(toast, cx));
        // Those whose messages went long ago can't be taken back any more.
        self.undo.truncate(UNDOS - 1);
        self.undo.push_front((id, undo));
    }

    /// Takes back the deletion the message `toast` tells of.
    fn take_back(&mut self, toast: ToastId, cx: &mut Context<Self>) {
        let at = self.undo.iter().position(|(of, _)| *of == toast);
        let Some((_, undo)) = at.and_then(|at| self.undo.remove(at)) else {
            return;
        };
        let one = match &undo {
            Undo::Account(gone, at) => return self.account_back(gone, *at, cx),
            Undo::Look(kind, id, bytes, who) => {
                self.look_back(*kind, bytes, cx);
                return self.worn_again(*kind, id, who, cx);
            }
            Undo::Installation(one, _)
            | Undo::World(one, ..)
            | Undo::Servers(one, _)
            | Undo::Mods(one, _) => one.clone(),
        };
        // The game wouldn’t have its files change under it.
        match self.plays(&one.id) {
            true => self.undo_after.push((one, undo)),
            false => self.alter(&one, Change::Undo(undo)),
        }
    }

    fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.shot_menu = None;
        if tab != Tab::Skins {
            self.look_menu = None;
            self.cape_watch = None;
        } else if self.tab != tab {
            self.refresh_capes();
            // A cape may arrive, or the service come back, while Skins stays open.
            // Dropping the task on tab change cancels its timer.
            self.cape_watch = Some(cx.spawn(async move |launcher, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_secs(300))
                        .await;
                    if launcher
                        .update(cx, |launcher, _| launcher.refresh_capes())
                        .is_err()
                    {
                        break;
                    }
                }
            }));
            self.figure.update(cx, |figure, cx| figure.open(cx));
        }
        if tab == Tab::Screenshots {
            // Those taken since, too.
            self.ask(Ask::Screenshots);
        }
        self.tab = tab;
    }

    fn show_dialog(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "ios")]
        let open = match open {
            Open::Add | Open::NewInstallation => Open::NewHorizon,
            other => other,
        };
        if matches!(open, Open::Screenshot(_)) {
            self.film.reset();
            self.viewer.reset();
            self.shot_pages.rest();
            self.shot_popup = None;
        }
        self.report_scroll.to_top();
        let typed = match &open {
            Open::NewHorizon => Some(free_name("Rust Edition", &self.all)),
            Open::NewInstallation => {
                if matches!(self.versions, Versions::Unknown(_)) {
                    self.versions = Versions::Asked;
                    self.ask(Ask::Versions);
                }
                // Not one that was chosen for something else.
                self.version = match &self.versions {
                    Versions::Known(versions) => newest(versions),
                    _ => None,
                };
                self.versions_scroll.to_top();
                Some(free_name("My Minecraft", &self.all))
            }
            Open::Edit(id) => {
                let one = self.one(id).cloned();
                self.block = one
                    .as_ref()
                    .map_or("", |one| crate::blocks::block(&one.block).id);
                self.search.update(cx, |search, cx| search.clear(cx));
                one.map(|one| one.name)
            }
            Open::OfflineAccount => Some(String::new()),
            Open::NewWorld => {
                self.mode = Mode::Survival;
                let first = self.can_hold_worlds().next().map(|one| one.id.clone());
                self.with = first;
                Some("New world".to_owned())
            }
            Open::AddServer => {
                self.address.update(cx, |field, cx| field.clear(cx));
                self.address_refused = None;
                let first = self.ready().next().map(|one| one.id.clone());
                self.with = first;
                Some(String::new())
            }
            Open::TransferWorld(_, from, world) => {
                let made = self.world_version(from, world);
                let others = || self.destinations(from);
                let fits = others().find(|one| !self.older(&one.version, &made));
                let other = fits.or_else(|| others().next());
                self.with = other.map(|one| one.id.clone());
                None
            }
            Open::Version(id) | Open::Loader(id) => {
                let one = self.one(id).cloned();
                (self.reach, self.left_out) = (None, None);
                self.on_copy = false;
                if let Some(one) = one {
                    self.version = Some(one.version.clone());
                    self.kind = one.loader.map_or(Kind::Fabric, |loader| loader.kind);
                    let mods = self.holds.get(id).map(|holds| holds.mods.clone());
                    self.ask(Ask::Reach(one.id, mods.unwrap_or_default()));
                }
                self.versions_scroll.to_top();
                None
            }
            _ => None,
        };
        if let Some(typed) = typed {
            self.name.update(cx, |field, cx| {
                field.set_text(typed, cx);
                field.select_all(cx);
            });
            let first = match open {
                Open::AddServer => &self.address,
                _ => &self.name,
            };
            window.focus(&first.focus_handle(cx));
        }
        self.refused = None;
        self.open = Some(open);
    }

    /// The keyboard goes back to what opened it.
    fn close_dialog(&mut self) {
        // The last frame stays visible during dismissal. Reset the strip
        // and immersive state only when opening a new viewer.
        self.film.cancel();
        self.shot_pages.rest();
        self.shot_popup = None;
        if matches!(self.open, Some(Open::Microsoft | Open::Again(..))) {
            self.stop_signing();
        }
        self.open = None;
    }

    /// Asks for the name that's missing, ready to be typed.
    fn nameless(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refused = Some("Give it a name");
        let field = self.name.focus_handle(cx);
        window.focus(&field);
    }

    /// The open form's main button, or Enter in its field.
    fn agree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.name.read(cx).text().trim().to_owned();
        match self.open.clone() {
            Some(Open::NewInstallation | Open::NewHorizon) => {
                let horizon = matches!(self.open, Some(Open::NewHorizon));
                if typed.is_empty() {
                    return self.nameless(window, cx);
                }
                let version = if horizon {
                    if !self.horizon_available {
                        return;
                    }
                    crate::horizon::VERSION.to_owned()
                } else if let Some(version) = self.version.clone() {
                    version
                } else {
                    return;
                };
                let block = if horizon {
                    crate::blocks::for_rust(&self.all)
                } else {
                    free(&self.all)
                };
                match installation::make(&self.store, &typed, block, &version) {
                    Ok(mut one) => {
                        one.horizon = horizon;
                        self.keep(&one, cx);
                        let id = one.id.clone();
                        self.all.insert(0, one);
                        self.get_ready(&id, cx);
                        self.home_scroll.to_top();
                        self.go_home(window);
                    }
                    Err(error) => self.fail("It couldn’t be made", error, cx),
                }
            }
            Some(Open::Version(id) | Open::Loader(id)) => {
                let (Some(one), Some((version, loader))) =
                    (self.one(&id).cloned(), self.moves_to())
                else {
                    return;
                };
                if (&version, &loader) != (&one.version, &one.loader) {
                    let name = match version == one.version {
                        true => "Changing mod loader",
                        false => "Changing version",
                    };
                    let task = Task::Move { version, loader };
                    // The switch for that is only there where something's lost.
                    let style = cx.global::<Style>().clone();
                    if self.on_copy && self.costs(&id, &style).is_some() {
                        self.copy(&id, Some((name.to_owned(), task)));
                    } else {
                        self.pane = Pane::Mods;
                        self.begin(&one, name.to_owned(), task, cx);
                    }
                }
            }
            Some(Open::Edit(id)) => {
                if typed.is_empty() {
                    return self.nameless(window, cx);
                }
                let block = self.block.to_owned();
                self.change(&id, cx, |one| {
                    one.name = typed;
                    one.block = block;
                });
            }
            Some(Open::OfflineAccount) => {
                if !self.can_add_offline_account() {
                    return self.show_dialog(Open::Microsoft, window, cx);
                }
                if typed.is_empty() {
                    return self.nameless(window, cx);
                }
                if !frogspawn_core::launch::is_player_name(&typed) {
                    self.refused = Some("Use 1–16 letters (A–Z), digits or underscores");
                } else if self
                    .settings
                    .accounts
                    .iter()
                    .any(|one| one.name.eq_ignore_ascii_case(&typed))
                {
                    self.refused = Some("That player name is already in use");
                }
                if self.refused.is_some() {
                    return window.focus(&self.name.focus_handle(cx));
                }
                self.settings.accounts.push(crate::settings::Account {
                    name: typed,
                    ..Default::default()
                });
                self.settings.me = self.settings.accounts.len() - 1;
                self.dressed_anew(None, cx);
            }
            Some(Open::NewWorld) => {
                if typed.is_empty() {
                    return self.nameless(window, cx);
                }
                let Some(one) = self.chosen_or_new(cx) else {
                    return;
                };
                self.alter(&one, Change::NewWorld(typed, self.mode));
                self.show_top(window);
            }
            Some(Open::AddServer) => {
                let address = self.address.read(cx).text().trim().to_lowercase();
                let has = |one: &str| {
                    let holds = self.holds.get(one);
                    let servers = holds.map(|holds| &holds.servers[..]).unwrap_or_default();
                    servers.iter().any(|held| held.server.address == address)
                };
                self.address_refused = match address.is_empty() {
                    true => Some("Enter an address"),
                    _ if !is_address(&address) => Some("That isn’t a server address"),
                    _ if self.with.as_deref().is_some_and(has) => {
                        Some("You already have this server")
                    }
                    _ => None,
                };
                if self.address_refused.is_some() {
                    let field = self.address.focus_handle(cx);
                    return window.focus(&field);
                }
                // A game writes its servers down itself.
                if let Some(with) = self.with.clone()
                    && !self.can_change(&with, cx)
                {
                    return;
                }
                let Some(one) = self.chosen_or_new(cx) else {
                    return;
                };
                let name = match typed.is_empty() {
                    true => address.clone(),
                    false => typed,
                };
                self.change(&one.id, cx, |one| {
                    one.added.insert(address.clone(), installation::now());
                });
                self.alter(
                    &one,
                    Change::AddServer(Server {
                        name,
                        address,
                        picture: None,
                    }),
                );
                self.show_top(window);
            }
            Some(Open::TransferWorld(action, from, world)) => {
                let Some(to) = self.with.as_deref() else {
                    return;
                };
                let Some(other) = self.destinations(&from).find(|one| one.id == to).cloned() else {
                    return;
                };
                if !self.can_change(&from, cx) {
                    return;
                }
                if let Some(one) = self.one(&from).cloned() {
                    self.alter(&one, Change::Transfer(action, world, other));
                }
            }
            _ => return,
        }
        self.close_dialog();
    }

    /// The version and the loader chosen in the dialog, once the loaders
    /// there are are known.
    fn moves_to(&self) -> Option<(String, Option<Loader>)> {
        let (Open::Version(id) | Open::Loader(id)) = self.open.as_ref()? else {
            return None;
        };
        let one = self.one(id)?;
        let version = self.version.clone()?;
        let kind = one.loader.as_ref().map(|_| self.kind);
        let loader = match (kind, &self.reach) {
            (None, _) => None,
            // As it is, whatever's newer: only what was chosen changes.
            (Some(kind), _)
                if version == one.version
                    && one.loader.as_ref().is_some_and(|one| one.kind == kind) =>
            {
                one.loader.clone()
            }
            (Some(kind), Some(Ok((_, offered)))) => offered.of(kind, &version),
            _ => return None,
        };
        Some((version, loader))
    }

    /// Asks what the version and the loader chosen would leave out.
    fn weigh(&mut self) {
        let Some((version, loader)) = self.moves_to() else {
            return;
        };
        let (Some(Open::Version(id) | Open::Loader(id)), known) = (&self.open, &self.left_out)
        else {
            return;
        };
        let same = |out: &LeftOut| out.of == *id && out.version == version && out.loader == loader;
        let mods = self.holds.get(id).map(|holds| holds.mods.clone());
        if let Some(mods) = mods.filter(|mods| !mods.is_empty())
            && !known.as_ref().is_some_and(same)
        {
            self.ask(Ask::LeftOut(id.clone(), mods, version, loader));
        }
    }

    /// The installations that are here to play.
    fn ready(&self) -> impl Iterator<Item = &Installation> {
        let ready = |id: &str| !self.getting.contains_key(id) && !self.stopped.contains_key(id);
        self.all.iter().filter(move |one| ready(&one.id))
    }

    fn destinations<'a>(&'a self, from: &'a str) -> impl Iterator<Item = &'a Installation> {
        self.ready()
            .filter(move |one| one.id != from && self.free(&one.id))
    }

    /// Those that can open a world as they start.
    fn can_hold_worlds(&self) -> impl Iterator<Item = &Installation> {
        self.ready()
            .filter(|one| self.holds.get(&one.id).is_some_and(|holds| holds.opens))
    }

    /// The installation chosen in a dialog, or the new one asked for.
    fn chosen_or_new(&mut self, cx: &mut Context<Self>) -> Option<Installation> {
        if let Some(one) = self.with.as_deref().and_then(|id| self.one(id)) {
            return Some(one.clone());
        }
        #[cfg(target_os = "ios")]
        {
            match crate::horizon::make(&self.store, &self.all) {
                Ok(one) => {
                    self.all.insert(0, one.clone());
                    Some(one)
                }
                Err(error) => {
                    self.fail("It couldn’t be made", error, cx);
                    None
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            let newest = match &self.versions {
                Versions::Known(versions) => newest(versions),
                _ => None,
            };
            let Some(newest) = newest else {
                self.fail("It couldn’t be made", "The versions aren’t known yet.", cx);
                return None;
            };
            let name = installation::free_name("Minecraft", &self.all);
            match installation::make(&self.store, &name, free(&self.all), &newest) {
                Ok(one) => {
                    self.keep(&one, cx);
                    self.all.insert(0, one.clone());
                    self.get_ready(&one.id, cx);
                    Some(one)
                }
                Err(error) => {
                    self.fail("It couldn’t be made", error, cx);
                    None
                }
            }
        }
    }

    /// The page to play from, from its top.
    fn show_top(&mut self, window: &mut Window) {
        self.cape_watch = None;
        self.tab = Tab::Play;
        self.home_scroll.to_top();
        self.go_home(window);
    }

    fn delete(&mut self, id: &str, window: &mut Window) {
        if !self.free(id) && !self.getting.contains_key(id) {
            return;
        }
        if let Some(progress) = self.getting.remove(id) {
            progress.stop.store(true, Ordering::Relaxed);
        }
        self.stopped.remove(id);
        if let Some(at) = self.all.iter().position(|one| one.id == id) {
            let one = self.all.remove(at);
            self.jobs.retain(|job| job.of.as_deref() != Some(id));
            // Its worlds' pictures go with it, and are drawn anew if it's back.
            self.holds.remove(id);
            self.newer.remove(id);
            self.waits.remove(id);
            self.dared.remove(id);
            self.changes
                .entry(id.to_owned())
                .or_default()
                .push_back(PendingChange::default());
            self.ask(Ask::Delete(one));
        }
        self.go_home(window);
    }

    /// Whether the window may close now. With a game open it asks first, and
    /// what's still being done is done first. Asked again, it may.
    #[cfg(target_os = "ios")]
    fn may_close(&mut self, _: &mut Context<Self>) -> bool {
        true
    }
    #[cfg(target_os = "linux")]
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.game.is_none() {
            if self.quitting || !self.keeps_open() {
                return true;
            }
            self.quit_when_kept(cx);
            return false;
        }
        // Asked again if they stay: the game only asks once.
        if let Some(uses @ Open::Uses(_)) = self.open.replace(Open::Leave) {
            self.waiting.push_front(uses);
        }
        false
    }

    fn quit(&mut self, cx: &mut Context<Self>) {
        if self.may_close(cx) {
            cx.quit();
        }
        cx.notify();
    }

    /// A handler that changes the launcher.
    fn act<F: Fn(&mut Launcher, &mut Window, &mut Context<Launcher>) + 'static>(
        cx: &Context<Self>,
        act: F,
    ) -> impl Fn(&mut Window, &mut App) + use<F> + 'static {
        let launcher = cx.entity().downgrade();
        move |window, cx| {
            let _ = launcher.update(cx, |launcher, cx| {
                act(launcher, window, cx);
                cx.notify();
            });
        }
    }

    /// `button` with what it does and the focus ring round it.
    fn button(
        &self,
        id: impl Into<SharedString>,
        button: Button,
        style: &Style,
        cx: &Context<Self>,
        act: impl Fn(&mut Launcher, &mut Window, &mut Context<Launcher>) + 'static,
    ) -> Stateful<Div> {
        let act = Self::act(cx, act);
        let corners = button.radius();
        let button = button
            .on_click(move |_, window, cx| act(window, cx))
            .build(style);
        self.ring
            .control(button, skaera::ElementId::Name(id.into()), corners, cx)
    }

    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "ios")]
        if self.starting.is_some() {
            if event.keystroke.key == "escape" {
                self.cancel_launch(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.shot_keys(event, window, cx) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        let modifiers = event.keystroke.modifiers;
        #[cfg(target_os = "linux")]
        if game::fills(event) {
            window.toggle_fullscreen();
            cx.stop_propagation();
            return;
        }
        // The pages hear these only once the keyboard is on something in them.
        let back = match event.keystroke.key.as_str() {
            "escape" => !modifiers.modified(),
            "left" => modifiers.alt && !modifiers.control && !modifiers.shift,
            _ => false,
        };
        #[cfg(target_os = "ios")]
        let covered = false;
        #[cfg(target_os = "linux")]
        let covered = self.game.as_ref().is_some_and(Game::is_shown);
        if back && self.open.is_none() && !covered && !self.pages.is_empty() {
            self.back(window);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if back && !covered && self.pages.is_empty() && self.sign_in_back() {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        match event.keystroke.key.as_str() {
            "w" | "q" if !modifiers.shift => self.quit(cx),
            _ if self.open.is_some() || covered => return,
            "1" if self.pages.is_empty() => self.select_tab(0, window, cx),
            "2" if self.pages.is_empty() => self.select_tab(1, window, cx),
            "3" if self.pages.is_empty() => self.select_tab(2, window, cx),
            "n" if !modifiers.shift => self.show_dialog(Open::Add, window, cx),
            "," => self.show_settings(window, cx),
            "?" | "/" => self.show_dialog(Open::Shortcuts, window, cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}

impl Focusable for Launcher {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.surface.clone()
    }
}

impl Render for Launcher {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ring.begin();
        match self.next.take() {
            Some(Next::To(id)) => window.focus(&self.ring.handle(id.into(), cx)),
            Some(Next::Back(place)) => self.ring.give_back(&place, window, cx),
            None => {}
        }
        #[cfg(target_os = "linux")]
        self.follow_origin();
        self.show_waiting(window, cx);
        let style = cx.global::<Style>().clone();
        let floating = window::floating(window);
        window::set_inset(floating, window);
        let picture = matches!(self.open, Some(Open::Screenshot(_)))
            || (self.open.is_none()
                && matches!(self.dialog.shown(), Some((Open::Screenshot(_), _))));
        if picture {
            self.dialog
                .sync_page(self.open.as_ref(), motion::animate(cx));
        } else {
            self.dialog.sync(self.open.as_ref(), motion::animate(cx));
        }
        let room = breakpoints::available_width(window);
        // The page left is drawn as long as it's seen.
        let left = self
            .left
            .take_if(|left| !motion::page_progress(left.since).1);
        drop(left);
        let leaving = self.left.clone().filter(|_| motion::animate(cx));
        let phone = cfg!(target_os = "ios") || room < 550.;
        if phone && self.shot_popup == Some(pictures::ViewerPopup::Info) {
            self.shot_popup = None;
        }
        self.phone = phone;
        // The ring goes at once, and is back once what it's round is in place.
        let moving = leaving.is_some() || (picture && self.dialog.moving());
        let grows = leaving.as_ref().and_then(|left| {
            // Out of its picture as it opens, and back into that as it closes.
            let shown = self.pages.last();
            match left.under {
                true => self.grows(left.page.as_ref(), shown?, phone, &style),
                false => self.grows(shown, left.page.as_ref()?, phone, &style),
            }
        });
        let leaving = leaving.map(|left| {
            let page = self.page_of(left.page.as_ref(), left.at, room, &style, window, cx);
            NavigationView::new("left").page(page).into_any_element()
        });
        let under = !self.pages.is_empty() && self.swipe.uncovered() > 0.;
        let under = under.then(|| {
            let at = self.pages.len() - 1;
            let below = at.checked_sub(1).map(|below| self.pages[below].clone());
            self.page_of(below.as_ref(), at, room, &style, window, cx)
        });
        let shown = self.pages.last().cloned();
        let page = self.page_of(shown.as_ref(), self.pages.len(), room, &style, window, cx);
        let pages = NavigationView::new("pages")
            .page(page)
            .depth(self.pages.len())
            .when_some(leaving, NavigationView::leaving)
            .when_some(grows, |pages, (card, page)| pages.grows(card, page))
            .when_some(under, NavigationView::under)
            .swipe(&self.swipe)
            .pop_on_escape(self.open.is_none())
            .focus_ring(&self.ring)
            .on_pop(Self::act(cx, |launcher, window, _| {
                launcher.back(window);
            }));
        let raised = skaera::widgets::dialog::content_palette(&style);
        // Heard again once a dialog over the game has closed.
        #[cfg(target_os = "linux")]
        self.tell_focus(window);
        #[cfg(target_os = "linux")]
        self.hold(window, cx);
        #[cfg(target_os = "ios")]
        let game = self.launch_view(floating, &style, window, cx);
        #[cfg(target_os = "ios")]
        let (covered, unseen) = (
            game.is_some(),
            self.starting.as_ref().is_some_and(ios::Launch::covers_all),
        );
        #[cfg(target_os = "linux")]
        let game = self.game_view(floating, &style, window, cx);
        // Nothing under a game is reached.
        #[cfg(target_os = "linux")]
        let covered = self.game.as_ref().is_some_and(Game::is_shown);
        // Nor drawn, once none of it is seen: it would be with every picture of
        // the game's.
        #[cfg(target_os = "linux")]
        let unseen = self.game.as_ref().is_some_and(Game::covers_all);
        let under = div().absolute().inset_0().when(unseen, Div::invisible);
        let shown = self
            .dialog
            .shown()
            .map(|(open, phase)| (open.clone(), phase));
        let dialog = shown.map(|(open, phase)| self.dialog(open, phase, &raised, window, cx));
        let surface: Stateful<Div> = div()
            .id("surface")
            .track_focus(&self.surface)
            .relative()
            .size_full()
            .bg(style.main)
            .text_color(style.text)
            .font_family(style.font.clone())
            .text_size(text::BODY.px())
            .font_weight(FontWeight::MEDIUM)
            .on_key_down(cx.listener(Self::keys))
            .on_modifiers_changed(
                cx.listener(|launcher, event: &ModifiersChangedEvent, _, _| {
                    launcher.masks = event.masks;
                }),
            )
            .child(self.places.room())
            .child(under.child(layer(pages).inert(covered)))
            .children(game)
            .children(dialog)
            .child(
                div().absolute().inset_0().child(
                    ToastOverlay::new(&self.toasts)
                        .palette(&raised)
                        .focus_ring(&self.ring)
                        .on_action(cx.listener(|launcher, press: &ToastAction, window, cx| {
                            if press.action == "storage" {
                                launcher.show_storage(window, cx);
                            } else {
                                launcher.take_back(press.toast, cx);
                            }
                            cx.notify();
                        })),
                ),
            )
            .child(self.ring.overlay(
                window.focus_visible() && !moving,
                cx.animations_enabled() && !moving,
            ));
        window::frame(window::surface(surface, floating, &style), floating, &style)
    }
}

/// The page gone from, seen for as long as it takes.
#[derive(Clone)]
struct Left {
    page: Option<Page>,
    /// How many pages in it is: none for the first.
    at: usize,
    /// Whether the one shown opened over it, rather than was under it.
    under: bool,
    since: Instant,
}

/// What the keyboard goes to.
enum Next {
    /// The control of this name.
    To(&'static str),
    /// Where it was before.
    Back(FocusPlace),
}

/// Where something that scrolls has got to, and its bar.
#[derive(Clone, Default)]
struct Scroller(ScrollHandle, ScrollBar);

impl Scroller {
    /// Which third of what's shown it has scrolled by.
    fn about(&self) -> i32 {
        let tall = f32::from(self.0.bounds().size.height).max(1.);
        self.0
            .offset_as(move |at| (f32::from(at.y) * 3. / tall).round() as i32)
    }

    fn to_top(&self) {
        self.0.set_offset(Default::default());
    }

    fn area(&self, id: &'static str) -> ScrolledWindow {
        ScrolledWindow::new(id, &self.0, &self.1)
    }

    /// `inside`, as tall as it is but no taller than `most`: scrolling from
    /// there, with a shadow where it goes on.
    fn hold(
        &self,
        id: &'static str,
        most: f32,
        inside: impl IntoElement,
        style: &Style,
    ) -> Stateful<Div> {
        div()
            .id((id, 0usize))
            .max_h(px(most))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(self.area(id).child(inside).build(style)),
            )
    }
}

/// The room beside a page's edges, and how wide what's in it gets. The edges
/// close in little by little, so nothing jumps as a window's resized.
fn page_room(room: f32, most: f32) -> (f32, f32) {
    let side = (16. + (room - 550.) * 0.12).clamp(16., 28.).round();
    (side, (room - 2. * side).min(most))
}

/// What a page showed when it was recorded: how much had been heard by then,
/// its colours, and about where it had scrolled to, for lists that draw only
/// what's near.
type Still = (u64, Style, i32);

/// A page's content, scrolling as a whole, in a centred column. The page has
/// the shadow under its header.
fn column(
    id: &'static str,
    scroll: &Scroller,
    side: f32,
    width: f32,
    inside: impl IntoElement,
    style: &Style,
) -> Stateful<Div> {
    const TOP: f32 = 4.;
    scroll.1.set_track_start(TOP);
    scroll
        .area(id)
        .shadows(false, false)
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .px(px(side))
                .pt(px(TOP))
                .pb(px(28.))
                .child(div().w(px(width)).child(inside)),
        )
        .build(style)
}

/// A block's picture, corners and all, is content: `radius` round.
const HERO_RADIUS: f32 = radius::SURFACE;
