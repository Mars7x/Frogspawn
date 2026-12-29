//! The picture of a world nobody has been in, which has no land yet: a portal
//! at dusk, with a bright new land on its other side.

use crate::pictures::art::{Canvas, Colour, Scene, colour, mix, paint as paint_scene, paint_laid};
use crate::pictures::place::Place;
use crate::pictures::scene::{Chance, Laid, lay_in};

/// Where the portal stands.
const HERE: [Place; 7] = [
    Place::Plains,
    Place::Forest,
    Place::Birch,
    Place::Cherry,
    Place::Taiga,
    Place::Savanna,
    Place::Meadow,
];
/// What's through it.
const THERE: [Place; 9] = [
    Place::SunflowerPlains,
    Place::Forest,
    Place::FlowerForest,
    Place::Cherry,
    Place::Savanna,
    Place::Desert,
    Place::SnowyTaiga,
    Place::Mushroom,
    Place::Jungle,
];
/// How wide and tall it is, in blocks, and its opening.
const WIDE: usize = 4;
const TALL: usize = 5;
/// A block's own dots, each way.
const DOTS: usize = 8;

const DUSK: Colour = colour(0x2a1c78);
const GLEAM: Colour = colour(0xffce8c);
const EDGE: Colour = colour(0xc882ff);

/// In rows of red, green, blue and opacity, `scale` pixels to a point. No two
/// seeds make the same one.
pub fn paint(seed: u64, width: usize, height: usize, scale: f32) -> Vec<u8> {
    let mut chance = Chance::new(seed);
    let here = chance.of(&HERE).unwrap_or(Place::Plains);
    let others = THERE.map(|there| if there == here { Place::Desert } else { there });
    let there = chance.of(&others).unwrap_or(Place::Desert);
    let land = |here, hour, seed| Scene {
        here,
        beside: None,
        beyond: None,
        water: false,
        things: Vec::new(),
        mobs: Vec::new(),
        hour,
        wet: false,
        day: 0,
        feast: None,
        hardcore: false,
        far_out: false,
        seed,
    };
    // The land is seen from close by, and the portal is closer still.
    let dusk = land(here, 13_600., seed);
    let laid = lay_in(&dusk, width, height, (height / 12).max(2));
    let mut canvas = paint_laid(&dusk, &laid, width, height, scale);
    canvas.fill([0., 0.], [width as f32, height as f32], DUSK, 0.36);

    let dot = (height as f32 / 8. / DOTS as f32).round().max(1.) as usize;
    let block = dot * DOTS;
    let (left, top) = spot(&laid, block, width, height, &mut chance);
    let size = block as f32;
    let middle = [left + size * 2., top + size * 2.5];
    canvas.glow(middle[0], middle[1], size * 5.2, GLEAM, 0.5);

    let (wide, tall) = (block * (WIDE - 2), block * (TALL - 2));
    let day = land(there, 3000. + chance.part() * 6000., seed ^ 0xda7);
    let through = paint_scene(&day, wide, tall, scale);
    let corner = [left + size, top + size];
    show(&mut canvas, &through, wide, corner);

    for row in 0..TALL {
        for along in 0..WIDE {
            if [0, TALL - 1].contains(&row) || [0, WIDE - 1].contains(&along) {
                let at = [left + (along * block) as f32, top + (row * block) as f32];
                obsidian(&mut canvas, at, dot as f32, &mut chance);
            }
        }
    }
    // The light catches the edge of the opening.
    let line = scale.max(1.);
    let ends = [corner[0] + wide as f32, corner[1] + tall as f32];
    for (step, much) in [0.55, 0.3, 0.14].into_iter().enumerate() {
        let (near, far) = (step as f32 * line, (step + 1) as f32 * line);
        let [x, y] = corner;
        let [to_x, to_y] = ends;
        for (from, to) in [
            ([x - far, y - far], [to_x + far, y - near]),
            ([x - far, to_y + near], [to_x + far, to_y + far]),
            ([x - far, y - near], [x - near, to_y + near]),
            ([to_x + near, y - near], [to_x + far, to_y + near]),
        ] {
            canvas.fill(from, to, EDGE, much);
        }
    }
    canvas.glow(middle[0], middle[1], size * 2.4, GLEAM, 0.12);
    motes(&mut canvas, [left, top], size, &mut chance);
    canvas.pixels
}

/// The portal's top left corner. Its lowest blocks are in the ground, where
/// that's flattest; clear of a name at the left, where there's room for one.
fn spot(laid: &Laid, block: usize, width: usize, height: usize, chance: &mut Chance) -> (f32, f32) {
    let roomy = width > height * 5 / 2;
    let share = if roomy { 0.66 } else { 0.42 } + chance.part() * 0.16;
    let size = block as f32;
    let wanted = width as f32 * share - size * 2.;
    let Some(near) = laid.layers.last() else {
        return (wanted, height as f32 - size * TALL as f32);
    };
    let own = near.block as f32;
    let under = |left: f32| {
        let from = (left / own).floor().max(0.) as usize;
        let to = ((left + size * WIDE as f32) / own).ceil().max(1.) as usize;
        let tops = near.tops.iter().take(to).skip(from);
        let low = tops.clone().max().copied().unwrap_or(near.tall);
        let high = tops.min().copied().unwrap_or(near.tall);
        (low, low - high)
    };
    let places = (-3..=3).map(|by| wanted + by as f32 * own * 0.5);
    let left = places.min_by_key(|left| under(*left).1).unwrap_or(wanted);
    // Never so low that it's cut off, nor over the top.
    let foot = under(left).0 as f32 * own + size;
    let foot = foot.min(height as f32 - own * 0.4);
    (left.round(), (foot - size * TALL as f32).round())
}

/// Puts a smaller picture on this one.
fn show(canvas: &mut Canvas, picture: &[u8], wide: usize, [left, top]: [f32; 2]) {
    let (left, top) = (left as i64, top as i64);
    for (at, pixel) in picture.as_chunks::<4>().0.iter().enumerate() {
        let x = usize::try_from(left + (at % wide) as i64);
        let y = usize::try_from(top + (at / wide) as i64);
        if let (Ok(x), Ok(y)) = (x, y)
            && x < canvas.wide
            && y < canvas.tall
        {
            let at = (y * canvas.wide + x) * 4;
            canvas.pixels[at..at + 4].copy_from_slice(pixel);
        }
    }
}

/// One block: near black, with flecks, lit from above.
fn obsidian(canvas: &mut Canvas, [left, top]: [f32; 2], dot: f32, chance: &mut Chance) {
    let mut dots = [[colour(0); DOTS]; DOTS];
    for one in dots.iter_mut().flatten() {
        *one = mix(colour(0x191128), colour(0x291c42), chance.part());
    }
    let last = DOTS as i32 - 1;
    for _ in 0..4 {
        let (x, y) = (chance.from(0, last), chance.from(0, last));
        for step in 0..chance.from(2, 3) {
            let (x, y) = ((x + step).min(last), (y + (step + 1) / 2).min(last));
            dots[y as usize][x as usize] = colour(0x422e68);
        }
    }
    for (y, row) in dots.iter().enumerate() {
        for (x, of) in row.iter().enumerate() {
            let of = match (x, y) {
                (_, 0) => mix(*of, colour(0x624896), 0.4),
                (0, _) => mix(*of, colour(0x503a7c), 0.25),
                (_, y) if y == DOTS - 1 => mix(*of, colour(0x080510), 0.55),
                (x, _) if x == DOTS - 1 => mix(*of, colour(0x080510), 0.45),
                _ => *of,
            };
            let from = [left + x as f32 * dot, top + y as f32 * dot];
            canvas.fill(from, [from[0] + dot, from[1] + dot], of, 1.);
        }
    }
}

/// Sparks that drift out of it.
fn motes(canvas: &mut Canvas, [left, top]: [f32; 2], size: f32, chance: &mut Chance) {
    const HUES: [u32; 3] = [0xffecbe, 0xd69cff, 0xfffae6];
    for _ in 0..30 {
        // Most are close to it.
        let off = (chance.part() + chance.part() + chance.part() - 1.5) * 2.4;
        let x = left + size * (2. + off);
        let y = top + size * (chance.part() * 5.4 - 0.8);
        let of = chance.of(&HUES).map_or(EDGE, colour);
        let wide = (size / if chance.percent(33) { 8. } else { 16. }).max(1.);
        let much = 0.45 + chance.part() * 0.45;
        canvas.fill([x, y], [x + wide, y + wide], of, much);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_seed_makes_one_portal_and_no_other() {
        let one = paint(1, 288, 162, 1.);
        assert_eq!(one, paint(1, 288, 162, 1.));
        assert_ne!(one, paint(2, 288, 162, 1.));
        assert!(one.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
        for seed in 0..60 {
            for (wide, tall) in [(270, 80), (90, 40), (12, 9), (9, 40), (1, 1)] {
                assert_eq!(paint(seed, wide, tall, 1.).len(), wide * tall * 4);
            }
        }
    }
}
