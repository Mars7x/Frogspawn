//! What opens over the page.

use super::home::{clock, day_of, small_picture};
use super::worlds::mode_words;
use super::{Launcher, MODES, Open, Page, Versions};
use crate::blocks::{self, Block};
use crate::holds::{Change, Transfer};
use frogspawn_core::loader::Kind;
use frogspawn_core::modrinth::Sort;
use frogspawn_core::mods::Added;
use frogspawn_core::version::is_snapshot;
#[cfg(target_os = "linux")]
use frogspawn_sound::Sense;
use skaera::widgets::about::{AboutDialog, CreditGroup, parse_changelog, system_details};
use skaera::widgets::dialog::{self, is_sheet};
use skaera::widgets::feedback::warning;
use skaera::widgets::icons::icon;
use skaera::widgets::motion::{OpeningRows, Phase};
use skaera::widgets::navigation::breakpoints;
use skaera::widgets::preferences::{ROW_HEIGHT, parted};
use skaera::widgets::style::{space, text};
use skaera::widgets::{
    ActionRow, AlertDialog, Button, ButtonSize, Dialog, Entry, GridLayout, GridView, Item,
    LazyLayout, Menu, MenuButton, MenuItem, PreferencesGroup, RadioRow, ResponseAppearance,
    ScrolledWindow, SearchEntry, SelectionMode, ShortcutsDialog, ShortcutsItem, ShortcutsSection,
    Spinner, Style, SwitchRow, Toggle, ToggleGroup,
};
use skaera::{
    AnyElement, Context, Div, Focusable, FontWeight, Hsla, Role, SharedString, Stateful, Window,
    div, prelude::*, px,
};
use std::rc::Rc;

/// A block to choose, and the room between them.
const CHOICE: f32 = 72.;
const GAP: f32 = 8.;
const BETWEEN: f32 = 6.;
/// Its corners.
const TILE: f32 = 12.;

impl Launcher {
    pub(super) fn dialog(
        &self,
        open: Open,
        phase: Phase,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let close = Self::act(cx, |launcher, _, _| launcher.close_dialog());
        let agree = Self::act(cx, Self::agree);
        let ring = self.ring.clone();
        let shut = Self::act(cx, |launcher, _, _| launcher.close_dialog());
        // Skaera applies the initial field after layout on desktop. A phone
        // keeps focus on the sheet until the user chooses a field.
        let initial = match &open {
            Open::AddServer => Some(self.address.focus_handle(cx)),
            Open::NewHorizon | Open::NewInstallation | Open::Edit(_) | Open::OfflineAccount
            | Open::NewWorld => Some(self.name.focus_handle(cx)),
            _ => None,
        };
        let form =
            move |id: &'static str, title: &'static str, does: &'static str, enabled: bool| {
                Dialog::new(id)
                    .when_some(initial.as_ref(), |form, field| form.initial_focus(field))
                    .title(title)
                    .cancel("Cancel")
                    .action("agree", does, ResponseAppearance::Suggested)
                    .action_enabled(enabled)
                    .on_action(agree)
                    .focus_ring(&ring)
                    .phase(phase)
                    .on_close(shut)
            };
        match open {
            Open::NewHorizon => form("new-horizon", "Rust Edition", "Create", true)
                .child(
                    div().flex().flex_col().gap(px(space::L))
                        .child(self.name_field(style, cx))
                        .child(ActionRow::new("Minecraft").value(crate::horizon::VERSION).build(style))
                        .child(if cfg!(target_os="ios") {"Play local worlds on this iPhone with Horizon."} else {"Horizon requires a Microsoft account that owns Java Edition. The first launch prepares game files. Worlds are separate and Java mods won’t load."}),
                )
                .into_any_element(),
            Open::NewInstallation => form(
                "new-installation-form",
                "New installation",
                "Create",
                self.version.is_some(),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::L))
                    .child(self.name_field(style, cx))
                    .child(self.versions(style, cx))
                    .child(self.snapshots(style, cx)),
            )
            .into_any_element(),
            Open::Add => {
                let row = |id: &'static str, symbol: &'static str, title: &'static str| {
                    ActionRow::new(title).id(id).prefix(icon(symbol, 20.))
                };
                let plain = Self::act(cx, |launcher, window, cx| {
                    launcher.show_dialog(Open::NewInstallation, window, cx);
                });
                let packs = Self::act(cx, |launcher, window, cx| {
                    launcher.close_dialog();
                    launcher.browse(None, frogspawn_core::modrinth::Sort::Pack, window, cx);
                });
                let sent = Self::act(cx, |launcher, window, cx| {
                    launcher.close_dialog();
                    launcher.pick_sent(window, cx);
                });
                let horizon = self.horizon_available.then(|| {
                    let new = Self::act(cx, |launcher, window, cx| {
                        launcher.show_dialog(Open::NewHorizon, window, cx);
                    });
                    row("add-horizon", "cube", "Rust Edition")
                        .subtitle(format!("Horizon · {}", crate::horizon::VERSION))
                        .on_click(move |_, window, cx| new(window, cx))
                        .build(style)
                });
                let rows = PreferencesGroup::new()
                    .row(
                        row("add-plain", "cube", "Java Edition")
                            .on_click(move |_, window, cx| plain(window, cx))
                            .build(style),
                    )
                    .rows(horizon)
                    .row(
                        row("add-pack", "package", "Mod pack")
                            .on_click(move |_, window, cx| packs(window, cx))
                            .build(style),
                    )
                    .row(
                        row("add-sent", "file-archive", "From a friend")
                            .on_click(move |_, window, cx| sent(window, cx))
                            .build(style),
                    );
                Dialog::new("add-installation")
                    .title("New installation")
                    .close_button(true)
                    .focus_ring(&self.ring)
                    .phase(phase)
                    .on_close(close)
                    .child(rows.build(style))
                    .into_any_element()
            }
            Open::Version(ref id) | Open::Loader(ref id) => {
                let versions = matches!(open, Open::Version(_));
                let same =
                    self.one(id)
                        .zip(self.moves_to())
                        .is_none_or(|(one, (version, loader))| {
                            (&one.version, &one.loader) == (&version, &loader)
                        });
                let choices = match versions {
                    true => self.fitting_versions(id, style, cx),
                    false => self.loaders(id, style, cx),
                };
                let (title, id_of) = match versions {
                    true => ("Version", "version-form"),
                    false => ("Mod loader", "loader-form"),
                };
                let costs = self.costs(id, style);
                // Only where there's something to spare it.
                let instead = costs.is_some().then(|| {
                    let row = SwitchRow::new("on-copy", "Change a copy instead", self.on_copy)
                        .on_toggle(cx.listener(|launcher, on: &bool, _, cx| {
                            launcher.on_copy = *on;
                            cx.notify();
                        }));
                    PreferencesGroup::new().row(row.build(style)).build(style)
                });
                let left_out = self.left_out.as_ref();
                let left_out = left_out.is_some_and(|out| !out.files.is_empty());
                let wait = (versions && costs.is_some() && left_out).then(|| {
                    let id = id.clone();
                    let button = Button::new("wait").label("Tell me when everything works");
                    let button = self.button("wait", button, style, cx, move |launcher, _, cx| {
                        let version = launcher.version.clone();
                        launcher.close_dialog();
                        launcher.pane = super::Pane::Mods;
                        launcher.wait_for(&id, version, cx);
                    });
                    div().flex().child(button)
                });
                let snapshots = versions.then(|| self.snapshots(style, cx));
                let rows = [
                    ("choices", Some(choices.into_any_element())),
                    ("costs", costs.map(|row| row.into_any_element())),
                    ("instead", instead.map(|row| row.into_any_element())),
                    ("wait", wait.map(|row| row.into_any_element())),
                    ("snapshots", snapshots.map(|row| row.into_any_element())),
                ];
                let all = OpeningRows::new((id_of, 0usize)).gap(space::M);
                let rows = rows.into_iter().fold(all, |all, (id, row)| match row {
                    Some(row) => all.row(id, row),
                    None => all,
                });
                form(id_of, title, "Change", !same)
                    .child(rows)
                    .into_any_element()
            }
            Open::Clash {
                release_id,
                of,
                project,
                sort,
                name,
                with,
            } => {
                let use_it = format!("Use {name}");
                self.question(
                    "clash",
                    format!("{name} clashes with {}", with.name),
                    "Only one of them can be on.",
                    ("use-it", use_it, ResponseAppearance::Suggested),
                    phase,
                    cx,
                    move |launcher, _, cx| {
                        launcher.use_clashing(&of, project.clone(), sort, release_id.clone(), name.clone(), cx);
                    },
                )
            }
            Open::Edit(_) => form("edit-form", "Name and block", "Save", true)
                // A sheet is as tall as there's room for, all of it blocks.
                .when(is_sheet(window), |form| form.content_height(f32::MAX))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .gap(px(space::L))
                        .child(self.name_field(style, cx))
                        .child(self.blocks(style, window, cx)),
                )
                .into_any_element(),
            Open::OfflineAccount => form("offline-account-form", "Offline account", "Add", true)
                .child(self.name_field(style, cx))
                .child(dialog::body("Choose a player name for local worlds. You can play downloaded versions without connecting to Microsoft.", style))
                .into_any_element(),
            Open::Microsoft => self.microsoft_dialog(false, phase, style, cx),
            Open::Again(..) => self.microsoft_dialog(true, phase, style, cx),
            Open::NewWorld => form("new-world-form", "New world", "Create", true)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(space::L))
                        .child(self.name_field(style, cx))
                        .child(self.modes(style, cx))
                        .child(self.play_with(true, style, window, cx)),
                )
                .into_any_element(),
            Open::AddServer => form("add-server-form", "Add server", "Add", true)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(space::L))
                        .child(
                            Entry::new("address", self.address.clone())
                                .label("Address")
                                .error(self.address_refused)
                                .focus_ring(&self.ring)
                                .build(style, cx),
                        )
                        .child(self.name_field(style, cx))
                        .child(self.play_with(false, style, window, cx)),
                )
                .into_any_element(),
            Open::TransferWorld(action, from, world) => {
                let (title, verb, detail) = match action {
                    Transfer::Copy => ("Copy world", "Copy", "The original and its backups stay here."),
                    Transfer::Move => ("Move world", "Move", "The world and its backups will move together."),
                };
                let made = self.world_version(&from, &world);
                let page = Page::World(from.clone(), world);
                let name = self.spot(&page).map(|(_, spot)| spot.name().to_owned());
                let others: Vec<_> = self.destinations(&from).cloned().collect();
                let count = others.len();
                let rows = others.into_iter().enumerate().map(|(at, one)| {
                    let on = self.with.as_ref() == Some(&one.id);
                    let edition = if one.horizon { "Rust Edition" } else { "Java Edition" };
                    let mut info = format!("{edition} · {}", one.version);
                    if self.older(&one.version, &made) {
                        info.push_str(" · Too old for this world");
                    }
                    RadioRow::new(
                        format!("to-{}", one.id),
                        one.name.clone(),
                        on,
                        at + 1,
                        count,
                    )
                    .subtitle(info)
                    .focus_ring(&self.ring)
                    .on_activate(cx.listener(move |launcher, _, _, cx| {
                        launcher.with = Some(one.id.clone());
                        cx.notify();
                    }))
                    .build(style, cx)
                });
                let rows: Vec<_> = rows.collect();
                let enabled = self.destinations(&from).any(|one| Some(&one.id) == self.with.as_ref());
                let detail = if count == 0 { "No other installation is available right now." } else { detail };
                form("transfer-world", title, verb, enabled)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(space::S))
                            .child(label(format!("{verb} “{}” to", name.unwrap_or_default())))
                            .child(PreferencesGroup::new().rows(rows).build(style))
                            .child(label(detail.to_owned())),
                    )
                    .into_any_element()
            }
            Open::GoBack(id, world, backup) => {
                let when = format!("{}, {}", day_of(backup.made), clock(backup.made));
                self.question(
                    "go-back",
                    format!("Go back to {when}?"),
                    "The world as it is now is backed up first.",
                    ("go-back", "Go back", ResponseAppearance::Suggested),
                    phase,
                    cx,
                    move |launcher, _, cx| {
                        if !launcher.can_change(&id, cx) {
                            return;
                        }
                        if let Some(one) = launcher.one(&id).cloned() {
                            let change = Change::GoBack(world.clone(), backup.clone());
                            launcher.alter(&one, change);
                        }
                    },
                )
            }
            Open::Send(ref id) => self.send_dialog(id, phase, style, cx),
            Open::Newer(ref sent) => self.newer_dialog(sent, phase, style, cx),
            Open::Trouble(ref id, ref place, ref all) => {
                self.trouble_dialog(id, place, all, phase, style, cx)
            }
            Open::Crashed => self.crashed_dialog(phase, style, cx),
            Open::Report => self.report_dialog(phase, style, cx),
#[cfg(target_os = "linux")]
            Open::Frozen => self.question(
                "frozen",
                "Minecraft isn’t answering".to_owned(),
                "If you close it, you may lose the last few minutes.",
                ("kill", "Close it", ResponseAppearance::Destructive),
                phase,
                cx,
                |launcher, _, _| launcher.kill_game(),
            ),
#[cfg(target_os = "linux")]
            Open::Uses(sense) => {
                let (what, body) = match sense {
                    Sense::Microphone => ("microphone", "One of its mods wants to listen."),
                    Sense::Camera => ("camera", "One of its mods wants to see you."),
                };
                let game = self.game.as_ref().and_then(|game| self.one(&game.id));
                let (id, name) = game
                    .map(|one| (one.id.clone(), one.name.clone()))
                    .unwrap_or_default();
                let answer = cx.listener(move |launcher, yes: &bool, _, cx| {
                    launcher.close_dialog();
                    if *yes {
                        launcher.let_use(&id, sense, true, cx);
                    }
                    cx.notify();
                });
                AlertDialog::new("uses", format!("Let “{name}” use your {what}?"))
                    .body(body)
                    .response("no", "Don’t allow", ResponseAppearance::Default)
                    .response("yes", "Allow", ResponseAppearance::Suggested)
                    .close_response("no")
                    // It comes up in the middle of a game, where Enter was
                    // meant for that.
                    .default_response("no")
                    .focus_ring(&self.ring)
                    .phase(phase)
                    .on_response(move |response, window, cx| {
                        answer(&(response.as_ref() == "yes"), window, cx);
                    })
                    .on_close(close)
                    .into_any_element()
            }
#[cfg(target_os = "linux")]
            Open::Leave => self.question(
                "leave",
                "Close the game too?".to_owned(),
                "Minecraft is still open. It saves your world as it closes.",
                ("leave", "Close both", ResponseAppearance::Suggested),
                phase,
                cx,
                |launcher, window, cx| launcher.leave(window, cx),
            ),
            Open::Screenshot(path) => self.screenshot_dialog(&path, phase, style, window, cx),
            Open::Shortcuts => ShortcutsDialog::new("shortcuts")
                .sections([
                    ShortcutsSection::new("Launcher")
                        .item(ShortcutsItem::new("Play", "ctrl-1"))
                        .item(ShortcutsItem::new("Screenshots", "ctrl-2"))
                        .item(ShortcutsItem::new("Skins", "ctrl-3"))
                        .item(ShortcutsItem::new("New installation", "ctrl-n"))
                        .item(ShortcutsItem::new("Settings", "ctrl-,"))
                        .item(ShortcutsItem::new("Keyboard shortcuts", "ctrl-?")),
                    ShortcutsSection::new("Window")
                        .item(ShortcutsItem::new("Back", "alt-left").or("escape"))
                        .item(ShortcutsItem::new("Full screen", "f11"))
                        .item(ShortcutsItem::new("Close window", "ctrl-w"))
                        .item(ShortcutsItem::new("Quit", "ctrl-q")),
                ])
                .focus_ring(&self.ring)
                .phase(phase)
                .on_close(close)
                .into_any_element(),
            Open::Settings => self.settings_dialog(phase, style, window, cx),
            Open::About => AboutDialog::new("about")
                .icon(crate::APP_ICON)
                .name("Frogspawn")
                .version(env!("CARGO_PKG_VERSION"))
                .tagline("A Minecraft launcher for Linux")
                .developer("Mars7x (Andrew Slaiman)")
                .release_notes(parse_changelog(include_str!("../../CHANGELOG.md")))
                .system_details(system_details(
                    concat!("Frogspawn ", env!("CARGO_PKG_VERSION")),
                    window,
                    cx,
                ))
                .report_problems_at("https://github.com/Mars7x/Frogspawn/issues")
                .credits([
                    CreditGroup::new(
                        "Interface and graphics",
                        ["Skaera, started from Zed’s GPUI"],
                    ),
                    CreditGroup::new("Java", ["Eclipse Temurin"]),
                    CreditGroup::new("The game’s display", ["Smithay’s wayland-rs"]),
                ])
                .legal(
                    "Not an official Minecraft product. Not approved by or associated with \
                     Mojang or Microsoft.\n\nFrogspawn is free software under the MIT or Apache \
                     2.0 licence, at your choice.",
                )
                .sheet(is_sheet(window))
                .focus_ring(&self.ring)
                .phase(phase)
                .on_close(close)
                .into_any_element(),
        }
    }

    /// A question with one thing to do and Cancel.
    #[allow(clippy::too_many_arguments)]
    fn question(
        &self,
        id: &'static str,
        title: String,
        body: &'static str,
        (answer, label, look): (&'static str, impl Into<SharedString>, ResponseAppearance),
        phase: Phase,
        cx: &Context<Self>,
        act: impl Fn(&mut Launcher, &mut Window, &mut Context<Launcher>) + 'static,
    ) -> AnyElement {
        let respond = cx.listener(move |launcher, yes: &bool, window, cx| {
            launcher.close_dialog();
            if *yes {
                act(launcher, window, cx);
            }
            cx.notify();
        });
        let lasting = matches!(look, ResponseAppearance::Destructive);
        AlertDialog::new(id, title)
            .body(body)
            .response("cancel", "Cancel", ResponseAppearance::Default)
            .response(answer, label.into(), look)
            .close_response("cancel")
            .default_response(if lasting { "cancel" } else { answer })
            .focus_ring(&self.ring)
            .phase(phase)
            .on_response(move |response, window, cx| {
                respond(&(response.as_ref() == answer), window, cx);
            })
            .on_close(Self::act(cx, |launcher, _, _| launcher.close_dialog()))
            .into_any_element()
    }

    fn modes(&self, style: &Style, cx: &mut Context<Self>) -> Div {
        let toggles = MODES
            .iter()
            .fold(ToggleGroup::new("modes").label("Game mode"), |all, mode| {
                all.toggle(Toggle::new(mode_words(*mode), mode_words(*mode)))
            });
        let toggles = toggles
            .active(
                MODES
                    .iter()
                    .position(|mode| *mode == self.mode)
                    .unwrap_or(0),
            )
            .on_activate(cx.listener(|launcher, at: &usize, _, cx| {
                launcher.mode = MODES[(*at).min(MODES.len() - 1)];
                cx.notify();
            }))
            .build_with(style, |at, toggle| {
                self.ring.toggle(toggle, ("mode", at).into(), cx)
            });
        div()
            .flex()
            .flex_col()
            .gap(px(space::S))
            .child(label("Game mode"))
            .child(toggles)
    }

    /// Which installation it's for: one there is, or a new one.
    fn play_with(
        &self,
        worlds: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let new = "New installation";
        let offered: Vec<_> = match worlds {
            true => self.can_hold_worlds().cloned().collect(),
            false => self.ready().cloned().collect(),
        };
        let pick =
            |id: Option<String>| Self::act(cx, move |launcher, _, _| launcher.with = id.clone());
        let each = offered.iter().map(|one| {
            let on = self.with.as_ref() == Some(&one.id);
            MenuItem::radio(format!("with-{}", one.id), one.name.clone(), on)
                .on_activate(pick(Some(one.id.clone())))
        });
        let another = MenuItem::radio("with-new", new, self.with.is_none()).on_activate(pick(None));
        let menu = Menu::new()
            .items(each)
            .section(None::<SharedString>, Menu::new().item(another));
        let chosen = self.with.as_deref().and_then(|id| self.one(id));
        let button = MenuButton::new("play-with")
            .label(chosen.map_or(new.to_owned(), |one| one.name.clone()))
            .menu(menu)
            .menu_label("Play it with")
            .focus_ring(&self.ring)
            .build(style, window, cx);
        let row = ActionRow::new("Play it with").suffix(button).build(style);
        PreferencesGroup::new().row(row).build(style)
    }

    fn name_field(&self, style: &Style, cx: &mut Context<Self>) -> Stateful<Div> {
        Entry::new("name", self.name.clone())
            .label("Name")
            .error(self.refused)
            .focus_ring(&self.ring)
            .build(style, cx)
    }

    /// The mods of `id` that are on and that Modrinth knows.
    fn checked_mods(&self, id: &str) -> Vec<&Added> {
        let mods = self.holds.get(id).map(|holds| &holds.mods[..]);
        let mods = mods.unwrap_or_default().iter();
        mods.filter(|added| added.on && added.from.is_some())
            .collect()
    }

    /// How many of `id`'s work with a version and a loader, in words.
    fn fit_words(&self, id: &str, version: &str, kind: Option<Kind>) -> String {
        let Some(Ok((reach, offered))) = &self.reach else {
            return String::new();
        };
        let mods = self.checked_mods(id);
        if mods.is_empty() {
            return String::new();
        }
        // What's certain of the one that's chosen.
        let sure = self.left_out.as_ref().filter(|out| {
            out.version == version && out.loader.as_ref().map(|loader| loader.kind) == kind
        });
        let ready = kind.is_none_or(|kind| offered.has(kind, version));
        let works = |added: &&&Added| {
            if let Some(sure) = sure {
                return ![&sure.files, &sure.unsure]
                    .iter()
                    .any(|out| out.contains(&added.file));
            }
            let Some((games, loaders)) = added.project().and_then(|project| reach.get(project))
            else {
                return false;
            };
            let loads = added.sort != Sort::Mod
                || ready
                    && kind.is_some_and(|kind| {
                        loaders
                            .iter()
                            .any(|name| kind.runs().contains(&name.as_str()))
                    });
            loads && games.iter().any(|game| game == version)
        };
        let (count, all) = (mods.iter().filter(works).count(), mods.len());
        match count {
            0 => "Nothing works".to_owned(),
            count if count == all => "Everything works".to_owned(),
            count => format!("{count} of {all} work"),
        }
    }

    /// The versions, each with how much of what's there works with it.
    fn fitting_versions(&self, id: &str, style: &Style, cx: &mut Context<Self>) -> AnyElement {
        let (Versions::Known(known), Some(one)) = (&self.versions, self.one(id)) else {
            return self.versions(style, cx);
        };
        let known = self.offered(known, Some(&one.version));
        let kind = one.loader.as_ref().map(|loader| loader.kind);
        let rows = self.version_rows(known.len(), style, |at| {
            let version = known[at];
            let on = self.version.as_ref() == Some(version);
            let words = match *version == one.version {
                true => "Now".to_owned(),
                false if on && kind.is_some() && matches!(self.reach, Some(Err(_))) => {
                    "Can’t be checked without internet".to_owned()
                }
                false => self.fit_words(id, version, kind),
            };
            let picked = version.clone();
            RadioRow::new(
                format!("version-{version}"),
                version.clone(),
                on,
                at + 1,
                known.len(),
            )
            .suffix(muted(words, style))
            .focus_ring(&self.ring)
            .on_activate(cx.listener(move |launcher, _, _, cx| {
                launcher.version = Some(picked.clone());
                launcher.weigh();
                cx.notify();
            }))
            .build(style, cx)
        });
        self.versions_scroll
            .hold("versions", 300., rows, style)
            .role(Role::RadioGroup)
            .aria_label("Version")
            .into_any_element()
    }

    /// The loaders, each with how much of what's there works with it.
    fn loaders(&self, id: &str, style: &Style, cx: &mut Context<Self>) -> AnyElement {
        let Some(one) = self.one(id) else {
            return div().into_any_element();
        };
        let now = one.loader.as_ref().map(|loader| loader.kind);
        // Loaders come for the newest version, not for those they passed by.
        let coming = match &self.versions {
            super::Versions::Known(all) => super::newest(all).as_ref() == Some(&one.version),
            _ => false,
        } || is_snapshot(&one.version);
        let rows = Kind::ALL.iter().enumerate().map(|(at, kind)| {
            let ready = match &self.reach {
                Some(Ok((_, offered))) => offered.has(*kind, &one.version),
                _ => false,
            };
            let words = match (now == Some(*kind), &self.reach) {
                (true, _) => "Now".to_owned(),
                (_, None) => String::new(),
                (_, Some(Err(_))) => "Can’t be checked without internet".to_owned(),
                _ if !ready && coming => format!("Not ready for {} yet", one.version),
                _ if !ready => format!("Not for {}", one.version),
                _ => self.fit_words(id, &one.version, Some(*kind)),
            };
            RadioRow::new(
                format!("loader-{}", kind.id()),
                kind.name(),
                self.kind == *kind,
                at + 1,
                Kind::ALL.len(),
            )
            .suffix(muted(words, style))
            .disabled(!ready && now != Some(*kind))
            .focus_ring(&self.ring)
            .on_activate(cx.listener(move |launcher, _, _, cx| {
                launcher.kind = *kind;
                launcher.weigh();
                cx.notify();
            }))
            .build(style, cx)
        });
        PreferencesGroup::new()
            .rows(rows.collect::<Vec<_>>())
            .build(style)
            .into_any_element()
    }

    /// What the change chosen would cost.
    pub(super) fn costs(&self, id: &str, style: &Style) -> Option<Div> {
        let one = self.one(id)?;
        let (version, loader) = self.moves_to()?;
        if (&version, &loader) == (&one.version, &one.loader) {
            return None;
        }
        let holds = self.holds.get(id)?;
        let mut costs = Vec::new();
        let named = |files: &[String]| {
            let named = holds.mods.iter().filter(|added| added.on);
            let named = named.filter(|added| files.contains(&added.file));
            named.map(|added| added.name.as_str()).collect::<Vec<_>>()
        };
        let out = self.left_out.as_ref();
        let out = out.filter(|out| out.version == version && out.loader == loader);
        if let (Some(was), None) = (&one.loader, &loader) {
            let name = was.kind.name();
            costs.push(format!(
                "{name} isn’t ready for {version} yet, so no mods will load"
            ));
        } else if let Some(out) = out {
            match named(&out.files)[..] {
                [] => {}
                [only] => costs.push(format!("{only} won’t work and will be turned off")),
                [first, second] => costs.push(format!(
                    "{first} and {second} won’t work and will be turned off"
                )),
                ref many => costs.push(format!(
                    "{} mods won’t work and will be turned off",
                    many.len()
                )),
            }
        }
        if let Some(out) = out {
            match named(&out.unsure)[..] {
                [] => {}
                [only] => costs.push(format!("{only} can’t be checked")),
                ref many => costs.push(format!("{} mods can’t be checked", many.len())),
            }
        }
        if let Some(pack) = one.pack.as_ref().filter(|_| version != one.version) {
            costs.push(format!("{} is made for {}", pack.name, one.version));
        }
        if self.older(&version, &one.version) && !holds.worlds.is_empty() {
            costs.push("An older version can damage your worlds".to_owned());
        }
        if version != one.version && is_snapshot(&version) && !holds.worlds.is_empty() {
            costs.push("A snapshot can damage your worlds".to_owned());
        }
        if costs.is_empty() {
            return None;
        }
        let sign = || icon("dialog-warning", 18.).text_color(warning(style));
        let rows = costs
            .into_iter()
            .map(|cost| ActionRow::new(cost).prefix(sign()).build(style));
        Some(PreferencesGroup::new().rows(rows).build(style))
    }

    /// The version a world was last played in.
    pub(super) fn world_version(&self, id: &str, folder: &str) -> String {
        let held = self.holds_of(id).worlds.iter();
        let mut held = held.filter(|held| held.world.folder == folder);
        let own = held.next().and_then(|held| held.world.version.clone());
        let its = || self.one(id).map(|one| one.version.clone());
        own.or_else(its).unwrap_or_default()
    }

    /// Whether the version `one` came out before `other`.
    pub(super) fn older(&self, one: &str, other: &str) -> bool {
        let Versions::Known(known) = &self.versions else {
            return false;
        };
        let at = |wanted: &str| known.iter().position(|one| one == wanted);
        // The newest is first.
        matches!((at(one), at(other)), (Some(one), Some(other)) if one > other)
    }

    /// The versions to choose from: snapshots only where they're asked for, or
    /// for one that's on a snapshot already.
    fn offered<'a>(&self, known: &'a [String], now: Option<&String>) -> Vec<&'a String> {
        let shown = |id: &&String| self.settings.snapshots || !is_snapshot(id) || now == Some(*id);
        known.iter().filter(shown).collect()
    }

    /// Whether snapshots are among them.
    fn snapshots(&self, style: &Style, cx: &mut Context<Self>) -> AnyElement {
        let row = SwitchRow::new("snapshots", "Show snapshots", self.settings.snapshots);
        let row = row.on_toggle(cx.listener(|launcher, on: &bool, _, cx| {
            launcher.set(|settings| settings.snapshots = *on);
            cx.notify();
        }));
        PreferencesGroup::new()
            .row(row.build(style))
            .build(style)
            .into_any_element()
    }

    /// `count` versions on a card, only those seen drawn: with the snapshots
    /// there are hundreds.
    fn version_rows(
        &self,
        count: usize,
        style: &Style,
        mut row: impl FnMut(usize) -> Stateful<Div>,
    ) -> Div {
        let rows = self.versions_rows.rows(
            "versions",
            count,
            LazyLayout::rows(ROW_HEIGHT + 1.),
            &self.versions_scroll.0,
            |at| parted(at, row(at), style),
        );
        PreferencesGroup::new().parted(rows).build(style)
    }

    fn versions(&self, style: &Style, cx: &mut Context<Self>) -> AnyElement {
        let known = match &self.versions {
            Versions::Known(known) => known,
            Versions::Asked => {
                return div()
                    .h(px(120.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(Spinner::new("finding", 20., style.muted).label("Finding versions"))
                    .into_any_element();
            }
            Versions::Unknown(why) => {
                let button = Button::new("ask-again")
                    .size(ButtonSize::Small)
                    .label("Try again");
                let again = self.button("ask-again", button, style, cx, |launcher, _, _| {
                    launcher.versions = Versions::Asked;
                    launcher.ask(crate::work::Ask::Versions);
                });
                return div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(space::S))
                    .child(div().text_color(style.error).child(why.clone()))
                    .child(again)
                    .into_any_element();
            }
        };
        let known = self.offered(known, None);
        let rows = self.version_rows(known.len(), style, |at| {
            let version = known[at];
            let on = self.version.as_ref() == Some(version);
            let picked = version.clone();
            RadioRow::new(
                format!("version-{version}"),
                version.clone(),
                on,
                at + 1,
                known.len(),
            )
            .focus_ring(&self.ring)
            .on_activate(cx.listener(move |launcher, _, _, cx| {
                launcher.version = Some(picked.clone());
                cx.notify();
            }))
            .build(style, cx)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(space::S))
            .child(label("Version"))
            .child(
                self.versions_scroll
                    .hold("versions", 260., rows, style)
                    .role(Role::RadioGroup)
                    .aria_label("Version"),
            )
            .into_any_element()
    }

    fn blocks(&self, style: &Style, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let query = self.search.read(cx).text().trim().to_lowercase();
        let found: Rc<Vec<&'static Block>> = Rc::new(
            blocks::all()
                .iter()
                .filter(|block| block.name.to_lowercase().contains(&query))
                .collect(),
        );
        let search = SearchEntry::new("search-blocks", self.search.clone()).build(style, cx);
        let nothing = found.is_empty().then(|| {
            div()
                .h(px(260.))
                .flex()
                .items_center()
                .justify_center()
                .font_weight(FontWeight::NORMAL)
                .text_color(style.muted)
                .child("Nothing found")
        });
        let grid = (!found.is_empty()).then(|| {
            // As many as fit, as wide as fills the dialog.
            let wide = breakpoints::available_width(window).min(dialog::WIDTH);
            let room = wide - 2. * dialog::PADDING;
            let columns = ((room + BETWEEN) / (CHOICE + GAP + BETWEEN))
                .floor()
                .max(1.);
            let each = (room + BETWEEN) / columns - BETWEEN;
            let (chosen, shown) = (self.block, found.clone());
            let launcher = cx.entity().downgrade();
            let picked = found.clone();
            let plain = style.inset;
            let grid = GridView::new(
                "blocks",
                &self.blocks_scroll,
                found.len(),
                GridLayout::fixed(columns as usize, each, each, BETWEEN),
                move |at, _, _| {
                    let block = shown[at];
                    let content = div()
                        .p(px(GAP / 2.))
                        .size_full()
                        .child(div().relative().size_full().child(tile(block, plain)));
                    Item::new(block.name, content).selected(block.id == chosen)
                },
            )
            .label("Block")
            .padding(0., dialog::PADDING, dialog::PADDING)
            .mode(SelectionMode::Single)
            .cursor(found.iter().position(|block| block.id == chosen))
            .focus(&self.blocks_focus)
            .focus_ring(&self.ring)
            .on_select(move |change, _, cx| {
                use skaera::widgets::SelectionChange::{Cursor, Only, Toggle};
                let (Only(at) | Cursor(at) | Toggle(at)) = change else {
                    return;
                };
                let Some(block) = picked.get(*at) else {
                    return;
                };
                let _ = launcher.update(cx, |launcher, cx| {
                    launcher.block = block.id;
                    cx.notify();
                });
            })
            .build(style, window, cx);
            // They scroll on to the dialog's edge, past the room round the rest.
            let scroll = self.blocks_scroll.0.borrow().base_handle.clone();
            // Nothing's below them to have a shadow.
            let area = ScrolledWindow::new("blocks-area", &scroll, &self.blocks_bar);
            let area = area.shadows(true, false);
            // Their pictures go when the dialog does: there are many.
            let list = div()
                .image_cache(blocks::AtOnce)
                .mx(px(-dialog::PADDING))
                .mb(px(-dialog::PADDING))
                .child(area.list(grid).build(style));
            match is_sheet(window) {
                true => list.flex_1().min_h_0(),
                // Half a row says there are more.
                false => list.h(px(3.5 * (each + BETWEEN))),
            }
        });
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(px(space::S))
            .child(label("Block"))
            // The field grows into any room there is, and this keeps it off the grid's.
            .child(div().flex_none().flex().child(search))
            .children(nothing)
            .children(grid)
            .into_any_element()
    }
}

/// A block to choose. Till it's drawn, its place is plain: a shadow alone would
/// look broken.
fn tile(block: &Block, plain: Hsla) -> Div {
    match block.is_ready() {
        true => small_picture(block.id, TILE),
        // nothing-custom: block, its place till it's drawn.
        false => div().absolute().inset_0().rounded(px(TILE)).bg(plain),
    }
}

/// What's above a choice, as a field's own label looks.
fn label(words: impl Into<SharedString>) -> Div {
    div()
        .text_size(text::CAPTION.px())
        .font_weight(FontWeight::SEMIBOLD)
        .child(words.into())
}

/// What a choice says of itself, at its end.
fn muted(words: String, style: &Style) -> Div {
    div()
        .text_size(text::SECONDARY.px())
        .font_weight(FontWeight::NORMAL)
        .text_color(style.muted)
        .child(words)
}
