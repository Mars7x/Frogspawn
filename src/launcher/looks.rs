//! An installation's resource packs, in the order they're used, and its
//! shaders, of which one is.

use super::home::bold_title;

use super::{Launcher, Page};
use crate::holds::Change;
use frogspawn_core::installation::Installation;
use frogspawn_core::looks::{are_textures, has_shaders, one_at_a_time};
use frogspawn_core::modrinth::Sort;
use frogspawn_core::mods::{Added, ordered};
use skaera::widgets::style::space;
use skaera::widgets::{Button, ButtonSize, OrderedRows, PreferencesGroup, RadioRow, Style};
use skaera::{AnyElement, Context, Div, FontWeight, Window, div, prelude::*, px};

/// What `sort` is called for `version`, and the button to add some.
fn names(sort: Sort, version: &str) -> (&'static str, &'static str, &'static str) {
    match sort {
        Sort::Shaders => ("Shaders", "Add shaders", "No shader"),
        _ if are_textures(version) => ("Texture packs", "Add packs", "No texture pack"),
        _ => ("Resource packs", "Add packs", "No resource pack"),
    }
}

/// Whether it's what runs shaders.
fn runs_shaders(added: &Added) -> bool {
    let name = added.name.to_lowercase();
    // Iris on Modrinth.
    added.project() == Some("YL57xq9U")
        || ["iris", "oculus", "optifine", "canvas"]
            .iter()
            .any(|one| name.starts_with(one))
}

impl Launcher {
    pub(super) fn looks_pane(
        &self,
        one: &Installation,
        phone: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut pane = div()
            .flex()
            .flex_col()
            .gap(px(space::XL))
            .children(self.mods_news(one, phone, style, cx));
        for sort in [Sort::Textures, Sort::Shaders] {
            let all = &self.holds_of(&one.id).mods;
            let these: Vec<&Added> = all.iter().filter(|added| added.sort == sort).collect();
            // Iris was never made for the oldest versions.
            if sort == Sort::Shaders && these.is_empty() && !has_shaders(&one.version) {
                continue;
            }
            pane = pane.child(self.looks_group(one, sort, &these, style, window, cx));
        }
        pane
    }

    fn looks_group(
        &self,
        one: &Installation,
        sort: Sort,
        these: &[&Added],
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (title, add, _) = names(sort, &one.version);
        let shaders = sort == Sort::Shaders;
        let id = if shaders { "shaders" } else { "packs" };
        let of = one.id.clone();
        let button = format!("add-{id}");
        let add = self.button(
            button.clone(),
            Button::new(button)
                .size(ButtonSize::Small)
                .icon("list-add")
                .label(add),
            style,
            cx,
            move |launcher, window, cx| launcher.browse(Some(of.clone()), sort, window, cx),
        );
        let head = div()
            .flex()
            .items_center()
            .justify_between()
            .child(bold_title(id, title))
            .child(add);
        let group = div().flex().flex_col().gap(px(space::M)).child(head);
        if these.is_empty() {
            return group.child(
                div()
                    .font_weight(FontWeight::NORMAL)
                    .text_color(style.muted)
                    .child(format!("No {} yet", title.to_lowercase())),
            );
        }
        let rows = OrderedRows::new(format!("{id}-{}", one.id));
        let rows = match one_at_a_time(sort, &one.version) {
            true => self.radio_rows(rows, one, sort, these, style, cx),
            false => self.pack_rows(rows, one, these, style, cx),
        };
        let rows = rows.build(style, window, cx);
        group.child(PreferencesGroup::new().row(rows).build(style))
    }

    /// Any of them can be on, and the first is on top.
    fn pack_rows(
        &self,
        rows: OrderedRows,
        one: &Installation,
        these: &[&Added],
        style: &Style,
        cx: &Context<Self>,
    ) -> OrderedRows {
        let free = self.free(&one.id);
        let rows = these.iter().fold(rows, |rows, added| {
            let row = self.mod_row(one, added, free && these.len() > 1, style, cx);
            rows.row(added.file.clone(), added.name.clone(), row.build(style))
        });
        if !free || these.len() < 2 {
            return rows;
        }
        let of = one.clone();
        rows.on_move(
            cx.listener(move |launcher, &(from, to): &(usize, usize), _, cx| {
                launcher.reorder(&of, from, to);
                cx.notify();
            }),
        )
    }

    /// One of them can be on, or none.
    fn radio_rows(
        &self,
        rows: OrderedRows,
        one: &Installation,
        sort: Sort,
        these: &[&Added],
        style: &Style,
        cx: &Context<Self>,
    ) -> OrderedRows {
        let free = self.free(&one.id);
        let count = these.len() + 1;
        let on = these
            .iter()
            .find(|added| added.on)
            .map(|on| on.file.clone());
        let (_, _, none) = names(sort, &one.version);
        let of = one.clone();
        let used = on.clone();
        let first = RadioRow::new(format!("none-{none}"), none, on.is_none(), 1, count)
            .disabled(!free)
            .focus_ring(&self.ring)
            .on_activate(cx.listener(move |launcher, _, _, cx| {
                if let Some(file) = &used {
                    launcher.turn(&of, file, false);
                    cx.notify();
                }
            }))
            .build(style, cx);
        let rows = rows.row("", none, first);
        these.iter().enumerate().fold(rows, |rows, (at, added)| {
            let row = self.radio_row(one, added, (at + 2, count), free, style, cx);
            rows.row(added.file.clone(), added.name.clone(), row)
        })
    }

    fn radio_row(
        &self,
        one: &Installation,
        added: &Added,
        (at, count): (usize, usize),
        free: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = self.key_among(&one.id, added);
        let url = added.from.as_ref().and_then(|from| from.icon.as_deref());
        let (mut words, mut wrong) = self.mod_words(one, added);
        let all = &self.holds_of(&one.id).mods;
        let runs = |there: &&Added| there.sort == Sort::Mod && runs_shaders(there);
        if added.sort == Sort::Shaders && added.on && !all.iter().filter(runs).any(|there| there.on)
        {
            let off = all.iter().find(runs);
            words = Some(
                off.map_or("Needs Iris, which isn’t here".to_owned(), |iris| {
                    format!("Needs {}, which is off", iris.name)
                }),
            );
            wrong = true;
        }
        let page = Page::Project(Some(one.id.clone()), key.clone());
        let about = format!("about-{key}");
        let about = self
            .button(
                about.clone(),
                Button::new(about)
                    .flat()
                    .size(ButtonSize::Icon)
                    .icon("go-next")
                    .label(format!("About {}", added.name)),
                style,
                cx,
                move |launcher, window, cx| launcher.go(page.clone(), window, cx),
            )
            // As bright as the arrow of any other row.
            .text_color(style.muted);
        let ends = div()
            .block_mouse_except_scroll()
            // That arrow is a button, with room round it: moved over to be
            // where the others are.
            .relative()
            .left(px(9.))
            .flex()
            .items_center()
            .gap(px(space::S))
            .children((free && !self.phone).then(|| self.remove_button(one, added, style, cx)))
            .child(about);
        let (of, file) = (one.clone(), added.file.clone());
        let mut row = RadioRow::new(
            format!("use-{key}"),
            added.name.clone(),
            added.on,
            at,
            count,
        )
        .prefix(self.badge(url, "image", 32., style))
        .suffix(ends)
        .disabled(!free)
        .focus_ring(&self.ring);
        if let Some(words) = words {
            row = row.subtitle(words);
        }
        if wrong {
            row = row.subtitle_colour(skaera::widgets::feedback::warning(style));
        }
        row.on_activate(cx.listener(move |launcher, _, _, cx| {
            launcher.turn(&of, &file, true);
            cx.notify();
        }))
        .build(style, cx)
        .into_any_element()
    }

    /// Puts one of its packs in another place. Shown at once, before it's
    /// done.
    pub(super) fn reorder(&mut self, one: &Installation, from: usize, to: usize) {
        let Some(holds) = self.holds.get_mut(&one.id) else {
            return;
        };
        let packs = holds
            .mods
            .iter()
            .filter(|added| added.sort == Sort::Textures);
        let mut files: Vec<String> = packs.map(|added| added.file.clone()).collect();
        if from.max(to) >= files.len() {
            return;
        }
        let moved = files.remove(from);
        files.insert(to, moved);
        ordered(&mut holds.mods, &files);
        self.choose(one, Change::Order(files));
    }
}
