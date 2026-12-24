//! An installation waiting for all its mods to work with another version.

use super::{Launcher, Open};
use crate::work::Ask;
use frogspawn_core::installation::Installation;
use skaera::widgets::{Banner, BannerKind, Style};
use skaera::{AnyElement, Context, prelude::*};

impl Launcher {
    /// Waits for all of `id` to work with `version`, or for nothing.
    pub(super) fn wait_for(&mut self, id: &str, version: Option<String>, cx: &mut Context<Self>) {
        self.change(id, cx, |one| one.wants = version);
        self.waits.remove(id);
        self.look_whether_ready(id);
    }

    /// Asks what the version `id` waits for still leaves out.
    pub(super) fn look_whether_ready(&self, id: &str) {
        if let Some(one) = self.one(id).filter(|one| one.wants.is_some()) {
            self.ask(Ask::Waits(one.clone()));
        }
    }

    /// What it still waits for, by name, or that it's over.
    pub(super) fn waited(
        &mut self,
        id: String,
        version: &str,
        names: Vec<String>,
        window: &skaera::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(one) = self.one(&id) else {
            return;
        };
        // Another may be waited for by now, or none.
        if one.wants.as_deref() != Some(version) {
            return;
        }
        let over = names.is_empty() && self.waits.get(&id).is_none_or(|was| !was.is_empty());
        if over {
            let words = format!("Everything in {} works with {version} now", one.name);
            self.tell_desktop(words, window, cx);
        }
        self.waits.insert(id, names);
    }

    pub(super) fn waits_news(
        &self,
        one: &Installation,
        phone: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let version = one.wants.as_ref()?;
        let names = self.waits.get(&one.id)?;
        let words = match &names[..] {
            [] => format!("Everything works with {version} now"),
            [only] => format!("{version} is waiting for {only}"),
            [first, second] => format!("{version} is waiting for {first} and {second}"),
            many => format!("{version} is waiting for {} mods", many.len()),
        };
        let id = one.id.clone();
        let ready = names.is_empty();
        let act = Self::act(cx, move |launcher, window, cx| {
            if ready {
                let version = launcher.one(&id).and_then(|one| one.wants.clone());
                launcher.show_dialog(Open::Version(id.clone()), window, cx);
                launcher.version = version;
                launcher.weigh();
            } else {
                launcher.wait_for(&id, None, cx);
            }
        });
        let banner = Banner::new("waits-news", words)
            .kind(BannerKind::Info)
            .icon(if ready { "view-refresh" } else { "history" })
            .narrow(phone)
            .inset(0.)
            .palette(style)
            .focus_ring(&self.ring);
        let banner = match ready {
            true => banner.primary_button("Change version", move |_, window, cx| act(window, cx)),
            false => banner.button("Stop waiting", move |_, window, cx| act(window, cx)),
        };
        Some(banner.into_any_element())
    }
}
