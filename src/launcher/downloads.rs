//! What's downloading: the header's button, there while anything is, and the
//! card it opens.

use super::Launcher;
use super::mods::Job;
use crate::work::Stopped;
use frogspawn_core::fetch::Progress;

use skaera::widgets::menu::Popover;
use skaera::widgets::style::space;
use skaera::widgets::{
    Button, ButtonSize, MenuButton, PreferencesGroup, ProgressRow, ProgressState, Style,
};
use skaera::{Context, SharedString, Window, div, prelude::*, px};
use std::sync::atomic::Ordering;

/// Which of them it is.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Which {
    /// An installation's own files.
    Files(String),
    Job(u64),
}

struct Download {
    which: Which,
    name: String,
    state: ProgressState,
    detail: String,
    /// Whether it can go from the list: there's nothing half done.
    can_go: bool,
}

/// "12 of 340 MB", once that's known.
fn so_far(progress: &Progress) -> String {
    let mb = |bytes: u64| bytes / 1_000_000;
    let total = progress.total();
    let done = progress.done.load(Ordering::Relaxed).min(total);
    match mb(total) {
        0 => String::new(),
        most => format!("{} of {most} MB", mb(done)),
    }
}

fn running(progress: &Progress) -> (ProgressState, String) {
    let state = match progress.total() {
        0 => ProgressState::Indeterminate,
        _ => ProgressState::Running(progress.fraction()),
    };
    (state, so_far(progress))
}

impl Launcher {
    fn game_in_use(&self) -> bool {
        #[cfg(target_os = "ios")]
        {
            self.starting.is_some()
        }
        #[cfg(target_os = "linux")]
        {
            self.game.is_some()
        }
    }
    fn downloads(&self) -> Vec<Download> {
        let mut all = Vec::new();
        for one in &self.all {
            // A pack's files are its own download's.
            let packed = |job: &&Job| job.of.as_ref() == Some(&one.id) && job.task.is_none();
            if self.jobs.iter().any(|job| packed(&job)) {
                continue;
            }
            let (state, detail) = match (self.getting.get(&one.id), self.stopped.get(&one.id)) {
                (Some(progress), _) => running(progress),
                (_, Some(why)) => (ProgressState::Failed(0.), why.clone()),
                _ => continue,
            };
            all.push(Download {
                which: Which::Files(one.id.clone()),
                name: one.name.clone(),
                state,
                detail,
                can_go: false,
            });
        }
        all.extend(self.jobs.iter().map(|job| {
            let (state, detail) = match &job.failed {
                Some(why) => (ProgressState::Failed(job.progress.fraction()), why.clone()),
                None => running(&job.progress),
            };
            Download {
                which: Which::Job(job.number),
                name: job.name.clone(),
                state,
                detail,
                can_go: job.failed.is_some() && (job.task.is_some() || job.of.is_none()),
            }
        }));
        all
    }

    /// Whether anything is on its way that uses the game files.
    pub(super) fn is_busy(&self) -> bool {
        !self.getting.is_empty()
            || self.jobs.iter().any(|job| job.failed.is_none())
            || self.game_in_use()
    }

    fn stop(&mut self, which: &Which) {
        match which {
            Which::Files(id) => {
                if let Some(progress) = self.getting.get(id) {
                    progress.stop.store(true, Ordering::Relaxed);
                }
            }
            Which::Job(number) => {
                if let Some(job) = self.jobs.iter().find(|job| job.number == *number) {
                    job.progress.stop.store(true, Ordering::Relaxed);
                }
            }
        }
    }

    fn retry(&mut self, which: &Which, cx: &mut Context<Self>) {
        match which {
            Which::Files(id) => self.get_ready(id, cx),
            Which::Job(number) => self.again(*number, cx),
        }
    }

    /// An installation's files are here, or aren't.
    pub(super) fn got_ready(
        &mut self,
        id: String,
        done: Result<(), Stopped>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.getting.remove(&id).is_none() {
            // Deleted meanwhile.
            return;
        }
        match done {
            Ok(()) => {
                self.look_at(&id);
                // The game's own blocks and skins are in it.
                if !crate::blocks::are_real() {
                    self.ask_looks();
                }
                let name = self.one(&id).map(|one| one.name.clone());
                self.tell_of(name.unwrap_or_default(), window, cx);
            }
            Err(why) => {
                let why = why.unwrap_or_else(|| "You stopped it".to_owned());
                self.stopped.insert(id, why);
            }
        }
    }

    /// Tells the desktop that `name` is ready, where the window isn't being
    /// looked at.
    pub(super) fn tell_of(&self, name: String, window: &Window, cx: &mut Context<Self>) {
        self.tell_desktop(format!("{name} is ready to play"), window, cx);
    }

    /// Has the desktop say `words`, where nobody's looking at the window.
    pub(super) fn tell_desktop(&self, words: String, window: &Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "ios")]
        let _ = (words, cx);
        if !self.settings.tell || window.is_window_active() || cfg!(test) {
            return;
        }
        #[cfg(target_os = "linux")]
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = skaera::portal::notify("download", &words, "").await {
                    log::info!("The desktop wasn’t told: {error}");
                }
            })
            .detach();
    }

    /// The header's button, while there's anything to show.
    pub(super) fn downloads_button(
        &self,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let all = self.downloads();
        if all.is_empty() {
            return None;
        }
        let going = |one: &&Download| !matches!(one.state, ProgressState::Failed(_));
        let count = all.iter().filter(going).count();
        let raised = style.raised();
        let mut rows = PreferencesGroup::new();
        for one in &all {
            let id: SharedString = match &one.which {
                Which::Files(id) => format!("download-{id}").into(),
                Which::Job(number) => format!("download-job-{number}").into(),
            };
            let which = one.which.clone();
            let failed = matches!(one.state, ProgressState::Failed(_));
            let act = Self::act(cx, move |launcher, _, cx| match failed {
                true => launcher.retry(&which, cx),
                false => launcher.stop(&which),
            });
            let (symbol, label) = match failed {
                true => ("view-refresh", "Try again"),
                false => ("stop", "Stop"),
            };
            let gone = one.which.clone();
            let remove = Self::act(cx, move |launcher, _, _| {
                launcher.jobs.retain(|job| Which::Job(job.number) != gone);
            });
            rows = rows.row(
                ProgressRow::new(id.clone(), one.name.clone())
                    .detail(one.detail.clone())
                    .state(one.state)
                    .narrow(true)
                    .icon_action(
                        SharedString::from(format!("{id}-act")),
                        symbol,
                        label,
                        move |_, window, cx| act(window, cx),
                    )
                    .when(one.can_go, |row| {
                        row.icon_action(
                            SharedString::from(format!("{id}-remove")),
                            "window-close",
                            "Remove",
                            move |_, window, cx| remove(window, cx),
                        )
                    })
                    .focus_ring(&self.ring)
                    .build(&raised, cx),
            );
        }
        let all_of_them = (count > 1).then(|| {
            let button = Button::new("stop-all")
                .size(ButtonSize::Small)
                .label("Stop all");
            let button = self.button("stop-all", button, &raised, cx, |launcher, _, _| {
                for one in launcher.downloads() {
                    launcher.stop(&one.which);
                }
            });
            div().flex().justify_end().child(button)
        });
        let card = Popover::new("downloads-card")
            .label("Downloads")
            .width(360.)
            .palette(&raised)
            .child(
                self.downloads_scroll
                    .hold("downloads-list", 360., rows.build(&raised), &raised),
            )
            .children(all_of_them);
        let button = MenuButton::new("downloads")
            .icon("download")
            .label("Downloads")
            .popover(card)
            .focus_ring(&self.ring);
        Some(match self.phone {
            true => div().child(button.mobile_header().build(style, window, cx)),
            false => div()
                .pr(px(space::XS))
                .child(button.build(style, window, cx)),
        })
    }
}
