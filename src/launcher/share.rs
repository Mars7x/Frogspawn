//! An installation copied, or sent to a friend as a file and opened from one.

use super::{Launcher, Open, Page};
use crate::finds::{Sent, Task};
use crate::holds::Change;
use crate::work::{Ask, Wanted};
use frogspawn_core::installation::{Installation, free_name, now};
use skaera::widgets::motion::Phase;
use skaera::widgets::style::space;
use skaera::widgets::{ActionRow, Dialog, PreferencesGroup, ResponseAppearance, Style, SwitchRow};
use skaera::{AnyElement, Context, FileType, PathPromptOptions, Window, div, prelude::*, px};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;

impl Launcher {
    /// What can be done with the whole of `one`, on its page.
    pub(super) fn whole(
        &self,
        one: &Installation,
        free: bool,
        style: &Style,
        cx: &Context<Self>,
    ) -> PreferencesGroup {
        let id = one.id.clone();
        let row = |name: &'static str, title: &'static str| ActionRow::new(title).id(name);
        let mut send = row("send", "Send to a friend");
        if one.sent.is_some_and(|sent| sent != self.sum(one)) {
            send = send.value("Changed since you sent it");
        }
        let mut copy = row("copy", "Make a copy");
        if self.copying.contains_key(&id) {
            copy = copy.value("Copying");
        }
        // Not while it's open, or being changed.
        if free {
            let of = id.clone();
            let ask = Self::act(cx, move |launcher, window, cx| {
                let any = launcher.holds.get(&of);
                match any.is_some_and(|holds| !holds.worlds.is_empty()) {
                    true => {
                        launcher.with_worlds = false;
                        launcher.show_dialog(Open::Send(of.clone()), window, cx);
                    }
                    false => launcher.send(&of, false, window, cx),
                }
            });
            send = send.on_click(move |_, window, cx| ask(window, cx));
            let of = id.clone();
            let make = Self::act(cx, move |launcher, _, _| launcher.copy(&of, None));
            copy = copy.on_click(move |_, window, cx| make(window, cx));
        }
        let folder = one.game_folder(&self.store);
        let folder =
            row("folder", "Open its folder").on_click(move |_, _, cx| cx.reveal_path(&folder));
        PreferencesGroup::new()
            .row(send.build(style))
            .row(copy.build(style))
            .row(folder.build(style))
    }

    /// Makes another just like `id`, with something changed in it, if `then`
    /// says so.
    pub(super) fn copy(&mut self, id: &str, then: Option<(String, Task)>) {
        if let Some(one) = self.one(id).cloned() {
            let name = free_name(&format!("{} copy", one.name), &self.all);
            let block = crate::blocks::free(&self.all);
            self.alter(&one, Change::Copy(name, block));
            self.copying.insert(one.id, then);
        }
    }

    /// The copy is there: it's shown, if the one it's of still is, and what
    /// was to be done with it is.
    pub(super) fn copied(
        &mut self,
        of: &str,
        one: Installation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.all.insert(0, one.clone());
        self.look_at(&one.id);
        let then = self.copying.remove(of).flatten();
        if self.pages.last() == Some(&Page::Installation(of.to_owned())) {
            self.go(Page::Installation(one.id.clone()), window, cx);
        } else {
            self.say(format!("{} is ready", one.name), cx);
        }
        if let Some((name, task)) = then {
            self.begin(&one, name, task, cx);
        }
    }

    /// What a friend would get of `one`, as a number: another once it's
    /// changed.
    fn sum(&self, one: &Installation) -> u64 {
        let mut sum = DefaultHasher::new();
        one.version.hash(&mut sum);
        let loader = one.loader.as_ref();
        loader
            .map(|loader| (loader.kind.id(), &loader.version))
            .hash(&mut sum);
        let holds = self.holds.get(&one.id);
        for added in holds
            .iter()
            .flat_map(|holds| &holds.mods)
            .filter(|one| one.on)
        {
            (&added.file, added.size).hash(&mut sum);
        }
        sum.finish()
    }

    pub(super) fn send(
        &mut self,
        id: &str,
        worlds: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self.one(id).map(|one| one.name.clone()) else {
            return;
        };
        let id = id.to_owned();
        let name = format!("{}.mrpack", name.replace('/', "_"));
        let chosen = cx.prompt_for_new_path(&PathBuf::new(), Some(&name));
        cx.spawn_in(window, async move |launcher, cx| {
            let chosen = chosen.await;
            let _ = launcher.update(cx, |launcher, cx| match chosen {
                Ok(Ok(Some(file))) if launcher.can_change(&id, cx) => {
                    let Some(one) = launcher.one(&id) else {
                        return;
                    };
                    let sum = launcher.sum(one);
                    let mut known = DefaultHasher::new();
                    (&one.id, one.created, now(), std::process::id()).hash(&mut known);
                    let known = format!("{:016x}", known.finish());
                    launcher.change(&id, cx, |one| {
                        one.shared.get_or_insert(known);
                        one.sent = Some(sum);
                    });
                    if let Some(one) = launcher.one(&id).cloned() {
                        launcher.alter(&one, Change::Send(file, worlds));
                    }
                }
                Ok(Err(error)) => launcher.fail("Files couldn’t be shown", error, cx),
                _ => {}
            });
        })
        .detach();
    }

    pub(super) fn send_dialog(
        &self,
        id: &str,
        phase: Phase,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let count = self.holds.get(id).map_or(0, |holds| holds.worlds.len());
        let worlds = SwitchRow::new("with-worlds", "Include my worlds", self.with_worlds)
            .subtitle(match count {
                1 => "1 world".to_owned(),
                _ => format!("{count} worlds"),
            })
            .on_toggle(cx.listener(|launcher, on: &bool, _, cx| {
                launcher.with_worlds = *on;
                cx.notify();
            }))
            .build(style);
        let id = id.to_owned();
        Dialog::new("send-dialog")
            .title("Send to a friend")
            .cancel("Cancel")
            .action("save", "Save file", ResponseAppearance::Suggested)
            .on_action(Self::act(cx, move |launcher, window, cx| {
                launcher.close_dialog();
                launcher.send(&id, launcher.with_worlds, window, cx);
            }))
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(Self::act(cx, |launcher, _, _| launcher.close_dialog()))
            .child(PreferencesGroup::new().row(worlds).build(style))
            .into_any_element()
    }

    /// Asks for the file a friend sent.
    pub(super) fn pick_sent(&self, window: &mut Window, cx: &mut Context<Self>) {
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open".into()),
        };
        let kinds = [
            FileType::new("Installations", ["mrpack"]),
            FileType::any("All files"),
        ];
        let chosen = cx.prompt_for_paths_of(options, kinds);
        cx.spawn_in(window, async move |launcher, cx| {
            let chosen = chosen.await;
            let _ = launcher.update(cx, |launcher, cx| match chosen {
                Ok(Ok(Some(files))) => files
                    .into_iter()
                    .for_each(|file| launcher.ask(Ask::Sent(file))),
                Ok(Err(error)) => launcher.fail("Files couldn’t be shown", error, cx),
                _ => {}
            });
        })
        .detach();
    }

    /// What a friend sent has been looked into: it's a new installation, or
    /// a newer one of one that's here.
    pub(super) fn got_sent(&mut self, sent: Sent, window: &mut Window, cx: &mut Context<Self>) {
        let here = sent.here.as_ref();
        let here = here.and_then(|(id, differs)| Some((self.one(id)?.clone(), differs)));
        let Some((one, differs)) = here else {
            let name = sent.name.clone();
            self.begin_pack(None, Wanted::Sent(sent), name, cx);
            return;
        };
        if *differs == Default::default() {
            self.say(format!("{} is up to date", one.name), cx);
        } else if self.can_change(&one.id, cx) {
            self.show_next(Open::Newer(Box::new(sent)), window, cx);
        }
    }

    pub(super) fn newer_dialog(
        &self,
        sent: &Sent,
        phase: Phase,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some((id, differs)) = &sent.here else {
            return div().into_any_element();
        };
        let name = self.one(id).map_or(&sent.name, |one| &one.name);
        let row = |id: &'static str, title: &'static str, names: &[String]| {
            (!names.is_empty()).then(|| {
                ActionRow::new(title)
                    .id(id)
                    .subtitle(names.join(", "))
                    .build(style)
            })
        };
        let version = differs.version.as_ref();
        let rows = PreferencesGroup::new()
            .rows(version.map(|version| {
                let row = ActionRow::new("Version").id("sent-version");
                row.value(version.clone()).build(style)
            }))
            .rows(row("sent-adds", "Adds", &differs.adds))
            .rows(row("sent-updates", "Updates", &differs.updates))
            .rows(row("sent-removes", "Removes", &differs.removes));
        let (id, file) = (id.clone(), sent.file.clone());
        Dialog::new("newer-dialog")
            .title(format!("{name} has changed"))
            .cancel("Cancel")
            .action("update", "Update", ResponseAppearance::Suggested)
            .on_action(Self::act(cx, move |launcher, _, cx| {
                launcher.close_dialog();
                let one = launcher.one(&id).cloned();
                if let Some(one) = one.filter(|one| launcher.can_change(&one.id, cx)) {
                    let name = format!("Updating {}", one.name);
                    launcher.begin(&one, name, Task::Friend(file.clone()), cx);
                }
            }))
            .focus_ring(&self.ring)
            .phase(phase)
            .on_close(Self::act(cx, |launcher, _, _| launcher.close_dialog()))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(space::L))
                    .child(rows.build(style))
                    .child("Your worlds and the mods you added stay."),
            )
            .into_any_element()
    }
}
