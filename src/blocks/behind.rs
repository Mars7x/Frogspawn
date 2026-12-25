//! What's behind an installation's block: a glow in the block's colour with
//! sparks and petals around it, scattered otherwise for each installation.

use image::{ImageFormat, Rgba, RgbaImage};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Cursor;

/// How large it's drawn: on a card, and where it's as wide as the page.
const CARD: (u32, u32) = (640, 360);
const WIDE: (u32, u32) = (1560, 480);
/// The side of the smallest square.
const DOT: u32 = 9;
/// How far from the middle the block reaches, of the height.
const BLOCK: f32 = 0.45;
/// Where words start on a wide one, of the height.
const WORDS: f32 = 0.6;

/// What a spark or petal is made of, in dots across and down.
const SHAPES: [&[(u32, u32)]; 6] = [
    &[(0, 0)],
    &[(0, 0)],
    &[(0, 0)],
    &[(0, 0), (1, 0), (0, 1), (1, 1)],
    &[(0, 0), (1, 0), (1, 1)],
    &[(1, 0), (0, 1), (1, 1), (2, 1), (1, 2)],
];

/// Its name among the app's assets, behind a block of this `tint` that stands
/// for the installation called `of`.
pub fn name(tint: u32, of: &str, wide: bool) -> String {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    let size = if wide { "wide" } else { "card" };
    format!("blocks/behind/{size}/{tint:06x}/{:016x}", hasher.finish())
}

/// The picture with the rest of that name.
pub fn load(rest: &str) -> Option<Vec<u8>> {
    let (size, rest) = rest.split_once('/')?;
    let (tint, seed) = rest.split_once('/')?;
    let size = if size == "wide" { WIDE } else { CARD };
    let tint = u32::from_str_radix(tint, 16).ok()?;
    let picture = draw(tint, u64::from_str_radix(seed, 16).ok()?, size);
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

/// The bright colour of a block's `tint`, for where there's no room for more.
pub fn bright(tint: u32) -> u32 {
    of_parts(hue(tint), 0.88, 0.54)
}

fn hue(tint: u32) -> f32 {
    match parts(tint) {
        // Grey on grey says nothing: those stand on blue.
        (_, ..0.22, _) => 3.6,
        // Strong on the same is hard to see: those stand on the next.
        (hue, 0.52.., _) => (hue + 0.7) % 6.,
        (hue, ..) => hue,
    }
}

fn draw(tint: u32, seed: u64, (wide, tall): (u32, u32)) -> RgbaImage {
    let hue = hue(tint);
    // Towards yellow, cyan or pink, whichever is nearest: those are lightest.
    let nearer = hue - 0.3 * ((hue - 1.) * std::f32::consts::PI).sin();
    let (middle, edge) = (of_parts(nearer, 1., 0.66), bright(tint));
    let (w, h) = (wide as f32, tall as f32);
    let mut picture = RgbaImage::from_fn(wide, tall, |x, y| {
        let across = (x as f32 - w / 2.) / (w * 0.62).max(h);
        let far = across.hypot((y as f32 - h / 2.) / h) / 0.8;
        mix(middle, edge, far.min(1.))
    });

    let other = match hue {
        ..2. => of_parts(0.95, 1., 0.68),
        2. ..3.4 => of_parts(3.7, 1., 0.62),
        3.4..4. => of_parts(1.1, 1., 0.7),
        4. ..5. => of_parts(3.1, 1., 0.7),
        _ => of_parts(hue, 1., 0.94),
    };
    let colours = [0xffffff, of_parts(hue, 1., 0.88), other];
    let mut random = Random(seed);
    let (columns, rows) = (wide / DOT, tall / DOT);
    let mut placed: Vec<(f32, f32)> = Vec::new();
    for _ in 0..columns * rows / 9 {
        let (x, y) = (random.below(columns), random.below(rows));
        let shape = SHAPES[random.below(SHAPES.len() as u32) as usize];
        let colour = colours[random.below(colours.len() as u32) as usize];
        let (at, down) = ((x * DOT) as f32, (y * DOT) as f32);
        let behind =
            (at + 13. - w / 2.).abs() < h * BLOCK && (down + 13. - h / 2.).abs() < h * BLOCK;
        let near = |(a, b): &(f32, f32)| (a - at).hypot(b - down) < DOT as f32 * 5.;
        // On a wide one there are fewer further out, and none under the words.
        let far = (at - w / 2.).abs() / w * 2.;
        let thin =
            wide == WIDE.0 && (down > h * WORDS || random.below(100) as f32 > 85. * (1. - far));
        if behind || thin || placed.iter().any(near) {
            continue;
        }
        placed.push((at, down));
        for (a, b) in shape {
            for place in 0..DOT * DOT {
                let x = (x + a) * DOT + place % DOT;
                let y = (y + b) * DOT + place / DOT;
                if let Some(pixel) = picture.get_pixel_mut_checked(x, y) {
                    *pixel = mix(colour, colour, 0.);
                }
            }
        }
    }
    picture
}

fn mix(from: u32, to: u32, part: f32) -> Rgba<u8> {
    let ([_, a, b, c], [_, x, y, z]) = (from.to_be_bytes(), to.to_be_bytes());
    let between = |from: u8, to: u8| {
        (f32::from(from) + (f32::from(to) - f32::from(from)) * part).round() as u8
    };
    Rgba([between(a, x), between(b, y), between(c, z), 255])
}

/// Numbers that are the same each time from the same start: splitmix64.
struct Random(u64);

impl Random {
    fn below(&mut self, most: u32) -> u32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut now = self.0;
        now = (now ^ (now >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        now = (now ^ (now >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((now ^ (now >> 31)) % u64::from(most)) as u32
    }
}

/// A colour's hue, from 0 to 6 with red at 0, how strong it is and how light.
pub fn parts(colour: u32) -> (f32, f32, f32) {
    let [_, rgb @ ..] = colour.to_be_bytes();
    let [red, green, blue] = rgb.map(|part| f32::from(part) / 255.);
    let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
    let light = (most + least) / 2.;
    let spread = most - least;
    let strong = spread / (1. - (2. * light - 1.).abs()).max(0.01);
    let hue = match spread {
        ..0.001 => 0.,
        _ if most == red => ((green - blue) / spread).rem_euclid(6.),
        _ if most == green => (blue - red) / spread + 2.,
        _ => (red - green) / spread + 4.,
    };
    (hue, strong, light)
}

/// The colour with that hue, that strong and that light.
pub fn of_parts(hue: f32, strong: f32, light: f32) -> u32 {
    let hue = hue.rem_euclid(6.);
    let spread = (1. - (2. * light - 1.).abs()) * strong;
    let middle = spread * (1. - (hue % 2. - 1.).abs());
    let rgb = match hue as u32 {
        0 => [spread, middle, 0.],
        1 => [middle, spread, 0.],
        2 => [0., spread, middle],
        3 => [0., middle, spread],
        4 => [middle, 0., spread],
        _ => [spread, 0., middle],
    };
    rgb.iter().fold(0, |all, part| {
        all << 8 | ((part + light - spread / 2.) * 255.).clamp(0., 255.) as u32
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_installation_has_its_own() {
        let one = name(0x5a94c4, "one", false);
        assert_eq!(one, name(0x5a94c4, "one", false));
        let two = name(0x5a94c4, "two", false);
        let load = |name: &str| load(name.strip_prefix("blocks/behind/").unwrap()).unwrap();
        assert_eq!(load(&one), load(&one));
        assert_ne!(load(&one), load(&two));
    }

    #[test]
    fn none_is_dull() {
        for tint in [0x7e7e7e, 0x000000, 0xffffff, 0x6b5232, 0x5a94c4, 0xc8372a] {
            let (_, strong, light) = parts(bright(tint));
            assert!(strong > 0.8 && (0.5..0.6).contains(&light), "{tint:06x}");
        }
    }

    #[test]
    fn sparks_keep_clear_of_the_block() {
        for seed in 0..20 {
            let glow = draw(0x5a94c4, seed, CARD);
            // Its middle has no white in it, and there's some around it.
            let white = |from: u32, to: u32| {
                (from..to).any(|x| (60..300).any(|y| glow.get_pixel(x, y).0 == [255; 4]))
            };
            assert!(!white(190, 450));
            assert!(white(0, 160) || white(480, 640));
        }
    }

    #[test]
    fn words_have_none_under_them() {
        for seed in 0..20 {
            let glow = draw(0x5a94c4, seed, WIDE);
            let white = |y| (0..WIDE.0).any(|x| glow.get_pixel(x, y).0 == [255; 4]);
            assert!(!(330..WIDE.1).any(white));
            assert!((0..280).any(white));
        }
    }
}
