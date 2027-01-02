//! Who plays, and what they wear.

use super::home::{WIDEST, bold_title, small};
use super::{Launcher, Open, column, page_room};
use crate::doll::{self, Dressed, Turning};
use crate::holds::Undo;
use crate::settings::Account;
use crate::work::Ask;
use frogspawn_core::skins::{self, BUILT_IN, Kind};
use frogspawn_core::store::Store;
use image::{Frame, RgbaImage};
use skaera::widgets::motion::Places;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    ActionRow, Button, ButtonSize, ContextMenuArea, GridLayout, GridView, Item, LazyRows, Menu,
    MenuButton, MenuItem, NavigationPage, PopoverMenu, PreferencesGroup, SelectionMode, Style,
    SwitchRow, Toggle, ToggleGroup, Windowing, motion,
};
use skaera::{
    AnyElement, App, Bounds, Context, CursorStyle, Div, ElementId, FileType, FocusHandle,
    FontWeight, HitboxBehavior, Hsla, ImageSource, KeyDownEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Path, PathPromptOptions, Pixels, Point, RenderImage, Role,
    ScrollDelta, ScrollWheelEvent, Shapes, SharedString, Size, TouchPhase, Window, canvas,
    deferred, div, img, point, prelude::*, px, rgba,
};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Clone)]
pub(super) struct Removal {
    kind: Kind,
    id: String,
    position: Point<Pixels>,
    keyboard: bool,
    open: bool,
}

/// A skin or a cape to choose.
const CHOICE: (f32, f32) = (78., 112.);
const SKIN_PREVIEW: (u32, u32) = (68, 104);
const PREVIEW_SCALE: u32 = 4;
/// Between the figure and what's beside it.
const BESIDE: f32 = 28.;

/// What there is to choose from, and where the keyboard is in it.
pub(super) struct Choices {
    rows: LazyRows,
    pub(super) focus: FocusHandle,
    /// What's worn, till it's moved.
    at: Option<usize>,
}

impl Choices {
    pub(super) fn new(cx: &App) -> Choices {
        Choices {
            rows: LazyRows::default(),
            focus: cx.focus_handle().tab_stop(true),
            at: None,
        }
    }
}

/// A skin or a cape to wear.
struct Choice {
    id: Option<String>,
    name: String,
    picture: Option<Arc<RenderImage>>,
}

/// A skin as it's worn, with slim arms or not, or a cape, to choose.
#[derive(Clone)]
enum Look {
    Skin(String, bool),
    Cape(String),
}

impl Look {
    fn key(&self) -> String {
        match self {
            Look::Skin(id, slim) => format!("skin-{id}-{slim}"),
            Look::Cape(id) => format!("cape-{id}"),
        }
    }

    fn draw(&self, store: &Store) -> Option<RgbaImage> {
        Some(swapped(match self {
            Look::Skin(id, slim) => {
                let skin = doll::open_skin(&skins::skin(store, id, *slim)?)?;
                Dressed::new(&skin, *slim, None).draw(
                    doll::Pose::small(),
                    SKIN_PREVIEW.0 * PREVIEW_SCALE,
                    SKIN_PREVIEW.1 * PREVIEW_SCALE,
                )
            }
            Look::Cape(id) => doll::cloth(&doll::open_cape(&skins::cape(store, id)?)?, 70, 112),
        }))
    }
}

/// Pictures of heads, skins and capes, each worked out once.
#[derive(Default)]
pub(super) struct Drawn(RefCell<HashMap<String, Option<Arc<RenderImage>>>>);

impl Drawn {
    fn get(
        &self,
        name: String,
        draw: impl FnOnce() -> Option<RgbaImage>,
    ) -> Option<Arc<RenderImage>> {
        let mut kept = self.0.borrow_mut();
        kept.entry(name)
            .or_insert_with(|| draw().map(shown))
            .clone()
    }

    /// The picture of `look`, if it's drawn.
    fn there(&self, look: &Look) -> Option<Arc<RenderImage>> {
        self.0.borrow().get(&look.key())?.clone()
    }

    /// Those of `looks` still to be drawn.
    fn missing(&self, looks: impl Iterator<Item = Look>) -> Vec<Look> {
        let kept = self.0.borrow();
        looks
            .filter(|look| !kept.contains_key(&look.key()))
            .collect()
    }

    /// `drawn`, there from now on.
    fn keep(&self, drawn: Vec<(Look, Arc<RenderImage>)>) {
        let mut kept = self.0.borrow_mut();
        for (look, picture) in drawn {
            kept.entry(look.key()).or_insert(Some(picture));
        }
    }

    /// Those that weren't there to be drawn may be now.
    pub(super) fn try_again(&self) {
        self.0.borrow_mut().retain(|_, drawn| drawn.is_some());
    }
}

fn shown(picture: RgbaImage) -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![Frame::new(picture)]))
}

/// Skaera takes blue first.
fn swapped(mut picture: RgbaImage) -> RgbaImage {
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    picture
}

/// A picture, and how much of the figure's own it covers, across and down.
type Shadow = (Arc<RenderImage>, [Range<f32>; 2]);

/// The figure that can be turned.
pub(super) struct Figure {
    stand: Rc<RefCell<Stand>>,
    worn: Option<Account>,
    elytra: bool,
    held: Option<(Point<Pixels>, Instant)>,
    finger: Option<Finger>,
}

/// A finger on the preview turns and tilts the figure in one gesture.
enum Finger {
    /// It hasn't gone either way yet.
    Down,
    /// It turns it, and last did then.
    Turns(Instant),
}

/// The figure as it's painted, with nothing else of the window drawn again
/// while it turns.
struct Stand {
    turning: Turning,
    dressed: Option<Dressed>,
    /// Its shadow, where that was looked at from and the room it was in.
    shadow: Option<(doll::Pose, Size<Pixels>, Shadow)>,
    /// When it was last painted, while it moves by itself.
    last: Option<Instant>,
}

impl Stand {
    fn paint(&mut self, bounds: Bounds<Pixels>, animate: bool, shapes: &mut Shapes) {
        let now = motion::now();
        let time = self.last.map_or(1. / 60., |last| {
            now.saturating_duration_since(last).as_secs_f32()
        });
        let moves = self.turning.step(time, animate);
        self.last = moves.then_some(now);
        if moves {
            shapes.go_on();
        }
        let (wide, tall) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let pose = self.turning.pose();
        // Only looking from elsewhere changes its shadow, or other room.
        let same = |was: &doll::Pose, room: &Size<Pixels>| {
            (was.yaw, was.pitch, *room) == (pose.yaw, pose.pitch, bounds.size)
        };
        let old = self.shadow.as_ref();
        if old.is_none_or(|(was, room, _)| !same(was, room)) {
            let shadow = doll::shadow(pose, wide, tall);
            let shadow = shadow.map(|(picture, over)| (pose, bounds.size, (shown(picture), over)));
            if let Some((_, _, (old, _))) = std::mem::replace(&mut self.shadow, shadow) {
                shapes.drop_image(&old);
            }
        }
        if let Some((_, _, (picture, [across, down]))) = &self.shadow {
            let ends = |x, y| bounds.origin + point(px(x), px(y));
            let over =
                Bounds::from_corners(ends(across.start, down.start), ends(across.end, down.end));
            shapes.paint_image(over, picture);
        }
        if let Some(dressed) = &self.dressed {
            paint_figure(dressed, pose, bounds, shapes);
        }
    }
}

impl Figure {
    pub(super) fn new(_: &mut Context<Self>) -> Figure {
        Figure {
            stand: Rc::new(RefCell::new(Stand {
                turning: Turning::new(),
                dressed: None,
                shadow: None,
                last: None,
            })),
            worn: None,
            elytra: false,
            held: None,
            finger: None,
        }
    }

    /// It faces the front as its page opens.
    pub(super) fn open(&mut self, cx: &mut Context<Self>) {
        self.stand.borrow_mut().turning = Turning::new();
        cx.notify();
    }

    fn wear(&mut self, store: &Store, who: &Account, cx: &mut Context<Self>) {
        if self.worn.as_ref() == Some(who) {
            return;
        }
        self.worn = Some(who.clone());
        let (store, who) = (store.clone(), who.clone());
        let wings = self.elytra;
        let dressing = cx.background_spawn(async move {
            let skin = skins::skin(&store, &who.skin, who.slim);
            let skin = skin.and_then(|path| doll::open_skin(&path));
            let cape = who.cape.as_deref().and_then(|id| skins::cape(&store, id));
            let cape = cape.and_then(|path| doll::open_cape(&path));
            let dressed = skin.map(|skin| {
                let model = Dressed::new(&skin, who.slim, cape.as_ref());
                if wings {
                    model.with_elytra(cape.as_ref())
                } else {
                    model
                }
            });
            (who, dressed)
        });
        // It stays in what it had on till then.
        cx.spawn(async move |figure, cx| {
            let (who, dressed) = dressing.await;
            let _ = figure.update(cx, |figure, cx| {
                if figure.worn.as_ref() == Some(&who) && figure.elytra == wings {
                    figure.stand.borrow_mut().dressed = dressed;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Its skin or its cape may be here now, or gone.
    pub(super) fn look_again(&mut self, cx: &mut Context<Self>) {
        self.worn = None;
        cx.notify();
    }

    fn face(&mut self, back: bool, cx: &mut Context<Self>) {
        let turning = &mut self.stand.borrow_mut().turning;
        if back && self.elytra {
            turning.face_wings();
        } else {
            turning.face(back);
        }
        cx.notify();
    }

    fn keys(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.modifiers.modified() {
            return;
        }
        let turning = &mut self.stand.borrow_mut().turning;
        match event.keystroke.key.as_str() {
            // Up and down go on to what's over and under it.
            "left" => turning.turn(-1., 0.),
            "right" => turning.turn(1., 0.),
            "home" => turning.face(false),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    #[cfg(test)]
    pub(super) fn yaw(&self) -> f32 {
        self.stand.borrow().turning.pose().yaw
    }

    #[cfg(test)]
    pub(super) fn pitch(&self) -> f32 {
        self.stand.borrow().turning.pose().pitch
    }

    /// The pointer went somewhere, while it's held or not.
    fn moved(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some((at, then)) = self.held else {
            return;
        };
        // Let go of where the window didn't hear it.
        if event.pressed_button != Some(MouseButton::Left) {
            self.let_go(cx);
            return;
        }
        self.drag(event.position - at, then, window);
        self.held = Some((event.position, motion::now()));
    }

    fn drag(&self, by: Point<Pixels>, then: Instant, window: &mut Window) {
        let time = motion::elapsed(then).as_secs_f32();
        let turning = &mut self.stand.borrow_mut().turning;
        turning.drag(f32::from(by.x), f32::from(by.y), time);
        window.live_on();
    }

    /// A finger comes as what it would scroll. Only a touchscreen says that
    /// has started: a wheel or a touchpad scrolls the page.
    fn touched(&mut self, event: &ScrollWheelEvent, window: &mut Window, cx: &mut Context<Self>) {
        match (event.touch_phase, event.delta) {
            (TouchPhase::Started, _) => self.finger = Some(Finger::Down),
            (TouchPhase::Moved, ScrollDelta::Pixels(by)) => {
                let then = match self.finger.take() {
                    Some(Finger::Turns(then)) => then,
                    Some(Finger::Down) => {
                        self.stand.borrow_mut().turning.hold();
                        motion::now()
                    }
                    _ => return,
                };
                self.drag(by, then, window);
                self.finger = Some(Finger::Turns(motion::now()));
                cx.stop_propagation();
            }
            (TouchPhase::Ended, _) => {
                if let Some(Finger::Turns(then)) = self.finger.take() {
                    let turning = &mut self.stand.borrow_mut().turning;
                    turning.let_go(motion::elapsed(then).as_secs_f32());
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Some((_, then)) = self.held.take() {
            let turning = &mut self.stand.borrow_mut().turning;
            turning.let_go(motion::elapsed(then).as_secs_f32());
            cx.notify();
        }
    }
}

impl Render for Figure {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let stand = self.stand.clone();
        let held = self.held.is_some();
        let figure = cx.entity().downgrade();
        // nothing-custom: skin-model, the player, who can be turned.
        div()
            .id("figure")
            .debug_selector(|| "figure".into())
            .size_full()
            .relative()
            .cursor(CursorStyle::OpenHand)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|figure, event: &MouseDownEvent, _, cx| {
                    if event.click_count == 2 {
                        figure.face(false, cx);
                        return;
                    }
                    figure.stand.borrow_mut().turning.hold();
                    figure.held = Some((event.position, motion::now()));
                    cx.notify();
                }),
            )
            .on_scroll_wheel(cx.listener(Self::touched))
            // nothing-custom: skin-model, the player, in the skin they wear.
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        let animate = motion::animate(cx);
                        window.paint_live(move |shapes| {
                            stand.borrow_mut().paint(bounds, animate, shapes);
                        });
                    },
                )
                .absolute()
                .size_full(),
            )
            // Held, it's turned wherever the pointer goes, in the window or
            // out of it. Nothing else hears of the pointer till it's let go:
            // over the whole window, it's the hand that holds this.
            // nothing-custom: skin-model, only listens: it draws nothing.
            .children(held.then(|| {
                deferred(
                    canvas(
                        |_, window, _| {
                            let all = Bounds::new(Point::default(), window.viewport_size());
                            window.insert_hitbox(all, HitboxBehavior::BlockMouse);
                        },
                        move |_, _, window, _| {
                            window.set_window_cursor_style(CursorStyle::ClosedHand);
                            let moved = figure.clone();
                            window.on_mouse_event(
                                move |event: &MouseMoveEvent, phase, window, cx| {
                                    if phase.capture() {
                                        let _ = moved.update(cx, |figure, cx| {
                                            figure.moved(event, window, cx)
                                        });
                                    }
                                },
                            );
                            window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                                if phase.capture() && event.button == MouseButton::Left {
                                    let _ = figure.update(cx, |figure, cx| figure.let_go(cx));
                                }
                            });
                        },
                    )
                    .absolute()
                    .size_0(),
                )
            }))
    }
}

fn paint_figure(dressed: &Dressed, pose: doll::Pose, bounds: Bounds<Pixels>, shapes: &mut Shapes) {
    let (wide, tall) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
    let mut figure = Path::new(bounds.center());
    dressed.show(pose, wide, tall, |[red, green, blue, clear], pieces| {
        for piece in pieces {
            figure.push_quad(piece.map(|[x, y]| bounds.origin + point(px(x), px(y))));
        }
        figure.fill(rgba(u32::from_be_bytes([red, green, blue, clear])));
    });
    shapes.paint_filled_path(figure);
}

/// The cape others see, as far as is known, and those asked for since.
pub(super) struct Seen {
    now: Option<String>,
    asked: VecDeque<Option<String>>,
}

/// Whether both are the same player.
fn same(one: &Account, other: &Account) -> bool {
    (&one.name, &one.member) == (&other.name, &other.member)
}

impl Launcher {
    /// Who plays now. There's always one once the first page is past.
    pub(super) fn me(&self) -> Account {
        self.settings.account().cloned().unwrap_or_default()
    }

    pub(super) fn refresh_capes(&mut self) {
        let Some(player) = self.me().microsoft_member() else {
            self.cape_watch = None;
            self.cape_checked = None;
            self.cape_failures = 0;
            return;
        };
        if self.checking_capes.insert(player.id.clone()) {
            self.cape_watch = None;
            if self
                .cape_checked
                .as_ref()
                .is_none_or(|(id, _)| *id != player.id)
            {
                self.cape_failures = 0;
            }
            self.ask(Ask::RefreshCapes(player));
        }
    }

    pub(super) fn cape_result(
        &mut self,
        id: &str,
        success: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.cape_checked = Some((id.to_owned(), cx.background_executor().now()));
        self.cape_failures = if success {
            0
        } else {
            self.cape_failures.saturating_add(1)
        };
        if window.is_window_active() {
            self.watch_capes(cx);
        }
    }

    // Keep one timer per launcher. A short outage deserves a quick retry, but
    // repeated failures should not keep hammering the profile service.
    fn watch_capes(&mut self, cx: &mut Context<Self>) {
        let Some((id, checked)) = &self.cape_checked else {
            return;
        };
        if self.checking_capes.contains(id) || self.me().member.as_ref() != Some(id) {
            return;
        }
        let interval = match self.cape_failures {
            1 => 60,
            0 if self.tab != super::Tab::Skins => 1800,
            _ => 300,
        };
        let age = cx
            .background_executor()
            .now()
            .saturating_duration_since(*checked);
        let wait = Duration::from_secs(interval).saturating_sub(age);
        if wait.is_zero() {
            self.refresh_capes();
            return;
        }
        self.cape_watch = Some(cx.spawn(async move |launcher, cx| {
            cx.background_executor().timer(wait).await;
            // The user may have left Skins while the timer was running.
            let _ = launcher.update(cx, |launcher, cx| launcher.watch_capes(cx));
        }));
    }

    pub(super) fn cape_focus(&mut self, active: bool, cx: &mut Context<Self>) {
        self.cape_watch = None;
        if !active {
            return;
        }
        let fresh = self.cape_checked.as_ref().is_some_and(|(id, checked)| {
            self.me().member.as_ref() == Some(id)
                && cx
                    .background_executor()
                    .now()
                    .saturating_duration_since(*checked)
                    < Duration::from_secs(300)
        });
        if fresh {
            self.watch_capes(cx);
        } else {
            self.refresh_capes();
        }
    }

    pub(super) fn received_capes(
        &mut self,
        id: &str,
        mut capes: Vec<frogspawn_core::signin::Owned>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(who) = self
            .settings
            .accounts
            .iter_mut()
            .find(|a| a.member.as_deref() == Some(id))
        else {
            return;
        };
        // A cape may have been selected while the profile was in flight.
        if self.capes_seen.contains_key(id) {
            // Until the server answers, preserve both the optimistic choice
            // and the last confirmed one for rollback.
            for old in &who.capes {
                if !capes.iter().any(|cape| cape.id == old.id) {
                    capes.push(old.clone());
                }
            }
            for cape in &mut capes {
                cape.worn = who.capes.iter().any(|old| old.id == cape.id && old.worn);
            }
        }
        let pictures: Vec<_> = capes.iter().map(|cape| cape.picture.clone()).collect();
        if who.capes != capes {
            who.capes = capes;
            who.only_theirs(&self.store);
            self.keep_settings();
        }
        // Publish names immediately. Only the pictures depend on the
        // texture service, and its completion must never replay a profile.
        if !pictures.is_empty() {
            self.ask(Ask::CapePictures(id.to_owned(), pictures));
        } else if self.me().member.as_deref() == Some(id) {
            self.cape_result(id, true, window, cx);
        }
        if self.me().member.as_deref() == Some(id) {
            self.draw_looks(cx);
            self.dress(cx);
        }
    }

    pub(super) fn reload_cape_pictures(&self, cx: &mut Context<Self>) {
        self.drawn.try_again();
        self.draw_looks(cx);
        self.figure.update(cx, |figure, cx| figure.look_again(cx));
        self.dress(cx);
    }

    /// Asks for what there is to wear, with the capes anyone here owns.
    pub(super) fn ask_looks(&self) {
        let all = self.settings.accounts.iter().flat_map(|one| &one.capes);
        self.ask(Ask::Looks(all.map(|cape| cape.picture.clone()).collect()));
    }

    /// The picture of a player's face, once the game's skins are here.
    fn face(&self, who: &Account) -> Option<ImageSource> {
        let name = format!("head-{}-{}", who.skin, who.slim);
        let head = self.drawn.get(name, || {
            let path = skins::skin(&self.store, &who.skin, who.slim)?;
            Some(swapped(doll::head(&doll::open_skin(&path)?, 64)))
        });
        head.map(ImageSource::from)
    }

    pub(super) fn can_add_offline_account(&self) -> bool {
        self.verified
    }

    /// Who plays, and the others who can.
    pub(super) fn accounts(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let me = self.me();
        let each = self.settings.accounts.iter().enumerate().map(|(at, who)| {
            MenuItem::radio(
                format!("account-{at}"),
                if who.member.is_some() {
                    who.name.clone()
                } else {
                    format!("{} (offline)", who.name)
                },
                at == self.settings.me,
            )
            .picture(self.face(who).unwrap_or_else(|| crate::HEAD.into()))
            .on_activate(Self::act(cx, move |launcher, _, cx| {
                launcher.settings.me = at;
                launcher.refresh_capes();
                launcher.dressed_anew(None, cx);
            }))
        });
        let each: Vec<_> = each.collect();
        let mut actions = Menu::new();
        if self.can_add_offline_account() {
            let offline = MenuItem::new("add-offline", "Add an offline account")
                .icon("list-add")
                .on_activate(Self::act(cx, |launcher, window, cx| {
                    launcher.show_dialog(Open::OfflineAccount, window, cx);
                }));
            actions = actions.item(offline);
        }
        let add = MenuItem::new("add-account", "Add a Microsoft account")
            .icon("list-add")
            .on_activate(Self::act(cx, |launcher, window, cx| {
                launcher.show_dialog(Open::Microsoft, window, cx);
            }));
        let name = me.name.clone();
        let (label, icon) = if me.member.is_some() {
            ("Sign out", "eject")
        } else {
            ("Remove offline account", "trash")
        };
        let remove = MenuItem::new("remove-account", label)
            .icon(icon)
            .on_activate(Self::act(cx, |launcher, _, cx| launcher.remove_account(cx)));
        let menu = Menu::new().items(each);
        let menu = menu.section(None::<SharedString>, actions.item(add).item(remove));
        let button = MenuButton::new("player")
            .touch(self.phone)
            .picture(self.face(&me).unwrap_or_else(|| crate::HEAD.into()))
            .label(name)
            .menu(menu)
            .menu_label("Accounts")
            .role(skaera::widgets::ButtonRole::Flat)
            .align(skaera::widgets::menu::Align::Start)
            .focus_ring(&self.ring);
        match self.phone {
            true => button.mobile_header().build(style, window, cx),
            false => button.build(style, window, cx),
        }
    }

    /// Keeps what's changed about who plays, and shows it.
    /// Has the figure wear what they do.
    pub(super) fn dress(&self, cx: &mut Context<Self>) {
        let (store, me) = (self.store.clone(), self.me());
        self.figure
            .update(cx, |figure, cx| figure.wear(&store, &me, cx));
    }

    pub(super) fn dressed_anew(&mut self, back: Option<bool>, cx: &mut Context<Self>) {
        self.keep_settings();
        self.refresh_player();
        self.dress(cx);
        if let Some(back) = back {
            self.figure.update(cx, |figure, cx| figure.face(back, cx));
        }
        self.draw_looks(cx);
    }

    fn remove_account(&mut self, cx: &mut Context<Self>) {
        if self.settings.accounts.is_empty() {
            return;
        }
        let at = self.settings.me.min(self.settings.accounts.len() - 1);
        let gone = self.settings.accounts.remove(at);
        self.settings.me = 0;
        self.refresh_capes();
        self.dressed_anew(None, cx);
        self.name.update(cx, |name, cx| name.clear(cx));
        let words = if gone.member.is_some() {
            format!("{} signed out", gone.name)
        } else {
            format!("{} removed", gone.name)
        };
        self.deleted(words, Undo::Account(Box::new(gone), at), cx);
    }

    /// Puts an account back where it was, unless they've signed in with it again.
    pub(super) fn account_back(&mut self, gone: &Account, at: usize, cx: &mut Context<Self>) {
        let all = &mut self.settings.accounts;
        let there = all.iter().position(|one| match &gone.member {
            Some(id) => one.member.as_ref() == Some(id),
            None => one.member.is_none() && one.name.eq_ignore_ascii_case(&gone.name),
        });
        self.settings.me = there.unwrap_or_else(|| {
            let at = at.min(all.len());
            all.insert(at, gone.clone());
            at
        });
        self.refresh_capes();
        self.dressed_anew(None, cx);
    }

    /// Those who wore a skin or a cape that's back wear it again, where they
    /// haven't chosen another since.
    pub(super) fn worn_again(
        &mut self,
        kind: Kind,
        id: &str,
        who: &[Account],
        cx: &mut Context<Self>,
    ) {
        let was = self.me().skin;
        for one in &mut self.settings.accounts {
            if !who.iter().any(|other| same(one, other)) {
                continue;
            }
            match kind {
                Kind::Skin if one.skin == Account::default().skin => one.skin = id.to_owned(),
                Kind::Cape if one.cape.is_none() => one.cape = Some(id.to_owned()),
                _ => {}
            }
        }
        self.dressed_anew(None, cx);
        if self.me().skin != was {
            self.show_everyone(kind, cx);
        }
    }

    pub(super) fn look_back(&mut self, kind: Kind, bytes: &[u8], cx: &mut Context<Self>) {
        match skins::kept_at(&self.store, kind, bytes) {
            Ok((_, path)) => self.ask(Ask::Keep(path, bytes.to_owned())),
            Err(error) => self.fail("That couldn’t be put back", error, cx),
        }
        self.ask_looks();
    }

    /// One added from a file is worn at once.
    pub(super) fn look_added(
        &mut self,
        kind: Kind,
        added: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        match added {
            Ok(id) => self.put_on(kind, Some(id), cx),
            Err(why) => {
                let what = match kind {
                    Kind::Skin => "That skin couldn’t be added",
                    Kind::Cape => "That cape couldn’t be added",
                };
                self.fail(what, why, cx);
            }
        }
    }

    fn put_on(&mut self, kind: Kind, id: Option<String>, cx: &mut Context<Self>) {
        let Some(me) = self.settings.account_mut() else {
            return;
        };
        let back = match kind {
            Kind::Skin => {
                me.skin = id.unwrap_or_else(|| Account::default().skin);
                false
            }
            Kind::Cape => {
                me.cape = id;
                me.cape.is_some()
            }
        };
        self.dressed_anew(Some(back), cx);
        self.show_everyone(kind, cx);
    }

    /// Has Mojang show others the skin or the cape that's worn now, once
    /// nothing else has been chosen for a moment. A cape they don't own is
    /// theirs alone to see: what others see stays.
    pub(super) fn show_everyone(&mut self, kind: Kind, cx: &mut Context<Self>) {
        if kind == Kind::Cape {
            let Some(me) = self.settings.account_mut() else {
                return;
            };
            let worn = me.cape.clone();
            if let Some(cape) = &worn
                && !me.owns(cape)
            {
                return;
            }
            self.seen(worn.as_deref(), cx);
            return;
        }
        let me = self.me();
        let path = skins::place(&self.store, &me.skin, me.slim);
        if let (Some(member), Some(path)) = (me.microsoft_member(), path) {
            self.ask(Ask::ShowSkin(member, path, me.slim));
        }
    }

    /// Has others see the cape with this picture, or none.
    fn seen(&mut self, picture: Option<&str>, cx: &mut Context<Self>) {
        let Some(me) = self.settings.account_mut() else {
            return;
        };
        let was = me.capes.clone();
        for cape in &mut me.capes {
            cape.worn = Some(cape.picture.as_str()) == picture;
        }
        if me.capes == was {
            return;
        }
        let id = me.capes.iter().find(|cape| cape.worn);
        let id = id.map(|cape| cape.id.clone());
        if let Some(member) = me.microsoft_member() {
            let worn = was.into_iter().find(|cape| cape.worn).map(|cape| cape.id);
            let seen = self.capes_seen.entry(member.id.clone());
            let seen = seen.or_insert_with(|| Seen {
                now: worn,
                asked: VecDeque::new(),
            });
            seen.asked.push_back(id.clone());
            self.ask(Ask::ShowCape(member, id));
        }
        self.dressed_anew(None, cx);
    }

    /// Mojang has the cape that was asked for longest ago, or won't.
    pub(super) fn cape_told(&mut self, member: &str, shown: bool, cx: &mut Context<Self>) {
        let Some(seen) = self.capes_seen.get_mut(member) else {
            return;
        };
        let asked = seen.asked.pop_front();
        if shown && let Some(asked) = asked {
            seen.now = asked;
        }
        // The last one that's asked for settles it.
        if !seen.asked.is_empty() {
            return;
        }
        let Some(Seen { now: was, .. }) = self.capes_seen.remove(member) else {
            return;
        };
        if shown {
            return;
        }
        let mut all = self.settings.accounts.iter_mut();
        let Some(who) = all.find(|who| who.member.as_deref() == Some(member)) else {
            return;
        };
        for cape in &mut who.capes {
            cape.worn = Some(&cape.id) == was.as_ref();
        }
        self.dressed_anew(None, cx);
    }

    fn take_off(&mut self, kind: Kind, id: &str, cx: &mut Context<Self>) {
        if !self.removable(kind, id) {
            return;
        }
        self.heard += 1;
        if let Some(menu) = &mut self.look_menu {
            menu.open = false;
        }
        let bytes = match skins::remove(&self.store, kind, id) {
            Ok(bytes) => bytes,
            Err(error) => return self.fail("That couldn’t be removed", error, cx),
        };
        let was = self.settings.clone();
        for one in &mut self.settings.accounts {
            match kind {
                Kind::Skin if one.skin == id => one.skin = Account::default().skin,
                Kind::Cape if one.cape.as_deref() == Some(id) => one.cape = None,
                _ => {}
            }
        }
        let own = match kind {
            Kind::Skin => &mut self.own_skins,
            Kind::Cape => &mut self.own_capes,
        };
        own.retain(|one| one != id);
        match kind {
            Kind::Skin => self.skins_grid.at = None,
            Kind::Cape => self.capes_grid.at = None,
        }
        self.dressed_anew(None, cx);
        if kind == Kind::Skin && was.account().is_some_and(|me| me.skin == id) {
            self.show_everyone(kind, cx);
        }
        let words = match kind {
            Kind::Skin => "Skin removed",
            Kind::Cape => "Cape removed",
        };
        let wore = |one: &Account| match kind {
            Kind::Skin => one.skin == id,
            Kind::Cape => one.cape.as_deref() == Some(id),
        };
        let who = was.accounts.into_iter().filter(wore).collect();
        self.deleted(words, Undo::Look(kind, id.to_owned(), bytes, who), cx);
    }

    fn pick_look(&self, kind: Kind, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Add".into()),
        };
        let kinds = [
            FileType::new("Pictures", ["png"]),
            FileType::any("All files"),
        ];
        let chosen = cx.prompt_for_paths_of(options, kinds);
        cx.spawn_in(window, async move |launcher, cx| {
            let chosen = chosen.await;
            let _ = launcher.update(cx, |launcher, cx| match chosen {
                Ok(Ok(Some(files))) => {
                    if let Some(file) = files.into_iter().next() {
                        launcher.ask(Ask::AddLook(kind, file));
                    }
                }
                Ok(Err(error)) => launcher.fail("Files couldn’t be shown", error, cx),
                _ => {}
            });
        })
        .detach();
    }

    // ---- the page

    pub(super) fn skins_page(
        &mut self,
        room: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let page = self.tab_page("skins", room, style, window, cx);
        let me = self.me();
        let (side, width) = page_room(room, WIDEST.min(860.));
        let phone = super::breakpoints::Layout::of(room).collapsed();
        let (wide, tall) = if phone { (width, 212.) } else { (250., 400.) };
        self.dress(cx);
        let label = format!("{} in 3D. Left and Right turn it", me.name);
        let figure = self.figure.clone();
        // nothing-custom: skin-model, what the figure stands on.
        let stage = div()
            .id("stage")
            .role(Role::Image)
            .aria_label(label)
            .on_key_down(move |event, window, cx: &mut App| {
                figure.update(cx, |figure, cx| figure.keys(event, window, cx));
            })
            .w(px(wide))
            .h(px(tall))
            .flex_none()
            .rounded(px(radius::SURFACE))
            .bg(style.inset)
            .child(self.figure.clone());
        let stage = self
            .ring
            .control(stage, ElementId::Name("stage".into()), radius::SURFACE, cx);

        let beside = if phone { width } else { width - wide - BESIDE };
        // Each by itself: one the keyboard is in is always drawn.
        let same = self.same_near(&self.skins_scroll, style);
        type Build = fn(&Launcher, f32, &Style, &mut Window, &mut Context<Launcher>) -> AnyElement;
        let part = |id: &'static str, build: Build| {
            Self::still(cx, id, same.clone(), move |launcher, style, window, cx| {
                build(launcher, beside, style, window, cx)
            })
        };
        let alone = me.cape.as_deref().is_some_and(|id| !me.owns(id));
        let others = alone && !me.capes.is_empty();
        let stage = div()
            .id("preview-controls")
            .w(px(wide))
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(space::M))
            .child(stage)
            .child(self.preview_controls(style, cx));
        let parts = [
            Some(part("skin-part", |launcher, _, style, _, cx| {
                launcher.heading(Kind::Skin, style, cx)
            })),
            Some(part("skins-part", Self::skin_choices)),
            Some(part("cape-part", |launcher, _, style, _, cx| {
                launcher.heading(Kind::Cape, style, cx)
            })),
            Some(part("capes-part", Self::cape_choices)),
            alone.then(|| {
                small(style)
                    .child("Only you can see this cape")
                    .into_any_element()
            }),
            others.then(|| part("others-part", Self::others_see)),
        ];
        let parts = parts.into_iter().enumerate().filter_map(|(index, part)| {
            part.map(|part| match index {
                0 | 2 => motion::turn_grid_heading(part).into_any_element(),
                1 | 3 => part, // GridView moves the tiles and their captions together.
                _ => motion::in_turn(part).into_any_element(),
            })
        });
        let rest = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(space::M))
            .child(
                div()
                    .text_size(text::LARGE_TITLE.px())
                    .line_height(text::LARGE_TITLE.line_px())
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(me.name.clone())
                    .map(motion::in_turn),
            )
            .children(parts);
        let places = Places::new("skins-places", phone, window, cx);
        let inside = div()
            .flex()
            .when(phone, |all| all.flex_col())
            .items_start()
            .gap(px(BESIDE))
            .child(motion::in_turn(
                places.holds("stage", stage.focus_section()),
            ))
            .child(
                places.holds(
                    "rest",
                    rest.when(phone, |rest| rest.w_full())
                        .id("skins-rest")
                        .focus_section(),
                ),
            );
        let page_content = column("skins", &self.skins_scroll, side, width, inside, style);
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .child(page_content)
            .children(self.removal_menu(cx));
        page.scroll(&self.skins_scroll.0)
            .content(self.comes(body, style))
    }

    fn skin_choices(
        &self,
        room: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let me = self.me();
        let own = self.own_skins.iter().map(String::as_str);
        let all = own.chain(BUILT_IN).map(|id| self.skin_choice(id, &me));
        // The game's own come with it.
        let all = all.filter(|one| one.picture.is_some());
        let all: Vec<Choice> = all.collect();
        self.choices(Kind::Skin, all, Some(&me.skin), room, style, window, cx)
    }

    fn cape_choices(
        &self,
        room: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let me = self.me();
        let mut capes = vec![self.cape_choice(None, "No cape")];
        // Those they own first: others can see them.
        for cape in &me.capes {
            capes.push(self.cape_choice(Some(&cape.picture), &cape.name));
        }
        for id in &self.own_capes {
            capes.push(self.cape_choice(Some(id), "Yours"));
        }
        self.choices(Kind::Cape, capes, me.cape.as_ref(), room, style, window, cx)
    }

    /// What they are, and a way to add another.
    fn heading(&self, kind: Kind, style: &Style, cx: &mut Context<Self>) -> AnyElement {
        let (add, id, words) = match kind {
            Kind::Skin => ("add-skin", "skin", "Skin"),
            Kind::Cape => ("add-cape", "cape", "Cape"),
        };
        let button = Button::new(add)
            .size(ButtonSize::Small)
            .icon("list-add")
            .label("Add");
        let button = self.button(button, style, cx, move |launcher, window, cx| {
            launcher.pick_look(kind, window, cx);
        });
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(bold_title(id, words))
            .child(button.aria_label(format!("Add {id} from a file")))
            .into_any_element()
    }

    fn removable(&self, kind: Kind, id: &str) -> bool {
        match kind {
            Kind::Skin => !BUILT_IN.contains(&id) && self.own_skins.iter().any(|own| own == id),
            Kind::Cape => self.own_capes.iter().any(|own| own == id) && !self.me().owns(id),
        }
    }

    fn removal_menu(&self, cx: &Context<Self>) -> Option<PopoverMenu> {
        let Removal {
            kind,
            id,
            position,
            keyboard,
            open,
        } = self.look_menu.clone()?;
        let label = if kind == Kind::Skin {
            "Remove skin"
        } else {
            "Remove cape"
        };
        let remove = MenuItem::new("remove", label)
            .icon("trash")
            .destructive(true)
            .on_activate(Self::act(cx, move |launcher, _, cx| {
                launcher.take_off(kind, &id, cx)
            }));
        let half = point(px(22.), px(22.));
        Some(
            PopoverMenu::new("look-menu", Menu::new().item(remove))
                .anchor(Bounds::new(position - half, skaera::size(px(44.), px(44.))))
                .align(skaera::widgets::menu::Align::Start)
                .label(label)
                .keyboard(keyboard)
                .touch(self.phone)
                .open(open)
                .on_close(Self::act(cx, |launcher, _, _| {
                    if let Some(menu) = &mut launcher.look_menu {
                        menu.open = false;
                    }
                })),
        )
    }

    /// The cape others see, while the one worn is only seen here.
    fn others_see(
        &self,
        _: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let me = self.me();
        let now = me.capes.iter().find(|cape| cape.worn);
        let choose = |at: usize, name: &str, picture: Option<String>| {
            let on = now.map(|cape| &cape.picture) == picture.as_ref();
            MenuItem::radio(format!("seen-{at}"), name.to_owned(), on)
                .on_activate(Self::act(cx, move |launcher, _, cx| {
                    launcher.seen(picture.as_deref(), cx)
                }))
        };
        let mut menu = Menu::new().item(choose(0, "No cape", None));
        for (at, cape) in me.capes.iter().enumerate() {
            menu = menu.item(choose(at + 1, &cape.name, Some(cape.picture.clone())));
        }
        let button = MenuButton::new("others-see")
            .touch(self.phone)
            .label(now.map_or("No cape".to_owned(), |cape| cape.name.clone()))
            .menu(menu)
            .menu_label("Others see")
            .focus_ring(&self.ring)
            .build(&style.on_card_button(), window, cx);
        let row = ActionRow::new("Others see").suffix(button).build(style);
        PreferencesGroup::new()
            .row(row)
            .build(style)
            .into_any_element()
    }

    fn preview_controls(&self, style: &Style, cx: &Context<Self>) -> AnyElement {
        let me = self.me();
        let arms = ToggleGroup::new("arms")
            .label("Arms")
            .toggle(Toggle::new("Wide", "Wide"))
            .toggle(Toggle::new("Slim", "Slim"))
            .active(usize::from(me.slim))
            .on_activate(cx.listener(|launcher, at: &usize, _, cx| {
                if let Some(me) = launcher.settings.account_mut() {
                    me.slim = *at == 1;
                }
                launcher.dressed_anew(None, cx);
                launcher.show_everyone(Kind::Skin, cx);
                cx.notify();
            }))
            .build_with(style, |at, toggle| {
                self.ring.toggle(toggle, ("arm", at).into(), cx)
            });
        let arms = ActionRow::new("Arms")
            .id("arms-row")
            .suffix(
                div()
                    .w(px(138.))
                    .debug_selector(|| "arm-options".into())
                    .child(arms),
            )
            .build(style);
        let wings = SwitchRow::new("elytra", "Elytra", self.figure.read(cx).elytra)
            .on_toggle(cx.listener(|launcher, on: &bool, _, cx| {
                launcher.figure.update(cx, |figure, cx| {
                    figure.elytra = *on;
                    figure.look_again(cx);
                    figure.face(*on, cx);
                });
                launcher.dress(cx);
                cx.notify();
            }))
            .build(style);
        PreferencesGroup::new()
            .row(arms)
            .row(wings)
            .build(style)
            .into_any_element()
    }

    /// Skins or capes to choose from, across `room`.
    #[allow(clippy::too_many_arguments)]
    fn choices(
        &self,
        kind: Kind,
        all: Vec<Choice>,
        worn: Option<&String>,
        room: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (id, label, grid) = match kind {
            Kind::Skin => ("skins-grid", "Skin", &self.skins_grid),
            Kind::Cape => ("capes-grid", "Cape", &self.capes_grid),
        };
        let on = all.iter().position(|one| one.id.as_ref() == worn);
        let all = Rc::new(all);
        let (shown, chosen) = (all.clone(), all.clone());
        let (moved, launcher) = (cx.entity().downgrade(), cx.entity().downgrade());
        let divider = style.divider;
        let cursor = grid.at.or(on).unwrap_or(0).min(all.len().saturating_sub(1));
        let custom: Rc<Vec<_>> = Rc::new(
            all.iter()
                .map(|one| one.id.clone().filter(|id| self.removable(kind, id)))
                .collect(),
        );
        let targets = custom.clone();
        // Focus belongs to the grid. Anchor keyboard requests to the actual tile.
        let positions = Rc::new(RefCell::new(HashMap::new()));
        let drawn = positions.clone();
        let owner = cx.entity().downgrade();
        let view = GridView::new(
            id,
            Windowing::in_page(&grid.rows, &self.skins_scroll.0),
            all.len(),
            GridLayout::spread_gaps(room, CHOICE.0, CHOICE.1, space::S, space::S),
            move |at, _, _| {
                let one = &shown[at];
                let content = match kind {
                    Kind::Skin => skin_shown(one),
                    Kind::Cape => cape_shown(one, divider),
                };
                let Some(item) = targets[at].clone() else {
                    return Item::new(one.name.clone(), content).selected(on == Some(at));
                };
                let owner = owner.clone();
                let positions = drawn.clone();
                let content = content
                    .id(("appearance", at))
                    .debug_selector(move || format!("{id}-custom-{at}"))
                    .relative()
                    .child(skaera::widgets::menu::measure_bounds(move |bounds| {
                        positions.borrow_mut().insert(at, bounds.center());
                    }));
                let area = ContextMenuArea::new(("custom", at))
                    .size_full()
                    .on_request(move |request, _, cx| {
                        let _ = owner.update(cx, |launcher, cx| {
                            launcher.look_menu = Some(Removal {
                                kind,
                                id: item.clone(),
                                position: request.position,
                                keyboard: request.keyboard,
                                open: true,
                            });
                            cx.notify();
                        });
                    })
                    .child(content);
                Item::new(one.name.clone(), area).selected(on == Some(at))
            },
        )
        .label(label)
        // Moving the keyboard over them wears none: Mojang would hear of each.
        .mode(SelectionMode::None)
        .single_click_activate(true)
        .cursor(Some(cursor))
        .focus(&grid.focus)
        .focus_ring(&self.ring)
        .on_select(move |change, _, cx| {
            let Some(at) = change.cursor() else {
                return;
            };
            let _ = moved.update(cx, |launcher, cx| {
                match kind {
                    Kind::Skin => launcher.skins_grid.at = Some(at),
                    Kind::Cape => launcher.capes_grid.at = Some(at),
                }
                cx.notify();
            });
        })
        .on_activate(move |at, window, cx| {
            let Some(one) = chosen.get(at) else {
                return;
            };
            let _ = launcher.update(cx, |launcher, cx| {
                if on != Some(at) {
                    window.haptic(skaera::Haptic::Click);
                }
                launcher.put_on(kind, one.id.clone(), cx);
                cx.notify();
            });
        })
        .build(style, window, cx);
        div()
            .id(ElementId::Name(format!("{id}-keys").into()))
            .w_full()
            .on_key_down(
                cx.listener(move |launcher, event: &KeyDownEvent, window, cx| {
                    let key = &event.keystroke;
                    let menu = skaera::widgets::menu::context::is_menu_key(key);
                    let remove = key.key == "delete" && !key.modifiers.modified();
                    if !menu && !remove {
                        return;
                    }
                    cx.stop_propagation();
                    if event.is_held {
                        return;
                    }
                    let grid = match kind {
                        Kind::Skin => &launcher.skins_grid,
                        Kind::Cape => &launcher.capes_grid,
                    };
                    let at = grid
                        .at
                        .unwrap_or(cursor)
                        .min(custom.len().saturating_sub(1));
                    let Some(Some(item)) = custom.get(at) else {
                        return;
                    };
                    if remove {
                        launcher.take_off(kind, item, cx);
                    } else {
                        let position = positions
                            .borrow()
                            .get(&at)
                            .copied()
                            .or_else(|| window.focused_bounds().map(|bounds| bounds.center()))
                            .unwrap_or_else(|| {
                                point(
                                    window.viewport_size().width * 0.5,
                                    window.viewport_size().height * 0.5,
                                )
                            });
                        launcher.look_menu = Some(Removal {
                            kind,
                            id: item.clone(),
                            position,
                            keyboard: true,
                            open: true,
                        });
                    }
                    cx.notify();
                }),
            )
            .child(view)
            .into_any_element()
    }

    /// The picture of one to choose, once it's drawn: till then a skin's with
    /// its arms as they were.
    fn look(&self, look: &Look) -> Option<Arc<RenderImage>> {
        self.drawn.there(look).or_else(|| match look {
            Look::Skin(id, slim) => self.drawn.there(&Look::Skin(id.clone(), !slim)),
            Look::Cape(_) => None,
        })
    }

    /// Draws what there is to choose beside everything else, so that it's
    /// there when its page opens.
    pub(super) fn draw_looks(&self, cx: &mut Context<Self>) {
        let me = self.me();
        let skins = self.own_skins.iter().map(String::as_str).chain(BUILT_IN);
        let skins = skins.map(|id| Look::Skin(id.to_owned(), me.slim));
        let theirs = me.capes.iter().map(|cape| &cape.picture);
        let capes = theirs.chain(&self.own_capes).cloned().map(Look::Cape);
        let missing = self.drawn.missing(skins.chain(capes));
        if missing.is_empty() {
            return;
        }
        let store = self.store.clone();
        let drawing = cx.background_spawn(async move {
            let each = missing.into_iter();
            each.filter_map(|look| look.draw(&store).map(|picture| (look, shown(picture))))
                .collect()
        });
        cx.spawn(async move |launcher, cx| {
            let drawn = drawing.await;
            let _ = launcher.update(cx, |launcher, cx| {
                launcher.drawn.keep(drawn);
                launcher.heard += 1;
                cx.notify();
            });
        })
        .detach();
    }

    fn skin_choice(&self, id: &str, me: &Account) -> Choice {
        let name = match BUILT_IN.contains(&id) {
            true => {
                let mut name = id.to_owned();
                name[..1].make_ascii_uppercase();
                name
            }
            false => "Your skin".to_owned(),
        };
        Choice {
            id: Some(id.to_owned()),
            name,
            picture: self.look(&Look::Skin(id.to_owned(), me.slim)),
        }
    }

    fn cape_choice(&self, id: Option<&str>, name: &str) -> Choice {
        let picture = id.and_then(|id| self.look(&Look::Cape(id.to_owned())));
        Choice {
            id: id.map(str::to_owned),
            name: name.to_owned(),
            picture,
        }
    }
}

fn skin_shown(one: &Choice) -> Div {
    let picture = one.picture.clone();
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .children(picture.map(|picture| {
            img(picture)
                .w(px(SKIN_PREVIEW.0 as f32))
                .h(px(SKIN_PREVIEW.1 as f32))
        }))
}

/// A cape as it hangs, with its name.
fn cape_shown(one: &Choice, divider: Hsla) -> Div {
    let cloth = div()
        .w(px(35.))
        .h(px(56.))
        .rounded(px(3.))
        .overflow_hidden();
    let cloth = match one.picture.clone() {
        Some(picture) => cloth.child(img(picture).size_full()),
        None => cloth.border_2().border_color(divider),
    };
    div()
        .size_full()
        .pt(px(space::S))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(space::XS))
        .child(cloth)
        .child(
            div()
                .w(px(CHOICE.0 - 4.))
                .text_center()
                .text_size(text::CAPTION.px())
                .line_height(px(14.))
                .line_clamp(2)
                .child(one.name.clone()),
        )
}
