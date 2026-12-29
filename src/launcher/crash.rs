//! The game stopped by itself: what's likely to blame, and a way to go on.

use super::{Launcher, Open};
use crate::finds::Task;
use crate::work::Ask;
use frogspawn_core::crash::{Cause, Crash};
use frogspawn_core::installation::MEMORY;
use frogspawn_core::launch::Place;
use frogspawn_core::modrinth::Sort;
use skaera::widgets::motion::Phase;
use skaera::widgets::style::{space, text};
use skaera::widgets::{AlertDialog, Button, ButtonSize, Dialog, ResponseAppearance, Style};
use skaera::{AnyElement, ClipboardItem, Context, Window, div, prelude::*, px};
use std::rc::Rc;

/// The last game to stop by itself.
#[derive(Debug)]
pub(super) struct Crashed {
    id: String,
    place: Place,
    /// When it was played the time before.
    last: u64,
    crash: Option<Crash>,
}

/// What may mend it.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Mend {
    GoBack,
    TurnOff(String),
    /// This much memory, in GB.
    Memory(u32),
}

impl Launcher {
    /// Finds out why the game that was open stopped.
    pub(super) fn look_into(&mut self, id: String, place: Place, began: u64, last: u64) {
        let Some(one) = self.one(&id).cloned() else {
            return;
        };
        self.crashed = Some(Crashed {
            id,
            place,
            last,
            crash: None,
        });
        self.ask(Ask::Crash(one, began));
    }

    pub(super) fn explain(
        &mut self,
        id: &str,
        crash: Crash,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.crashed.as_mut().filter(|crashed| crashed.id == id);
        if let Some(crashed) = waiting {
            crashed.crash = Some(crash);
            self.show_next(Open::Crashed, window, cx);
        }
    }

    /// What happened in words, and what to do about it.
    fn verdict(&self) -> (String, Option<(Mend, String)>) {
        let Some(crashed) = &self.crashed else {
            return (String::new(), None);
        };
        let cause = crashed.crash.as_ref().map(|crash| &crash.cause);
        // The first time since something was changed: that's to blame before
        // anything the game says.
        let before = self.holds_of(&crashed.id).before.as_ref();
        if let Some(before) = before.filter(|before| before.at >= crashed.last) {
            let mend = (Mend::GoBack, "Go back and play".to_owned());
            return (
                format!("It started after this: {}.", before.why),
                Some(mend),
            );
        }
        match cause {
            Some(Cause::Mod(file, name)) => {
                let mend = Mend::TurnOff(file.clone());
                let words = format!("{name} most likely caused it.");
                (words, Some((mend, "Turn off and play".to_owned())))
            }
            Some(Cause::Memory) => {
                let now = self.one(&crashed.id).map_or(0, |one| one.memory);
                let more = (now + 2).min(*MEMORY.end());
                let mend = (more > now)
                    .then(|| (Mend::Memory(more), format!("Give it {more} GB and play")));
                (format!("It ran out of memory. It may use {now} GB."), mend)
            }
            _ => ("What caused it isn’t clear.".to_owned(), None),
        }
    }

    pub(super) fn crashed_dialog(
        &self,
        phase: Phase,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (words, mend) = self.verdict();
        let details = Button::new("details")
            .size(ButtonSize::Small)
            .label("Details");
        let details = self.button("details", details, style, cx, |launcher, window, cx| {
            launcher.show_dialog(Open::Report, window, cx);
        });
        let dialog = AlertDialog::new("crashed", "Minecraft stopped")
            .body(words)
            .extra_child(div().flex().justify_center().child(details))
            .close_response("close")
            .focus_ring(&self.ring)
            .phase(phase);
        let dialog = match &mend {
            Some((_, label)) => dialog
                .response("close", "Not now", ResponseAppearance::Default)
                .response("mend", label.clone(), ResponseAppearance::Suggested)
                .default_response("mend"),
            None => dialog.response("close", "Close", ResponseAppearance::Default),
        };
        let mend = mend.map(|(mend, _)| mend);
        let act = Self::act(cx, move |launcher, window, cx| {
            launcher.close_dialog();
            if let Some(mend) = &mend {
                launcher.mend(mend, window, cx);
            }
        });
        // Details may have opened another.
        let shut = Rc::new(Self::act(cx, |launcher, _, _| {
            if launcher.open == Some(Open::Crashed) {
                launcher.close_dialog();
            }
        }));
        let close = shut.clone();
        dialog
            .on_response(move |response, window, cx| match response.as_ref() {
                "mend" => act(window, cx),
                _ => close(window, cx),
            })
            .on_close(move |window, cx| shut(window, cx))
            .into_any_element()
    }

    fn mend(&mut self, mend: &Mend, window: &mut Window, cx: &mut Context<Self>) {
        let Some(crashed) = self.crashed.take() else {
            return;
        };
        let Some(one) = self.one(&crashed.id).cloned() else {
            return;
        };
        let (id, place) = (crashed.id, crashed.place);
        match mend {
            Mend::GoBack => {
                self.begin(&one, "Going back".to_owned(), Task::GoBack, cx);
                self.then_play = Some((self.last_job, id, place));
            }
            // It's played once these are done.
            Mend::TurnOff(file) => {
                self.turn(&one, Sort::Mod, file, false);
                self.play_at(&id, place, window, cx);
            }
            Mend::Memory(memory) => {
                self.change(&one.id, cx, |one| one.memory = *memory);
                self.play_at(&id, place, window, cx);
            }
        }
    }

    /// Plays what was to be played once this job was done.
    pub(super) fn go_on_playing(
        &mut self,
        number: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, id, place)) = self.then_play.take_if(|(job, ..)| *job == number) {
            self.play_at(&id, place, window, cx);
        }
    }

    pub(super) fn report_dialog(
        &self,
        phase: Phase,
        style: &Style,
        cx: &Context<Self>,
    ) -> AnyElement {
        let report = self
            .crashed
            .as_ref()
            .and_then(|crashed| crashed.crash.as_ref());
        let report = report
            .map(|crash| crash.report.clone())
            .filter(|report| !report.is_empty())
            .unwrap_or_else(|| "The game said nothing.".to_owned());
        let copied = report.clone();
        let copy = Button::new("copy-report").icon("edit-copy").label("Copy");
        let copy = self.button("copy-report", copy, style, cx, move |launcher, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
            launcher.say("Copied", cx);
        });
        let lines = report
            .lines()
            .map(|line| div().min_h(px(16.)).child(line.to_owned()));
        let lines: Vec<_> = lines.collect();
        Dialog::new("report")
            .title("Details")
            .close_button(true)
            .w(px(640.))
            .focus_ring(&self.ring)
            .phase(phase)
            // Back to what can be done about it.
            .on_close(Self::act(cx, |launcher, window, cx| {
                launcher.show_dialog(Open::Crashed, window, cx);
            }))
            .child(
                self.report_scroll
                    .hold("report-text", 360., div().children(lines), style)
                    .font_family("DejaVu Sans Mono")
                    .text_size(text::SECONDARY.px()),
            )
            .child(div().flex().justify_end().mt(px(space::M)).child(copy))
            .into_any_element()
    }
}
