//! A camera's picture, however it came, as the size and the one kind of
//! picture that games get: YUYV, which everything for cameras on Linux reads.

use crate::frames::Frames;

/// How a camera's pictures are kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A brightness for each pixel and colours for each two, in turn: where
    /// in the four bytes the first brightness and the two colours are.
    Mixed([usize; 3]),
    /// The colours for each four pixels are after all the brightness, in
    /// turn: which byte is which.
    Two([usize; 2]),
    /// The same, one colour after the other.
    Three([usize; 2]),
    /// Red, green and blue, where they are and how many bytes there are.
    Rgb([usize; 3], usize),
    /// A JPEG each.
    Jpeg,
}

/// Which one PipeWire means, by its number. None that isn't asked for.
pub const KINDS: [(u32, Kind); 13] = [
    (4, Kind::Mixed([0, 1, 3])),
    (23, Kind::Two([0, 1])),
    (24, Kind::Two([1, 0])),
    (2, Kind::Three([0, 1])),
    (3, Kind::Three([1, 0])),
    (5, Kind::Mixed([1, 0, 2])),
    (19, Kind::Mixed([0, 3, 1])),
    (7, Kind::Rgb([0, 1, 2], 4)),
    (8, Kind::Rgb([2, 1, 0], 4)),
    (11, Kind::Rgb([0, 1, 2], 4)),
    (12, Kind::Rgb([2, 1, 0], 4)),
    (15, Kind::Rgb([0, 1, 2], 3)),
    (16, Kind::Rgb([2, 1, 0], 3)),
];

/// One picture: its parts, and how many bytes a row of the first takes.
pub struct Picture<'a> {
    pub kind: Kind,
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub parts: &'a [&'a [u8]],
}

impl Picture<'_> {
    /// Puts it into `frames`, as large as fills them, its middle if it's of
    /// another shape. Anything it says it has and doesn't is black.
    pub fn put(&self, frames: &Frames) {
        if self.width < 2 || self.height < 2 || !frames.wants() {
            return;
        }
        if self.kind == Kind::Jpeg {
            return self.put_jpeg(frames);
        }
        let (width, height) = (frames.width, frames.height);
        // The part of this that has the shape of those.
        let across = self.width.min(self.height * width / height).max(2);
        let up = self.height.min(self.width * height / width).max(2);
        let (left, top) = ((self.width - across) / 2, (self.height - up) / 2);
        let columns: Vec<usize> = (0..width).map(|x| left + x * across / width).collect();
        frames.put(|y, row| {
            let y = top + y * up / height;
            for (two, x) in row.as_chunks_mut::<4>().0.iter_mut().zip(columns.chunks(2)) {
                let [first, second] = [x[0], x[1]].map(|x| self.at(x, y));
                *two = [first[0], first[1], second[0], first[2]];
            }
        });
    }

    fn put_jpeg(&self, frames: &Frames) {
        let Some(bytes) = self.parts.first() else {
            return;
        };
        let mut jpeg = zune_jpeg::JpegDecoder::new(*bytes);
        let pixels = match jpeg.decode() {
            Ok(pixels) => pixels,
            Err(error) => return log::debug!("The camera sent a bad picture: {error}"),
        };
        let Some((width, height)) = jpeg.dimensions() else {
            return;
        };
        let each = pixels.len() / (width * height).max(1);
        let kind = match each {
            3 => Kind::Rgb([0, 1, 2], 3),
            1 => Kind::Rgb([0; 3], 1),
            _ => return,
        };
        let stride = width * each;
        Picture {
            kind,
            width,
            height,
            stride,
            parts: &[&pixels],
        }
        .put(frames);
    }

    /// The brightness and the two colours of a pixel.
    #[inline]
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let byte = |part: usize, at: usize| {
            let part = self.parts.get(part)?;
            part.get(at).copied()
        };
        // Its parts may all be in one, one after the other.
        let later = |part: usize, before: usize, at: usize| match self.parts.len() {
            1 => byte(0, before + at),
            _ => byte(part, at),
        };
        let start = y * self.stride;
        let whole = self.stride * self.height;
        let found = match self.kind {
            Kind::Mixed([bright, blue, red]) => {
                let two = start + x / 2 * 4;
                byte(0, two + bright + x % 2 * 2).zip(byte(0, two + blue).zip(byte(0, two + red)))
            }
            Kind::Two([blue, red]) => {
                let two = y / 2 * self.stride + x / 2 * 2;
                byte(0, start + x).zip(later(1, whole, two + blue).zip(later(1, whole, two + red)))
            }
            Kind::Three(order) => {
                let one = y / 2 * (self.stride / 2) + x / 2;
                let quarter = self.stride / 2 * self.height.div_ceil(2);
                let [blue, red] = order.map(|at| later(1 + at, whole + at * quarter, one));
                byte(0, start + x).zip(blue.zip(red))
            }
            Kind::Rgb(places, each) => {
                let [red, green, blue] = places.map(|at| byte(0, start + x * each + at));
                red.zip(green.zip(blue)).map(|(red, (green, blue))| {
                    let [bright, blue, red] = from_rgb(red, green, blue);
                    (bright, (blue, red))
                })
            }
            Kind::Jpeg => None,
        };
        found.map_or([16, 128, 128], |(bright, (blue, red))| [bright, blue, red])
    }
}

/// As every camera has it (BT.601).
fn from_rgb(red: u8, green: u8, blue: u8) -> [u8; 3] {
    let [red, green, blue] = [red, green, blue].map(i32::from);
    let part = |of: i32, add: i32| (((of + 128) >> 8) + add) as u8;
    [
        part(66 * red + 129 * green + 25 * blue, 16),
        part(-38 * red - 74 * green + 112 * blue, 128),
        part(112 * red - 94 * green - 18 * blue, 128),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 3] = [82, 90, 240];

    fn picture<'a>(kind: Kind, stride: usize, parts: &'a [&'a [u8]]) -> Picture<'a> {
        Picture {
            kind,
            width: 4,
            height: 2,
            stride,
            parts,
        }
    }

    #[test]
    fn every_kind_has_the_same_colours() {
        assert_eq!(from_rgb(255, 0, 0), RED);
        assert_eq!(from_rgb(255, 255, 255), [235, 128, 128]);
        let [y, u, v] = RED;
        let rgb = [255, 0, 0].repeat(8);
        let bgrx = [0, 0, 255, 9].repeat(8);
        let yuyv = [y, u, y, v].repeat(4);
        let uyvy = [u, y, v, y].repeat(4);
        let bright = [y; 8];
        let nv12 = [&bright[..], &[u, v, u, v]].concat();
        let i420 = [&bright[..], &[u, u, v, v]].concat();
        for (number, stride, bytes) in [
            (15, 12, &rgb),
            (8, 16, &bgrx),
            (4, 8, &yuyv),
            (5, 8, &uyvy),
            (23, 4, &nv12),
            (2, 4, &i420),
        ] {
            let kind = KINDS.iter().find(|(at, _)| *at == number).unwrap().1;
            for (x, y) in [(0, 0), (3, 1)] {
                let parts = [&bytes[..]];
                assert_eq!(picture(kind, stride, &parts).at(x, y), RED, "{number}");
            }
        }
        let parts = [&bright[..], &[u, v, u, v]];
        assert_eq!(picture(Kind::Two([0, 1]), 4, &parts).at(3, 1), RED);
    }

    #[test]
    fn what_is_missing_is_black() {
        let short = picture(Kind::Mixed([0, 1, 3]), 1 << 40, &[&[1, 2, 3]]);
        assert_eq!(short.at(3, 1), [16, 128, 128]);
        assert_eq!(picture(Kind::Two([0, 1]), 4, &[]).at(0, 0), [16, 128, 128]);
    }
}
