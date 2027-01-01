//! Settings for the whole launcher: a dialog of pages.

use super::home::small_picture;
use super::worlds::size_words;
use super::{Launcher, Open};
use crate::settings::Settings;
use crate::work::Ask;
use skaera::widgets::dialog::is_sheet;
use skaera::widgets::motion::Phase;
use skaera::widgets::preferences::PageTab;
use skaera::widgets::style::space;
use skaera::widgets::{
    ActionRow, Button, ButtonSize, PreferencesDialog, PreferencesGroup, Style, SwitchRow, Toggle,
    ToggleGroup,
};
use skaera::{AnyElement, Context, Window, div, prelude::*, px};

#[cfg(target_os = "ios")]
const PAGES: [(&str, &str, &str); 3] = [
    ("set-general", "General", "settings"),
    ("set-backups", "Backups", "history"),
    ("set-storage", "Storage", "drive"),
];
#[cfg(target_os = "linux")]
const PAGES: [(&str, &str, &str); 4] = [
    ("set-general", "General", "settings"),
    ("set-backups", "Backups", "history"),
    ("set-downloads", "Downloads", "download"),
    ("set-storage", "Storage", "drive"),
];

const KEEPS: [(usize, &str); 3] = [(5, "5"), (10, "10"), (20, "20")];
const LIMITS: [(Option<u32>, &str); 3] = [(None, "None"), (Some(5), "5 MB/s"), (Some(1), "1 MB/s")];

/// Downloads as fast as these say.
pub(super) fn limit(settings: &Settings) {
    let bytes = settings.limit.map(|mb| u64::from(mb) * 1_000_000);
    frogspawn_core::fetch::limit(bytes);
}

impl Launcher {
    /// A change to the settings, kept.
    pub(super) fn set(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        limit(&self.settings);
        self.keep_settings();
    }

    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_page = 0;
        self.show_dialog(Open::Settings, window, cx);
    }

    /// Settings, open where room is made on the disk.
    pub(super) fn show_storage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_page = PAGES.len() - 1;
        self.show_dialog(Open::Settings, window, cx);
        self.measure(false);
    }

    fn measure(&self, clear: bool) {
        self.ask(Ask::Storage(self.all.clone(), clear));
    }

    pub(super) fn settings_dialog(
        &self,
        phase: Phase,
        style: &Style,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let page = match self.settings_page {
            0 => self.general(style, cx),
            1 => self.backups_kept(style, cx),
            2 if cfg!(target_os = "linux") => self.speed(style, cx),
            _ => self.storage(style, cx),
        };
        let page = div().flex().flex_col().gap(px(space::L)).children(page);
        // The dialog has the shadows.
        let content = self
            .settings_scroll
            .area("settings-content")
            .shadows(false, false)
            .child(page.px(px(20.)).pb(px(20.)))
            .build(style);
        let shut = Self::act(cx, |launcher, _, _| launcher.close_dialog());
        PreferencesDialog::new("settings", "Settings")
            .pages(PAGES.map(|(id, title, icon)| PageTab::new(id, title, icon)))
            .shown(self.settings_page)
            .sheet(is_sheet(window))
            .scroll(&self.settings_scroll.0)
            .focus_ring(&self.ring)
            .phase(phase)
            .content(content)
            .on_page(cx.listener(|launcher, page: &usize, _, cx| {
                launcher.settings_page = *page;
                launcher.settings_scroll.to_top();
                if PAGES[(*page).min(PAGES.len() - 1)].1 == "Storage" {
                    launcher.measure(false);
                }
                cx.notify();
            }))
            .on_close(shut)
            .into_any_element()
    }

    /// One of a few, side by side at a row's end.
    #[allow(clippy::too_many_arguments)]
    fn one_of<T: Copy + PartialEq + 'static>(
        &self,
        id: &'static str,
        title: &'static str,
        all: &'static [(T, &'static str)],
        now: T,
        style: &Style,
        cx: &Context<Self>,
        set: impl Fn(&mut Settings, T) + 'static,
    ) -> AnyElement {
        let toggles = all
            .iter()
            .fold(ToggleGroup::new(id).label(title), |group, (_, name)| {
                group.toggle(Toggle::new(*name, *name))
            });
        let toggles = toggles
            .active(all.iter().position(|(one, _)| *one == now).unwrap_or(0))
            .on_activate(cx.listener(move |launcher, at: &usize, _, cx| {
                if let Some((one, _)) = all.get(*at) {
                    launcher.set(|settings| set(settings, *one));
                }
                cx.notify();
            }))
            .build_with(style, |at, toggle| {
                self.ring.toggle(toggle, (id, at).into(), cx)
            });
        ActionRow::new(title)
            .suffix(toggles)
            .build(style)
            .into_any_element()
    }

    fn switch(
        &self,
        id: &'static str,
        title: &'static str,
        on: bool,
        style: &Style,
        cx: &Context<Self>,
        set: impl Fn(&mut Settings, bool) + 'static,
    ) -> AnyElement {
        SwitchRow::new(id, title, on)
            .on_toggle(cx.listener(move |launcher, on: &bool, _, cx| {
                launcher.set(|settings| set(settings, *on));
                cx.notify();
            }))
            .build(style)
            .into_any_element()
    }

    #[cfg(target_os = "ios")]
    fn general(&self, style: &Style, cx: &Context<Self>) -> Vec<AnyElement> {
        let distance = self.one_of(
            "distance",
            "Render distance",
            &[(6, "6"), (12, "12"), (18, "18")],
            self.settings.distance,
            style,
            cx,
            |s, value| s.distance = value,
        );
        vec![
            PreferencesGroup::new()
                .row(distance)
                .build(style)
                .into_any_element(),
        ]
    }
    #[cfg(target_os = "linux")]
    fn general(&self, style: &Style, cx: &Context<Self>) -> Vec<AnyElement> {
        let now = &self.settings;
        let full = "Play in full screen";
        let full = self.switch("full", full, now.full, style, cx, |all, on| all.full = on);
        let carry = "Share game controls between installations";
        let carry = self.switch("carry", carry, now.carry, style, cx, |all, on| {
            all.carry = on;
        });
        let group = PreferencesGroup::new().rows([full, carry]);
        vec![group.build(style).into_any_element()]
    }

    fn backups_kept(&self, style: &Style, cx: &Context<Self>) -> Vec<AnyElement> {
        let now = &self.settings;
        let after = "Back up after playing";
        let after = self.switch("back-up", after, now.back_up, style, cx, |all, on| {
            all.back_up = on;
        });
        let title = "Backups to keep for each world";
        let keep = self.one_of("keep", title, &KEEPS, now.keep, style, cx, |all, keep| {
            all.keep = keep;
        });
        let group = PreferencesGroup::new()
            .rows(cfg!(target_os = "linux").then_some(after))
            .row(keep);
        vec![group.build(style).into_any_element()]
    }

    fn speed(&self, style: &Style, cx: &Context<Self>) -> Vec<AnyElement> {
        let now = &self.settings;
        let most = self.one_of(
            "limit",
            "Speed limit",
            &LIMITS,
            now.limit,
            style,
            cx,
            |all, limit| all.limit = limit,
        );
        let tell = "Tell me when downloads finish";
        let tell = self.switch("tell", tell, now.tell, style, cx, |all, on| all.tell = on);
        let group = PreferencesGroup::new().rows([most, tell]);
        vec![group.build(style).into_any_element()]
    }

    fn storage(&self, style: &Style, cx: &Context<Self>) -> Vec<AnyElement> {
        let Some((found, free)) = &self.kept else {
            return Vec::new();
        };
        let row = |title: &'static str, bytes: u64| {
            ActionRow::new(title)
                .value(size_words(bytes))
                .build(style)
                .into_any_element()
        };
        let nothing = found.unused < 1_000_000;
        let unused = ActionRow::new("No longer used").value(match nothing {
            true => "Nothing to clear".to_owned(),
            false => size_words(found.unused),
        });
        let clear = Button::new("clear")
            .size(ButtonSize::Small)
            .label("Clear")
            .disabled(self.is_busy());
        let unused = match nothing {
            true => unused,
            false => unused.suffix(self.button("clear", clear, style, cx, |launcher, _, _| {
                if !launcher.is_busy() {
                    launcher.measure(true);
                }
            })),
        };
        let whole = PreferencesGroup::new().rows([
            row("Free", *free),
            unused.build(style).into_any_element(),
            row("Game files", found.shared),
            row("World backups", found.backups),
        ]);
        let mut each = found.each.clone();
        each.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
        let each = each.iter().filter_map(|(id, size)| {
            let one = self.one(id)?;
            let block = div()
                .size(px(28.))
                .child(small_picture(&one.block, space::S));
            let row = ActionRow::new(one.name.clone()).prefix(block);
            Some(row.value(size_words(*size)).build(style).into_any_element())
        });
        let each: Vec<AnyElement> = each.collect();
        let mut page = vec![whole.build(style).into_any_element()];
        if !each.is_empty() {
            let group = PreferencesGroup::new().heading("Installations").rows(each);
            page.push(group.build(style).into_any_element());
        }
        page
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes_in_words() {
        assert_eq!(super::size_words(640_000_000), "640\u{a0}MB");
        assert_eq!(super::size_words(2_400_000_000), "2.4\u{a0}GB");
        assert_eq!(super::size_words(999_700_000), "1.0\u{a0}GB");
        assert_eq!(super::size_words(17_000), "17\u{a0}KB");
        assert_eq!(super::size_words(0), "0\u{a0}MB");
    }
}
