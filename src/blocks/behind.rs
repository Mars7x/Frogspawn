//! What's round an installation's block: a soft light of its own colour, or where it's
//! small, a square of that, deep behind a light one and light behind a dark one.

use image::{ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;

/// The colour of the light round a block of this `tint`, on a `light` card or a
/// dark one.
pub fn shine(tint: u32, light: bool) -> u32 {
    let [bright, strong, hue] = seen(tint);
    // A dark colour is dirt on a light card, and nothing on a dark one.
    match light {
        true => colour(0.8, (strong * 1.4).min(0.16), hue),
        false => colour(bright.max(0.5), strong, hue),
    }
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
    fn its_light_is_light() {
        let of = |tint, light| seen(shine(tint, light))[0];
        for tint in [0x100c1c, 0x4a7a2c, 0xe8b4cc, 0x7e7e7e] {
            assert!(of(tint, true) > 0.75, "{tint:06x}");
            assert!(of(tint, false) > 0.45, "{tint:06x}");
        }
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
}
