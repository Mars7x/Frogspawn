//! What opens from a card grows out of its picture, and goes back into it:
//! where those pictures are, and what they look like.

use super::home::{behind, hero_action, hero_button, hero_shade, hero_words, in_front};
use super::{HERO_RADIUS, Launcher, Page};
use crate::blocks;
use frogspawn_core::launch::Place;
use skaera::widgets::Style;
use skaera::widgets::navigation::{GrowEnd, PictureSpot};
use skaera::{AnyElement, Bounds, Corner, Div, Pixels, div, prelude::*, px};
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

/// Where a game's window grows out of, and what the picture there looks like.
#[derive(Clone)]
pub(super) struct Origin {
    spot: PictureSpot,
    looks: Looks,
    page: Page,
    /// The page it's on, where it opens `page` from there.
    on: Option<Option<Page>>,
}

impl Origin {
    pub(super) fn now_looks(&mut self, looks: Looks) {
        self.looks = looks;
    }

    /// How round its corners are.
    pub(super) fn corners(&self) -> f32 {
        self.looks.corners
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

    /// The spot of the picture on the page `on` that opens `page`.
    pub(super) fn opening(&self, on: Option<Page>, page: Page) -> Option<PictureSpot> {
        let open = self.open.borrow();
        open.get(&(on, page)).map(|(spot, _)| spot.clone())
    }

    /// Marks the picture at the top of `page`.
    pub(super) fn tops(&self, page: Page) -> impl IntoElement + use<> {
        self.top_of(&page).mark()
    }

    pub(super) fn room(&self) -> impl IntoElement + use<> {
        self.room.mark()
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
        let card = GrowEnd::new(&spot, self.looks(page, looks.wide, looks.size, 0.)?)
            .corners(px(looks.corners));
        let card = self.with_block(card, page, hero);
        let card = match hero {
            true => self.named(card, page, phone, style)?,
            false => card.on(style.inset),
        };
        // A world's own page has its name in the header instead.
        let named = matches!(page, Page::Installation(_));
        let top = GrowEnd::new(&self.places.top_of(page), self.looks(page, true, 96., 0.)?)
            .corners(px(HERO_RADIUS));
        let top = self.with_block(top, page, named);
        let page = match named {
            true => self.named(top, page, phone, style)?,
            false => top,
        };
        Some((card, page))
    }

    /// The picture seen now that stands for `place` in `id`, for its game to
    /// grow out of.
    pub(super) fn origin(&self, id: &str, place: &Place) -> Option<Origin> {
        let id = id.to_owned();
        let page = match place.clone() {
            Place::Title => Page::Installation(id),
            Place::World(folder) => Page::World(id, folder),
            Place::Server(address) => Page::Server(id, address),
        };
        let on = self.pages.last();
        let top = on == Some(&page);
        let (spot, looks) = if top {
            let named = matches!(page, Page::Installation(_));
            let looks = Looks {
                size: 96.,
                corners: HERO_RADIUS,
                wide: true,
                within: if named { Within::Hero } else { Within::Card },
            };
            (self.places.top_of(&page), looks)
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

    pub(super) fn room(&self) -> Option<Bounds<Pixels>> {
        self.places.room.bounds()
    }

    /// The picture there and what's on it, to fade out over the game's own.
    pub(super) fn origin_looks(
        &self,
        origin: &Origin,
        corners: f32,
        phone: bool,
        style: &Style,
    ) -> Option<Div> {
        let looks = origin.looks;
        let hero = looks.within == Within::Hero;
        let words = hero.then(|| self.words_on(&origin.page, phone, style));
        let (words, play) = words.flatten().unzip();
        Some(
            div()
                .absolute()
                .inset_0()
                .child(self.looks(&origin.page, looks.wide, looks.size, corners)?)
                .children(self.block_of(&origin.page, hero))
                .children(hero.then(|| hero_shade(corners)))
                .children(origin.spot.light().map(|(light, part, _)| {
                    // nothing-custom: block, the light on it as it is by now.
                    let light = div().absolute().inset_0().rounded(px(corners)).bg(light);
                    light.opacity(part)
                }))
                .children(words)
                .children(play.flatten()),
        )
    }

    /// The picture of what `page` is about, an installation's without its
    /// block.
    fn looks(&self, page: &Page, wide: bool, size: f32, corners: f32) -> Option<AnyElement> {
        let shown = match page {
            Page::Installation(id) => behind(self.one(id)?, wide, corners),
            _ => self.spot(page)?.1.picture(wide, size, corners),
        };
        Some(div().size_full().child(shown).into_any_element())
    }

    /// The block in that, for a card or `large`.
    fn block_of(&self, page: &Page, large: bool) -> Option<Div> {
        let Page::Installation(id) = page else {
            return None;
        };
        let size = if large { blocks::LARGE } else { blocks::CARD };
        let block = in_front(self.one(id)?, size)?;
        // As it is in its picture.
        let room = div().absolute().inset_0().flex();
        Some(room.items_center().justify_center().child(block))
    }

    fn with_block(&self, end: GrowEnd, page: &Page, large: bool) -> GrowEnd {
        match self.block_of(page, large) {
            Some(block) => end.shared(block),
            None => end,
        }
    }

    /// `end` with its shade, and the name and the button on it: only how they look, with
    /// nothing to press.
    fn named(&self, end: GrowEnd, page: &Page, phone: bool, style: &Style) -> Option<GrowEnd> {
        let (words, play) = self.words_on(page, phone, style)?;
        let end = end.shade(hero_shade(0.)).over(Corner::BottomLeft, words);
        let corner = match phone {
            true => Corner::BottomLeft,
            false => Corner::BottomRight,
        };
        Some(match play {
            Some(play) => end.over(corner, play),
            None => end,
        })
    }

    /// The name on the picture of `page`, and what plays it.
    fn words_on(&self, page: &Page, phone: bool, style: &Style) -> Option<(Div, Option<Div>)> {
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
                let play = play.label("Play");
                let line = self.spot_hero_line(&one, &spot);
                (spot.name().to_owned(), line, Some(play))
            }
        };
        let play = play.map(|play| hero_action(phone).child(play.build(style)));
        Some((hero_words(2, name, line, phone), play))
    }
}
