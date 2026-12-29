//! Draws a world's picture: flat blocks, lit by the time of day.

use crate::pictures::mobs::{self, Kind, Mob, Way};
use crate::pictures::place::{Block, Form, Place, Realm};
use crate::pictures::scene::{Chance, Laid, Layer, is_whole, lay};

pub use crate::pictures::scene::{Feast, Scene};

pub(super) type Colour = [f32; 3];

pub(super) const fn colour(of: u32) -> Colour {
    [
        (of >> 16 & 255) as f32,
        (of >> 8 & 255) as f32,
        (of & 255) as f32,
    ]
}

pub(super) fn mix(a: Colour, b: Colour, part: f32) -> Colour {
    [0, 1, 2].map(|at| a[at] + (b[at] - a[at]) * part)
}

const LIGHT: Colour = colour(0xfff6d8);
const SHADE: Colour = colour(0x1a1240);
const WHITE: Colour = colour(0xffffff);

fn lighter(of: Colour, part: f32) -> Colour {
    mix(of, LIGHT, part)
}

fn darker(of: Colour, part: f32) -> Colour {
    mix(of, SHADE, part)
}

/// The colours of the air at some time: the sky from its top to the horizon,
/// and what the light does to everything under it.
#[derive(Clone, Copy)]
struct Air {
    sky: [Colour; 3],
    tint: Colour,
    /// How much of the tint there is.
    much: f32,
    /// How dark it is, for stars and lamps: 0 by day, 1 at night.
    dark: f32,
}

const fn air(sky: [u32; 3], tint: u32, much: f32, dark: f32) -> Air {
    Air {
        sky: [colour(sky[0]), colour(sky[1]), colour(sky[2])],
        tint: colour(tint),
        much,
        dark,
    }
}

const DAWN: Air = air([0x6a86dc, 0xf7a8b8, 0xffe0a8], 0xff9a90, 0.1, 0.45);
const DAY: Air = air([0x3f9cec, 0x8fd2f7, 0xe2f6f1], 0xffffff, 0., 0.);
const DUSK: Air = air([0x3d3f97, 0xe0688a, 0xffb765], 0x7a2a70, 0.24, 0.8);
const NIGHT: Air = air([0x0b1138, 0x24327c, 0x5d70c4], 0x10195e, 0.5, 1.);

fn air_of(scene: &Scene) -> Air {
    use Place::*;
    let fixed = |sky: [u32; 3]| air(sky, sky[0], 0.08, 1.);
    match scene.here {
        Warped => fixed([0x071630, 0x0f4f66, 0x2fb39f]),
        SoulValley => fixed([0x06141f, 0x123f52, 0x3aa3b0]),
        Basalt => fixed([0x1a1016, 0x5c3a44, 0xd98055]),
        Wastes | Crimson => fixed([0x2c0810, 0x7a1a20, 0xe0592c]),
        DragonIsle | EndHighlands | EndBarrens | Void => fixed([0x0b0618, 0x2c1656, 0x7d4bb6]),
        LushCaves => fixed([0x08201f, 0x15483f, 0x3a8a62]),
        SulfurCaves => fixed([0x1c1a0e, 0x4a4420, 0x9a8f3a]),
        IceCaves => fixed([0x0a1a33, 0x1f4a78, 0x6fb4dc]),
        Dripstone => fixed([0x1a100e, 0x40281f, 0x7a4f3a]),
        DeepDark => fixed([0x040e16, 0x0a3444, 0x176c7e]),
        Caves => fixed([0x0c0a20, 0x1d1a44, 0x40357c]),
        _ => {
            const DAYS: [(f32, Air); 9] = [
                (0., DAWN),
                (400., DAWN),
                (1800., DAY),
                (10800., DAY),
                (12000., DUSK),
                (13000., DUSK),
                (14600., NIGHT),
                (22400., NIGHT),
                (24000., DAWN),
            ];
            let hour = scene.hour.rem_euclid(24000.);
            let after = DAYS.iter().position(|(at, _)| *at > hour).unwrap_or(8);
            let ((from, a), (to, b)) = (DAYS[after - 1], DAYS[after]);
            let part = (hour - from) / (to - from);
            Air {
                sky: [0, 1, 2].map(|at| mix(a.sky[at], b.sky[at], part)),
                tint: mix(a.tint, b.tint, part),
                much: a.much + (b.much - a.much) * part,
                dark: a.dark + (b.dark - a.dark) * part,
            }
        }
    }
}

pub(super) struct Canvas {
    pub wide: usize,
    pub tall: usize,
    pub pixels: Vec<u8>,
}

impl Canvas {
    fn dab(&mut self, x: usize, y: usize, of: Colour, part: f32) {
        let at = (y * self.wide + x) * 4;
        for (byte, of) in self.pixels[at..at + 3].iter_mut().zip(of) {
            *byte = (f32::from(*byte) + (of - f32::from(*byte)) * part).round() as u8;
        }
    }

    /// Fills from one corner to the other, whatever of it there is.
    pub fn fill(&mut self, from: [f32; 2], to: [f32; 2], of: Colour, part: f32) {
        let clip = |at: f32, most: usize| (at.round().max(0.) as usize).min(most);
        let (left, right) = (clip(from[0], self.wide), clip(to[0], self.wide));
        let (top, bottom) = (clip(from[1], self.tall), clip(to[1], self.tall));
        if left >= right {
            return;
        }
        let whole = of.map(|of| of.round() as u8);
        for y in top..bottom {
            if part >= 1. {
                let row = &mut self.pixels[(y * self.wide + left) * 4..(y * self.wide + right) * 4];
                for pixel in row.as_chunks_mut::<4>().0 {
                    pixel[..3].copy_from_slice(&whole);
                }
            } else {
                for x in left..right {
                    self.dab(x, y, of, part);
                }
            }
        }
    }

    /// Light round a place, added to what's there.
    pub fn glow(&mut self, x: f32, y: f32, reach: f32, of: Colour, much: f32) {
        let clip = |at: f32, most: usize| (at.max(0.) as usize).min(most);
        for row in clip(y - reach, self.tall)..clip(y + reach, self.tall) {
            for along in clip(x - reach, self.wide)..clip(x + reach, self.wide) {
                let far = ((along as f32 - x).hypot(row as f32 - y) / reach).min(1.);
                let part = (1. - far) * much;
                let at = (row * self.wide + along) * 4;
                for (byte, of) in self.pixels[at..at + 3].iter_mut().zip(of) {
                    *byte = (f32::from(*byte) + of * part).min(255.) as u8;
                }
            }
        }
    }
}

/// The picture, in rows of red, green, blue and opacity, `scale` pixels to a
/// point.
pub fn paint(scene: &Scene, width: usize, height: usize, scale: f32) -> Vec<u8> {
    let laid = lay(scene, width, height, scale);
    paint_laid(scene, &laid, width, height, scale).pixels
}

pub(super) fn paint_laid(
    scene: &Scene,
    laid: &Laid,
    width: usize,
    height: usize,
    scale: f32,
) -> Canvas {
    let air = air_of(scene);
    let mut canvas = Canvas {
        wide: width,
        tall: height,
        pixels: vec![255; width * height * 4],
    };
    // Its own chances, so the sky changes nothing on the ground.
    let mut chance = Chance::new(scene.seed ^ 0x51);
    let sun = sky(&mut canvas, scene, &air, scale, &mut chance);
    let last = laid.layers.len().saturating_sub(1);
    for (at, layer) in laid.layers.iter().enumerate() {
        if at == last {
            far_water(&mut canvas, laid, &air, sun, scale, &mut chance);
        }
        draw(&mut canvas, layer, scene, &air);
        lights(&mut canvas, layer, &air);
        smoke(&mut canvas, layer);
        beams(&mut canvas, layer);
        if at + 2 == laid.layers.len() {
            stranger(&mut canvas, layer, scene, &air);
            pink_sheep(&mut canvas, layer, scene, &air, scale);
        }
    }
    if let Some(near) = laid.layers.last() {
        trimmings(&mut canvas, near, scene, &air);
        frog(&mut canvas, near, scene, &air, scale);
        cake(&mut canvas, near, &laid.taken, scene, &air, scale);
        let mut chance = Chance::new(scene.seed ^ 0x77);
        animals(
            &mut canvas,
            near,
            &laid.taken,
            scene,
            &air,
            scale,
            &mut chance,
        );
    }
    weather(&mut canvas, scene, scale, &mut chance);
    canvas
}

/// Where the sun or the moon is, where there's one.
fn sky(
    canvas: &mut Canvas,
    scene: &Scene,
    air: &Air,
    scale: f32,
    chance: &mut Chance,
) -> Option<f32> {
    let (wide, tall) = (canvas.wide as f32, canvas.tall as f32);
    let grey = |of: Colour| match scene.wet && !scene.here.is_dry() {
        true => mix(of, colour(0x6b7894), 0.45),
        false => of,
    };
    for y in 0..canvas.tall {
        let down = (y as f32 / (tall * 0.78)).min(1.) * 2.;
        let of = match down < 1. {
            true => mix(air.sky[0], air.sky[1], down),
            false => mix(air.sky[1], air.sky[2], down - 1.),
        };
        let open = scene.here.realm() == Realm::Open;
        let of = if open { grey(of) } else { of };
        canvas.fill([0., y as f32], [wide, y as f32 + 1.], of, 1.);
    }
    let realm = scene.here.realm();
    if realm == Realm::End || (realm == Realm::Open && air.dark > 0.5) {
        let part = if realm == Realm::End {
            1.
        } else {
            air.dark * 2. - 1.
        };
        for _ in 0..(wide / scale / 9.) as usize {
            let (x, y) = (chance.part() * wide, chance.part() * tall * 0.6);
            let of = if chance.percent(20) {
                colour(0xffe9b0)
            } else {
                WHITE
            };
            let size = scale * (1. + chance.part());
            let much = (0.3 + chance.part() * 0.7) * part;
            canvas.fill([x, y], [x + size, y + size], of, much);
        }
    }
    if realm != Realm::Open {
        return None;
    }
    // Up on the left, down on the right: the sun, and then the moon.
    let hour = scene.hour.rem_euclid(24000.);
    let night = (12800. ..23200.).contains(&hour);
    let way = match night {
        true => (hour - 12800.) / 10400.,
        false => ((hour + 800.) % 24000.) / 13600.,
    };
    let x = wide * (0.08 + 0.84 * way);
    let y = tall * (0.5 - 0.34 * (way * std::f32::consts::PI).sin());
    let half = tall * 0.075;
    let of = if night && scene.hardcore {
        colour(0xe0453a)
    } else if night {
        colour(0xeef2ff)
    } else {
        mix(colour(0xfff8d8), colour(0xfff0c0), air.dark)
    };
    let seen = if scene.wet && !scene.here.is_dry() {
        0.35
    } else {
        1.
    };
    canvas.glow(x, y, half * 5., of, (0.16 + air.dark * 0.12) * seen);
    if !night || scene.wet {
        canvas.fill([x - half, y - half], [x + half, y + half], of, seen);
    } else {
        moon(canvas, scene, [x, y], half, of);
        if scene.seed.is_multiple_of(9) {
            falling_star(canvas, scale, chance);
        }
    }
    clouds(canvas, scene, air, scale, chance);
    if matches!(scene.day, 100 | 1000) {
        fireworks(canvas, scene, scale);
    }
    Some(x)
}

/// The moon, which goes through the game's eight phases. What's dark of it is
/// only just there.
fn moon(canvas: &mut Canvas, scene: &Scene, [x, y]: [f32; 2], half: f32, of: Colour) {
    let phase = scene.day % 8;
    let lit = [1., 0.75, 0.5, 0.25, 0., 0.25, 0.5, 0.75][phase as usize];
    let dark = half * 2. * (1. - lit);
    let (from, to) = match phase < 4 {
        true => (x + half - dark, x + half),
        false => (x - half, x - half + dark),
    };
    let dark = if scene.hardcore { 0x4a1836 } else { 0x2a356e };
    let (left, right) = if phase < 4 {
        (x - half, from)
    } else {
        (to, x + half)
    };
    canvas.fill([left, y - half], [right, y + half], of, 1.);
    canvas.fill([from, y - half], [to, y + half], colour(dark), 0.42);
}

/// For a world's hundredth day, and more of them for its thousandth.
fn fireworks(canvas: &mut Canvas, scene: &Scene, scale: f32) {
    const HUES: [u32; 6] = [0xff5a4f, 0xffc93a, 0x6fe06a, 0x5ab8ff, 0xd77aff, 0xff8fc4];
    let mut chance = Chance::new(scene.seed ^ 0x100);
    let (wide, tall) = (canvas.wide as f32, canvas.tall as f32);
    let large = wide / scale > 500.;
    let more = if scene.day == 1000 { 2 } else { 0 };
    let many = more + if large { 6 } else { 3 };
    let first = chance.from(0, 5);
    let dot = (tall / 100.).round().max(1.);
    for at in 0..many {
        let x = wide * (at as f32 + 0.25 + chance.part() * 0.5) / many as f32;
        let y = tall * (0.12 + chance.part() * 0.24);
        let reach = tall * (0.08 + chance.part() * 0.07);
        let hue = |more: i32| colour(HUES[((first + at + more) % 6) as usize]);
        // The way it came up.
        for step in 0..14 {
            let down = y + reach * 0.5 + step as f32 * dot * 3.;
            let part = 0.5 - step as f32 * 0.035;
            canvas.fill([x, down], [x + dot, down + dot * 2.], WHITE, part);
        }
        canvas.glow(x, y, reach * 2.2, hue(0), 0.3);
        for (ring, points, of) in [(0.35, 8, WHITE), (0.7, 14, hue(3)), (1., 18, hue(0))] {
            for point in 0..points {
                let turn = (point as f32 + ring) / points as f32 * std::f32::consts::TAU;
                let far = reach * ring * (0.92 + chance.part() * 0.16);
                let (left, top) = (x + turn.cos() * far, y + turn.sin() * far);
                let size = dot * if ring == 1. { 2. } else { 1.5 };
                canvas.fill([left, top], [left + size, top + size], of, 0.95);
                // Each falls a little.
                let end = top + size * 2.;
                canvas.fill([left, top + size], [left + dot, end], of, 0.35);
            }
        }
    }
}

fn falling_star(canvas: &mut Canvas, scale: f32, chance: &mut Chance) {
    let x = canvas.wide as f32 * (0.3 + chance.part() * 0.6);
    let y = canvas.tall as f32 * (0.05 + chance.part() * 0.1);
    for step in 0..16 {
        let along = step as f32 * 1.6 * scale;
        let (x, y) = (x + along, y - along * 0.45);
        let size = 2. * scale;
        canvas.fill(
            [x, y + size * 4.],
            [x + size, y + size * 5.],
            WHITE,
            0.95 - step as f32 * 0.058,
        );
    }
}

/// The light of beacons, all the way up.
fn beams(canvas: &mut Canvas, layer: &Layer) {
    let size = layer.block as f32;
    let much = 1. - layer.haze;
    for (x, y, of) in &layer.beams {
        let (middle, foot) = ((*x as f32 + 0.5) * size, *y as f32 * size);
        let of = colour(*of);
        for (half, of, part) in [
            (1.3, of, 0.1),
            (0.5, of, 0.45),
            (0.24, mix(of, WHITE, 0.45), 0.95),
        ] {
            let half = half * size;
            canvas.fill([middle - half, 0.], [middle + half, foot], of, part * much);
        }
    }
}

/// Where the bank meets the water, for the frog, and which way the water is.
fn bank(layer: &Layer) -> Option<(i32, i32)> {
    let sea = layer.sea?;
    let covered = |x: i32| layer.tops.get(x as usize).is_some_and(|top| *top >= sea);
    let from_middle = |x: &i32| (x - layer.wide / 2).abs();
    (1..layer.wide - 1)
        .filter(|x| !covered(*x))
        .filter_map(|x| {
            [-1, 1]
                .into_iter()
                .find(|way| covered(x + way))
                .map(|way| (x, way))
        })
        .min_by_key(|(x, _)| from_middle(x))
}

/// A frog on the bank, and its spawn on the water beside it.
fn frog(canvas: &mut Canvas, layer: &Layer, scene: &Scene, air: &Air, scale: f32) {
    let place = bank(layer).filter(|_| scene.has_frog());
    let (Some((x, way)), Some(sea), Some(kind)) = (place, layer.sea, Kind::of("frog")) else {
        return;
    };
    let size = layer.block as f32;
    for along in 1..=3 {
        let left = (x + way * along) as f32 * size;
        let top = sea as f32 * size;
        let jelly = aired(colour(0xd3e6cf), layer, scene, air);
        canvas.fill(
            [left, top - size * 0.12],
            [left + size, top + size * 0.16],
            jelly,
            0.75,
        );
        for egg in 0..2 {
            let left = left + (egg as f32 * 0.5 + 0.12) * size;
            let egg = aired(colour(0x2f2a26), layer, scene, air);
            let dot = (size * 0.24).round().max(2.);
            canvas.fill(
                [left, top - dot * 0.5],
                [left + dot, top + dot * 0.5],
                egg,
                1.,
            );
        }
    }
    let mut mob = Mob::new(kind);
    mob.coat = if scene.here == Place::Mangrove { 2 } else { 0 };
    let unit = (size / 16. * 2.6).max(scale * 2.).round().max(1.);
    let foot = layer.tops[x as usize] as f32 * size;
    // On the bank, all of it.
    let x = (x as f32 + 0.5) * size - way as f32 * (mob.half() * unit - size * 0.5);
    let lit = |of: Colour, _| aired(of, layer, scene, air);
    mob.draw(&mut figure(canvas, (x, foot), (unit, way as f32), lit));
}

/// The game's birthday cake.
fn cake(canvas: &mut Canvas, layer: &Layer, taken: &[bool], scene: &Scene, air: &Air, scale: f32) {
    if scene.feast != Some(Feast::Birthday) {
        return;
    }
    let size = layer.block as f32;
    let unit = (size / 16. * 2.6).max(scale * 2.).round().max(1.);
    let ground = Ground {
        layer,
        taken,
        full: Vec::new(),
    };
    let mut chance = Chance::new(scene.seed ^ 0x517);
    let mut any = (0..80).map(|_| {
        let part = 0.35 + chance.part() * 0.4;
        (part * layer.wide as f32).round()
    });
    let Some(x) = any.find(|x| ground.fits(Way::Ground, *x, 8. * unit / size)) else {
        return;
    };
    let at = (x * size, ground.top(x) as f32 * size);
    let lit = |of: Colour, shines: bool| match shines {
        true => of,
        false => aired(of, layer, scene, air),
    };
    if air.dark > 0.3 {
        let glow = colour(0xffc46a);
        canvas.glow(at.0, at.1 - 12. * unit, size * 3., glow, 0.3 * air.dark);
    }
    let mut pen = figure(canvas, at, (unit, 1.), lit);
    pen([-7., 0., 14., 4.], 0xa85f2c, false);
    pen([-7., 0., 14., 1.], 0x8a4a22, false);
    pen([-7., 4., 14., 4.], 0xf6efe4, false);
    pen([-7., 7., 14., 1.], 0xffffff, false);
    // Icing run down its side, and berries.
    for x in [-6., -2., 1., 5.] {
        pen([x, 3., 1., 1.], 0xf6efe4, false);
    }
    for (x, y) in [(-5., 7.), (-2., 6.), (2., 7.), (5., 6.)] {
        pen([x, y, 1., 1.], 0xd8342e, false);
    }
    pen([-1., 8., 2., 5.], 0x7fd06a, false);
    pen([-1., 13., 2., 2.], 0xffa62e, true);
    pen([-0.5, 13., 1., 1.], 0xfff0b0, true);
}

/// Somewhere clear on the land behind, from some way along it.
fn clear_spot(layer: &Layer, start: i32, half: i32) -> Option<i32> {
    let clear = |x: &i32| {
        let top = layer.tops[*x as usize];
        (x - half..=x + half).all(|x| (1..5).all(|up| layer.at(x, top - up) == Block::Air))
    };
    let start = start.clamp(2, (layer.wide - 2).max(2));
    (start..layer.wide - 2).chain(2..start).find(clear)
}

fn pink_sheep(canvas: &mut Canvas, layer: &Layer, scene: &Scene, air: &Air, scale: f32) {
    if !scene.has_pink_sheep() || air.dark > 0.6 {
        return;
    }
    let start = layer.wide * (30 + (scene.seed / 611 % 40) as i32) / 100;
    let (Some(x), Some(kind)) = (clear_spot(layer, start, 1), Kind::of("sheep")) else {
        return;
    };
    let size = layer.block as f32;
    let foot = layer.tops[x as usize] as f32 * size;
    let lit = |of: Colour, _| aired(of, layer, scene, air);
    let unit = (size / 9.).max(scale * 0.7);
    let mut mob = Mob::new(kind);
    mob.coat = 6;
    let at = ((x as f32 + 0.5) * size, foot);
    mob.draw(&mut figure(canvas, at, (unit, 1.), lit));
}

/// Lights on a string, rails and what's on them.
fn trimmings(canvas: &mut Canvas, layer: &Layer, scene: &Scene, air: &Air) {
    let size = layer.block as f32;
    for (x, y, wide) in &layer.rails {
        let (left, top) = (*x as f32 * size, (*y + 1) as f32 * size);
        let right = left + *wide as f32 * size;
        canvas.fill(
            [left, top - size * 0.22],
            [right, top - size * 0.08],
            aired(colour(0xa8a8b0), layer, scene, air),
            1.,
        );
        for at in 0..wide * 2 {
            let left = left + at as f32 * size / 2.;
            canvas.fill(
                [left, top - size * 0.1],
                [left + size * 0.25, top],
                aired(colour(0x7a5634), layer, scene, air),
                1.,
            );
        }
    }
    for (x, y) in &layer.carts {
        let (left, foot) = (*x as f32 * size, (*y + 1) as f32 * size - size * 0.2);
        let mut fill = |[a, b, wide, tall]: [f32; 4], of: u32| {
            let from = [left + a * size, foot - (b + tall) * size];
            let to = [from[0] + wide * size, from[1] + tall * size];
            canvas.fill(from, to, aired(colour(of), layer, scene, air), 1.);
        };
        fill([0.25, 0.7, 1., 0.6], 0xb87a32);
        fill([0.7, 0.85, 0.14, 0.2], 0xf0e6c0);
        fill([0., 0.2, 1.5, 0.65], 0x7d808c);
        fill([0., 0.75, 1.5, 0.12], 0xa4a7b2);
        fill([0.2, 0., 0.28, 0.25], 0x3f414a);
        fill([1.02, 0., 0.28, 0.25], 0x3f414a);
    }
    const BULBS: [u32; 4] = [0xff4f4a, 0xffd23f, 0x5fe06a, 0x5ab4ff];
    for (at, (x, y)) in layer.strings.iter().enumerate() {
        let (left, top) = ((*x as f32 + 0.36) * size, (*y as f32 + 0.95) * size);
        let of = colour(BULBS[at % 4]);
        canvas.glow(left, top, size * 1.2, of, 0.1 + air.dark * 0.22);
        canvas.fill([left, top], [left + size * 0.34, top + size * 0.38], of, 1.);
    }
}

/// Draws one thing made in sixteenths of a block, its feet at a place.
fn figure<'a>(
    canvas: &'a mut Canvas,
    (x, foot): (f32, f32),
    (unit, way): (f32, f32),
    colours: impl Fn(Colour, bool) -> Colour + 'a,
) -> impl FnMut([f32; 4], u32, bool) + 'a {
    // Whole pixels, so that what's as wide is drawn as wide.
    let (x, foot) = (x.round(), foot.round());
    move |[a, b, wide, tall], of, lit| {
        let left = if way > 0. { a } else { -a - wide };
        let from = [
            (x + left * unit).round(),
            (foot - (b + tall) * unit).round(),
        ];
        // Nothing gets too thin to see.
        let to = [
            (x + (left + wide) * unit).round().max(from[0] + 1.),
            (foot - b * unit).round().max(from[1] + 1.),
        ];
        canvas.fill(from, to, colours(colour(of), lit), 1.);
    }
}

/// Where there's room on the near land, and who's there already.
struct Ground<'a> {
    layer: &'a Layer,
    taken: &'a [bool],
    full: Vec<(f32, f32)>,
}

impl Ground<'_> {
    fn sea(&self) -> i32 {
        self.layer.sea.unwrap_or(self.layer.tall)
    }

    fn top(&self, x: f32) -> i32 {
        let last = self.layer.wide - 1;
        self.layer.tops[(x as i32).clamp(0, last) as usize]
    }

    /// Whether something reaching so far to either side can be there.
    fn fits(&self, way: Way, x: f32, reach: f32) -> bool {
        let span = (x - reach) as i32..=(x + reach) as i32;
        if span.clone().any(|x| x < 1 || x >= self.layer.wide - 1) {
            return false;
        }
        let tops = || span.clone().map(|x| self.layer.tops[x as usize]);
        let at_home = match way {
            Way::Air => true,
            Way::Water => tops().all(|top| top >= self.sea() + 2),
            Way::Ground => {
                let level = tops().max() == tops().min();
                let clear = span.clone().all(|x| !self.taken[x as usize]);
                level && clear && tops().all(|top| top <= self.sea())
            }
        };
        let mut others = self.full.iter();
        at_home && others.all(|(other, room)| (other - x).abs() > room + reach)
    }
}

/// The few mobs there are, on their own ground, in the air or the water.
#[allow(clippy::too_many_arguments)]
fn animals(
    canvas: &mut Canvas,
    layer: &Layer,
    taken: &[bool],
    scene: &Scene,
    air: &Air,
    scale: f32,
    chance: &mut Chance,
) {
    let size = layer.block as f32;
    // Those in small pictures, or beside something large, are still seen.
    let unit = (size / 16. * 1.6).max(scale).round().max(1.);
    let blocks = unit / size;
    let large = canvas.wide as f32 / scale > 500.;
    let mut ground = Ground {
        layer,
        taken,
        full: Vec::new(),
    };
    let lit = |of: Colour, shines: bool| match shines {
        true => of,
        false => aired(of, layer, scene, air),
    };
    let under = |of: Colour, shines: bool| lit(mix(of, colour(0x2f83cc), 0.3), shines);
    let wide = layer.wide as f32;
    let most = if large { 6 } else { 3 };
    for mob in scene.mobs.iter().take(most) {
        let (way, reach) = (mob.kind.way(), mob.half() * blocks);
        let reach = if mob.tall() <= 16. { reach * 2. } else { reach };
        let sky = mob.kind.is_huge();
        let place = if sky {
            Some(wide * 0.5)
        } else {
            // Where the eye goes, before it goes to the edges.
            let any = (0..60).map(|_| {
                let part = 0.5 + (chance.part() - 0.5) * (0.5 + chance.part() * 0.45);
                (part * wide).round()
            });
            let mut any = any;
            any.find(|x| ground.fits(way, *x, reach))
        };
        let Some(x) = place else {
            continue;
        };
        let (top, sea) = (ground.top(x), ground.sea());
        let foot = match way {
            _ if mob.kind.is("ender_dragon") => layer.tall as f32 * 0.52,
            _ if sky => layer.tall as f32 * 0.45,
            Way::Ground => top as f32,
            Way::Water => sea as f32 + 1.6 + chance.part() * (top - sea - 2) as f32,
            Way::Air => top as f32 - 1.8 - chance.part() * 2.,
        };
        // Those as large as houses are smaller in a small picture, so that
        // all of them is in it.
        let unit = match sky {
            true => {
                let most = (canvas.wide as f32 * 0.7 / (mob.half() * 2.))
                    .min(canvas.tall as f32 * 0.42 / mob.tall());
                if most >= 1. {
                    most.floor().min(unit * 2.)
                } else {
                    most
                }
            }
            // Nor is anything too small to make out.
            false if mob.tall() <= 16. => unit * 2.,
            false => unit,
        };
        if !sky {
            ground.full.push((x, reach));
        }
        let at = (x * size, foot * size);
        let facing = facing(mob, chance);
        if way == Way::Water {
            mob.draw(&mut figure(canvas, at, (unit, facing), under));
        } else {
            mob.draw(&mut figure(canvas, at, (unit, facing), lit));
        }
    }
}

/// Which way a mob is turned. What it holds stays in the same hand.
fn facing(mob: &Mob, chance: &mut Chance) -> f32 {
    let side = chance.side() as f32;
    if mob.half() * 2. < mob.tall() {
        1.
    } else {
        side
    }
}

/// Now and then, at night, somebody stands far off.
fn stranger(canvas: &mut Canvas, layer: &Layer, scene: &Scene, air: &Air) {
    let night = scene.here.realm() == Realm::Open && air.dark > 0.95;
    if !night || scene.seed % 40 != 13 {
        return;
    }
    let size = layer.block as f32;
    let start = (scene.seed / 40 % 1000) as i32 * layer.wide / 1400 + layer.wide / 7;
    let Some(x) = clear_spot(layer, start, 1) else {
        return;
    };
    let foot = layer.tops[x as usize] as f32 * size;
    let lit = |of: Colour, shines: bool| {
        if shines {
            of
        } else {
            aired(of, layer, scene, air)
        }
    };
    mobs::stranger(&mut figure(
        canvas,
        ((x as f32 + 0.5) * size, foot),
        (size / 10., 1.),
        lit,
    ));
}

fn clouds(canvas: &mut Canvas, scene: &Scene, air: &Air, scale: f32, chance: &mut Chance) {
    let (wide, tall) = (canvas.wide as f32, canvas.tall as f32);
    let size = (tall / 38.).round().max(2.);
    let wet = scene.wet && !scene.here.is_dry();
    let of = match wet {
        true => mix(air.sky[1], colour(0x4a5674), 0.55),
        false => mix(WHITE, air.sky[1], 0.1 + air.dark * 0.45),
    };
    let much = if wet { 0.9 } else { 0.88 - air.dark * 0.35 };
    let many = (wide / scale / if wet { 120. } else { 230. }).max(2.) as usize;
    for at in 0..many {
        let x = ((at as f32 + chance.part() * 0.8) * wide / many as f32 / size).round() * size;
        let y = (tall * (0.03 + chance.part() * 0.2) / size).round() * size;
        let long = chance.from(4, if wet { 14 } else { 9 });
        // Rows of one cloud, each some way along.
        let top = (chance.from(1, 2), long - chance.from(1, 2));
        let bottom = (-chance.from(0, 2), long - chance.from(1, 3));
        for (row, (from, to)) in [top, (0, long), bottom].into_iter().enumerate() {
            let row = y + row as f32 * size;
            let edge = |at: i32| x + at as f32 * size;
            canvas.fill([edge(from), row], [edge(to), row + size], of, much);
        }
    }
}

/// Water, or lava, reaching back behind the near land, with the far land in it.
fn far_water(
    canvas: &mut Canvas,
    laid: &Laid,
    air: &Air,
    sun: Option<f32>,
    scale: f32,
    chance: &mut Chance,
) {
    let Some(shore) = laid.shore.filter(|shore| *shore < canvas.tall) else {
        return;
    };
    let above = canvas.pixels.clone();
    let (wide, tall) = (canvas.wide, canvas.tall);
    let (near, deep) = match laid.lava {
        true => (colour(0xffb03a), colour(0xe0521c)),
        false => (
            mix(air.sky[2], colour(0x4fb4ea), 0.55 - air.dark * 0.25),
            mix(air.sky[0], colour(0x1f6fc0), 0.5),
        ),
    };
    let mirrored = if laid.lava { 0.12 } else { 0.42 };
    let step = (2. * scale).round().max(1.) as usize;
    for y in shore..tall {
        let down = y - shore;
        let of = mix(near, deep, down as f32 / (tall - shore) as f32);
        let from = shore as f32 - (down / step * step) as f32 * 1.5 - 1.;
        let shift = ((down / step) as f32 * 1.9).sin() * 2. * scale;
        for x in 0..wide {
            let mut dab = of;
            if from >= 0. {
                let along = (x as f32 + shift).clamp(0., wide as f32 - 1.) as usize;
                let at = (from as usize * wide + along) * 4;
                let seen = [0, 1, 2].map(|part| f32::from(above[at + part]));
                dab = mix(of, seen, mirrored);
            }
            canvas.dab(x, y, dab, 1.);
        }
    }
    let point = 4. * scale;
    for _ in 0..(wide as f32 / scale / 18.) as usize {
        let x = match sun {
            Some(sun) if chance.percent(40) => sun + (chance.part() - 0.5) * 70. * scale,
            _ => chance.part() * wide as f32,
        };
        let y = shore as f32 + 2. + chance.part() * (tall - shore) as f32;
        let (x, y) = ((x / point).round() * point, (y / point).round() * point);
        let long = chance.from(2, 8) as f32 * point;
        let much = 0.2 + chance.part() * 0.28;
        canvas.fill([x, y], [x + long, y + scale * 1.5], WHITE, much);
    }
}

/// How the air changes a colour: nearer the sky's the further off it is, and
/// lit as the time of day has it.
fn aired(of: Colour, layer: &Layer, scene: &Scene, air: &Air) -> Colour {
    let of = mix(of, mix(air.sky[1], air.sky[2], 0.45), layer.haze);
    let of = mix(of, air.tint, air.much);
    match scene.wet && !scene.here.is_dry() && scene.here.realm() == Realm::Open {
        true => mix(of, colour(0x4a5a86), 0.16),
        false => of,
    }
}

fn draw(canvas: &mut Canvas, layer: &Layer, scene: &Scene, air: &Air) {
    let size = layer.block as f32;
    let far = layer.haze > 0.;
    for y in 0..layer.tall {
        for x in 0..layer.wide {
            let block = layer.at(x, y);
            if block == Block::Air {
                continue;
            }
            let form = block.form();
            let drowned = layer.sea.filter(|sea| y >= *sea && !form.is_ground());
            let wet = |of: Colour| match drowned {
                Some(sea) if form != Form::Water => {
                    let deep = ((y - sea) as f32 * 0.04 + 0.34).min(0.62);
                    mix(of, colour(0x2f83cc), deep)
                }
                _ => of,
            };
            let own = colour(block.colour());
            let mut fill = |[left, top, wide, tall]: [f32; 4], of: Colour| {
                let from = [(x as f32 + left) * size, (y as f32 + top) * size];
                let to = [from[0] + wide * size, from[1] + tall * size];
                canvas.fill(from, to, aired(wet(of), layer, scene, air), 1.);
            };
            let above = layer.at(x, y - 1);
            if form.is_small() {
                if let Some(sea) = drowned {
                    fill([0., 0., 1., 1.], deeper(y - sea));
                }
                small(block, (x, y), &mut fill);
                continue;
            }
            // Every block a little unlike the next.
            let own_way = ((x * 37 + y * 61).rem_euclid(7) - 3) as f32 / 3. * 0.07;
            let mut of = match own_way > 0. {
                true => lighter(own, own_way),
                false => darker(own, -own_way),
            };
            if form == Form::Water {
                let sea = layer.sea.unwrap_or(y);
                fill([0., 0., 1., 1.], deeper(y - sea));
                if y == sea {
                    fill([0., 0., 1., 0.16], colour(0xe6f8ff));
                }
                continue;
            }
            if form.is_ground() {
                of = darker(of, (layer.depth(x, y) as f32 * 0.055).min(0.5));
            }
            fill([0., 0., 1., 1.], of);
            let open = !is_whole(above);
            if form == Form::Grass && !far {
                let under = scene_under(layer, x, y);
                fill([0., 0.55, 1., 0.45], under);
            } else if open && form != Form::Glow && form != Form::Window {
                fill([0., 0., 1., 0.2], lighter(own, 0.3));
            }
            if form == Form::Wall && matches!(above.form(), Form::Roof | Form::Leaf) && !open {
                fill([0., 0., 1., 0.3], darker(of, 0.2));
            }
            let beside = layer.at(x + 1, y);
            if matches!(form, Form::Leaf | Form::Roof | Form::Trunk) && !is_whole(beside) {
                fill([0.72, 0., 0.28, 1.], darker(of, 0.16));
            }
            if form == Form::Window {
                fill([0.42, 0., 0.14, 1.], colour(0x5b3a22));
            }
        }
    }
}

fn deeper(down: i32) -> Colour {
    let of = colour(Block::Water.colour());
    mix(of, colour(0x1d5fae), (down as f32 * 0.12).min(0.6))
}

/// What shows under a block's grass: what it stands on.
fn scene_under(layer: &Layer, x: i32, y: i32) -> Colour {
    let under = layer.at(x, y + 1);
    let of = match under.form() {
        Form::Ground if under != Block::Air => under,
        _ => Block::Dirt,
    };
    colour(of.colour())
}

fn small(block: Block, (x, y): (i32, i32), fill: &mut impl FnMut([f32; 4], Colour)) {
    const SIXTH: f32 = 1. / 6.;
    let own = colour(block.colour());
    let leaf = colour(0x4f9a3f);
    let wood = colour(0x5a3d28);
    let lean = (x * 7 + y * 3).rem_euclid(3) as f32 * SIXTH;
    match block.form() {
        Form::Tuft => {
            fill([SIXTH, 0.5, SIXTH, 0.5], darker(own, 0.2));
            fill([0.5, SIXTH + lean, SIXTH, 5. * SIXTH - lean], own);
            fill([0.75, 0.45, SIXTH, 0.55], darker(own, 0.12));
        }
        Form::Flower => {
            fill([0.42, 0.5, SIXTH, 0.5], leaf);
            fill([0.25, SIXTH, 0.5, 0.36], own);
            let eye = if block == Block::Dandelion {
                0xa85a1a
            } else {
                0xffe680
            };
            fill([0.42, 0.26, SIXTH, SIXTH], colour(eye));
        }
        Form::Mushroom => {
            fill([0.42, 0.55, SIXTH, 0.45], colour(0xf1e6d2));
            fill([SIXTH, 0.25, 4. * SIXTH, 2. * SIXTH], own);
            if block == Block::RedShroom {
                fill([0.34, 0.3, SIXTH, 0.14], WHITE);
            }
        }
        Form::Post => fill([0.36, 0., 0.28, 1.], own),
        Form::Reed if block == Block::Sunflower => {
            fill([0.42, 0.3, SIXTH, 0.7], leaf);
            fill([SIXTH, -0.35, 4. * SIXTH, 0.67], own);
            fill([2. * SIXTH, -0.18, 2. * SIXTH, 0.33], colour(0x7a4a1c));
        }
        Form::Reed => {
            fill([0.2, 0.05, SIXTH, 0.95], own);
            fill([0.62, 0.25, SIXTH, 0.75], darker(own, 0.15));
        }
        Form::Vine => {
            fill([0.1, 0., 0.2, 0.9], own);
            fill([0.5, 0., 0.2, 0.6], darker(own, 0.2));
        }
        Form::Banner => {
            fill([0.2, 0., 0.6, 1.], own);
            fill([0.35, 0.3, 0.3, 0.25], colour(0x4a4a5a));
        }
        Form::Lamp => {
            fill([0.42, 0.55, SIXTH, 0.45], wood);
            fill([0.25, 0.12, 0.5, 0.48], own);
        }
        Form::Fire => {
            fill([SIXTH, 0.8, 4. * SIXTH, 0.2], wood);
            fill([0.25, 0.35, 0.5, 0.48], own);
            let heart = if block == Block::SoulFlame {
                0xd8fbff
            } else {
                0xffd84a
            };
            fill([0.38, 0.12, 0.24, 0.6], colour(heart));
        }
        Form::Torch => {
            fill([0.42, 0.42, SIXTH, 0.45], wood);
            fill([0.42, 0.22, SIXTH, 0.22], own);
        }
        Form::Rod => {
            fill([0.42, 0., SIXTH, 0.9], own);
            fill([0.3, 0.86, 0.4, 0.14], colour(0xa878b0));
        }
        Form::Crystal => {
            fill([0., 0.05, 1., 0.9], colour(0xdcc6ea));
            fill([0.12, 0.17, 0.76, 0.66], colour(0x8a4aa8));
            fill([0.26, 0.29, 0.48, 0.42], own);
            fill([0.4, 0.4, 0.2, 0.18], colour(0xffd8f6));
        }
        Form::Cage => fill([0., 0.7, 1., 0.3], own),
        Form::Beacon => {
            fill([0., 0., 1., 1.], colour(0xc4e8ee));
            fill([0.1, 0.8, 0.8, 0.2], colour(0x2a1a45));
            fill([0.22, 0.2, 0.56, 0.6], colour(0x4fc4cc));
            fill([0.32, 0.3, 0.36, 0.4], own);
        }
        Form::Egg => {
            fill([0.12, 0.45, 0.76, 0.55], own);
            fill([0.25, 0.2, 0.5, 0.3], own);
            fill([0.38, 0.05, 0.24, 0.2], own);
            fill([0.3, 0.5, 0.14, 0.14], colour(0x5a3478));
        }
        _ => {}
    }
}

/// What shines, in its own colours whatever the light, and light round it.
fn lights(canvas: &mut Canvas, layer: &Layer, air: &Air) {
    if air.dark < 0.3 || layer.haze > 0.55 {
        return;
    }
    let size = layer.block as f32;
    let strength = (air.dark * 1.2).min(1.) * (1. - layer.haze);
    let mut shining = Vec::new();
    for y in 0..layer.tall {
        for x in 0..layer.wide {
            let block = layer.at(x, y);
            let form = block.form();
            if block == Block::Air || !form.is_lit() {
                continue;
            }
            let own = colour(block.colour());
            let (left, top) = (x as f32 * size, y as f32 * size);
            let mut fill = |[a, b, wide, tall]: [f32; 4], of: Colour| {
                let from = [left + a * size, top + b * size];
                canvas.fill(
                    from,
                    [from[0] + wide * size, from[1] + tall * size],
                    of,
                    strength,
                );
            };
            match form {
                Form::Window => {
                    fill([0., 0., 1., 1.], own);
                    fill([0.42, 0., 0.14, 1.], colour(0x6b442a));
                }
                Form::Glow => fill([0., 0., 1., 1.], own),
                _ => small(block, (x, y), &mut fill),
            }
            let (reach, much) = match form {
                Form::Window => (2.6, 0.24),
                // There are many of these, side by side.
                Form::Glow if block != Block::Shroomlight => (3.2, 0.09),
                Form::Torch | Form::Rod => (1.6, 0.16),
                Form::Crystal => (2.6, 0.2),
                _ => (3.4, 0.26),
            };
            shining.push((left + size / 2., top + size / 2., reach * size, own, much));
        }
    }
    for (x, y, reach, own, much) in shining {
        canvas.glow(x, y, reach, own, much * strength);
    }
}

fn smoke(canvas: &mut Canvas, layer: &Layer) {
    let size = layer.block as f32;
    for (x, y) in &layer.smoke {
        for up in 0..4 {
            let up = up as f32;
            let left = (*x as f32 + up * 0.5) * size;
            let top = (*y as f32 - up * 1.1) * size;
            let puff = size * (0.6 + up * 0.25);
            canvas.fill(
                [left, top],
                [left + puff, top + puff],
                WHITE,
                0.42 - up * 0.09,
            );
        }
    }
}

fn weather(canvas: &mut Canvas, scene: &Scene, scale: f32, chance: &mut Chance) {
    let (wide, tall) = (canvas.wide as f32, canvas.tall as f32);
    let points = wide * tall / scale / scale;
    match scene.here.realm() {
        Realm::Open if scene.wet && !scene.here.is_dry() => {
            let snow = scene.here.is_snowy();
            for _ in 0..(points / if snow { 900. } else { 1300. }) as usize {
                let (x, y) = (chance.part() * wide, chance.part() * tall);
                if snow {
                    let size = scale * (1.5 + chance.part() * 1.5);
                    canvas.fill([x, y], [x + size, y + size], WHITE, 0.8);
                } else {
                    let long = (8. + chance.part() * 9.) * scale;
                    let steps = (long / scale) as usize;
                    for step in 0..steps {
                        let down = step as f32 * scale;
                        let (x, y) = (x - down * 0.22, y + down);
                        canvas.fill([x, y], [x + scale, y + scale], colour(0xdcecff), 0.42);
                    }
                }
            }
        }
        Realm::Open => {}
        realm => {
            // Spores, embers and dust.
            let of = match (realm, scene.here) {
                (Realm::End, _) => colour(0xd9a8ff),
                (_, Place::Warped | Place::SoulValley) => colour(0x6ff5dc),
                (Realm::Nether, _) => colour(0xffae5a),
                _ => colour(0xcfe6ff),
            };
            for _ in 0..(points / 4200.) as usize {
                let (x, y) = (chance.part() * wide, chance.part() * tall);
                let much = 0.2 + chance.part() * 0.6;
                canvas.fill([x, y], [x + 1.6 * scale, y + 1.6 * scale], of, much);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pictures::place::{Beacon, Look, Metal, Thing};

    const LIT: Beacon = Beacon {
        steps: 4,
        metal: Metal::Gold,
        beam: 0xff0000,
    };

    fn plains(seed: u64) -> Scene {
        Scene {
            here: Place::Plains,
            beside: None,
            beyond: None,
            water: false,
            things: Vec::new(),
            mobs: Vec::new(),
            day: 0,
            feast: None,
            hardcore: false,
            far_out: false,
            hour: 6000.,
            wet: false,
            seed,
        }
    }

    #[test]
    fn a_seed_makes_one_picture_and_no_other() {
        let one = paint(&plains(1), 270, 150, 1.);
        assert_eq!(one.len(), 270 * 150 * 4);
        assert_eq!(one, paint(&plains(1), 270, 150, 1.));
        assert_ne!(one, paint(&plains(2), 270, 150, 1.));
        assert!(one.chunks(4).all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn every_place_and_thing_at_any_size() {
        use Thing::*;
        let things = [
            Village(Look::Oak),
            Village(Look::Desert),
            Home,
            Camp,
            DesertTemple,
            JungleTemple,
            Igloo,
            WitchHut,
            Outpost,
            Mansion,
            RuinedPortal,
            TrailRuins,
            Shipwreck,
            OceanRuins { warm: true },
            OceanRuins { warm: false },
            Monument,
            Mineshaft,
            Stronghold,
            TrialChambers,
            AncientCity,
            Fortress,
            Bastion,
            Fossil,
            EndCity,
            Ruins,
            Beacon(LIT),
        ];
        for (at, here) in Place::ALL.iter().enumerate() {
            for (number, thing) in things.iter().enumerate() {
                let seed = (at * 100 + number) as u64;
                let scene = Scene {
                    here: *here,
                    beside: (number % 2 == 0).then_some((Place::Cherry, number % 4 == 0)),
                    beyond: (number % 3 == 0).then_some(Place::SnowyPeaks),
                    water: number % 2 == 1,
                    things: vec![
                        (*thing, *here),
                        (things[(number + 7) % things.len()], Place::Cherry),
                    ],
                    mobs: Kind::all()
                        .skip((at * 7 + number) * 4 % 100)
                        .take(4)
                        .map(Mob::new)
                        .collect(),
                    feast: [None, Some(Feast::Lights), Some(Feast::Birthday)][number % 3],
                    hardcore: number % 2 == 0,
                    far_out: number % 3 == 1,
                    day: [0, 100, 1000][number % 3],
                    hour: number as f32 * 1000.,
                    wet: number % 5 == 0,
                    ..plains(seed)
                };
                let (wide, tall) = [(270, 150), (90, 40), (12, 9), (1, 1)][number % 4];
                assert_eq!(paint(&scene, wide, tall, 1.).len(), wide * tall * 4);
            }
        }
    }
}
