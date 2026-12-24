//! Settings for the whole launcher: a dialog of pages.

use super::home::small_picture;
use super::{Launcher, Open};
use crate::settings::{Look, Settings};
use crate::work::Ask;
use skaera::widgets::dialog::is_sheet;
use skaera::widgets::motion::Phase;
use skaera::widgets::preferences::PageTab;
use skaera::widgets::style::{radius, space};
use skaera::widgets::{
    ActionRow, Button, ButtonSize, PreferencesDialog, PreferencesGroup, Style, SwitchRow, Toggle,
    ToggleGroup,
};
use skaera::{AnyElement, App, Context, Window, WindowAppearance, div, prelude::*, px};

const PAGES: [(&str, &str, &str); 4] = [
    ("set-general", "General", "settings"),
    ("set-backups", "Backups", "history"),
    ("set-downloads", "Downloads", "download"),
    ("set-storage", "Storage", "drive"),
];

const LOOKS: [(Look, &str); 3] = [
    (Look::Desktop, "Desktop"),
    (Look::Light, "Light"),
    (Look::Dark, "Dark"),
];
const KEEPS: [(usize, &str); 3] = [(5, "5"), (10, "10"), (20, "20")];
const LIMITS: [(Option<u32>, &str); 3] = [(None, "None"), (Some(5), "5 MB/s"), (Some(1), "1 MB/s")];

/// Draws the app light or dark, as chosen or as the desktop is.
pub fn dress(look: Look, desktop: WindowAppearance, cx: &mut App) {
    let style = cx.global::<Style>();
    let light = match look {
        Look::Light => true,
        Look::Dark => false,
        Look::Desktop => matches!(
            desktop,
            WindowAppearance::Light | WindowAppearance::VibrantLight
        ),
    };
    if style.light != light {
        let contrast = style.high_contrast;
        let style = Style::for_scheme(style.font.clone(), light, style.accent_rgb())
            .with_high_contrast(contrast);
        cx.set_global(style);
    }
}

/// Downloads as fast as these say.
pub(super) fn limit(settings: &Settings) {
    let bytes = settings.limit.map(|mb| u64::from(mb) * 1_000_000);
    frogspawn_core::fetch::limit(bytes);
}

/// "640 MB", "2.4 GB".
fn sized(bytes: u64) -> String {
    match bytes / 1_000_000 {
        mb @ 0..=999 => format!("{mb} MB"),
        _ => format!("{:.1} GB", bytes as f64 / 1e9),
    }
}

impl Launcher {
    /// A change to the settings, kept.
    pub(super) fn set(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        limit(&self.settings);
        if let Err(why) = self.settings.save(&self.store) {
            self.fail("That couldn’t be saved", why, cx);
        }
    }

    pub(super) fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_page = 0;
        self.show_dialog(Open::Settings, window, cx);
    }

    /// Settings, open where room is made on the disk.
    pub(super) fn show_storage(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_page = 3;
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
            2 => self.speed(style, cx),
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
                    launcher.set(cx, |settings| set(settings, *one));
                }
                cx.notify();
            }))
            .build_with(style, |at, toggle| {
                self.ring
                    .control(toggle, (id, at).into(), radius::BUTTON, cx)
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
                launcher.set(cx, |settings| set(settings, *on));
                cx.notify();
            }))
            .build(style)
            .into_any_element()
    }

    fn general(&self, style: &Style, cx: &Context<Self>) -> Vec<AnyElement> {
        let now = &self.settings;
        let look = self.one_of("look", "Style", &LOOKS, now.look, style, cx, |all, look| {
            all.look = look;
        });
        let full = "Play in full screen";
        let full = self.switch("full", full, now.full, style, cx, |all, on| all.full = on);
        let carry = "Share game controls between installations";
        let carry = self.switch("carry", carry, now.carry, style, cx, |all, on| {
            all.carry = on;
        });
        let group = PreferencesGroup::new().rows([look, full, carry]);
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
        let group = PreferencesGroup::new().rows([after, keep]);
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
                .value(sized(bytes))
                .build(style)
                .into_any_element()
        };
        let nothing = found.unused < 1_000_000;
        let unused = ActionRow::new("No longer used").value(match nothing {
            true => "Nothing to clear".to_owned(),
            false => sized(found.unused),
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
            Some(row.value(sized(*size)).build(style).into_any_element())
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
        assert_eq!(super::sized(640_000_000), "640 MB");
        assert_eq!(super::sized(2_400_000_000), "2.4 GB");
    }
}
