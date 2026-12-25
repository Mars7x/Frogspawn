//! What opens from a card grows out of its picture, and goes back into it:
//! where those pictures are, and what they look like.

use super::home::{hero_action, hero_button, hero_shade, hero_words, picture};
use super::{HERO_RADIUS, Launcher, Page};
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
}

impl Origin {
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
        let card = GrowEnd::new(&spot, self.looks(page, looks.wide, looks.size, hero)?)
            .corners(px(looks.corners));
        let card = match hero {
            true => self
                .named(card, page, phone, style)?
                .lit(style.picture_light()),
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
        let (spot, looks) = if on == Some(&page) {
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
        Some(Origin { spot, looks, page })
    }

    /// Where that is in the window's room, while it's drawn.
    pub(super) fn origin_at(&self, origin: &Origin) -> Option<Bounds<Pixels>> {
        let room = self.places.room.bounds()?;
        let mut at = origin.spot.bounds()?;
        at.origin = at.origin - room.origin;
        Some(at)
    }

    pub(super) fn room(&self) -> Option<Bounds<Pixels>> {
        self.places.room.bounds()
    }

    /// The picture there and what's on it, to fade out over the game's own.
    pub(super) fn origin_looks(
        &self,
        origin: &Origin,
        lit: bool,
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
                .child(self.looks(&origin.page, looks.wide, looks.size, hero)?)
                .children((lit && hero).then(|| {
                    // nothing-custom: block, the light it had as it was pressed.
                    div().absolute().inset_0().bg(style.picture_light())
                }))
                .children(words)
                .children(play.flatten()),
        )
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
        let (words, play) = self.words_on(page, phone, style)?;
        let end = end.over(Corner::BottomLeft, words);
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
                let play = play.label(self.spot_words(&one, &spot));
                let line = self.spot_hero_line(&one, &spot);
                (spot.name().to_owned(), line, Some(play))
            }
        };
        let play = play.map(|play| hero_action(phone).child(play.build(style)));
        Some((hero_words(2, name, line, phone), play))
    }
}
