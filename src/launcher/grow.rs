//! What opens from a card grows out of its picture, and goes back into it:
//! where those pictures are, and what they look like.

use super::home::{hero_action, hero_button, hero_shade, hero_words, picture};
use super::{HERO_RADIUS, Launcher, Page};
use skaera::widgets::Style;
use skaera::widgets::navigation::{GrowEnd, PictureSpot};
use skaera::{AnyElement, Corner, div, prelude::*, px};
use std::cell::RefCell;
use std::collections::HashMap;

/// How a picture that opens a page is drawn.
#[derive(Clone, Copy)]
pub(super) struct Looks {
    /// How large what's on a plain colour is ([`super::worlds::Spot::picture`]).
    pub size: f32,
    pub corners: f32,
    /// Whether it's the wide one.
    pub wide: bool,
    pub within: Within,
}

/// What a picture that opens a page is in.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Within {
    Card,
    Row,
    /// None: it's large, with a name and a button on it.
    Hero,
}

/// The page a picture is on (`None` for the first), and the one it opens.
type Opening = (Option<Page>, Page);

/// Where the pictures were last drawn.
#[derive(Default)]
pub(super) struct Places {
    /// Those that open a page.
    open: RefCell<HashMap<Opening, (PictureSpot, Looks)>>,
    /// Those at the top of a page.
    top: RefCell<HashMap<Page, PictureSpot>>,
}

impl Places {
    /// Marks the picture on the page `on` that opens `page`.
    pub(super) fn opens(
        &self,
        on: Option<Page>,
        page: Page,
        looks: Looks,
    ) -> impl IntoElement + use<> {
        let mut open = self.open.borrow_mut();
        let held = open
            .entry((on, page))
            .or_insert_with(|| (PictureSpot::default(), looks));
        held.1 = looks;
        held.0.mark()
    }

    /// Marks the picture at the top of `page`.
    pub(super) fn tops(&self, page: Page) -> impl IntoElement + use<> {
        self.top_of(&page).mark()
    }

    fn top_of(&self, page: &Page) -> PictureSpot {
        self.top
            .borrow_mut()
            .entry(page.clone())
            .or_default()
            .clone()
    }

    /// The page `on` is made again: what it no longer shows has no place.
    pub(super) fn made_again(&self, on: Option<&Page>) {
        for ((at, _), (spot, _)) in self.open.borrow().iter() {
            if at.as_ref() == on {
                spot.forget();
            }
        }
    }
}

impl Launcher {
    /// What `page` grows out of on the page `on`, and into, if it was opened
    /// from a picture there. One that's been deleted has none any more.
    pub(super) fn grows(
        &self,
        on: Option<&Page>,
        page: &Page,
        phone: bool,
        style: &Style,
    ) -> Option<(GrowEnd, GrowEnd)> {
        let held = (on.cloned(), page.clone());
        let (spot, looks) = self.places.open.borrow().get(&held)?.clone();
        let hero = looks.within == Within::Hero;
        let card = GrowEnd::new(&spot, self.looks(page, looks.wide, looks.size, hero)?)
            .corners(px(looks.corners));
        let card = match hero {
            true => self.named(card, page, phone, style)?,
            false => card.on(style.inset),
        };
        // A world's own page has its name in the header instead.
        let named = matches!(page, Page::Installation(_));
        let top = GrowEnd::new(
            &self.places.top_of(page),
            self.looks(page, true, 96., named)?,
        )
        .corners(px(HERO_RADIUS));
        let page = match named {
            true => self.named(top, page, phone, style)?,
            false => top,
        };
        Some((card, page))
    }

    /// The picture of what `page` is about, shaded where there's a name on it.
    fn looks(&self, page: &Page, wide: bool, size: f32, named: bool) -> Option<AnyElement> {
        let shown = match page {
            Page::Installation(id) => picture(self.one(id)?, wide, 0.),
            _ => self.spot(page)?.1.picture(wide, size, 0.),
        };
        let shown = div().size_full().child(shown);
        let shown = shown.children(named.then(|| hero_shade(0.)));
        Some(shown.into_any_element())
    }

    /// `end` with the name and the button on it: only how they look, with
    /// nothing to press.
    fn named(&self, end: GrowEnd, page: &Page, phone: bool, style: &Style) -> Option<GrowEnd> {
        let (name, line, play) = match page {
            Page::Installation(id) => {
                let one = self.one(id)?;
                let play = self.hero_play("grows", one);
                let play = (!self.getting.contains_key(id)).then_some(play);
                (one.name.clone(), self.hero_line(one), play)
            }
            _ => {
                let (one, spot) = self.spot(page)?;
                let play = hero_button("grows").icon("play");
                let play = play.label(self.spot_words(&one, &spot));
                let line = self.spot_hero_line(&one, &spot);
                (spot.name().to_owned(), line, Some(play))
            }
        };
        let end = end.over(Corner::BottomLeft, hero_words(2, name, line, phone));
        let corner = match phone {
            true => Corner::BottomLeft,
            false => Corner::BottomRight,
        };
        Some(match play {
            Some(play) => end.over(corner, hero_action(phone).child(play.build(style))),
            None => end,
        })
    }
}
