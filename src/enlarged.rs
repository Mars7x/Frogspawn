//! The pictures drawn of worlds, among the app's assets: Frogspawn made them,
//! out of any game's reach, so they need no process of their own to be read in,
//! which would have them come in after the window.
//!
//! One's as large as a window too. It's drawn for the top of a page, and all of
//! squares: each is made twice as large, so that their edges stay as sharp as
//! they are there.

use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::FilterType;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// What such pictures are called among the app's assets, before the file.
pub const WORLDS: &str = "worlds/";

/// And as they're drawn.
pub const DRAWN: &str = "drawn/";

/// The name of the one in `file`, as it's drawn.
pub fn as_drawn(file: &Path) -> Option<String> {
    Some(format!("{DRAWN}{}", file.to_str()?))
}

/// The name of the one in `file`, enlarged.
pub fn name(file: &Path) -> Option<String> {
    Some(format!("{WORLDS}{}", file.to_str()?))
}

/// The last one: it's asked for again and again as it grows.
static LAST: Mutex<Option<(String, Vec<u8>)>> = Mutex::new(None);

/// The picture called that.
pub fn load(name: &str) -> Result<Vec<u8>> {
    if let Some(file) = name.strip_prefix(DRAWN) {
        return std::fs::read(file);
    }
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, bytes)) = last.as_ref().filter(|(of, _)| of == name) {
        return Ok(bytes.clone());
    }
    let file = name.strip_prefix(WORLDS).ok_or(ErrorKind::NotFound)?;
    let picture = image::open(file).map_err(Error::other)?.into_rgb8();
    let (wide, tall) = picture.dimensions();
    let large = image::imageops::resize(&picture, wide * 2, tall * 2, FilterType::Nearest);
    let mut bytes = Vec::new();
    let quickly = PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, PngFilter::Sub);
    large.write_with_encoder(quickly).map_err(Error::other)?;
    *last = Some((name.to_owned(), bytes.clone()));
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn each_square_is_twice_as_large_and_as_sharp() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a-wide.png");
        let mut small = RgbImage::from_pixel(4, 2, Rgb([10, 20, 30]));
        small.put_pixel(1, 1, Rgb([200, 100, 0]));
        small.save(&file).unwrap();
        let bytes = load(&name(&file).unwrap()).unwrap();
        let large = image::load_from_memory(&bytes).unwrap().into_rgb8();
        assert_eq!(large.dimensions(), (8, 4));
        for (x, y, dot) in large.enumerate_pixels() {
            assert_eq!(dot, small.get_pixel(x / 2, y / 2));
        }
        assert!(load("worlds/nowhere.png").is_err());
        let drawn = load(&as_drawn(&file).unwrap()).unwrap();
        assert_eq!(drawn, std::fs::read(&file).unwrap());
    }
}
