//! The page to play from: what was played last large at the top, with its
//! numbers beside it, then the other worlds, and the installations.

use super::grow::{Looks, Within};
use super::stands::{self, Stand};
use super::worlds::Spot;
use super::{Launcher, Open, Page, Tab, column, numbers, page_room};
use crate::blocks::{self, Block, block};
use crate::holds::{Drawn, HeldWorld};
use frogspawn_core::installation::Installation;
use frogspawn_core::launch::Place;
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use skaera::widgets::motion::{self, Places, Swap};
use skaera::widgets::navigation::PictureSpot;
use skaera::widgets::navigation::breakpoints::switcher_at_foot;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    Button, ButtonSize, HeaderBar, Menu, MenuButton, MenuItem, NavigationPage, PictureCard,
    ProgressBar, StatusPage, Style, ViewSwitcher, ViewSwitcherBar, ViewSwitcherItem,
};
use skaera::{
    AnyElement, Context, Corner, Div, ElementId, FontWeight, Img, Role, SharedString, Stateful,
    Window, div, img, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb,
    transparent_black,
};

pub(super) const WIDEST: f32 = 1040.;
const CARD: f32 = 230.;
const GAP: f32 = 16.;
/// A card's picture on a phone.
const SMALL: (f32, f32) = (104., 65.);
/// How tall an installation's card is.
const TALL: f32 = 124.;
/// Shorter than this, an installation's banner has no room for its name.
const BANNER: f32 = 270.;
/// Under the large picture: its name, its line and the button that plays it.
const WORDS: f32 = 76.;
/// How many worlds and servers there are under that.
const SPOTS: usize = 4;
/// How wide the card beside what was played last is, and how narrow a page has
/// no room for it there.
const BESIDE: f32 = 236.;
const NO_ROOM: f32 = 700.;
/// A picture's corners on a card.
pub(super) const CORNERS: f32 = radius::SURFACE - PictureCard::PADDING;

/// In the order they're shown.
const TABS: [Tab; 3] = [Tab::Play, Tab::Screenshots, Tab::Skins];

impl Launcher {
    /// `page`, or the one to play from, `at` so many pages in.
    pub(super) fn page_of(
        &mut self,
        page: Option<&Page>,
        at: usize,
        room: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        match page {
            Some(Page::Installation(id)) => match self.one(id).cloned() {
                Some(one) => self.installation_page(&one, room, style, cx),
                None => self.gone_page(style, cx),
            },
            Some(Page::Browse(id)) => {
                let one = self.one(id).cloned();
                self.browse_page(one.as_ref(), room, style, cx)
            }
            Some(Page::Packs) => self.browse_page(None, room, style, cx),
            Some(Page::Project(id, key)) => {
                let one = id.as_deref().and_then(|id| self.one(id)).cloned();
                self.project_page(one.as_ref(), key, room, style, cx)
            }
            Some(page) => match self.spot(page) {
                Some((one, spot)) => {
                    // From its installation's page, that's the one before.
                    let before = at.checked_sub(2).and_then(|under| self.pages.get(under));
                    let within = before == Some(&Page::Installation(one.id.clone()));
                    self.spot_page(&one, &spot, within, room, style, cx)
                }
                None => self.gone_page(style, cx),
            },
            None if self.settings.accounts.is_empty() => self.welcome_page(room, style, window, cx),
            None if self.tab == Tab::Skins => self.skins_page(room, style, window, cx),
            None if self.tab == Tab::Screenshots => self.screenshots_page(room, style, window, cx),
            None => self.home_page(room, style, window, cx),
        }
    }

    fn home_page(
        &mut self,
        room: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let page = self.tab_page("home", room, style, window, cx);
        let Some(first) = self.all.first().cloned() else {
            let add = self.button(
                Button::new("first-installation")
                    .primary()
                    .size(ButtonSize::Large)
                    .label("New installation"),
                style,
                cx,
                |launcher, window, cx| launcher.show_dialog(Open::Add, window, cx),
            );
            return page.content(
                self.comes(
                    StatusPage::new("no-installations", "Ready when you are")
                        .icon("cube")
                        .narrow(switcher_at_foot(room))
                        .child(add)
                        .build(style),
                    style,
                ),
            );
        };
        // Another world would be the large one till they're read.
        if !self.read {
            return page;
        }
        let (side, width) = page_room(room, WIDEST);
        let phone = switcher_at_foot(room);
        let same = self.same(style);
        let inside = Self::still(
            cx,
            "home-still",
            same,
            move |launcher, style, window, cx| {
                launcher.home_inside(first, width, phone, style, window, cx)
            },
        );
        page.scroll(&self.home_scroll.0).content(self.comes(
            column("home", &self.home_scroll, side, width, inside, style),
            style,
        ))
    }

    /// What has the large picture whatever's newer: the game that's open. Once
    /// it's closed it stays there until something else is played or made, as
    /// it goes back into that picture, and its own world is yet to be read.
    pub(super) fn last_played(
        &self,
        spots: &[(Installation, Spot)],
        first: &Installation,
    ) -> Option<(&String, &Place)> {
        if let Some(game) = self.open_game() {
            return Some((&game.id, &game.place));
        }
        let (id, place, at) = self.played.as_ref()?;
        let there = match place {
            Place::Title => self.one(id).is_some(),
            _ => spots
                .iter()
                .any(|(one, spot)| one.id == *id && spot.place() == *place),
        };
        let newest = spots.first().map_or(0, |(one, spot)| spot.newest(one));
        let newest = newest.max(first.played.unwrap_or(0)).max(first.created);
        (there && newest <= *at).then_some((id, place))
    }

    /// How tall the large card is, its picture and its words.
    fn hero_tall(window: &Window, phone: bool) -> f32 {
        let part = f32::from(window.page_size().height) * 0.42;
        match phone {
            true => part.clamp(200., 310.),
            // No less than what's beside it needs.
            false => part.clamp(306., 316.),
        }
    }

    /// How tall the picture on it is.
    fn picture_tall(window: &Window, phone: bool) -> f32 {
        Self::hero_tall(window, phone) - WORDS
    }

    fn home_inside(
        &self,
        first: Installation,
        width: f32,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let across = match phone {
            true => 1,
            false => ((width + GAP) / (CARD + GAP)).floor().max(1.) as usize,
        };
        let card = (width - GAP * (across as f32 - 1.)) / across as f32;
        self.places.made_again(None);
        // What was played last: a world or server, or an installation from its
        // own first screen. With a game open, that.
        let mut spots = self.spots();
        let open = self.last_played(&spots, &first);
        let last = match open {
            Some((id, place)) => spots
                .iter()
                .position(|(one, spot)| one.id == *id && spot.place() == *place),
            None => spots
                .first()
                .filter(|(one, spot)| spot.newest(one) >= first.played.unwrap_or(0))
                .map(|_| 0),
        };
        let last = last.map(|at| spots.remove(at));
        let first = match open.filter(|_| last.is_none()) {
            Some((id, _)) => self.one(id).cloned().unwrap_or(first),
            None => first,
        };
        let top = match &last {
            Some((one, spot)) => self.spot_hero(one, spot, true, phone, style, window, cx),
            None => self.hero(&first, true, phone, style, window, cx),
        };
        // The keyboard starts on what's likely wanted, not on the header.
        if self.starts.take() && self.surface.is_focused(window) {
            let id = if last.is_some() {
                "hero-spot"
            } else {
                "hero-last"
            };
            window.focus(&self.ring.handle(id.into(), cx));
        }
        let under = width < NO_ROOM;
        let banners = match phone {
            true => 1.,
            false => ((width + GAP) / (BANNER + GAP)).floor().clamp(1., 4.),
        };
        let others: Vec<Installation> = self
            .all
            .iter()
            .filter(|one| last.is_some() || one.id != first.id)
            .cloned()
            .collect();
        // As that changes, all there is grows or shrinks to its new place.
        // So it does as something comes or goes.
        let shown = spots.iter().take(SPOTS);
        let shown = shown.map(|(one, spot)| format!("{}-{}", one.id, spot.key()));
        let named = others.iter().map(|one| one.id.clone());
        let cards: Vec<String> = shown.chain(named).collect();
        let rows = (across, banners as u32, under);
        let layout = (rows, phone, width < numbers::FOUR, cards);
        let places = Places::new("home-places", layout, window, cx);
        let tall = (!under).then(|| Self::hero_tall(window, phone));
        let beside = match &last {
            Some((_, Spot::World(held))) => {
                let (mode, numbers) = (held.world.mode, &held.numbers);
                Some(Self::numbers_card(
                    mode, numbers, tall, width, style, window, cx,
                ))
            }
            // A server keeps its numbers to itself.
            Some(_) => None,
            None => Some(self.inside_card(&first, tall, width, style, window, cx)),
        };
        let top = places.holds("large", top);
        let top = match under {
            true => div().flex().flex_col().gap(px(GAP)).child(top),
            false => div()
                .flex()
                .gap(px(GAP))
                .child(div().flex_1().min_w_0().child(top)),
        };
        let beside = beside.map(|beside| places.holds("beside", beside));
        let beside = beside.map(|beside| match under {
            true => div().child(beside),
            false => div()
                .w(px(card.clamp(BESIDE, 260.)))
                .flex_none()
                .child(beside),
        });
        let top = top.children(beside);
        spots.truncate(SPOTS);
        let more = |id: &'static str, label: &'static str, open: Open| {
            let button = Button::new(id)
                .size(ButtonSize::Small)
                .icon("list-add")
                .label(label);
            let button = match open {
                Open::Add => button.shortcut("ctrl-n"),
                _ => button,
            };
            self.button(button, style, cx, move |launcher, window, cx| {
                launcher.show_dialog(open.clone(), window, cx);
            })
        };
        let new_world = self
            .can_hold_worlds()
            .next()
            .is_some()
            .then(|| more("new-world", "New world", Open::NewWorld));
        let new_server = self
            .ready()
            .next()
            .is_some()
            .then(|| more("add-server", "Add server", Open::AddServer));
        let news = [new_world, new_server].into_iter().flatten();
        let add = more("new-installation", "New installation", Open::Add);
        let servers = |spot: &Spot| matches!(spot, Spot::Server(_));
        let called = match (
            spots.iter().all(|(_, spot)| servers(spot)),
            spots.iter().any(|(_, spot)| servers(spot)),
        ) {
            (true, _) => "Servers",
            (_, true) => "Worlds and servers",
            _ => "Worlds",
        };
        let section = |title: Option<Stateful<Div>>, buttons: Vec<Stateful<Div>>| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(px(space::S))
                .mt(px(28.))
                .mb(px(space::M))
                .child(div().children(title))
                .child(div().flex().flex_wrap().gap(px(space::S)).children(buttons))
        };
        let grid = || div().flex().flex_wrap().gap(px(GAP));
        // Tab goes from one part to the next.
        let top = top.id("latest").focus_section();
        // Each part comes in after the last as the tab's gone to.
        let part = || div().flex().flex_col();
        let mut inside = part().child(motion::in_turn(top));
        let mut buttons: Vec<Stateful<Div>> = news.collect();
        if !spots.is_empty() {
            let title = Some(bold_title("spots", called));
            let cards = spots.iter().enumerate().map(|(index, (one, spot))| {
                let shown = self.spot_card(one, spot, card, phone, style, cx);
                let id = format!("{}-{}", one.id, spot.key());
                motion::turn_tile(
                    index,
                    across,
                    places.holds(ElementId::Name(id.into()), shown),
                )
            });
            let worlds = part()
                .child(motion::turn_grid_heading(
                    places.holds(
                        "worlds-title",
                        section(title, std::mem::take(&mut buttons))
                            .id("add-worlds")
                            .focus_section(),
                    ),
                ))
                .child(grid().children(cards).id("worlds").focus_section());
            inside = inside.child(worlds);
        }
        buttons.push(add);
        let title = (!others.is_empty()).then(|| bold_title("installations", "Installations"));
        let long = (width - GAP * (banners - 1.)) / banners;
        let cards = others.iter().enumerate().map(|(index, one)| {
            motion::turn_tile(
                index,
                banners as usize,
                places.holds(
                    ElementId::Name(one.id.clone().into()),
                    self.banner(one, long, style, cx),
                ),
            )
        });
        let installations = part()
            .child(motion::turn_grid_heading(
                places.holds(
                    "installations-title",
                    section(title, buttons)
                        .id("add-installations")
                        .focus_section(),
                ),
            ))
            .child(
                grid()
                    .children(cards)
                    .id("installations-all")
                    .focus_section(),
            );
        inside.child(installations).into_any_element()
    }

    /// The line on a world or server that's large. A phone has room for one
    /// thing: on its own page, whose it is comes right below.
    fn spot_hero_line(
        &self,
        one: &Installation,
        spot: &Spot,
        opens: bool,
        phone: bool,
    ) -> AnyElement {
        let words = match (phone, opens) {
            (true, true) => one.name.clone(),
            (true, false) => super::worlds::capital(&spot.played(one)),
            (false, _) => format!("{}, {}", one.name, spot.played(one)),
        };
        self.spot_line(one, words)
    }

    /// A world or a server large, with what plays it. It opens its page where
    /// `opens`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spot_hero(
        &self,
        one: &Installation,
        spot: &Spot,
        opens: bool,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let words = self.spot_hero_line(one, spot, opens, phone);
        // The page and the one it slides over both have one.
        let (id, play, land) = match opens {
            true => ("hero-spot", "play-spot", "land"),
            false => ("hero-its", "play-its", "land-its"),
        };
        let button = hero_button(play, style).pill().icon("play");
        let action = self.play_spot(button, one, spot, style, cx);
        let drawn = match spot {
            Spot::World(held) => held.drawn.clone(),
            Spot::Server(_) => None,
        };
        let art = |drawn| {
            let spot = match spot {
                Spot::World(held) => Spot::World(HeldWorld {
                    drawn,
                    ..held.clone()
                }),
                Spot::Server(_) => spot.clone(),
            };
            spot.picture(true, 112., CORNERS)
        };
        let name = format!("{land}-{}-{}", one.id, spot.key());
        let shown = Self::land(name, drawn, art, phone, window, cx);
        let page = spot.page(one);
        let place = match opens {
            true => self
                .places
                .opens(None, page.clone(), Looks::large(&page, phone)),
            false => self.places.top_of(&page),
        };
        self.hero_frame(
            id,
            spot.name().to_owned(),
            (shown, place, None),
            words,
            action,
            opens.then_some(page),
            phone,
            style,
            window,
            cx,
        )
    }

    /// The large picture of a world, or whatever `art` is. One that's drawn
    /// anew, as a world is once it's been played, fades in over the last.
    fn land(
        id: String,
        drawn: Option<Drawn>,
        art: impl Fn(Option<Drawn>) -> Div,
        phone: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let tall = Self::picture_tall(window, phone);
        let shown = |drawn| div().relative().w_full().h(px(tall)).child(art(drawn));
        let swap = Swap::new(SharedString::from(id), drawn.clone(), window, cx);
        // The last stays whole under it: it fills its place, and would darken if
        // it faded too.
        let under = swap.was().map(|was| shown(was).absolute().inset_0());
        let fades = under.is_some().then(|| div().into_any_element());
        div().absolute().inset_0().children(under).child(swap.draw(
            shown(drawn),
            fades,
            transparent_black(),
        ))
    }

    fn spot_card(
        &self,
        one: &Installation,
        spot: &Spot,
        width: f32,
        phone: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = format!("{}-{}", one.id, spot.key());
        let id = format!("play-{key}");
        let button = card_button(id);
        let play = self.play_spot(button, one, spot, &PictureCard::inside(style), cx);
        let line = small(style).child(self.spot_line(one, one.name.clone()));
        self.card_frame(
            &key,
            spot.name().to_owned(),
            spot.picture(false, if phone { 40. } else { 72. }, 0.),
            line,
            Some(play),
            spot.page(one),
            width,
            phone.then_some(SMALL),
            style,
            cx,
        )
    }

    /// What a tab shows, coming in when the tab's gone to. The header stays.
    pub(super) fn comes(&self, inside: impl IntoElement, style: &Style) -> AnyElement {
        let at = TABS.iter().position(|tab| *tab == self.tab).unwrap_or(0);
        motion::crossfade("tab-comes", self.tab, style.main, inside)
            .along(at, skaera::Axis::Horizontal)
            .into_any_element()
    }

    /// Transfer keyboard focus before drawing. Otherwise the outgoing page
    /// can take focus with it and force a second layout to restore it.
    pub(super) fn select_tab(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(&tab) = TABS.get(at) {
            window.focus(&self.ring.handle(("tab", at).into(), cx));
            self.show_tab(tab, cx);
        }
    }

    /// One of the tabs' pages: who plays at the start of its header, the tabs
    /// in the middle, or along the foot of a narrow window.
    pub(super) fn tab_page(
        &self,
        title: &'static str,
        room: f32,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let foot = switcher_at_foot(room);
        let accounts = self.accounts(style, window, cx);
        let tab = |name: &'static str, icon| ViewSwitcherItem::new(name, name).icon(icon);
        let (play, shots) = (tab("Play", "play"), tab("Screenshots", "image"));
        let skins = tab("Skins", "system-users");
        let active = TABS.iter().position(|tab| *tab == self.tab).unwrap_or(0);
        let show = cx.listener(|launcher, at: &usize, _, cx| {
            launcher.show_tab(TABS[(*at).min(2)], cx);
            cx.notify();
        });
        let corners = if foot { radius::PILL } else { radius::TAB };
        let ring = |at: usize, tab| self.ring.control(tab, ("tab", at).into(), corners, cx);
        let mut header = self.header("tabs-header", cx).start(accounts);
        let mut page = NavigationPage::new("tabs", title).background(style.main);
        if foot {
            let tabs = ViewSwitcherBar::new("tabs")
                .item(play)
                .item(shots)
                .item(skins)
                .label("Pages")
                .active(active)
                .reveal(true)
                .on_activate(show)
                .build_with(style, ring);
            page = page.floating_bar(tabs);
        } else {
            let tabs = ViewSwitcher::new("tabs")
                .item(play)
                .item(shots)
                .item(skins)
                .label("Pages")
                .active(active)
                .on_activate(show)
                .build_with(style, ring);
            header = header.title(tabs);
        }
        let header = match self.downloads_button(style, window, cx) {
            Some(downloads) if self.phone => {
                let menu = self.main_menu(cx).mobile_header();
                let menu = menu.build(style, window, cx);
                header.end(HeaderBar::actions(
                    "header-pill",
                    [downloads.into_any_element(), menu.into_any_element()],
                ))
            }
            downloads => {
                let menu = self.main_menu(cx);
                let menu = if self.phone {
                    menu.mobile_header()
                } else {
                    menu
                };
                let header = header.when_some(downloads, HeaderBar::end);
                header.end(menu.build(style, window, cx))
            }
        };
        page.header(header)
    }

    /// A page's header, whose Close asks first with a game open.
    pub(super) fn header(&self, id: &'static str, cx: &Context<Self>) -> HeaderBar {
        HeaderBar::new(id)
            .touch(self.phone)
            // In a narrow window its title goes right up to what's beside it.
            .gap(px(space::M))
            .on_close(Self::act(cx, |launcher, _, cx| launcher.quit(cx)))
    }

    fn main_menu(&self, cx: &mut Context<Self>) -> MenuButton {
        let shortcuts = MenuItem::new("menu-shortcuts", "Keyboard shortcuts")
            .shortcut("ctrl-?")
            .on_activate(Self::act(cx, |launcher, window, cx| {
                launcher.show_dialog(Open::Shortcuts, window, cx);
            }));
        let about = MenuItem::new("menu-about", "About Frogspawn")
            .on_activate(Self::act(cx, |launcher, window, cx| {
                launcher.show_dialog(Open::About, window, cx)
            }));
        let settings = MenuItem::new("menu-settings", "Settings")
            .shortcut("ctrl-,")
            .on_activate(Self::act(cx, Self::show_settings));
        MenuButton::new("main-menu")
            .touch(self.phone)
            .icon("open-menu")
            .label("Menu")
            .menu(Menu::new().item(shortcuts).item(about).item(settings))
            .focus_ring(&self.ring)
    }

    fn version_label(one: &Installation) -> String {
        if one.horizon {
            format!("Rust Edition · {}", one.version)
        } else {
            one.version.clone()
        }
    }

    /// Its version, what runs its mods and when it was played. How many mods
    /// there are is on their tab.
    fn about(one: &Installation) -> String {
        if one.horizon {
            return Self::version_label(one);
        }
        let loader = one.loader.as_ref().map(|loader| loader.kind.name());
        let loader = loader.map_or(String::new(), |name| format!(", {name}"));
        match one.played {
            Some(at) => format!("Version {}{loader}, played {}", one.version, day_of(at)),
            None => format!("Version {}{loader}, not played yet", one.version),
        }
    }

    /// The line on `one`, large: what's happening to it. The first page has what's
    /// in it on a card beside that.
    fn hero_line(&self, one: &Installation, first: bool) -> AnyElement {
        let line: SharedString = if self.getting.contains_key(&one.id) {
            "Getting it ready".into()
        } else if let Some(why) = self.stopped.get(&one.id) {
            format!("Download stopped. {why}").into()
        } else {
            match one.played {
                _ if !first => Self::about(one).into(),
                Some(at) => format!("Played {}", day_of(at)).into(),
                None => "Not played yet".into(),
            }
        };
        div().line_clamp(2).child(line).into_any_element()
    }

    /// The button on it, called `name`.
    fn hero_play(&self, name: &'static str, one: &Installation, style: &Style) -> Button {
        match self.stopped.contains_key(&one.id) {
            true => hero_button(name, style).label("Try again"),
            false => hero_button(name, style).pill().icon("play").label("Launch"),
        }
    }

    /// `one` large, with what's happening to it and the button that plays it.
    /// It opens its page where `opens`.
    pub(super) fn hero(
        &self,
        one: &Installation,
        opens: bool,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = one.id.clone();
        let action = match self.getting.get(&id) {
            Some(progress) => div()
                // On a phone the block is beside it.
                .w(px(if phone { 120. } else { 180. }))
                .h(px(40.))
                .flex()
                .items_center()
                .child(Self::bar("hero-progress", progress.fraction(), style))
                .into_any_element(),
            None => {
                let stopped = self.stopped.contains_key(&id);
                // The page and the one it slides over both have one.
                let name = if opens { "play-last" } else { "play-this" };
                let button = self.hero_play(name, one, style);
                self.button(
                    button,
                    style,
                    cx,
                    move |launcher, window, cx| match stopped {
                        true => launcher.get_ready(&id, cx),
                        false => launcher.play(&id, window, cx),
                    },
                )
                .into_any_element()
            }
        };
        let own = Page::Installation(one.id.clone());
        let stand = Stand::large(phone);
        // It goes to its place on a phone and back.
        let places = if opens { "block-last" } else { "block-this" };
        let places = Places::new(places, phone, window, cx);
        let shown = places.holds("block", stand.block(block(&one.block), style));
        let shown = div().absolute().inset_0().child(shown);
        let place = match opens {
            true => self
                .places
                .opens(None, own.clone(), Looks::large(&own, phone)),
            false => self.places.top_of(&own),
        };
        let page = opens.then_some(own);
        self.hero_frame(
            if opens { "hero-last" } else { "hero-this" },
            one.name.clone(),
            (shown, place, Some(stand)),
            self.hero_line(one, opens),
            action,
            page,
            phone,
            style,
            window,
            cx,
        )
    }

    /// A large picture, and the place it's in, on a card with a name, a line
    /// and what plays it: over them, or a block that stands behind them. All of it opens `page`.
    #[allow(clippy::too_many_arguments)]
    fn hero_frame(
        &self,
        id: &'static str,
        name: String,
        (shown, place, stand): (Div, PictureSpot, Option<Stand>),
        line: AnyElement,
        action: AnyElement,
        page: Option<Page>,
        phone: bool,
        style: &Style,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let level = if page.is_some() { 2 } else { 1 };
        let card = PictureCard::new(id, name)
            .large()
            .heading(level)
            .line(line)
            .end(action)
            .focus_ring(&self.ring);
        let card = match stand {
            Some(stand) => {
                let tall = Self::hero_tall(window, phone);
                card.picture_behind(shown, tall, stand.clear)
                    .grows_from(&place)
            }
            None => {
                let shown = div().relative().size_full().child(shown);
                card.picture(place.holds(shown), Self::picture_tall(window, phone))
            }
        };
        let card = match page {
            Some(page) => {
                let open = Self::act(cx, move |launcher, window, cx| {
                    launcher.go(page.clone(), window, cx);
                });
                let card = card.description("Open its page");
                card.on_click(move |_, window, cx| open(window, cx))
            }
            None => card,
        };
        let card = card.build(style, cx);
        // A page grows out of the whole of an installation's.
        match stand {
            Some(_) => place.holds(card).into_any_element(),
            None => card.into_any_element(),
        }
    }

    fn bar(id: &'static str, fraction: f32, style: &Style) -> Div {
        ProgressBar::new(fraction)
            .id(id)
            .label("Download")
            .height(6.)
            .glide(ElementId::Name(format!("{id}-glide").into()))
            .build(style)
    }

    /// What's on the card of `one`, but for its block: as it is there, for a
    /// game's window to grow out of.
    pub(super) fn words_on(
        &self,
        one: &Installation,
        large: bool,
        first: bool,
        style: &Style,
    ) -> [(Corner, Div); 2] {
        let (named, lined, edge) = match large {
            true => (text::TITLE_1, text::BODY, space::XL),
            false => (text::TITLE_4, text::SECONDARY, space::L),
        };
        let line = match large {
            true => self.hero_line(one, first),
            false => div().child(Self::version_label(one)).into_any_element(),
        };
        let button = (!self.getting.contains_key(&one.id)).then(|| match large {
            true => self
                .hero_play("was-large", one, style)
                .touch(self.phone)
                .build(style),
            false => installation_button("was-small", self.stopped.contains_key(&one.id))
                .touch(self.phone)
                .build(&PictureCard::inside(style)),
        });
        let name = div()
            .text_size(named.px())
            .line_height(named.line_px())
            .font_weight(FontWeight::SEMIBOLD)
            .child(one.name.clone());
        let line = small(style)
            .text_size(lined.px())
            .line_height(lined.line_px())
            .child(line);
        let held = || div().absolute().inset_0().p(px(edge)).flex().items_start();
        [
            (Corner::TopLeft, held().child(div().child(name).child(line))),
            (Corner::BottomLeft, held().items_end().children(button)),
        ]
    }

    /// An installation, with its block running out of its card.
    fn banner(
        &self,
        one: &Installation,
        width: f32,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let id = one.id.clone();
        let line = match self.getting.get(&id) {
            Some(progress) => div()
                .h(text::SECONDARY.line_px())
                .flex()
                .items_center()
                .child(
                    ProgressBar::new(progress.fraction())
                        .id(ElementId::Name(format!("progress-{id}").into()))
                        .label(format!("Download of {}", one.name))
                        .build(style),
                ),
            None => div()
                .truncate()
                .child(match self.stopped.contains_key(&id) {
                    true => "Download stopped".to_owned(),
                    false => Self::version_label(one),
                }),
        };
        let stopped = self.stopped.contains_key(&id);
        let action = (!self.getting.contains_key(&id)).then(|| {
            let name = format!("launch-{id}");
            let id = id.clone();
            let button = installation_button(name, stopped);
            self.button(
                button,
                &PictureCard::inside(style),
                cx,
                move |launcher, window, cx| match stopped {
                    true => launcher.get_ready(&id, cx),
                    false => launcher.play(&id, window, cx),
                },
            )
            .into_any_element()
        });
        let page = Page::Installation(one.id.clone());
        let looks = Looks {
            size: 0.,
            corners: radius::SURFACE,
            phone: false,
            within: Within::Banner,
        };
        let place = self.places.opens(None, page.clone(), looks);
        let open = Self::act(cx, move |launcher, window, cx| {
            launcher.go(page.clone(), window, cx);
        });
        let stand = Stand::SMALL;
        let shown = stand.holds(block(&one.block), style);
        let card = PictureCard::new(format!("open-{}", one.id), one.name.clone())
            .description("Open its page")
            .picture_behind(shown, TALL, stand.clear)
            .grows_from(&place)
            .line(line)
            .focus_ring(&self.ring)
            .on_click(move |_, window, cx| open(window, cx));
        let card = match action {
            Some(action) => card.end(action),
            None => card,
        };
        div()
            .w(px(width))
            .child(place.holds(card.build(style, cx)))
            .into_any_element()
    }

    /// A picture, a name and a line under it, and a button, opening `page`. The
    /// picture's above the rest, or `beside` it, this large.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn card_frame(
        &self,
        id: &str,
        name: String,
        picture: Div,
        line: Div,
        end: Option<AnyElement>,
        page: Page,
        width: f32,
        beside: Option<(f32, f32)>,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let looks = Looks {
            size: if beside.is_some() { 40. } else { 72. },
            corners: CORNERS,
            phone: false,
            within: Within::Card,
        };
        let place = self.places.opens(None, page.clone(), looks);
        let picture = place.holds(picture);
        let open = Self::act(cx, move |launcher, window, cx| {
            launcher.go(page.clone(), window, cx);
        });
        let card = PictureCard::new(format!("open-{id}"), name)
            .description("Open its page")
            .line(line)
            .focus_ring(&self.ring)
            .on_click(move |_, window, cx| open(window, cx));
        let card = match beside {
            Some(size) => card.picture_beside(picture, size),
            None => {
                let across = width - 2. * PictureCard::PADDING;
                card.picture(picture, (across * 9. / 16.).round())
            }
        };
        let card = match end {
            Some(end) => card.end(end),
            None => card,
        };
        div()
            .w(px(width))
            .child(card.build(style, cx))
            .into_any_element()
    }
}

/// Worlds and installations use the same compact action on a card.
fn card_button(id: impl Into<SharedString>) -> Button {
    Button::new(id).size(ButtonSize::Medium)
}

fn installation_button(id: impl Into<SharedString>, stopped: bool) -> Button {
    card_button(id).label(if stopped { "Try again" } else { "Launch" })
}

/// The button on the large card.
fn hero_button(name: &'static str, style: &Style) -> Button {
    let button = Button::new(name).size(ButtonSize::Large);
    // White is lost on a light card.
    match style.light {
        true => button.primary(),
        false => button.white(),
    }
}

/// A heading over part of a page.
pub(super) fn bold_title(id: &'static str, words: &'static str) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(words)
        .text_size(text::TITLE.px())
        .font_weight(FontWeight::SEMIBOLD)
        .child(words)
}

/// The line under a card's name.
pub(super) fn small(style: &Style) -> Div {
    div()
        .text_size(text::SECONDARY.px())
        .line_height(text::SECONDARY.line_px())
        .font_weight(FontWeight::NORMAL)
        .text_color(style.muted)
}

/// The block called `id` on its own colour, where there's little room.
pub(super) fn small_picture(id: &str, corners: f32) -> Div {
    let block = block(id);
    let shown = stands::shown(block, blocks::SMALL).map(on_small);
    on_colour(block, corners).children(shown)
}

/// A block's own picture, with room round it on a small one.
pub(super) fn on_small(shown: Img) -> Div {
    div().relative().size(relative(0.86)).child(shown)
}

/// What's behind that: its shades, and the shadow it throws on them.
pub(super) fn on_colour(block: &Block, corners: f32) -> Div {
    let [from, to] = block.shades();
    // nothing-custom: block, the shades of a block's colour.
    let shades = linear_gradient(
        135.,
        linear_color_stop(rgb(from), 0.),
        linear_color_stop(rgb(to), 1.),
    );
    // nothing-custom: block, a picture of a block on its colour.
    div()
        .absolute()
        .inset_0()
        .rounded(px(corners))
        .bg(shades)
        .flex()
        .items_center()
        .justify_center()
        .child(img(blocks::SHADOW).absolute().inset_0().size_full())
}

fn moment(seconds: u64) -> Timestamp {
    let seconds = i64::try_from(seconds).ok();
    seconds
        .and_then(|seconds| Timestamp::from_second(seconds).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

/// The day so many seconds after 1970 began.
pub(super) fn day_of(seconds: u64) -> String {
    day(moment(seconds))
}

/// The time then, here: "14:05".
pub(super) fn clock(seconds: u64) -> String {
    local_time(moment(seconds))
}

pub(super) fn local_time(at: Timestamp) -> String {
    let here = at.to_zoned_datetime(TimeZone::system());
    here.strftime("%H:%M").to_string()
}

/// The day `at` was, here, as it's said today.
pub(super) fn day(at: Timestamp) -> String {
    let zone = TimeZone::system();
    let now = Timestamp::now().to_zoned_datetime(zone.clone());
    day_words(&at.to_zoned_datetime(zone), &now)
}

/// The day `then` was, said on `now`.
fn day_words(then: &ZonedDateTime, now: &ZonedDateTime) -> String {
    let since = (now.date() - then.date()).get_days();
    let format = match since {
        ..=0 => return "today".to_owned(),
        1 => return "yesterday".to_owned(),
        2..=6 => "%A",
        _ if then.year() == now.year() => "%B %-d",
        _ => "%B %-d, %Y",
    };
    then.strftime(format).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_launch_actions_match_world_cards_even_during_growth() {
        let world = card_button("world").label("Play");
        assert_eq!(world.radius(), radius::COMPACT);
        for stopped in [false, true] {
            assert_eq!(
                installation_button("was-small", stopped).radius(),
                world.radius()
            );
        }
    }

    #[test]
    fn days_are_said_as_people_say_them() {
        let at = |words: &str| -> ZonedDateTime { format!("{words}T12:00[UTC]").parse().unwrap() };
        let now = at("2026-12-24");
        for (day, words) in [
            ("2026-12-24", "today"),
            ("2026-12-23", "yesterday"),
            ("2026-12-20", "Sunday"),
            ("2026-12-12", "December 12"),
            ("2025-12-31", "December 31, 2025"),
        ] {
            assert_eq!(day_words(&at(day), &now), words);
        }
    }
}
