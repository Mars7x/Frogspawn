//! What opens from a card grows out of its picture, and goes back into it:
//! where those pictures are, and what they look like.

use super::home::CORNERS;
use super::stands::Stand;
use super::{Launcher, Page};
use crate::blocks::block;
use frogspawn_core::launch::Place;
use skaera::widgets::navigation::{GrowEnd, PictureSpot};
use skaera::widgets::{Style, style::radius};
use skaera::{AnyElement, Bounds, Div, Hsla, Pixels, div, prelude::*, px, transparent_black};
use std::cell::RefCell;
use std::collections::HashMap;

/// How a picture that opens a page is drawn.
#[derive(Clone, Copy)]
pub(super) struct Looks {
    /// How large what's on a plain colour is ([`super::worlds::Spot::picture`]).
    pub size: f32,
    pub corners: f32,
    /// Whether it's on a phone, for where a block is on it.
    pub phone: bool,
    pub within: Within,
}

impl Looks {
    /// Those of the large one of `page`.
    pub(super) fn large(page: &Page, phone: bool) -> Looks {
        let block = matches!(page, Page::Installation(_));
        Looks {
            size: 112.,
            corners: if block { radius::SURFACE } else { CORNERS },
            phone,
            within: Within::Hero,
        }
    }

    /// Whether it's the large one.
    fn is_large(self) -> bool {
        self.within == Within::Hero
    }

    /// Where an installation's block is on such a card.
    fn stand(self) -> Stand {
        match self.within {
            Within::Hero => Stand::large(self.phone),
            _ => Stand::SMALL,
        }
    }
}

/// What a picture that opens a page is in.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Within {
    Card,
    Row,
    /// An installation's card.
    Banner,
    /// The large card.
    Hero,
}

/// Where a game's window grows out of, and what the picture there looks like.
#[derive(Clone)]
pub(super) struct Origin {
    pub(super) spot: PictureSpot,
    looks: Looks,
    page: Page,
    /// The page it's on, where it opens `page` from there.
    on: Option<Option<Page>>,
}

impl Origin {
    /// Whether it's an installation's block, rather than a picture.
    pub fn is_block(&self) -> bool {
        matches!(self.page, Page::Installation(_))
    }

    pub(super) fn now_looks(&mut self, looks: Looks) {
        self.looks = looks;
    }

    /// How round its corners are.
    pub(super) fn corners(&self) -> f32 {
        self.looks.corners
    }

    /// Where the block is on it, if it's an installation's.
    pub(super) fn stand(&self) -> Option<Stand> {
        matches!(self.page, Page::Installation(_)).then(|| self.looks.stand())
    }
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
    /// The window's own room.
    room: PictureSpot,
}

impl Places {
    /// What holds the picture on the page `on` that opens `page`.
    pub(super) fn opens(&self, on: Option<Page>, page: Page, looks: Looks) -> PictureSpot {
        let mut open = self.open.borrow_mut();
        let held = open
            .entry((on, page))
            .or_insert_with(|| (PictureSpot::default(), looks));
        held.1 = looks;
        held.0.clone()
    }

    pub(super) fn room(&self) -> impl IntoElement + use<> {
        self.room.holds(div().absolute().inset_0())
    }

    /// What holds the picture at the top of `page`.
    pub(super) fn top_of(&self, page: &Page) -> PictureSpot {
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
        let card =
            GrowEnd::new(&spot, self.looks(page, looks, 0., style)?).corners(px(looks.corners));
        let card = self.with_block(card, page, looks, style, true);
        let large = Looks::large(page, phone);
        let top = GrowEnd::new(
            &self.places.top_of(page),
            self.looks(page, large, 0., style)?,
        );
        let top = top.corners(px(large.corners));
        Some((card, self.with_block(top, page, large, style, false)))
    }

    /// The picture seen now that stands for `place` in `id`, for its game to
    /// grow out of.
    pub(super) fn origin(&self, id: &str, place: &Place, phone: bool) -> Option<Origin> {
        let id = id.to_owned();
        let page = match place.clone() {
            Place::Title => Page::Installation(id),
            Place::World(folder) => Page::World(id, folder),
            Place::Server(address) => Page::Server(id, address),
        };
        let on = self.pages.last();
        let top = on == Some(&page);
        let (spot, looks) = if top {
            (self.places.top_of(&page), Looks::large(&page, phone))
        } else {
            let open = self.places.open.borrow();
            open.get(&(on.cloned(), page.clone()))?.clone()
        };
        spot.bounds()?;
        let on = (!top).then(|| on.cloned());
        Some(Origin {
            spot,
            looks,
            page,
            on,
        })
    }

    /// How that picture looks by now: a card's may have become the large one.
    pub(super) fn looks_now(&self, origin: &Origin) -> Option<Looks> {
        let held = (origin.on.clone()?, origin.page.clone());
        let open = self.places.open.borrow();
        open.get(&held).map(|(_, looks)| *looks)
    }

    /// Where that is in the window's room, while it's drawn.
    pub(super) fn origin_at(&self, origin: &Origin) -> Option<Bounds<Pixels>> {
        let room = self.places.room.bounds()?;
        let mut at = origin.spot.bounds()?;
        at.origin -= room.origin;
        Some(at)
    }

    /// The light on it, and how much of that there is by now.
    pub(super) fn origin_light(origin: &Origin) -> Hsla {
        let light = origin.spot.light();
        light.map_or(transparent_black(), |(full, part, _)| full.opacity(part))
    }

    pub(super) fn room(&self) -> Option<Bounds<Pixels>> {
        self.places.room.bounds()
    }

    /// The picture there, to fade out over the game's own.
    pub(super) fn origin_looks(&self, origin: &Origin, corners: f32, style: &Style) -> Option<Div> {
        let looks = origin.looks;
        if let Page::Installation(id) = &origin.page {
            // Its block goes all the way: only the words fade.
            let large = looks.is_large();
            let words = self.words_on(self.one(id)?, large, origin.on.is_some(), style);
            let words = words.map(|(_, words)| words);
            return Some(div().absolute().inset_0().children(words));
        }
        Some(
            div()
                .absolute()
                .inset_0()
                .child(self.looks(&origin.page, looks, corners, style)?),
        )
    }

    /// The picture of what `page` is about. An installation's is its whole card.
    fn looks(&self, page: &Page, looks: Looks, corners: f32, style: &Style) -> Option<AnyElement> {
        let shown = match page {
            Page::Installation(_) => div().size_full().bg(style.inset),
            _ => self
                .spot(page)?
                .1
                .picture(looks.is_large(), looks.size, corners),
        };
        Some(div().size_full().child(shown).into_any_element())
    }

    fn with_block(
        &self,
        end: GrowEnd,
        page: &Page,
        looks: Looks,
        style: &Style,
        first: bool,
    ) -> GrowEnd {
        let Page::Installation(id) = page else {
            let whole = self
                .spot(page)
                .and_then(|(_, spot)| spot.whole(looks.is_large()));
            return whole.into_iter().fold(end, GrowEnd::whole);
        };
        let Some(one) = self.one(id) else {
            return end;
        };
        let stand = looks.stand();
        let large = looks.is_large();
        let end = end
            .shared(stand.holds(block(&one.block), style))
            .shared_at(move |card| stand.at(card));
        let words = self.words_on(one, large, first, style);
        words
            .into_iter()
            .fold(end, |end, (corner, words)| end.passing(corner, words))
    }
}
