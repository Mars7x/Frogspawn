//! One launch surface for the desktop stage and embedded iPhone runtime.
use skaera::widgets::{ProgressBar, Style, motion, style::space};
use skaera::{AnyElement, Div, FocusHandle, div, prelude::*, px, white};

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
