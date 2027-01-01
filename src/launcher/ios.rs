use super::*;
use crate::settings::Account;
use frogspawn_core::fetch::Progress;
use skaera::{Bounds, Pixels};

type Prepared = (
    Installation,
    Account,
    Result<frogspawn_ios::Profile, String>,
);

pub(super) struct Launch {
    id: String,
    place: Place,
    ticket: Arc<Progress>,
    ready: Option<Prepared>,
    phase: loading::Phase,
    grown: motion::Track,
    origin: Option<grow::Origin>,
    was: Option<Bounds<Pixels>>,
    focus: FocusHandle,
    fraction: f32,
}

impl Launch {
    pub(super) fn covers_all(&self) -> bool {
        self.grown.sample() == (1., false)
    }
}
use loading::Phase;

impl Launcher {
    pub(super) fn plays(&self, id: &str) -> bool {
        self.starting.as_ref().is_some_and(|launch| launch.id == id)
    }
    pub(super) fn play(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.play_at(id, Place::Title, window, cx);
    }
    pub(super) fn play_at(
        &mut self,
        id: &str,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.starting.is_some() || !self.can_change(id, cx) {
            return;
        }
        if let Some(one) = self.one(id).filter(|one| one.horizon).cloned() {
            let account = self.me();
            let requested = crate::horizon::Runtime::new(id, &account, self.settings.distance);
            if self
                .runtime
                .as_ref()
                .is_some_and(|active| *active != requested)
            {
                self.fail("Reopen Frogspawn", "Quit and reopen to change installation, account, appearance or render distance.", cx);
                return;
            }
            let origin = self.origin(id, &place, breakpoints::available_width(window) < 550.);
            let ticket = Arc::new(Progress::default());
            let focus = cx.focus_handle();
            window.focus(&focus);
            self.starting = Some(Launch {
                id: id.into(),
                place,
                ticket: ticket.clone(),
                ready: None,
                phase: Phase::Preparing,
                grown: loading::entrance(motion::animate(cx)),
                was: origin.as_ref().and_then(|o| self.origin_at(o)),
                origin,
                focus,
                fraction: 0.,
            });
            self.ask(Ask::Play {
                installation: one,
                account,
                ticket,
            });
            cx.notify();
        }
    }

    pub(super) fn prepared(
        &mut self,
        ticket: Arc<Progress>,
        one: Installation,
        account: Account,
        profile: Result<frogspawn_ios::Profile, String>,
        cx: &mut Context<Self>,
    ) {
        if let Some(start) = &mut self.starting
            && Arc::ptr_eq(&ticket, &start.ticket)
            && start.phase == Phase::Preparing
        {
            start.ready = Some((one, account, profile));
            cx.notify();
        }
    }

    pub(super) fn cancel_launch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(start) = &mut self.starting else {
            return;
        };
        match start.phase {
            Phase::Preparing => {
                start.ticket.stop.store(true, Ordering::Relaxed);
                start.ready = None;
                start.grown.set(false, motion::animate(cx));
                window.focus(&self.surface);
            }
            Phase::Running if frogspawn_ios::cancel() => {}
            _ => return,
        }
        start.phase.cancel();
        cx.notify();
    }

    pub(super) fn returned(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        window.focus(&self.surface);
        let start = self.starting.as_mut()?;
        let id = start.id.clone();
        if start.phase == Phase::Cancelling {
            if !frogspawn_ios::running() {
                self.runtime = None;
            }
            start.phase = Phase::Returning;
            start.grown.set(false, motion::animate(cx));
        } else {
            self.starting = None;
        }
        Some(id)
    }

    fn launch(
        &mut self,
        ticket: Arc<Progress>,
        (one, account, profile): Prepared,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(start) = &mut self.starting else {
            return;
        };
        if !Arc::ptr_eq(&ticket, &start.ticket) || start.phase != Phase::Preparing {
            return;
        }
        let place = start.place.clone();
        start.phase = Phase::Running;
        if self.me() != account {
            self.starting = None;
            window.focus(&self.surface);
            self.fail("Player changed", "Choose Play again.", cx);
            return;
        }
        let world = match place {
            Place::World(folder) => Some(folder),
            Place::Title => None,
            Place::Server(_) => {
                self.starting = None;
                window.focus(&self.surface);
                return;
            }
        };
        let distance = self.settings.distance;
        match profile.and_then(|profile| {
            frogspawn_ios::launch(&one.game_folder(&self.store), world, distance, profile)
        }) {
            Ok(()) => {
                self.runtime = Some(crate::horizon::Runtime::new(&one.id, &account, distance));
                cx.notify();
            }
            Err(e) => {
                self.starting = None;
                window.focus(&self.surface);
                self.fail("Couldn't start Rust Edition", e, cx)
            }
        }
    }

    pub(super) fn launch_view(
        &mut self,
        floating: bool,
        style: &Style,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let start = self.starting.as_mut()?;
        let (come, moving) = start.grown.sample();
        if start.phase == Phase::Returning && !moving {
            self.starting = None;
            return None;
        }
        // Let Skaera finish growing the pressed card before UIKit rotates
        // the scene or runs any synchronous game initialization.
        if !moving
            && start.phase == Phase::Preparing
            && let Some(ready) = start.ready.take()
        {
            let ticket = start.ticket.clone();
            cx.on_next_frame(window, move |launcher, window, cx| {
                launcher.launch(ticket, ready, window, cx)
            });
        }
        if matches!(start.phase, Phase::Running | Phase::Cancelling) {
            let Some(fraction) = frogspawn_ios::progress() else {
                if !frogspawn_ios::running() {
                    self.runtime = None;
                }
                self.starting = None;
                window.focus(&self.surface);
                self.fail(
                    "Launch interrupted",
                    "Return to Frogspawn and try again.",
                    cx,
                );
                return None;
            };
            start.fraction = fraction;
        }
        if moving || start.phase == Phase::Running && start.fraction < 1. {
            motion::next_frame(window);
        }
        let start = self.starting.as_ref()?;
        let one = self.one(&start.id)?;
        let origin = start.origin.as_ref();
        let was = origin.and_then(|o| self.origin_at(o)).or(start.was);
        let frame = loading::Frame::new(origin, was, come, floating);
        let (behind, left) = frame.art(self, one, &start.place, true, style, window);
        let step = match start.phase {
            Phase::Cancelling => "Cancelling…",
            _ if matches!(start.place, Place::World(_)) => "Opening world",
            _ => "Starting Rust Edition",
        };
        let cancel = self.cancel_start(
            style,
            cx,
            matches!(start.phase, Phase::Cancelling | Phase::Returning),
            Self::cancel_launch,
        );
        let loading = loading::view(
            behind?,
            step,
            start.fraction,
            come,
            Some(&start.focus),
            Some(cancel),
            style,
        );
        Some(frame.wrap(
            self,
            div().absolute().inset_0().child(loading).children(left),
        ))
    }
}
