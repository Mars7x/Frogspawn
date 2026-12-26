//! What's behind an installation's block: the block's own colour, deep behind a
//! light one and light behind a dark one. A large one has sparks and petals
//! around it, scattered otherwise for each installation.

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

/// The two shades a block of this `tint` stands on, which go into each other.
pub fn shades(tint: u32) -> [u32; 2] {
    let [light, strong, hue] = seen(tint);
    // A grey one has hardly any colour, and stands on a cool grey.
    let grey = strong < 0.025;
    let (hue, strong) = if grey { (4.6, 0.02) } else { (hue, strong) };
    if is_deep(tint) {
        // A dark yellow is a muddy green: those go to orange.
        let yellow = (1. - (hue - 1.8).abs() / 0.65).max(0.);
        let hue = hue - 0.85 * yellow;
        let strong = (strong * 3.).clamp(0.05, 0.21);
        let deep = 0.52 - 0.4 * (0.75 - light).max(0.);
        // Green goes on to blue, and the others back to red.
        let next = if hue > 2. { hue + 0.2 } else { hue - 0.2 };
        [colour(deep, strong, hue), colour(deep - 0.08, strong, next)]
    } else {
        let strong = (strong * 1.3).clamp(0.02, 0.15);
        [colour(0.89, strong, hue), colour(0.81, strong * 1.25, hue)]
    }
}

/// Whether a block of this `tint` is so light that it stands on a deep colour.
fn is_deep(tint: u32) -> bool {
    seen(tint)[0] > 0.63
}

fn draw(tint: u32, seed: u64, (wide, tall): (u32, u32)) -> RgbaImage {
    let [middle, edge] = shades(tint);
    let (w, h) = (wide as f32, tall as f32);
    let mut picture = RgbaImage::from_fn(wide, tall, |x, y| {
        let across = (x as f32 - w / 2.) / (w * 0.62).max(h);
        let far = across.hypot((y as f32 - h / 2.) / h) / 0.8;
        mix(middle, edge, far.min(1.))
    });

    let [_, strong, hue] = seen(middle);
    let strong = strong.max(0.06);
    let colours = match is_deep(tint) {
        true => [
            0xffffff,
            colour(0.86, strong, hue),
            colour(0.72, strong, hue + 0.4),
        ],
        false => [
            0xffffff,
            colour(0.97, strong * 0.4, hue),
            colour(0.74, strong * 1.5, hue),
        ],
    };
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

/// The colour as light as `whole`, the mean of a block's dots, and otherwise
/// like `strongest`, the mean of its most colourful ones: grass is green, for
/// all the earth under it.
pub fn tint(whole: u32, strongest: u32) -> u32 {
    let [_, strong, hue] = seen(strongest);
    colour(seen(whole)[0], strong, hue)
}

/// How light a colour looks, how strong, and its hue as an angle: Oklab, where
/// a yellow and a blue that are as light also look it.
fn seen(colour: u32) -> [f32; 3] {
    let [_, rgb @ ..] = colour.to_be_bytes();
    let [r, g, b] = rgb.map(|part| {
        let part = f32::from(part) / 255.;
        match part {
            ..0.04045 => part / 12.92,
            _ => ((part + 0.055) / 1.055).powf(2.4),
        }
    });
    let l = (0.41222 * r + 0.53633 * g + 0.05145 * b).cbrt();
    let m = (0.2119 * r + 0.6807 * g + 0.1074 * b).cbrt();
    let s = (0.0883 * r + 0.28172 * g + 0.62998 * b).cbrt();
    let a = 1.978 * l - 2.42859 * m + 0.45059 * s;
    let b = 0.0259 * l + 0.78277 * m - 0.80868 * s;
    let light = 0.21045 * l + 0.79362 * m - 0.00407 * s;
    [light, a.hypot(b), b.atan2(a)]
}

/// The colour that looks like that, or the strongest a screen has.
fn colour(light: f32, strong: f32, hue: f32) -> u32 {
    let of = |strong: f32| {
        let (b, a) = hue.sin_cos();
        let (a, b) = (a * strong, b * strong);
        let l = (light + 0.39634 * a + 0.2158 * b).powi(3);
        let m = (light - 0.10556 * a - 0.06385 * b).powi(3);
        let s = (light - 0.08948 * a - 1.29149 * b).powi(3);
        [
            4.07674 * l - 3.30771 * m + 0.23097 * s,
            -1.26844 * l + 2.60976 * m - 0.34132 * s,
            -0.0042 * l - 0.70342 * m + 1.70761 * s,
        ]
    };
    let there = |rgb: &[f32; 3]| rgb.iter().all(|part| (-0.001..1.001).contains(part));
    let less = (0..=40).map(|less| of(strong * (1. - less as f32 / 40.)));
    let rgb = less.into_iter().find(there).unwrap_or([light.powi(3); 3]);
    rgb.iter().fold(0, |all, part| {
        let part = part.clamp(0., 1.);
        let part = match part {
            ..0.0031308 => part * 12.92,
            _ => 1.055 * part.powf(1. / 2.4) - 0.055,
        };
        all << 8 | (part * 255.).round() as u32
    })
}

/// The name of the soft shadow under a block on a small picture.
pub const SHADOW: &str = "blocks/behind/shadow";

/// That shadow, the same for every block.
pub fn shadow() -> Option<Vec<u8>> {
    const SIDE: u32 = 96;
    let side = SIDE as f32;
    let picture = RgbaImage::from_fn(SIDE, SIDE, |x, y| {
        let (x, y) = (
            (x as f32 + 0.5) / side - 0.5,
            (y as f32 + 0.5) / side - 0.58,
        );
        let far = ((x.hypot(y) - 0.24) / 0.22).clamp(0., 1.);
        let dark = 1. - far * far * (3. - 2. * far);
        Rgba([8, 6, 24, (dark * 110.) as u8])
    });
    let mut bytes = Cursor::new(Vec::new());
    picture.write_to(&mut bytes, ImageFormat::Png).ok()?;
    Some(bytes.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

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
    fn a_colour_comes_back() {
        for one in [0x7e7e7e, 0x000000, 0xffffff, 0x6b5232, 0x5a94c4, 0xc8372a] {
            let [light, strong, hue] = seen(one);
            let (back, one) = (colour(light, strong, hue).to_be_bytes(), one.to_be_bytes());
            let near = (0..4).all(|at| back[at].abs_diff(one[at]) < 3);
            assert!(near, "{one:?} {back:?}");
        }
    }

    #[test]
    fn a_block_is_seen_on_its_own_colour() {
        for light in 1..20 {
            for hue in 0..24 {
                for strong in [0., 0.05, 0.1, 0.2] {
                    let tint = colour(light as f32 / 20., strong, hue as f32 / 24. * TAU);
                    for shade in shades(tint) {
                        let apart = (seen(tint)[0] - seen(shade)[0]).abs();
                        assert!(apart > 0.13, "{tint:06x} on {shade:06x}: {apart}");
                    }
                }
            }
        }
    }

    #[test]
    fn blossom_stands_on_pink() {
        let [first, _] = shades(0xe8b4cc).map(|shade| shade.to_be_bytes());
        assert!(first[1] > first[3] && first[3] > first[2], "{first:?}");
        assert!(seen(shades(0xe8b4cc)[0])[0] < 0.6);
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
