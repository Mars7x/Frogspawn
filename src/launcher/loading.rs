//! One launch surface for the desktop stage and embedded iPhone runtime.
use super::grow::Origin;
use super::stands::{in_middle, lit};
use super::worlds::full_picture;
use super::{HERO_RADIUS, Launcher, Page};
use crate::blocks::{self, Block, block};
use frogspawn_core::{installation::Installation, launch::Place};
use skaera::widgets::{
    Button, ButtonSize, ProgressBar, Style,
    collections::picture_shade,
    motion::{self, Track, ease_in_out},
    style::space,
};
use skaera::{
    AnyElement, Bounds, Context, Div, FocusHandle, Hsla, Pixels, Window, div, prelude::*, px, rgb,
    white,
};

pub(super) fn view(
    behind: Div,
    step: &'static str,
    fraction: f32,
    come: f32,
    focus: Option<&FocusHandle>,
    cancel: Option<AnyElement>,
    style: &Style,
) -> AnyElement {
    div()
        .id("starting")
        .when_some(focus, |view, handle| view.track_focus(handle))
        .absolute()
        .inset_0()
        .child(behind)
        .child(
            div()
                .absolute()
                .left(px(24.))
                .right(px(24.))
                .bottom(px(24.))
                .opacity(motion::stage(come, 0.5, 1.).clamp(0., 1.))
                .flex()
                .items_end()
                .gap(px(space::XL))
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(space::S))
                        .text_color(white())
                        .child(
                            div()
                                .id("step")
                                .role(skaera::Role::Status)
                                .aria_label(step)
                                .child(step),
                        )
                        .child(
                            ProgressBar::new(fraction)
                                .id("start-progress")
                                .label("Opening Minecraft")
                                .height(6.)
                                .track(white().opacity(0.3))
                                .fill(white())
                                .glide("start-glide")
                                .build(style),
                        ),
                )
                .children(cancel),
        )
        .into_any_element()
}

/// How long the block takes to fill the window.
const GROW: f32 = 0.45;

fn entrance(animate: bool) -> Track {
    let mut grown = Track::new(GROW, GROW, 0.);
    grown.set(true, animate);
    grown
}

/// The card that grows over the launcher, regardless of how the game runs.
pub(super) struct Card {
    pub(super) grown: Track,
    origin: Option<Origin>,
    was: Option<Bounds<Pixels>>,
}

impl Card {
    pub(super) fn frame(&self, come: f32, floating: bool) -> Frame<'_> {
        Frame::new(self.origin.as_ref(), self.was, come, floating)
    }
}

impl Launcher {
    pub(super) fn launch_card(
        &self,
        id: &str,
        place: &Place,
        window: &Window,
        cx: &Context<Self>,
    ) -> Card {
        let narrow = skaera::widgets::navigation::breakpoints::available_width(window) < 550.;
        let origin = self.origin(id, place, narrow);
        Card {
            grown: entrance(motion::animate(cx)),
            was: origin.as_ref().and_then(|origin| self.origin_at(origin)),
            origin,
        }
    }

    /// Keep the last known bounds for the return, even if a resize or rotation
    /// temporarily removes the source picture from the page.
    pub(super) fn follow_origin(&mut self) {
        let game = self.game.as_ref();
        #[cfg(target_os = "linux")]
        let game = game.or(self.gone.as_ref());
        let Some(origin) = game.and_then(|game| game.card.origin.as_ref()) else {
            return;
        };
        let (at, looks) = (self.origin_at(origin), self.looks_now(origin));
        let game = self.game.as_mut();
        #[cfg(target_os = "linux")]
        let game = game.or(self.gone.as_mut());
        if let Some(game) = game {
            let card = &mut game.card;
            card.was = at.or(card.was);
            if let (Some(origin), Some(looks)) = (&mut card.origin, looks) {
                origin.now_looks(looks);
            }
        }
    }
}

/// Behind an installation's block while its game opens.
const GROUND: u32 = 0x0f0f0f;

/// A block so much of the way from its place on a card to the middle of the
/// window.
fn block_on_way(
    block: &'static Block,
    (size, style): (u32, &Style),
    (from, to): (Bounds<Pixels>, Bounds<Pixels>),
    part: f32,
) -> Div {
    let between = |from: Pixels, to: Pixels| from + (to - from) * part;
    let there = lit(block, size, style)
        .left(between(from.left(), to.left()))
        .top(between(from.top(), to.top()))
        .size(between(from.size.width, to.size.width));
    div().absolute().inset_0().overflow_hidden().child(there)
}

impl Launcher {
    pub(super) fn cancel_start(
        &self,
        style: &Style,
        cx: &Context<Self>,
        disabled: bool,
        action: impl Fn(&mut Launcher, &mut Window, &mut Context<Self>) + 'static,
    ) -> AnyElement {
        self.button(
            "cancel-start",
            Button::new("cancel-start")
                .white()
                .size(ButtonSize::Large)
                .label("Cancel")
                .disabled(disabled),
            style,
            cx,
            action,
        )
        .into_any_element()
    }
}

pub(super) struct Frame<'a> {
    from: Option<&'a Origin>,
    was: Option<Bounds<Pixels>>,
    come: f32,
    eased: f32,
    pub(super) corners: f32,
}
impl<'a> Frame<'a> {
    fn new(
        from: Option<&'a Origin>,
        was: Option<Bounds<Pixels>>,
        come: f32,
        floating: bool,
    ) -> Self {
        let eased = ease_in_out(come);

        let small = from.map_or(HERO_RADIUS, |origin| origin.corners());
        let large = if floating { HERO_RADIUS } else { 0. };
        let corners = small + (large - small) * eased;

        Self {
            from,
            was,
            come,
            eased,
            corners,
        }
    }
    pub(super) fn art(
        &self,
        launcher: &Launcher,
        one: &Installation,
        place: &Place,
        starts: bool,
        style: &Style,
        window: &Window,
    ) -> (Option<Div>, Option<Div>) {
        let Self {
            from,
            eased,
            corners,
            ..
        } = *self;
        // Gone once the block has taken over, and back as it goes back.
        let left = (1. - motion::stage(eased, 0., 0.5)).clamp(0., 1.);
        let room = window.viewport_size();
        let across = f32::from(room.width.min(room.height)) * window.scale_factor();
        let size = blocks::size_for(across);
        let block_there = || {
            let room = launcher.room().map_or(room, |room| room.size);
            let from = from.and_then(|origin| Some(origin.stand()?.at(self.was?.size)));
            let from = from.unwrap_or_else(|| in_middle(room));
            // As lit as its card is.
            let light = self.from.map(Launcher::origin_light);
            let lit = light.map_or(style.inset, |light| style.inset.blend(light));
            // nothing-custom: block, what's behind it as it fills the window.
            block_on_way(
                block(&one.block),
                (size, style),
                (from, in_middle(room)),
                eased,
            )
            .rounded(px(corners))
            .bg(lit.blend(Hsla::from(rgb(GROUND)).opacity(eased)))
        };

        let left = from.filter(|_| left > 0.).and_then(|origin| {
            let looks = launcher.origin_looks(origin, corners, style)?;
            // The block is there already on the way in. On the way back it
            // takes over from the game's picture.
            let back = !starts && origin.is_block();
            let block = back.then(|| div().absolute().inset_0().child(block_there()));
            let whole = div().absolute().inset_0().opacity(left);
            Some(whole.children(block).child(looks))
        });
        let starting = starts.then(|| {
            // The picture that was pressed, all the way.
            let id = one.id.clone();
            let page = match place.clone() {
                Place::Title => None,
                Place::World(folder) => Some(Page::World(id, folder)),
                Place::Server(address) => Some(Page::Server(id, address)),
            };
            let spot = page.is_some();
            let behind = match page.and_then(|page| launcher.spot(&page)) {
                Some((_, spot)) => div()
                    .size_full()
                    .debug_selector(|| "starting-picture".into())
                    .child(full_picture(&spot, corners)),
                None => block_there(),
            };
            let shade = div().absolute().inset_0().opacity(match spot {
                true => 1.,
                false => eased,
            });
            let shade = shade.child(picture_shade(corners, 0.35, 0.62));
            div().absolute().inset_0().child(behind).child(shade)
        });

        (starting, left)
    }
    pub(super) fn wrap(&self, launcher: &Launcher, content: Div) -> AnyElement {
        let Self {
            from,
            eased,
            corners,
            come,
            ..
        } = *self;
        let view = div().id("game").absolute();
        let view = match (self.was, launcher.room()) {
            // Out of the picture that opened it, which it lies on exactly.
            (Some(was), Some(room)) => {
                // By its edges: once it's open it fills the window, even one
                // that has just become another size.
                let near = |edge: Pixels| edge * (1. - eased);
                view.left(near(was.left()))
                    .top(near(was.top()))
                    .right(near(room.size.width - was.right()))
                    .bottom(near(room.size.height - was.bottom()))
            }
            // From nothing that's seen: a little in from the window's edges.
            _ => {
                let edge = |whole: f32| px(whole * (1. - eased));
                view.top(edge(56.))
                    .left(edge(28.))
                    .right(edge(28.))
                    .bottom(edge(220.))
                    .opacity(motion::stage(come, 0., 0.3))
            }
        };
        let content = match from {
            Some(origin) if self.was.is_some() => origin.spot.reveal(eased, content),
            _ => content.into_any_element(),
        };
        view.rounded(px(corners))
            .occlude()
            .child(content)
            .into_any_element()
    }
}

#[cfg(any(target_os = "ios", test))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Preparing,
    Running,
    Cancelling,
    Returning,
}

#[cfg(any(target_os = "ios", test))]
impl Phase {
    pub(super) fn cancel(&mut self) {
        *self = match *self {
            Self::Preparing => Self::Returning,
            Self::Running => Self::Cancelling,
            other => other,
        }
    }
}

#[test]
fn only_a_running_game_needs_to_finish_closing_before_returning() {
    let mut phase = Phase::Preparing;
    phase.cancel();
    assert_eq!(phase, Phase::Returning);
    let mut phase = Phase::Running;
    phase.cancel();
    phase.cancel();
    assert_eq!(phase, Phase::Cancelling);
}

#[test]
fn reduced_motion_opens_and_returns_without_intermediate_frames() {
    let mut track = entrance(false);
    assert_eq!(track.sample(), (1., false));
    track.set(false, false);
    assert_eq!(track.sample(), (0., false));
}

#[test]
fn reversing_mid_launch_keeps_the_card_at_its_current_size() {
    use std::time::Duration;
    motion::freeze_clock(Some(motion::now()));
    let mut track = entrance(true);
    motion::advance(Duration::from_millis(225));
    let (mid, moving) = track.sample();
    assert!(moving && (mid - 0.5).abs() < 0.001);
    let before = Frame::new(None, None, mid, false);
    track.set(false, true);
    let after = Frame::new(None, None, track.sample().0, false);
    assert_eq!(before.corners, after.corners);
    motion::advance(Duration::from_millis(450));
    assert_eq!(track.sample(), (0., false));
    motion::freeze_clock(None);
}
