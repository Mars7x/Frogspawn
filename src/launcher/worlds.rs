//! Worlds and servers: on the page to play from, on an installation's, and
//! each on a page of its own.

use super::grow::{Looks, Within};
use super::home::{bold_title, clock, day_of};
use super::{Launcher, Open, Page, Pane, PendingChange, Transfer, column, page_room};
use crate::blocks::{self, block};
use crate::enlarged;
use crate::holds::{self, Change, Drawn, HeldServer, HeldWorld, View};
use crate::work::Ask;
use frogspawn_core::installation::Installation;
use frogspawn_core::launch::Place;
use frogspawn_core::worlds::Mode;
use skaera::widgets::icons::icon;
use skaera::widgets::style::{space, text};
use skaera::widgets::{
    ActionRow, Button, ButtonSize, NavigationPage, PreferencesGroup, StatusPage, Style, Toast,
};
use skaera::{
    AnyElement, ClipboardItem, Context, Div, FileType, FontWeight, Img, ObjectFit,
    PathPromptOptions, Pixels, Size, Window, div, img, prelude::*, px, rgb, size, white,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// One to play straight from the launcher.
#[derive(Clone)]
pub(super) enum Spot {
    World(HeldWorld),
    Server(HeldServer),
}

impl Spot {
    pub fn name(&self) -> &str {
        match self {
            Spot::World(held) => &held.world.name,
            Spot::Server(held) => &held.server.name,
        }
    }

    /// What sets it apart from the others in its installation.
    pub fn key(&self) -> &str {
        match self {
            Spot::World(held) => &held.world.folder,
            Spot::Server(held) => &held.server.address,
        }
    }

    pub fn place(&self) -> Place {
        match self {
            Spot::World(held) => Place::World(held.world.folder.clone()),
            Spot::Server(held) => Place::Server(held.server.address.clone()),
        }
    }

    pub fn page(&self, of: &Installation) -> Page {
        match self {
            Spot::World(held) => Page::World(of.id.clone(), held.world.folder.clone()),
            Spot::Server(held) => Page::Server(of.id.clone(), held.server.address.clone()),
        }
    }

    /// When it was last played, or made, to put the newest first.
    pub fn newest(&self, of: &Installation) -> u64 {
        match self {
            Spot::World(held) => held.world.played,
            Spot::Server(held) => {
                let at = |all: &BTreeMap<String, u64>| all.get(&held.server.address).copied();
                at(&of.joined).max(at(&of.added)).unwrap_or(0)
            }
        }
    }

    /// "played yesterday", or that it hasn't been.
    pub fn played(&self, of: &Installation) -> String {
        let fresh = match self {
            Spot::World(held) => held.world.fresh,
            Spot::Server(held) => !of.joined.contains_key(&held.server.address),
        };
        match self.newest(of) {
            0 => "not played yet".to_owned(),
            _ if fresh => "not played yet".to_owned(),
            at => format!("played {}", day_of(at)),
        }
    }

    /// The shape of its picture before it's cropped, if it's drawn.
    pub fn whole(&self, large: bool) -> Option<Size<Pixels>> {
        let Spot::World(HeldWorld { drawn: Some(_), .. }) = self else {
            return None;
        };
        let (wide, tall) = if large { holds::WIDE } else { holds::CARD };
        Some(size(px(wide as f32), px(tall as f32)))
    }

    /// Its picture, filling what it's in: a world as it's drawn, large or as
    /// on a card, and a server's own, `size` across.
    pub fn picture(&self, large: bool, size: f32, corners: f32) -> Div {
        let name = move |of: &Drawn| enlarged::as_drawn(if large { &of.wide } else { &of.card });
        if let Spot::World(HeldWorld {
            drawn: Some(drawn),
            before,
            ..
        }) = self
            && let Some(picture) = name(drawn)
        {
            let mut shown = filling(picture, corners);
            if let Some(before) = before.as_ref().and_then(name) {
                let before = move || filling(before.clone(), corners).into_any_element();
                shown = shown.with_loading(before).loading_after(Duration::ZERO);
            }
            return div().absolute().inset_0().child(shown);
        }
        let (view, symbol, tint) = match self {
            Spot::World(held) => (&held.view, "globe", 0x3f6f4f),
            Spot::Server(held) => (&held.view, "server", 0x4a5f86),
        };
        scene(view.as_ref(), symbol, tint, size, corners)
    }
}

/// A world's or a server's picture, as large as the window.
pub(super) fn full_picture(spot: &Spot, corners: f32) -> Div {
    let Spot::World(HeldWorld {
        drawn: Some(drawn), ..
    }) = spot
    else {
        return spot.picture(true, 112., corners);
    };
    let Some(large) = enlarged::name(&drawn.wide) else {
        return spot.picture(true, 112., corners);
    };
    // It takes a moment to enlarge: it's as on the page till then.
    let as_there = spot.clone();
    let till = move || as_there.picture(true, 112., corners).into_any_element();
    let large = filling(large, corners).with_loading(till);
    let large = large.loading_after(Duration::ZERO);
    div().absolute().inset_0().child(large)
}

/// The picture called that, filling what it's in.
fn filling(name: String, corners: f32) -> Img {
    let shown = img(name).size_full().rounded(px(corners));
    shown.object_fit(ObjectFit::Cover)
}

/// A small picture, `size` across, on a plain colour of its own. Without one,
/// a symbol on `tint`.
fn scene(view: Option<&View>, symbol: &'static str, tint: u32, size: f32, corners: f32) -> Div {
    // nothing-custom: block, a world's or server's picture on its colours.
    let scene = div()
        .absolute()
        .inset_0()
        .rounded(px(corners))
        .bg(rgb(view.map_or(tint, |view| view.tint)))
        .flex()
        .items_center()
        .justify_center();
    match view {
        Some(view) => scene.child(
            img(view.front.clone())
                .size(px(size))
                .rounded(px(size / 8.)),
        ),
        None => scene.child(icon(symbol, size * 0.6).text_color(white().opacity(0.85))),
    }
}

impl Launcher {
    pub(super) fn spot(&self, page: &Page) -> Option<(Installation, Spot)> {
        let (id, key) = match page {
            Page::World(id, key) | Page::Server(id, key) => (id, key),
            _ => return None,
        };
        let holds = self.holds.get(id)?;
        let spot = match page {
            Page::Server(..) => holds
                .servers
                .iter()
                .find(|held| held.server.address == *key)
                .map(|held| Spot::Server(held.clone())),
            _ => holds
                .worlds
                .iter()
                .find(|held| held.world.folder == *key)
                .map(|held| Spot::World(held.clone())),
        };
        Some((self.one(id)?.clone(), spot?))
    }

    /// All that can be played straight from here, the last played first.
    pub(super) fn spots(&self) -> Vec<(Installation, Spot)> {
        let ready = self.all.iter().filter(|one| {
            !self.getting.contains_key(&one.id) && !self.stopped.contains_key(&one.id)
        });
        let mut all: Vec<(Installation, Spot)> = ready
            .filter_map(|one| Some((one, self.holds.get(&one.id)?)))
            .flat_map(|(one, holds)| {
                let worlds = holds.worlds.iter().filter(|_| holds.opens);
                let worlds = worlds.cloned().map(Spot::World);
                let servers = holds.servers.iter().cloned().map(Spot::Server);
                worlds.chain(servers).map(|spot| (one.clone(), spot))
            })
            .collect();
        // A copy comes after what it was copied from.
        all.sort_by_key(|(one, spot)| (std::cmp::Reverse(spot.newest(one)), one.created));
        all
    }

    /// Its installation's block and name, and when it was played.
    pub(super) fn spot_line(&self, one: &Installation, words: String) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .min_w_0()
            .child(
                div().flex_none().size(px(18.)).children(
                    block(&one.block)
                        .picture(blocks::SMALL)
                        .map(|picture| img(picture).size_full().object_fit(ObjectFit::Contain)),
                ),
            )
            .child(div().min_w_0().truncate().child(words))
            .into_any_element()
    }

    /// The button that plays `spot`.
    pub(super) fn play_spot(
        &self,
        button: Button,
        one: &Installation,
        spot: &Spot,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (of, place) = (one.id.clone(), spot.place());
        // Older ones open worlds from their own menu alone.
        let opens = matches!(spot, Spot::Server(_)) || self.holds_of(&one.id).opens;
        let does = if opens { "Play" } else { "Launch" };
        self.button(
            button.label(does),
            style,
            cx,
            move |launcher, window, cx| launcher.play_at(&of, place.clone(), window, cx),
        )
        .into_any_element()
    }

    /// An installation's worlds and servers, on its page.
    pub(super) fn holds_pane(&self, one: &Installation, style: &Style, cx: &Context<Self>) -> Div {
        let id = one.id.clone();
        let add = self.button(
            Button::new("add-world-file")
                .size(ButtonSize::Small)
                .icon("folder")
                .label("Add from a file"),
            style,
            cx,
            move |launcher, window, cx| launcher.pick_world(&id, window, cx),
        );
        let holds = self.holds.get(&one.id);
        let row = |spot: Spot, plays: bool| {
            let page = spot.page(one);
            let looks = Looks {
                size: 28.,
                corners: space::S,
                phone: false,
                within: Within::Row,
            };
            let on = Some(Page::Installation(one.id.clone()));
            let place = self.places.opens(on, page.clone(), looks);
            let open = Self::act(cx, move |launcher, window, cx| {
                launcher.go(page.clone(), window, cx);
            });
            let key = spot.key().to_owned();
            let words = match &spot {
                Spot::World(held) => {
                    format!("{}, {}", mode_words(held.world.mode), spot.played(one))
                }
                Spot::Server(_) => capital(&spot.played(one)),
            };
            let play = plays.then(|| {
                let id = format!("play-row-{key}");
                let button = Button::new(id).size(ButtonSize::Small);
                div().block_mouse_except_scroll().child(self.play_spot(
                    button,
                    one,
                    &spot,
                    &style.on_card_button(),
                    cx,
                ))
            });
            let shown = div()
                .relative()
                // The shape a world is drawn in.
                .w(px(64.))
                .h(px(36.))
                .flex_none()
                .child(spot.picture(false, 28., space::S));
            let shown = place.holds(shown);
            ActionRow::new(spot.name().to_owned())
                .id(format!("row-{key}"))
                .subtitle(words)
                .prefix(shown)
                .suffix(div().children(play))
                .on_click(move |_, window, cx| open(window, cx))
                .build(style)
                .into_any_element()
        };
        let pane = (Pane::Holds, &*one.id);
        let worlds = holds.map(|holds| &holds.worlds[..]).unwrap_or_default();
        let opens = holds.is_some_and(|holds| holds.opens);
        let servers = holds.map(|holds| &holds.servers[..]).unwrap_or_default();
        let list = match worlds.is_empty() {
            true => div()
                .font_weight(FontWeight::NORMAL)
                .text_color(style.muted)
                .child("No worlds yet")
                .into_any_element(),
            false => self.long_group(pane, "worlds", worlds.len(), style, |at| {
                row(Spot::World(worlds[at].clone()), opens)
            }),
        };
        // Older ones open worlds from their own menu alone.
        let known = holds.is_some() && !self.getting.contains_key(&one.id);
        let hint = (known && !opens && !worlds.is_empty()).then(|| {
            div()
                .font_weight(FontWeight::NORMAL)
                .text_size(text::SECONDARY.px())
                .text_color(style.muted)
                .child(format!(
                    "Version {} can only open worlds from the game’s own menu.",
                    one.version
                ))
        });
        let servers = (!servers.is_empty()).then(|| {
            let rows = self.long_group(pane, "servers", servers.len(), style, |at| {
                row(Spot::Server(servers[at].clone()), true)
            });
            div()
                .flex()
                .flex_col()
                .gap(px(space::M))
                .mt(px(space::M))
                .child(bold_title("servers", "Servers"))
                .child(rows)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(space::M))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(bold_title("worlds", "Worlds"))
                    .child(add),
            )
            .child(list)
            .children(hint)
            .children(servers)
    }

    /// One world's or server's own page, over its installation's if it's
    /// `within` that.
    pub(super) fn spot_page(
        &self,
        one: &Installation,
        spot: &Spot,
        within: bool,
        room: f32,
        style: &Style,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let (side, width) = page_room(room, 640.);
        let phone = super::breakpoints::switcher_at_foot(room);
        let same = self.same(style);
        let (of, shown) = (one.clone(), spot.clone());
        let inside = Self::still(
            cx,
            if within {
                "spot-still-within"
            } else {
                "spot-still"
            },
            same,
            move |launcher, style, window, cx| {
                launcher.spot_inside(&of, &shown, within, phone, style, window, cx)
            },
        );
        let name = spot.name().to_owned();
        NavigationPage::new(format!("spot-{}-{}", one.id, spot.key()), name)
            .header(self.back_header("spot-header", style, cx))
            .background(style.main)
            .scroll(&self.spot_scroll.0)
            .content(column(
                "spot",
                &self.spot_scroll,
                side,
                width,
                inside,
                style,
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn spot_inside(
        &self,
        one: &Installation,
        spot: &Spot,
        within: bool,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let shown = self.spot_hero(one, spot, false, phone, style, window, cx);
        // Which installation, where that isn't the page before.
        let of = (!within).then(|| {
            let page = Page::Installation(one.id.clone());
            let open = Self::act(cx, move |launcher, window, cx| {
                launcher.go(page.clone(), window, cx);
            });
            let row = ActionRow::new("Installation")
                .id("spot-installation")
                .value(one.name.clone())
                .on_click(move |_, window, cx| open(window, cx))
                .build(style);
            PreferencesGroup::new().row(row).build(style)
        });
        let parts = match spot {
            Spot::World(held) => self.world_parts(one, held, style, cx),
            Spot::Server(held) => self.server_parts(one, held, style, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(px(space::XL))
            .child(div().id("its-top").focus_section().child(shown))
            .child(
                div()
                    .id("its-rest")
                    .focus_section()
                    .flex()
                    .flex_col()
                    .gap(px(space::XL))
                    .children(of)
                    .children(parts),
            )
            .into_any_element()
    }

    fn world_parts(
        &self,
        one: &Installation,
        held: &HeldWorld,
        style: &Style,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let world = &held.world.folder;
        let free = !self.busy(&one.id);
        // One at a time: each may push out an older one.
        let backs_up = self.doing(&one.id) == Some("Backing up");
        let now = {
            let (of, world) = (one.clone(), world.clone());
            let button = Button::new("back-up")
                .size(ButtonSize::Small)
                .label("Back up now")
                .disabled(!free || backs_up);
            self.button(button, style, cx, move |launcher, _, cx| {
                if launcher.can_change(&of.id, cx) {
                    launcher.alter(&of, Change::BackUp(world.clone()));
                }
            })
        };
        let rows = held.backups.iter().enumerate().map(|(at, backup)| {
            let (of, world, back) = (one.id.clone(), world.clone(), backup.clone());
            let id = format!("go-back-{at}");
            let button = Button::new(id)
                .size(ButtonSize::Small)
                .label("Go back to this")
                .disabled(!free);
            let button = self.button(
                button,
                &style.on_card_button(),
                cx,
                move |launcher, window, cx| {
                    if !launcher.can_change(&of, cx) {
                        return;
                    }
                    let open = Open::GoBack(of.clone(), world.clone(), back.clone());
                    launcher.show_dialog(open, window, cx);
                },
            );
            ActionRow::new(capital(&format!(
                "{}, {}",
                day_of(backup.made),
                clock(backup.made)
            )))
            .subtitle(format!("{}, {}", backup.why, size_words(backup.size)))
            .suffix(button)
            .build(style)
        });
        let list = match held.backups.is_empty() {
            true => div()
                .font_weight(FontWeight::NORMAL)
                .text_color(style.muted)
                .child("No backups yet")
                .into_any_element(),
            false => PreferencesGroup::new()
                .rows(rows)
                .build(style)
                .into_any_element(),
        };
        let backups = div()
            .flex()
            .flex_col()
            .gap(px(space::M))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(bold_title("backups", "Backups"))
                    .child(now),
            )
            .child(list);
        let link = |id: &'static str, title: &'static str| ActionRow::new(title).id(id);
        let mut group = PreferencesGroup::new();
        let mut parts = Vec::new();
        if self.all.len() > 1 && free {
            let mut actions = PreferencesGroup::new();
            for (id, title, action) in [
                ("copy-world", "Copy to another installation", Transfer::Copy),
                ("move-world", "Move to another installation", Transfer::Move),
            ] {
                let (of, world) = (one.id.clone(), world.clone());
                let ask = Self::act(cx, move |launcher, window, cx| {
                    if launcher.can_change(&of, cx) {
                        let open = Open::TransferWorld(action, of.clone(), world.clone());
                        launcher.show_dialog(open, window, cx);
                    }
                });
                actions = actions.row(
                    link(id, title)
                        .on_click(move |_, window, cx| ask(window, cx))
                        .build(style),
                );
            }
            parts.push(actions.build(style).into_any_element());
        }
        let save = {
            let (of, world, name) = (one.clone(), world.clone(), held.world.name.clone());
            Self::act(cx, move |launcher, window, cx| {
                launcher.save_world(&of, &world, &name, window, cx);
            })
        };
        if free {
            group = group.row(
                link("save-world", "Save as a file")
                    .on_click(move |_, window, cx| save(window, cx))
                    .build(style),
            );
        }
        let (of, world) = (one.clone(), world.clone());
        let delete = self.deleting("delete-world", "Delete this world", style, cx, {
            move |launcher, window, cx| {
                if !launcher.can_change(&of.id, cx) {
                    return;
                }
                let page = Page::World(of.id.clone(), world.clone());
                launcher.back_for_good(&page, window);
                launcher.alter(&of, Change::DeleteWorld(world.clone()));
            }
        });
        parts.push(backups.into_any_element());
        if free {
            parts.extend([group.build(style).into_any_element(), delete]);
        }
        parts
    }

    fn server_parts(
        &self,
        one: &Installation,
        held: &HeldServer,
        style: &Style,
        cx: &Context<Self>,
    ) -> Vec<AnyElement> {
        let address = held.server.address.clone();
        let button = Button::new("copy-address")
            .flat()
            .size(ButtonSize::Icon)
            .icon("edit-copy")
            .label("Copy the address");
        let copied = address.clone();
        let copy = self.button(button, style, cx, move |launcher, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            launcher.say("Address copied", cx);
        });
        let row = ActionRow::new("Address")
            .value(address)
            .suffix(copy)
            .build(style);
        let mut parts = vec![
            PreferencesGroup::new()
                .row(row)
                .build(style)
                .into_any_element(),
        ];
        if !self.busy(&one.id) {
            let (of, server) = (one.clone(), held.server.clone());
            parts.push(self.deleting(
                "remove-server",
                "Remove this server",
                style,
                cx,
                move |launcher, window, cx| {
                    if !launcher.can_change(&of.id, cx) {
                        return;
                    }
                    let page = Page::Server(of.id.clone(), server.address.clone());
                    launcher.back_for_good(&page, window);
                    launcher.alter(&of, Change::RemoveServer(server.clone()));
                },
            ));
        }
        parts
    }

    /// The red button at a page's end.
    pub(super) fn deleting(
        &self,
        id: &'static str,
        label: &'static str,
        style: &Style,
        cx: &Context<Self>,
        act: impl Fn(&mut Launcher, &mut Window, &mut Context<Launcher>) + 'static,
    ) -> AnyElement {
        let button = Button::new(id)
            .destructive()
            .size(ButtonSize::Large)
            .label(label);
        div()
            .flex()
            .child(self.button(button, style, cx, act))
            .into_any_element()
    }

    /// Asks for a change to what `one` holds.
    pub(super) fn alter(&mut self, one: &Installation, change: Change) {
        let pending = PendingChange {
            called: change.called(),
            copies_installation: matches!(change, Change::Copy(..)),
            destination: match &change {
                Change::Transfer(_, _, to) => Some(to.id.clone()),
                _ => None,
            },
        };
        self.changes
            .entry(one.id.clone())
            .or_default()
            .push_back(pending);
        self.ask(Ask::Change(one.clone(), change, self.settings.keep));
    }

    /// What's being done to `id`, if that can take long.
    pub(super) fn doing(&self, id: &str) -> Option<&'static str> {
        let mut going = self.changes.get(id)?.iter();
        going.find_map(|change| change.called)
    }

    pub(super) fn say(&self, words: impl Into<skaera::SharedString>, cx: &mut Context<Self>) {
        let toast = Toast::new(words);
        self.toasts.update(cx, |toasts, cx| toasts.queue(toast, cx));
    }

    fn pick_world(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(one) = self.one(id).cloned() else {
            return;
        };
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        };
        let kinds = [FileType::new("Worlds", ["zip"]), FileType::any("All files")];
        let chosen = cx.prompt_for_paths_of(options, kinds);
        cx.spawn_in(window, async move |launcher, cx| {
            let chosen = chosen.await;
            let _ = launcher.update(cx, |launcher, cx| match chosen {
                Ok(Ok(Some(files))) if launcher.can_change(&one.id, cx) => files
                    .into_iter()
                    .for_each(|file| launcher.alter(&one, Change::AddWorld(file))),
                Ok(Err(error)) => launcher.fail("Files couldn’t be shown", error, cx),
                _ => {}
            });
        })
        .detach();
    }

    fn save_world(
        &self,
        one: &Installation,
        world: &str,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (one, world) = (one.clone(), world.to_owned());
        let name = format!("{}.zip", name.replace('/', "_"));
        let chosen = cx.prompt_for_new_path(&PathBuf::new(), Some(&name));
        cx.spawn_in(window, async move |launcher, cx| {
            let chosen = chosen.await;
            let _ = launcher.update(cx, |launcher, cx| match chosen {
                Ok(Ok(Some(file))) if launcher.can_change(&one.id, cx) => {
                    launcher.alter(&one, Change::SaveAs(world, file));
                }
                Ok(Err(error)) => launcher.fail("Files couldn’t be shown", error, cx),
                _ => {}
            });
        })
        .detach();
    }

    /// The page a world or server had, once it's gone.
    pub(super) fn gone_page(&self, style: &Style, cx: &mut Context<Self>) -> NavigationPage {
        NavigationPage::new("gone", "")
            .header(self.back_header("gone-header", style, cx))
            .background(style.main)
            .content(StatusPage::new("gone", "It isn’t here any more").build(style))
    }
}

pub(super) fn mode_words(mode: Mode) -> &'static str {
    match mode {
        Mode::Survival => "Survival",
        Mode::Creative => "Creative",
        Mode::Adventure => "Adventure",
        Mode::Spectator => "Spectator",
        Mode::Hardcore => "Hardcore",
    }
}

/// `words` with a capital at the front.
pub(super) fn capital(words: &str) -> String {
    let mut letters = words.chars();
    letters
        .next()
        .map(|first| first.to_uppercase().chain(letters).collect())
        .unwrap_or_default()
}

/// "24 MB", "1.3 GB", never with the number on one line and the rest on the
/// next.
pub(super) fn size_words(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1e6;
    match megabytes {
        999.5.. => format!("{:.1}\u{a0}GB", megabytes / 1000.),
        1.0.. => format!("{megabytes:.0}\u{a0}MB"),
        0.0 => "0\u{a0}MB".to_owned(),
        _ => format!("{:.0}\u{a0}KB", (bytes as f64 / 1e3).max(1.)),
    }
}
