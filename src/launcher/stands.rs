//! An installation's block in a soft light of its own colour: large, and running
//! out of its card at the end, or in the middle of the window while it opens.

use crate::blocks::{self, Block};
use skaera::widgets::Style;
use skaera::{
    Bounds, Div, Hsla, Img, ObjectFit, Pixels, Size, div, img, point, prelude::*, px, radial_light,
    rgb,
};
use skaera::{relative, size};
use std::time::Duration;

/// Where the picture of a block is on a card. There's some room round the block in it.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Stand {
    /// How wide and tall it is: this share of the card's width, and no less than
    /// so much.
    share: f32,
    least: f32,
    /// How much of it is past the card's end: a share of the card's width, and
    /// so much more.
    past: f32,
    more: f32,
    /// How far from the card's top it begins.
    top: f32,
    /// The share of the card at its end that the name keeps off.
    pub clear: f32,
    /// How large its picture is drawn.
    pub size: u32,
}

impl Stand {
    pub(super) const SMALL: Stand = Stand {
        share: 0.,
        least: 188.,
        past: 0.,
        more: 32.,
        top: -6.,
        clear: 0.42,
        size: blocks::CARD,
    };
    const WIDE: Stand = Stand {
        share: 0.652,
        least: 340.,
        past: 0.097,
        more: 0.,
        top: -7.,
        clear: 0.48,
        size: blocks::WIDE,
    };
    /// On a phone the name is over it, not beside it.
    const PHONE: Stand = Stand {
        share: 0.83,
        least: 0.,
        past: 0.168,
        more: 0.,
        top: 74.,
        clear: 0.,
        size: blocks::LARGE,
    };

    /// The large card's.
    pub(super) fn large(phone: bool) -> Stand {
        if phone { Stand::PHONE } else { Stand::WIDE }
    }

    /// Where it is on a card of this size.
    pub(super) fn at(self, card: Size<Pixels>) -> Bounds<Pixels> {
        let side = (card.width * self.share).max(px(self.least));
        let right = card.width * (1. + self.past) + px(self.more);
        Bounds::new(point(right - side, px(self.top)), size(side, side))
    }

    /// `block` there, on the card that this fills.
    pub(super) fn holds(self, block: &'static Block, style: &Style) -> Div {
        div().absolute().inset_0().child(self.block(block, style))
    }

    /// `block` where it is on the card it's a child of.
    pub(super) fn block(self, block: &'static Block, style: &Style) -> Div {
        let mut there = lit(block, self.size, style)
            .top(px(self.top))
            .w(relative(self.share))
            .min_w(px(self.least));
        there.style().aspect_ratio = Some(1.);
        // Whichever it has.
        match self.past > 0. {
            true => there.right(relative(-self.past)),
            false => there.right(px(-self.more)),
        }
    }
}

/// Where it is in the middle of a room of this size.
pub(super) fn in_middle(room: Size<Pixels>) -> Bounds<Pixels> {
    let side = room.width.min(room.height);
    let aside = |length: Pixels| (length - side) / 2.;
    Bounds::new(
        point(aside(room.width), aside(room.height)),
        size(side, side),
    )
}

/// `block` in its light, to be placed.
pub(super) fn lit(block: &'static Block, size: u32, style: &Style) -> Div {
    // nothing-custom: block, the light round it, which reaches as far again.
    let light = div()
        .absolute()
        .inset(relative(-0.55))
        .size(relative(2.1))
        .bg(radial_light(
            Hsla::from(rgb(block.shine(style.light))).opacity(0.42),
            style.inset,
        ));
    let lit = div().absolute().debug_selector(|| "block".into());
    lit.child(light).children(shown(block, size))
}

/// The block's own picture.
pub(super) fn shown(block: &'static Block, size: u32) -> Option<Img> {
    let picture = img(block.picture(size)?);
    let shown = picture.size_full().object_fit(ObjectFit::Contain);
    // A large one takes a moment to draw: a smaller one is there till then, the
    // smallest as it's on the first page.
    let smaller = match size {
        blocks::SMALL => return Some(shown),
        blocks::CARD => blocks::SMALL,
        blocks::LARGE => blocks::CARD,
        _ => blocks::LARGE,
    };
    let till = move || {
        div()
            .size_full()
            .children(self::shown(block, smaller))
            .into_any_element()
    };
    Some(shown.with_loading(till).loading_after(Duration::ZERO))
}

#[cfg(test)]
mod tests {
    use super::*;
    use skaera::{Context, Render, TestAppContext, Window};

    struct Card(Stand);

    impl Render for Card {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let held = self.0.holds(blocks::block("hill"), cx.global::<Style>());
            let held = held.debug_selector(|| "card".into());
            div().size_full().child(held)
        }
    }

    /// It flies to the next page from where [`Stand::at`] says.
    #[skaera::test]
    fn it_stands_where_it_is_said_to(cx: &mut TestAppContext) {
        let style = Style::for_scheme("Inter".into(), false, 0x3584e4);
        cx.update(|cx| cx.set_global(style));
        let stands = [Stand::SMALL, Stand::WIDE, Stand::PHONE];
        for (stand, wide) in stands
            .into_iter()
            .flat_map(|one| [(one, 330.), (one, 776.)])
        {
            let (_, window) = cx.add_window_view(|_, _| Card(stand));
            let room = size(px(wide), px(300.));
            window.simulate_resize(room);
            window.run_until_parked();
            let at = window.debug_bounds("block").unwrap();
            let said = stand.at(room);
            assert!((at.left() - said.left()).abs() < px(1.), "{at:?} {said:?}");
            assert!((at.top() - said.top()).abs() < px(1.), "{at:?} {said:?}");
            assert!((at.size.width - said.size.width).abs() < px(1.));
            assert!((at.size.height - said.size.height).abs() < px(1.));
        }
    }
}
