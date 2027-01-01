//! An installation's own page: play it, and change what it's made of.

use super::{Launcher, Open, Page, Pane, column, page_room};
use frogspawn_core::installation::{Installation, MEMORY};
use frogspawn_core::modrinth::Sort;
use frogspawn_core::mods::Added;
#[cfg(target_os = "linux")]
use frogspawn_sound::Sense;
#[cfg(target_os = "linux")]
use skaera::widgets::SwitchRow;
use skaera::widgets::motion::Swap;
use skaera::widgets::navigation::back_button;
use skaera::widgets::style::{radius, space, text};
use skaera::widgets::{
    ActionRow, Adjustment, Button, ButtonSize, HeaderBar, InlineViewSwitcher, NavigationPage,
    PreferencesGroup, Scale, Style, ViewSwitcherItem,
};
use skaera::{AnyElement, Context, FontWeight, SharedString, Window, div, prelude::*, px};

impl Launcher {
    pub(super) fn installation_page(
        &mut self,
        one: &Installation,
        room: f32,
        style: &Style,
        cx: &mut Context<Self>,
    ) -> NavigationPage {
        let (side, width) = page_room(room, 760.);
        let phone = room < 550.;
        let of = one.clone();
        let same = match self.is_long(self.pane, &one.id) {
            true => self.same_near(&self.page_scroll, style),
            false => self.same(style),
        };
        let inside = Self::still(
            cx,
            "installation-still",
            same,
            move |launcher, style, window, cx| {
                launcher.installation_inside(&of, width, phone, style, window, cx)
            },
        );
        NavigationPage::new(format!("installation-{}", one.id), one.name.clone())
            .header(self.back_header("installation-header", style, cx))
            .background(style.main)
            .scroll(&self.page_scroll.0)
            .content(column(
                "installation",
                &self.page_scroll,
                side,
                width,
                inside,
                style,
            ))
    }

    fn installation_inside(
        &self,
        one: &Installation,
        width: f32,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = one.id.clone();
        self.places
            .made_again(Some(&Page::Installation(id.clone())));
        let edit = Self::act(cx, {
            let id = id.clone();
            move |launcher, window, cx| launcher.show_dialog(Open::Edit(id.clone()), window, cx)
        });
        let name = ActionRow::new("Name and block")
            .id("name-and-block")
            .value(one.name.clone())
            .on_click(move |_, window, cx| edit(window, cx))
            .build(style);
        let free = !self.busy(&id) && !self.getting.contains_key(&id);
        // One that's still being made can be.
        let delete_id = id.clone();
        let delete = (!self.busy(&id) || self.getting.contains_key(&id)).then(|| {
            self.deleting(
                "delete-this",
                "Delete this installation",
                style,
                cx,
                move |launcher, window, cx| {
                    let id = delete_id.clone();
                    if !launcher.plays(&id) || launcher.can_change(&id, cx) {
                        launcher.delete(&id, window);
                    }
                },
            )
        });
        if one.horizon {
            let details = PreferencesGroup::new().row(name).row(
                ActionRow::new("Rust Edition · Horizon")
                    .value(one.version.clone())
                    .build(style),
            );
            return div()
                .flex()
                .flex_col()
                .gap(px(space::XL))
                .child(self.hero(one, false, phone, style, window, cx))
                .child(details.build(style))
                .children(delete)
                .into_any_element();
        }
        let change = |id: &'static str, title: &'static str, value: String, open: Open| {
            let row = ActionRow::new(title).id(id).value(value);
            // Not while it's being changed.
            if !free {
                return row.build(style);
            }
            let of = one.id.clone();
            let show = Self::act(cx, move |launcher, window, cx| {
                if launcher.can_change(&of, cx) {
                    launcher.show_dialog(open.clone(), window, cx);
                }
            });
            row.on_click(move |_, window, cx| show(window, cx))
                .build(style)
        };
        let version = change(
            "version",
            "Version",
            one.version.clone(),
            Open::Version(id.clone()),
        );
        let loader = one.loader.as_ref().map(|loader| {
            let name = loader.kind.name().to_owned();
            change("loader", "Mod loader", name, Open::Loader(id.clone()))
        });
        let launcher = cx.entity().downgrade();
        let memory = Scale::new(
            "memory",
            Adjustment::new(
                f64::from(one.memory),
                f64::from(*MEMORY.start()),
                f64::from(*MEMORY.end()),
            )
            .step(1.)
            .page(2.),
        )
        .label("Memory")
        .format(|value| format!("{value:.0} GB").into())
        .focus_ring(&self.ring)
        .on_change({
            let id = id.clone();
            move |value, _, cx| {
                let memory = value.round() as u32;
                let _ = launcher.update(cx, |launcher, cx| {
                    if launcher.one(&id).is_some_and(|one| one.memory != memory) {
                        launcher.change(&id, cx, |one| one.memory = memory);
                        cx.notify();
                    }
                });
            }
        })
        .build(style, window, cx);
        let memory = ActionRow::new("Memory")
            .suffix(
                div()
                    .flex()
                    .items_center()
                    .gap(px(space::M))
                    .child(div().w(px((width * 0.4).clamp(130., 260.))).child(memory))
                    .child(
                        div()
                            .w(px(48.))
                            .text_right()
                            .text_size(text::SECONDARY.px())
                            .font_weight(FontWeight::NORMAL)
                            .text_color(style.muted)
                            .child(format!("{} GB", one.memory)),
                    ),
            )
            .build(style);
        #[cfg(target_os = "linux")]
        let uses = [
            ("hears", "Microphone", one.hears, Sense::Microphone),
            ("sees", "Camera", one.sees, Sense::Camera),
        ]
        .map(|(name, title, on, sense)| {
            let id = id.clone();
            let row = SwitchRow::new(name, title, on);
            row.on_toggle(cx.listener(move |launcher, on: &bool, _, cx| {
                launcher.let_use(&id, sense, *on, cx);
                cx.notify();
            }))
            .build(style)
        });
        let settings = PreferencesGroup::new()
            .row(name)
            .row(version)
            .rows(loader)
            .row(memory);
        #[cfg(target_os = "linux")]
        let settings = settings.rows(uses);
        let panes = [Pane::Mods, Pane::Looks, Pane::Holds, Pane::Settings];
        let held = self.holds.get(&one.id);
        // As it says under the name.
        let on = |added: &&Added| added.on && added.sort == Sort::Mod;
        let mods = held.map_or(0, |held| held.mods.iter().filter(on).count());
        let looks = |added: &&Added| added.sort != Sort::Mod;
        let looks = held.map_or(0, |held| held.mods.iter().filter(looks).count());
        let count = held.map_or(0, |held| held.worlds.len() + held.servers.len());
        // All four fit a phone without their symbols and numbers.
        let [mods, looks, count] = [mods, looks, count].map(|all| if phone { 0 } else { all });
        let item = |id: &'static str, name: &'static str, symbol: &'static str| {
            let item = ViewSwitcherItem::new(id, name);
            if phone { item } else { item.icon(symbol) }
        };
        let holds = if phone {
            "Worlds"
        } else {
            "Worlds and servers"
        };
        let tabs = InlineViewSwitcher::new("panes")
            .item(item("pane-mods", "Mods", "package").badge(mods))
            .item(item("pane-looks", "Looks", "image").badge(looks))
            .item(item("pane-holds", holds, "globe").badge(count))
            .item(item("pane-settings", "Settings", "settings"))
            .label("Installation")
            .active(
                panes
                    .iter()
                    .position(|pane| *pane == self.pane)
                    .unwrap_or(0),
            )
            .on_activate(cx.listener(move |launcher, at: &usize, _, cx| {
                launcher.pane = panes[(*at).min(3)];
                cx.notify();
            }))
            .build_with(style, |at, tab| {
                self.ring
                    .control(tab, ("pane", at).into(), radius::TAB, cx)
            });
        let swap = Swap::new(
            SharedString::from(format!("pane-{}", one.id)),
            self.pane,
            window,
            cx,
        );
        let mut settings = Some((settings, delete));
        let mut pane = |pane| match pane {
            Pane::Mods => self.mods_pane(one, phone, style, cx),
            Pane::Looks => self.looks_pane(one, phone, style, window, cx),
            Pane::Holds => self.holds_pane(one, style, cx),
            Pane::Settings => {
                let (settings, delete) = settings.take().expect("one pane is another's before");
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::XL))
                    .child(settings.build(style))
                    .child(self.whole(one, free, style, cx).build(style))
                    .children(delete)
            }
        };
        let old = swap.was().filter(|was| *was != self.pane);
        let old = old.map(|was| pane(was).into_any_element());
        let pane = swap.draw(pane(self.pane), old, style.main);
        div()
            .flex()
            .flex_col()
            .gap(px(space::XL))
            .child(
                div()
                    .id("this-top")
                    .focus_section()
                    .child(self.hero(one, false, phone, style, window, cx)),
            )
            .child(div().id("this-tabs").focus_section().child(tabs))
            .child(div().id("this-pane").focus_section().child(pane))
            .into_any_element()
    }

    /// A header with the way back to the page before.
    pub(super) fn back_header(
        &self,
        id: &'static str,
        style: &Style,
        cx: &mut Context<Self>,
    ) -> HeaderBar {
        let back = match self.phone {
            true => {
                let back = Button::new("back")
                    .mobile_header()
                    .size(ButtonSize::Icon)
                    .icon("go-previous")
                    .label("Back")
                    .shortcut("alt-left")
                    .build(style);
                self.ring.control(back, "back".into(), radius::HIGHLIGHT, cx)
            }
            false => back_button("back", Some(&self.ring), "go-previous", false, style, cx),
        };
        let back = back.on_click(cx.listener(|launcher, _, window, cx| {
            launcher.back(window);
            cx.notify();
        }));
        self.header(id, cx).back(back)
    }
}
