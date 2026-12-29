//! Every block's small picture, ready before there's a page of them to choose
//! from: none is seen without its block, nor comes in after the rest.

use super::{Block, SMALL, all, load};
use image::{Frame, RgbaImage, imageops::FilterType};
use skaera::{
    AnyImageCache, App, Entity, ImageCache, ImageCacheError, ImageCacheProvider, RenderImage,
    Resource, Window, prelude::*,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError, RwLock};

/// The files of the pictures, by their names among the app's assets.
static READY: RwLock<Option<HashMap<String, Vec<u8>>>> = RwLock::new(None);
/// How many are made before those there are can be shown.
const AT_ONCE: usize = 60;

/// Makes those that aren't yet: `more` is called as there are some to show.
pub fn prepare(more: impl Fn()) {
    static PREPARING: Mutex<()> = Mutex::new(());
    let _one = PREPARING.lock().unwrap_or_else(PoisonError::into_inner);
    let missing = all().iter().filter(|block| !block.is_ready());
    let missing: Vec<&Block> = missing.collect();
    for some in missing.chunks(AT_ONCE) {
        let made: Vec<_> = some.iter().filter_map(|block| made(block)).collect();
        let mut ready = READY.write().unwrap_or_else(PoisonError::into_inner);
        ready.get_or_insert_default().extend(made);
        drop(ready);
        more();
    }
}

fn made(block: &Block) -> Option<(String, Vec<u8>)> {
    let name = block.picture(SMALL)?;
    let bytes = load(&name)
        .inspect_err(|error| log::warn!("{name} isn’t drawn: {error}"))
        .ok()?;
    // Our own drawings are larger than there's a use for here.
    let picture = image::load_from_memory(&bytes).ok()?;
    if picture.width() <= SMALL {
        return Some((name, bytes));
    }
    let small = picture.resize(SMALL, SMALL, FilterType::CatmullRom);
    Some((name, super::real::packed(&small.into_rgba8())?))
}

impl Block {
    /// Whether its small picture is there to be shown at once.
    pub fn is_ready(&self) -> bool {
        let ready = READY.read().unwrap_or_else(PoisonError::into_inner);
        let name = self.picture(SMALL);
        name.zip(ready.as_ref())
            .is_some_and(|(name, ready)| ready.contains_key(&name))
    }
}

fn shown(name: &str) -> Option<Arc<RenderImage>> {
    let ready = READY.read().unwrap_or_else(PoisonError::into_inner);
    let picture = image::load_from_memory(ready.as_ref()?.get(name)?).ok()?;
    let mut picture: RgbaImage = picture.into_rgba8();
    // As they're drawn on the screen.
    for dot in picture.pixels_mut() {
        dot.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![Frame::new(picture)])))
}

/// Has the pictures of blocks in what it's given to there as they're first
/// drawn, not a moment later. They go when it does.
pub struct AtOnce;

#[derive(Default)]
struct Shown(HashMap<String, Arc<RenderImage>>);

impl ImageCache for Shown {
    fn load(
        &mut self,
        of: &Resource,
        _: &mut Window,
        _: &mut App,
    ) -> Option<Result<Arc<RenderImage>, ImageCacheError>> {
        let Resource::Embedded(name) = of else {
            return None;
        };
        if let Some(there) = self.0.get(name.as_ref()) {
            return Some(Ok(there.clone()));
        }
        let picture = shown(name)?;
        self.0.insert(name.to_string(), picture.clone());
        Some(Ok(picture))
    }
}

impl ImageCacheProvider for AtOnce {
    fn provide(&mut self, window: &mut Window, cx: &mut App) -> AnyImageCache {
        let new = |cx: &mut App| {
            let shown = cx.new(|_| Shown::default());
            let gone = |shown: &mut Shown, cx: &mut App| {
                for (_, picture) in shown.0.drain() {
                    cx.drop_image(picture, None);
                }
            };
            cx.observe_release(&shown, gone).detach();
            shown
        };
        window
            .with_global_id("blocks-at-once".into(), |id, window| {
                window.with_element_state::<Entity<Shown>, _>(id, |shown, _| {
                    let shown = shown.unwrap_or_else(|| new(cx));
                    (shown.clone(), shown)
                })
            })
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn every_block_is_ready_and_small() {
        let _ = super::super::LOOKED.set(());
        let told = Cell::new(0);
        prepare(|| told.set(told.get() + 1));
        for block in all() {
            assert!(block.is_ready(), "{}", block.id);
            let picture = shown(&block.picture(SMALL).unwrap()).unwrap();
            assert_eq!(picture.size(0).width.0, SMALL as i32, "{}", block.id);
        }
        assert!(told.get() > 1);
        // There's nothing left to do.
        prepare(|| panic!("They were ready"));
    }
}
