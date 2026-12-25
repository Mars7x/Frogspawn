//! The page to play from: the last played installation large at the top, the
//! others as cards under it.

use super::game::Still;
use super::grow::{Looks, Within};
use super::worlds::Spot;
use super::{HERO_RADIUS, Launcher, Open, Page, Tab, column, page_room};
use crate::blocks::{self, Block, block};
use crate::holds::{Drawn, HeldWorld};
use frogspawn_core::installation::Installation;
use frogspawn_core::launch::Place;
use frogspawn_core::modrinth::Sort;
use frogspawn_core::mods::Added;
use jiff::{Timestamp, ZonedDateTime, tz::TimeZone};
use skaera::widgets::motion::{self, Swap};
use skaera::widgets::navigation::breakpoints::switcher_at_foot;
use skaera::widgets::press::whole_light;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    Button, ButtonSize, HeaderBar, Menu, MenuButton, MenuItem, NavigationPage, PictureCard,
    ProgressBar, StatusIndicator, StatusPage, Style, Tag, ViewSwitcher, ViewSwitcherBar,
    ViewSwitcherItem,
};
use skaera::{
    AnyElement, Context, Div, ElementId, FontWeight, Img, ObjectFit, Role, SharedString, Stateful,
    Window, black, div, img, linear_color_stop, linear_gradient, prelude::*, px, rgb, white,
};
use std::time::Duration;

pub(super) const WIDEST: f32 = 1040.;
const CARD: f32 = 230.;
const GAP: f32 = 16.;
/// A card's picture on a phone.
const SMALL: (f32, f32) = (104., 65.);

/// In the order they're shown.
const TABS: [Tab; 3] = [Tab::Play, Tab::Screenshots, Tab::Skins];

impl Launcher {
    /// `page`, or the one to play from.
    pub(super) fn page_of(
        &mut self,
        page: Option<&Page>,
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
                Some((one, spot)) => self.spot_page(&one, &spot, room, style, cx),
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
                "first-installation",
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
                        .narrow(room < 550.)
                        .child(add)
                        .build(style),
                    style,
                ),
            );
        };
        let (side, width) = page_room(room, WIDEST);
        let phone = room < 550.;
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

    /// How tall the large picture is.
    fn hero_tall(window: &Window) -> f32 {
        (f32::from(window.viewport_size().height) * 0.42).clamp(200., 316.)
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
            Some((one, spot)) => self.spot_hero(one, spot, phone, style, window, cx),
            None => self.hero(&first, true, phone, style, window, cx),
        };
        spots.truncate(4);
        let others: Vec<Installation> = self
            .all
            .iter()
            .filter(|one| last.is_some() || one.id != first.id)
            .cloned()
            .collect();
        let more = |id: &'static str, label: &'static str, open: Open| {
            let button = Button::new(id)
                .size(ButtonSize::Small)
                .icon("list-add")
                .label(label);
            let button = match open {
                Open::Add => button.shortcut("ctrl-n"),
                _ => button,
            };
            self.button(id, button, style, cx, move |launcher, window, cx| {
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
        let mut inside = div().flex().flex_col().child(top);
        let mut buttons: Vec<Stateful<Div>> = news.collect();
        if !spots.is_empty() {
            let title = Some(bold_title("spots", called));
            let cards = spots
                .iter()
                .map(|(one, spot)| self.spot_card(one, spot, card, phone, style, cx));
            inside = inside
                .child(section(title, std::mem::take(&mut buttons)))
                .child(grid().children(cards));
        }
        buttons.push(add);
        let title = (!others.is_empty()).then(|| bold_title("installations", "Installations"));
        let cards = others
            .iter()
            .map(|one| self.card(one, card, phone, style, cx));
        inside
            .child(section(title, buttons))
            .child(grid().children(cards))
            .into_any_element()
    }

    /// The line on the world or server last played.
    pub(super) fn spot_hero_line(&self, one: &Installation, spot: &Spot) -> AnyElement {
        let words = match self.plays_at(&one.id, &spot.place()) {
            true => one.name.clone(),
            false => format!("{}, {}", one.name, spot.played(one)),
        };
        self.spot_line(one, words)
    }

    /// The world or server last played, large.
    fn spot_hero(
        &self,
        one: &Installation,
        spot: &Spot,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let words = self.spot_hero_line(one, spot);
        let button = hero_button("play-spot").icon("play");
        let action = self.play_spot("play-spot".to_owned(), button, one, spot, style, cx);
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
            let shown = spot.picture(!phone, 112., HERO_RADIUS);
            // Clear of the words, which reach under it there.
            match phone && !spot.is_drawn() {
                true => shown.pb(px(110.)),
                false => shown,
            }
        };
        let land = (self.left_at(&spot.page(one)), drawn);
        let name = format!("land-{}-{}", one.id, spot.key());
        let shown = Self::land(name, land, art, style, window, cx);
        let looks = Looks {
            size: 112.,
            corners: HERO_RADIUS,
            wide: !phone,
            within: Within::Hero,
        };
        let shown = shown.child(self.places.opens(None, spot.page(one), looks));
        self.hero_frame(
            "hero-spot",
            spot.name().to_owned(),
            shown,
            words,
            action,
            Some(spot.page(one)),
            self.is_open(&spot.page(one)),
            phone,
            style,
            window,
            cx,
        )
    }

    /// The large picture: the game as it was left while it's open, or `art`.
    /// Either fades in over the one before: a world is drawn anew once it's
    /// been played.
    fn land(
        id: String,
        land: (Option<Still>, Option<Drawn>),
        art: impl Fn(Option<Drawn>) -> Div,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let tall = Self::hero_tall(window);
        let shown = |(left, drawn): (Option<Still>, Option<Drawn>)| {
            let shown = div().relative().w_full().h(px(tall));
            match left {
                Some(left) => shown
                    .rounded(px(HERO_RADIUS))
                    .overflow_hidden()
                    .child(left.view()),
                None => shown.child(art(drawn)),
            }
        };
        let swap = Swap::new(SharedString::from(id), land.clone(), window, cx);
        let old = swap.was().map(|was| shown(was).into_any_element());
        swap.draw(shown(land), old, style.main).absolute().inset_0()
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
        let button = Button::new(id.clone()).size(ButtonSize::Medium);
        let play = self.play_spot(id, button, one, spot, &PictureCard::inside(style), cx);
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
        motion::crossfade("tab-comes", self.tab, style.main, inside).into_any_element()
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
        let ring = |at: usize, tab| {
            self.ring
                .control(tab, ("tab", at).into(), radius::BUTTON, cx)
        };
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
            page = page.bottom_bar(tabs);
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
        if let Some(downloads) = self.downloads_button(style, window, cx) {
            header = header.end(downloads);
        }
        // On the page to play from, the game itself is there to go back to.
        if let Some(name) = self.open_name().filter(|_| self.tab != Tab::Play) {
            let button = Button::new("back-in").size(ButtonSize::Small);
            let button = button
                .indicator(style.success)
                .label(if foot { "Open now".to_owned() } else { name })
                .tooltip("Go back in");
            let back = self.button("back-in", button, style, cx, |launcher, window, cx| {
                let game = launcher.game.as_ref();
                if let Some((id, place)) = game.map(|game| (game.id.clone(), game.place.clone())) {
                    launcher.play_at(&id, place, window, cx);
                }
            });
            header = header.end(back);
        }
        page.header(header.end(self.main_menu(style, window, cx)))
    }

    /// A page's header, whose Close asks first with a game open.
    pub(super) fn header(&self, id: &'static str, cx: &Context<Self>) -> HeaderBar {
        HeaderBar::new(id).on_close(Self::act(cx, |launcher, _, cx| launcher.quit(cx)))
    }

    fn main_menu(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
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
            .icon("open-menu")
            .label("Menu")
            .menu(Menu::new().item(shortcuts).item(about).item(settings))
            .focus_ring(&self.ring)
            .build(style, window, cx)
    }

    /// "Fabric", "Fabric and 12 mods": what `id` has besides the game.
    fn mods_in(&self, id: &str) -> Option<String> {
        let loader = self.one(id)?.loader.as_ref()?.kind.name();
        let on = |added: &&Added| added.on && added.sort == Sort::Mod;
        Some(match self.holds_of(id).mods.iter().filter(on).count() {
            0 => loader.to_owned(),
            1 => format!("{loader} and 1 mod"),
            mods => format!("{loader} and {mods} mods"),
        })
    }

    /// Its version, its mods and when it was played.
    fn about(&self, one: &Installation) -> String {
        let mods = self.mods_in(&one.id);
        let mods = mods.map_or(String::new(), |mods| format!(", {mods}"));
        match one.played {
            Some(at) => format!("Version {}{mods}, played {}", one.version, day_of(at)),
            None => format!("Version {}{mods}, not played yet", one.version),
        }
    }

    /// What the button that plays `one` says.
    fn play_words(&self, one: &Installation) -> &'static str {
        match self.open_game().is_some_and(|game| game.id == one.id) {
            true => "Go back in",
            false => "Open Minecraft",
        }
    }

    /// The line on `one`, large: what's happening to it.
    pub(super) fn hero_line(&self, one: &Installation) -> AnyElement {
        let line: SharedString = if self.getting.contains_key(&one.id) {
            "Getting it ready".into()
        } else if let Some(why) = self.stopped.get(&one.id) {
            format!("Download stopped. {why}").into()
        } else {
            self.about(one).into()
        };
        div().truncate().child(line).into_any_element()
    }

    /// The button on it, called `name`.
    pub(super) fn hero_play(&self, name: &'static str, one: &Installation) -> Button {
        match self.stopped.contains_key(&one.id) {
            true => hero_button(name).label("Try again"),
            false => hero_button(name).icon("play").label(self.play_words(one)),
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
    ) -> Stateful<Div> {
        let id = one.id.clone();
        let action = match self.getting.get(&id) {
            Some(progress) => div()
                .w(px(180.))
                .h(px(40.))
                .flex()
                .items_center()
                .child(self.bar("hero-progress", progress.fraction(), style))
                .into_any_element(),
            None => {
                let stopped = self.stopped.contains_key(&id);
                // The page and the one it slides over both have one.
                let name = if opens { "play-last" } else { "play-this" };
                let button = self.hero_play(name, one);
                self.button(
                    name,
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
        let land = (self.left_at(&own), None);
        let art = |_| picture(one, true, HERO_RADIUS, blocks::LARGE);
        let name = format!("land-{}-{opens}", one.id);
        let shown = Self::land(name, land, art, style, window, cx);
        let shown = match opens {
            true => {
                let looks = Looks {
                    size: 0.,
                    corners: HERO_RADIUS,
                    wide: true,
                    within: Within::Hero,
                };
                shown.child(self.places.opens(None, own.clone(), looks))
            }
            false => shown.child(self.places.tops(own.clone())),
        };
        let page = opens.then_some(own);
        self.hero_frame(
            if opens { "hero-last" } else { "hero-this" },
            one.name.clone(),
            shown,
            self.hero_line(one),
            action,
            page,
            self.open_game().is_some_and(|game| game.id == one.id),
            phone,
            style,
            window,
            cx,
        )
    }

    /// A large picture with a name and a line on it, and what plays it. All
    /// of it opens `page`.
    #[allow(clippy::too_many_arguments)]
    fn hero_frame(
        &self,
        id: &'static str,
        name: String,
        shown: Div,
        line: AnyElement,
        action: AnyElement,
        page: Option<Page>,
        open: bool,
        phone: bool,
        style: &Style,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let level = if page.is_some() { 2 } else { 1 };
        let words = hero_words(level, name.clone(), line, open, phone);
        let close = open.then(|| {
            let name = format!("{id}-close");
            let button = close_button(name.clone(), self.is_closing());
            self.button(name, button, style, cx, |launcher, _, _| {
                launcher.close_from_here();
            })
        });
        let action = hero_actions(close, action);
        let light = cx.global::<Style>().picture_light();
        let light = page.is_some().then(|| whole_light(id, light, HERO_RADIUS));
        let (lit, over) = light.unzip();
        // nothing-custom: block, a picture with a name on it.
        div()
            .id(id)
            .relative()
            .w_full()
            .h(px(Self::hero_tall(window)))
            .rounded(px(HERO_RADIUS))
            .overflow_hidden()
            .child(shown)
            .child(hero_shade(HERO_RADIUS))
            .children(lit)
            .children(page.map(|page| self.opener("open-hero", name, page, HERO_RADIUS, cx)))
            .child(words)
            .children(open.then(|| open_tag(style)))
            .child(hero_action(phone).block_mouse_except_scroll().child(action))
            .children(over)
    }

    fn bar(&self, id: &'static str, fraction: f32, style: &Style) -> Div {
        ProgressBar::new(fraction)
            .id(id)
            .label("Download")
            .height(6.)
            .track(white().opacity(0.3))
            .fill(white())
            .glide(ElementId::Name(format!("{id}-glide").into()))
            .build(style)
    }

    /// What opens a page: all of its picture or card, under
    /// the buttons on it.
    fn opener(
        &self,
        id: impl Into<SharedString>,
        name: String,
        page: Page,
        corners: f32,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id: SharedString = id.into();
        let open = Self::act(cx, move |launcher, window, _| {
            launcher.go(page.clone(), window);
        });
        let area = div()
            .id(ElementId::Name(id.clone()))
            .size_full()
            .tab_index(0)
            .role(Role::Button)
            .aria_label(name)
            .aria_description("Open its page")
            .on_click(move |_, window, cx| open(window, cx));
        div()
            .id(ElementId::Name(format!("{id}-place").into()))
            .absolute()
            .inset_0()
            .child(self.ring.control(area, ElementId::Name(id), corners, cx))
    }

    fn card(
        &self,
        one: &Installation,
        width: f32,
        phone: bool,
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
            None if self.plays(&id) => {
                let open = StatusIndicator::new(format!("open-{id}"), "Open now");
                div().flex().child(open.colour(style.success).build(style))
            }
            None => small(style)
                .truncate()
                .child(match self.stopped.contains_key(&id) {
                    true => "Download stopped".to_owned(),
                    false => match self.mods_in(&id) {
                        Some(mods) => format!("{}, {mods}", one.version),
                        None => one.version.clone(),
                    },
                }),
        };
        let retry = self.stopped.contains_key(&id).then(|| {
            let name = format!("retry-{id}");
            let id = id.clone();
            let button = Button::new(name.clone())
                .size(ButtonSize::Small)
                .label("Try again");
            let style = PictureCard::inside(style);
            self.button(name, button, &style, cx, move |launcher, _, cx| {
                launcher.get_ready(&id, cx);
            })
            .into_any_element()
        });
        self.card_frame(
            &id,
            one.name.clone(),
            picture(one, false, 0., blocks::CARD),
            line,
            retry,
            Page::Installation(id.clone()),
            width,
            phone.then_some(SMALL),
            style,
            cx,
        )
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
            corners: radius::SURFACE - PictureCard::PADDING,
            wide: false,
            within: Within::Card,
        };
        let picture = picture.child(self.places.opens(None, page.clone(), looks));
        let open = Self::act(cx, move |launcher, window, _| {
            launcher.go(page.clone(), window);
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

/// The button on a large picture.
pub(super) fn hero_button(name: &'static str) -> Button {
    Button::new(name).primary().pill().size(ButtonSize::Large)
}

/// What closes the game that's open, beside the button that goes back in.
pub(super) fn close_button(name: impl Into<SharedString>, closing: bool) -> Button {
    Button::new(name)
        .glass()
        .pill()
        .size(ButtonSize::Large)
        .label(if closing { "Closing" } else { "Close" })
        .disabled(closing)
}

/// The two of them.
pub(super) fn hero_actions(close: Option<impl IntoElement>, play: impl IntoElement) -> Div {
    div().flex().gap(px(space::S)).children(close).child(play)
}

/// Says on a large picture that its game is open.
pub(super) fn open_tag(style: &Style) -> Div {
    let tag = Tag::new("Open now").id("open-now");
    let tag = tag.indicator(style.success).over_picture(black());
    div()
        .absolute()
        .top(px(space::L))
        .left(px(space::L))
        .child(tag.build(style))
}

/// Where it is.
pub(super) fn hero_action(phone: bool) -> Div {
    let action = div().absolute().bottom(px(24.));
    match phone {
        true => action.left(px(24.)),
        false => action.right(px(24.)),
    }
}

/// The shade under the name on a large picture, to read it by.
pub(super) fn hero_shade(corners: f32) -> Div {
    // nothing-custom: block, shade over a picture.
    div()
        .absolute()
        .inset_0()
        .rounded(px(corners))
        .bg(linear_gradient(
            180.,
            linear_color_stop(black().opacity(0.), 0.35),
            linear_color_stop(black().opacity(0.62), 1.),
        ))
}

/// The name on a large picture, and the line under it.
pub(super) fn hero_words(
    level: usize,
    name: String,
    line: AnyElement,
    open: bool,
    phone: bool,
) -> Div {
    // Clear of the buttons beside them.
    let clear = match (phone, open) {
        (true, _) => 24.,
        (_, true) => 310.,
        _ => 210.,
    };
    div()
        .absolute()
        .left(px(24.))
        .right(px(clear))
        .bottom(px(if phone { 80. } else { 22. }))
        .text_color(white())
        .child(
            div()
                .id("hero-name")
                .role(Role::Heading)
                .aria_level(level)
                .aria_label(name.clone())
                .text_size(text::TITLE_1.px())
                .line_height(text::TITLE_1.line_px())
                .font_weight(FontWeight::SEMIBOLD)
                .truncate()
                .child(name),
        )
        .child(
            div()
                .font_weight(FontWeight::NORMAL)
                .text_color(white().opacity(0.86))
                .child(line),
        )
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

/// The block of `one`, with sparks and petals around it, filling what it's in.
pub(super) fn picture(one: &Installation, wide: bool, corners: f32, size: u32) -> Div {
    let block = block(&one.block);
    let behind = img(block.behind(&one.id, wide))
        .absolute()
        .inset_0()
        .size_full()
        .rounded(px(corners))
        .object_fit(ObjectFit::Cover);
    on_colour(block, corners)
        .child(behind)
        .children(shown(block, size))
}

/// The block called `id` on its own colour, where there are many of them, or
/// little room.
pub(super) fn small_picture(id: &str, corners: f32) -> Div {
    let block = block(id);
    on_colour(block, corners).children(shown(block, blocks::SMALL))
}

fn on_colour(block: &Block, corners: f32) -> Div {
    // nothing-custom: block, a picture of a block on its colour.
    div()
        .absolute()
        .inset_0()
        .rounded(px(corners))
        .bg(rgb(block.colour()))
        .flex()
        .items_center()
        .justify_center()
}

fn shown(block: &'static Block, size: u32) -> Option<Img> {
    let fill = |picture: String| img(picture).size_full().object_fit(ObjectFit::Contain);
    let shown = fill(block.picture(size)?);
    // A large one takes a moment to draw: a smaller one is there till then.
    let smaller = match size {
        blocks::SMALL | blocks::CARD => return Some(shown),
        blocks::LARGE => block.picture(blocks::CARD)?,
        _ => block.picture(blocks::LARGE)?,
    };
    let till = move || fill(smaller.clone()).into_any_element();
    Some(shown.with_loading(till).loading_after(Duration::ZERO))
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
    let here = moment(seconds).to_zoned_datetime(TimeZone::system());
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
