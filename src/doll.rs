//! The player as a figure, drawn from the skin and the cape they wear: a small
//! picture worked out here only when it has moved.

use image::{Rgba, RgbaImage};
use std::f32::consts::{PI, TAU};
use std::ops::Range;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

/// Turned a little, so it's seen to be solid.
pub const FRONT: f32 = -0.45;
pub const BACK: f32 = PI - 0.5;
const TILT: f32 = 0.14;
/// How far it can be looked at from above and from below.
const TILTS: (f32, f32) = (-0.5, 0.95);
/// How many times finer it's worked out than it's shown, each way: its edges
/// come out smooth.
const FINER: usize = 2;
/// The same while it moves on a screen with small pixels, where nobody sees
/// it: it's done in a third of the time.
const QUICK: usize = 1;
/// How many parts of it are worked out at once.
const AT_ONCE: usize = 8;

type Point = [f32; 3];
/// Part of a picture: from the left, from the top, how wide, how tall.
type Part = [f32; 4];

#[derive(Clone, Debug)]
enum Paint {
    /// One pixel of the skin's outer layer.
    Plain([u8; 4]),
    Skin(Part),
    Cape(Part),
}

#[derive(Clone, Debug)]
struct Side {
    corners: [Point; 4],
    out: Point,
    paint: Paint,
}

/// A skin, opened out as the game has it since 1.8, and the figure in it.
pub struct Dressed {
    skin: RgbaImage,
    sides: Vec<Side>,
    /// What the last picture was worked out in, for the next.
    rooms: Mutex<Vec<Room>>,
}

/// How near each point of a band is, and its colour.
type Room = (Vec<f32>, Vec<[u8; 4]>);

/// From where it's looked at, and how its cape hangs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub yaw: f32,
    pub pitch: f32,
    pub lift: f32,
    pub roll: f32,
    /// How much of its world the picture shows, up and across.
    pub tall: f32,
    pub wide: f32,
    pub shadow: bool,
    /// Whether it's worked out more roughly, to be done sooner.
    pub quick: bool,
}

impl Pose {
    /// As it's shown beside others to choose from.
    pub fn small() -> Pose {
        Pose {
            yaw: FRONT,
            pitch: 0.12,
            lift: 0.1,
            roll: 0.,
            tall: 18.6,
            wide: 10.5,
            shadow: false,
            quick: false,
        }
    }
}

/// Reads a skin. One from before 1.8 is half as tall, with one arm and one leg
/// for both sides.
pub fn open_skin(path: &Path) -> Option<RgbaImage> {
    let read = image::open(path).ok()?.into_rgba8();
    match read.dimensions() {
        (64, 64) => return Some(read),
        (64, 32) => {}
        _ => return None,
    }
    let mut skin = RgbaImage::new(64, 64);
    image::imageops::replace(&mut skin, &read, 0, 0);
    // Where each part of a limb is, how large, and where its mirror goes.
    const PARTS: [[u32; 5]; 6] = [
        [4, 0, 4, 4, 4],
        [8, 0, 4, 4, 8],
        [0, 4, 4, 12, 8],
        [4, 4, 4, 12, 4],
        [8, 4, 4, 12, 0],
        [12, 4, 4, 12, 12],
    ];
    for (from, to) in [((0, 16), (16, 48)), ((40, 16), (32, 48))] {
        for [x, y, wide, tall, at] in PARTS {
            for (i, j) in (0..wide).flat_map(|i| (0..tall).map(move |j| (i, j))) {
                let pixel = *read.get_pixel(from.0 + x + i, from.1 + y + j);
                skin.put_pixel(to.0 + at + wide - 1 - i, to.1 + y + j, pixel);
            }
        }
    }
    // An outer layer with nothing clear in it was never meant as one.
    let hat = || (32..64).flat_map(|x| (0..16).map(move |y| (x, y)));
    if hat().all(|(x, y)| skin.get_pixel(x, y).0[3] >= 128) {
        for (x, y) in hat() {
            skin.put_pixel(x, y, Rgba([0; 4]));
        }
    }
    Some(skin)
}

pub fn open_cape(path: &Path) -> Option<RgbaImage> {
    let read = image::open(path).ok()?.into_rgba8();
    (read.dimensions() == (64, 32)).then_some(read)
}

/// The front of a head, as large as asked.
pub fn head(skin: &RgbaImage, size: u32) -> RgbaImage {
    RgbaImage::from_fn(size, size, |x, y| {
        let (x, y) = (x * 8 / size, y * 8 / size);
        let over = *skin.get_pixel(40 + x, 8 + y);
        let mut under = *skin.get_pixel(8 + x, 8 + y);
        under.0[3] = 255;
        image::Pixel::blend(&mut under, &over);
        under
    })
}

/// The outside of a cape, as large as asked.
pub fn cloth(cape: &RgbaImage, wide: u32, tall: u32) -> RgbaImage {
    RgbaImage::from_fn(wide, tall, |x, y| {
        *cape.get_pixel(1 + x * 10 / wide, 1 + y * 16 / tall)
    })
}

/// How a box opens out on its picture: front, back, its right, its left, top,
/// bottom.
fn opened([u, v]: [f32; 2], [w, h, d]: Point) -> [Part; 6] {
    [
        [u + d, v + d, w, h],
        [u + 2. * d + w, v + d, w, h],
        [u, v + d, d, h],
        [u + d + w, v + d, d, h],
        [u + d, v, w, d],
        [u + d + w, v, w, d],
    ]
}

/// For each side of a box, which way is right, down and out.
const WAYS: [[Point; 3]; 6] = [
    [[1., 0., 0.], [0., -1., 0.], [0., 0., 1.]],
    [[-1., 0., 0.], [0., -1., 0.], [0., 0., -1.]],
    [[0., 0., 1.], [0., -1., 0.], [-1., 0., 0.]],
    [[0., 0., -1.], [0., -1., 0.], [1., 0., 0.]],
    [[1., 0., 0.], [0., 0., 1.], [0., 1., 0.]],
    [[1., 0., 0.], [0., 0., -1.], [0., -1., 0.]],
];

/// Turned round a joint: tipped back, then leant to a side.
#[derive(Clone, Copy)]
struct Joint {
    at: Point,
    back: f32,
    side: f32,
}

impl Joint {
    fn turn(&self, [x, y, z]: Point) -> Point {
        let (sin, cos) = self.back.sin_cos();
        let (y, z) = (y * cos - z * sin, y * sin + z * cos);
        let (sin, cos) = self.side.sin_cos();
        [x * cos - y * sin, x * sin + y * cos, z]
    }

    fn place(&self, point: Point) -> Point {
        let from: Point = std::array::from_fn(|k| point[k] - self.at[k]);
        let turned = self.turn(from);
        std::array::from_fn(|k| turned[k] + self.at[k])
    }
}

/// A box, about its middle, with where each point and direction ends up.
struct Solid {
    middle: Point,
    size: Point,
    joint: Option<Joint>,
}

impl Solid {
    /// The point `right` and `down` of the middle of a side, both from -1 to
    /// 1, and `out` from it, on a box larger all round by `grown`.
    fn point(&self, side: usize, right: f32, down: f32, grown: f32) -> Point {
        let [r, d, n] = WAYS[side];
        let half = |way: Point| {
            let sizes = way.iter().zip(self.size);
            sizes.map(|(way, size)| way.abs() * size / 2.).sum::<f32>() + grown
        };
        let point = std::array::from_fn(|k| {
            self.middle[k] + r[k] * right * half(r) + d[k] * down * half(d) + n[k] * half(n)
        });
        self.joint.map_or(point, |joint| joint.place(point))
    }

    fn way(&self, way: Point) -> Point {
        self.joint.map_or(way, |joint| joint.turn(way))
    }

    fn sides(&self, parts: [Part; 6], paint: fn(Part) -> Paint) -> impl Iterator<Item = Side> {
        parts.into_iter().enumerate().map(move |(side, part)| Side {
            corners: [(-1., -1.), (1., -1.), (1., 1.), (-1., 1.)]
                .map(|(right, down)| self.point(side, right, down, 0.)),
            out: self.way(WAYS[side][2]),
            paint: paint(part),
        })
    }

    /// The outer layer: every pixel on it stands out from the body as a block
    /// of its own, wider at the top so that the sides meet at the edges.
    fn raised(&self, skin: &RgbaImage, parts: [Part; 6], by: f32, sides: &mut Vec<Side>) {
        for (side, [u, v, wide, tall]) in parts.into_iter().enumerate() {
            let on = |i: f32, j: f32| {
                (0. ..wide).contains(&i)
                    && (0. ..tall).contains(&j)
                    && skin.get_pixel((u + i) as u32, (v + j) as u32).0[3] > 25
            };
            let point = |i: f32, j: f32, grown: f32| {
                self.point(side, i / wide * 2. - 1., j / tall * 2. - 1., grown)
            };
            let [right, down, out] = WAYS[side];
            let back = |way: Point| way.map(|part| -part);
            for (i, j) in
                (0..wide as u32).flat_map(|i| (0..tall as u32).map(move |j| (i as f32, j as f32)))
            {
                if !on(i, j) {
                    continue;
                }
                let paint = Paint::Plain(skin.get_pixel((u + i) as u32, (v + j) as u32).0);
                let mut add = |corners: [Point; 4], out: Point| {
                    sides.push(Side {
                        corners,
                        out: self.way(out),
                        paint: paint.clone(),
                    });
                };
                let (ni, nj) = (i + 1., j + 1.);
                let top = [(i, j), (ni, j), (ni, nj), (i, nj)].map(|(i, j)| point(i, j, by));
                let foot = [(i, j), (ni, j), (ni, nj), (i, nj)].map(|(i, j)| point(i, j, 0.));
                add(top, out);
                if !on(i - 1., j) {
                    add([foot[0], top[0], top[3], foot[3]], back(right));
                }
                if !on(ni, j) {
                    add([top[1], foot[1], foot[2], top[2]], right);
                }
                if !on(i, j - 1.) {
                    add([foot[0], foot[1], top[1], top[0]], back(down));
                }
                if !on(i, nj) {
                    add([top[3], top[2], foot[2], foot[3]], down);
                }
            }
        }
    }
}

impl Dressed {
    pub fn new(skin: RgbaImage, slim: bool) -> Dressed {
        let arm = if slim { 3. } else { 4. };
        let across = 4. + arm / 2.;
        let joint = |x: f32, side: f32| {
            Some(Joint {
                at: [x, 22., 0.],
                back: 0.,
                side,
            })
        };
        // The middle, the size, where it is on the picture and its outer
        // layer, its joint, and how far that layer stands out.
        let parts = [
            (
                [-2., 6., 0.],
                [4., 12., 4.],
                [0., 16.],
                [0., 32.],
                None,
                0.42,
            ),
            (
                [2., 6., 0.],
                [4., 12., 4.],
                [16., 48.],
                [0., 48.],
                None,
                0.4,
            ),
            (
                [0., 18., 0.],
                [8., 12., 4.],
                [16., 16.],
                [16., 32.],
                None,
                0.5,
            ),
            (
                [-across, 18., 0.],
                [arm, 12., 4.],
                [40., 16.],
                [40., 32.],
                joint(-5., -0.05),
                0.46,
            ),
            (
                [across, 18., 0.],
                [arm, 12., 4.],
                [32., 48.],
                [48., 48.],
                joint(5., 0.05),
                0.46,
            ),
            ([0., 28., 0.], [8., 8., 8.], [0., 0.], [32., 0.], None, 0.75),
        ];
        let mut sides = Vec::new();
        for (middle, size, inner, outer, joint, by) in parts {
            let solid = Solid {
                middle,
                size,
                joint,
            };
            sides.extend(solid.sides(opened(inner, size), Paint::Skin));
            solid.raised(&skin, opened(outer, size), by, &mut sides);
        }
        Dressed {
            skin,
            sides,
            rooms: Mutex::default(),
        }
    }

    /// The figure in `wide` by `tall` pixels, as Skaera takes pictures: blue
    /// first.
    pub fn draw(&self, cape: Option<&RgbaImage>, pose: Pose, wide: u32, tall: u32) -> RgbaImage {
        let mut hanging = Vec::new();
        if cape.is_some() {
            let solid = Solid {
                middle: [0., 16., -3.15],
                size: [10., 16., 1.],
                joint: Some(Joint {
                    at: [0., 24., -2.65],
                    back: pose.lift,
                    side: pose.roll,
                }),
            };
            // Its outside is behind.
            let [out, inner, ..] = opened([0., 0.], solid.size);
            let mut parts = opened([0., 0.], solid.size);
            (parts[0], parts[1]) = (inner, out);
            hanging.extend(solid.sides(parts, Paint::Cape));
        }
        let finer = if pose.quick { QUICK } else { FINER };
        let view = View::new(pose, wide, tall, finer);
        let seen: Vec<_> = self
            .sides
            .iter()
            .chain(&hanging)
            .filter_map(|side| view.see(side))
            .collect();
        // Only what the figure covers is worked out finer.
        let ends = seen.iter().flat_map(|side| side.corners.map(|at| at[0]));
        let (least, most) = ends.fold((f32::MAX, 0f32), |(least, most), x| {
            (least.min(x), most.max(x))
        });
        let left = (least.max(0.) as usize / finer).min(wide as usize);
        let right = (most.max(0.) as usize / finer + 1).clamp(left, wide as usize);
        let mut picture = RgbaImage::new(wide, tall);
        let rows = (tall as usize).div_ceil(AT_ONCE).max(1);
        std::thread::scope(|scope| {
            let mut parts = picture.chunks_mut(rows * wide as usize * 4).enumerate();
            let (seen, view) = (&seen, &view);
            let work = move |(at, part): (usize, &mut [u8])| {
                let rooms = || self.rooms.lock().unwrap_or_else(PoisonError::into_inner);
                let room = rooms().pop().unwrap_or_default();
                let count = part.len() / (wide as usize * 4);
                let mut band = Band::new(at * rows, count, left..right, finer, room);
                band.fill(view, seen, &self.skin, cape, wide as usize, part);
                rooms().push((band.near, band.colours));
            };
            // One of them here.
            let first = parts.next();
            for part in parts {
                scope.spawn(move || work(part));
            }
            first.into_iter().for_each(work);
        });
        picture
    }
}

/// How the world falls on the picture.
struct View {
    pose: Pose,
    /// Pixels to a unit, at the figure's middle.
    unit: f32,
    middle: [f32; 2],
    /// The sine and cosine of each.
    yaw: (f32, f32),
    pitch: (f32, f32),
}

/// How far away it's looked at from.
const AWAY: f32 = 90.;

struct Seen<'a> {
    /// Across, down, and one over how far away.
    corners: [Point; 4],
    light: f32,
    paint: &'a Paint,
}

impl View {
    fn new(pose: Pose, wide: u32, tall: u32, finer: usize) -> View {
        let (wide, tall) = (
            (wide as usize * finer) as f32,
            (tall as usize * finer) as f32,
        );
        View {
            pose,
            unit: (tall / pose.tall).min(wide / pose.wide) / 2.,
            middle: [wide / 2., tall / 2.],
            yaw: pose.yaw.sin_cos(),
            pitch: pose.pitch.sin_cos(),
        }
    }

    fn turn(&self, [x, y, z]: Point) -> Point {
        let (sin, cos) = self.yaw;
        let (x, z) = (x * cos + z * sin, z * cos - x * sin);
        let (sin, cos) = self.pitch;
        [x, y * cos - z * sin, y * sin + z * cos]
    }

    fn see<'a>(&self, side: &'a Side) -> Option<Seen<'a>> {
        let out = self.turn(side.out);
        let turned = side.corners.map(|[x, y, z]| self.turn([x, y - 16., z]));
        let [x, y, z] = turned[0];
        // Facing away.
        if out[0] * -x + out[1] * -y + out[2] * (AWAY - z) <= 0. {
            return None;
        }
        let light = 0.6 + 0.5 * (out[0] * -0.38 + out[1] * 0.57 + out[2] * 0.73).max(0.);
        Some(Seen {
            corners: turned.map(|[x, y, z]| {
                let near = AWAY / (AWAY - z);
                [
                    self.middle[0] + x * near * self.unit,
                    self.middle[1] - y * near * self.unit,
                    near,
                ]
            }),
            light: light.min(1.06),
            paint: &side.paint,
        })
    }

    /// Where in the picture the shadow can be, across and down.
    fn ground(&self) -> [Range<f32>; 2] {
        let mut ends = [f32::MAX..f32::MIN, f32::MAX..f32::MIN];
        // A box round it: `shade` reaches 13 to its sides and 10 before it.
        for (x, z) in [(-13., -10.), (13., -10.), (13., 10.), (-13., 10.)] {
            let [x, y, z] = self.turn([x, -16.05, z]);
            let near = AWAY / (AWAY - z);
            let at = [
                self.middle[0] + x * near * self.unit,
                self.middle[1] - y * near * self.unit,
            ];
            for (end, at) in ends.iter_mut().zip(at) {
                *end = end.start.min(at)..end.end.max(at);
            }
        }
        ends
    }

    /// How dark the ground is under a point of the picture.
    fn shade(&self, x: f32, y: f32) -> f32 {
        let (sin, cos) = self.pitch;
        let strength = 0.5 * ((self.pose.pitch + 0.02) * 8.).min(1.);
        if strength <= 0. {
            return 0.;
        }
        // Along the look, from the eye down to the ground 16 below the middle.
        let look = [
            (x - self.middle[0]) / self.unit,
            (self.middle[1] - y) / self.unit,
            -AWAY,
        ];
        let down = look[1] * cos + look[2] * sin;
        let eye = AWAY * sin;
        let along = (-16.05 - eye) / down;
        if down >= 0. || along <= 0. {
            return 0.;
        }
        let ground_x = look[0] * along;
        let ground_z = AWAY * cos + (look[2] * cos - look[1] * sin) * along;
        let (sin, cos) = self.yaw;
        let (x, z) = (
            ground_x * cos - ground_z * sin,
            ground_z * cos + ground_x * sin,
        );
        let far = (x / 13.).hypot(z / 10.);
        if far >= 1. {
            return 0.;
        }
        strength * (1. - far).powf(1.6)
    }
}

/// Some rows of the picture, worked out by themselves.
struct Band {
    finer: usize,
    first: usize,
    rows: usize,
    left: usize,
    wide: usize,
    near: Vec<f32>,
    colours: Vec<[u8; 4]>,
}

impl Band {
    fn new(
        first: usize,
        rows: usize,
        across: Range<usize>,
        finer: usize,
        (mut near, mut colours): Room,
    ) -> Band {
        let (first, rows) = (first * finer, rows * finer);
        let (left, wide) = (across.start * finer, across.len() * finer);
        near.clear();
        near.resize(rows * wide, 0.);
        colours.clear();
        colours.resize(rows * wide, [0; 4]);
        Band {
            finer,
            first,
            rows,
            left,
            wide,
            near,
            colours,
        }
    }

    fn fill(
        &mut self,
        view: &View,
        seen: &[Seen],
        skin: &RgbaImage,
        cape: Option<&RgbaImage>,
        across: usize,
        out: &mut [u8],
    ) {
        for side in seen {
            // Where in the picture each corner is, from 0 to 1.
            const ENDS: [[f32; 2]; 4] = [[0., 0.], [1., 0.], [1., 1.], [0., 1.]];
            for three in [[0, 1, 2], [0, 2, 3]] {
                let corners = three.map(|at| side.corners[at]);
                let ends = three.map(|at| ENDS[at]);
                self.triangle(corners, ends, |at| {
                    let (picture, [u, v, w, h]) = match side.paint {
                        Paint::Plain(colour) => return Some((*colour, side.light)),
                        Paint::Skin(part) => (skin, *part),
                        Paint::Cape(part) => (cape?, *part),
                    };
                    let x = (u + (at[0] * w).clamp(0., w - 0.01)) as u32;
                    let y = (v + (at[1] * h).clamp(0., h - 0.01)) as u32;
                    let mut colour = picture.get_pixel(x, y).0;
                    match side.paint {
                        // The body is never seen through.
                        Paint::Skin(_) => colour[3] = 255,
                        _ if colour[3] < 25 => return None,
                        _ => {}
                    }
                    Some((colour, side.light))
                });
            }
        }
        let finer = self.finer;
        let half = |at: usize| at as f32 + finer as f32 / 2.;
        let whole = (finer * finer * 255) as u32;
        let (figure, ground) = (self.left..self.left + self.wide, view.ground());
        for (row, pixels) in out.chunks_exact_mut(across * 4).enumerate() {
            let y = row * finer;
            let down = half(self.first + y);
            // Only where the figure or its shadow is.
            let shaded = match view.pose.shadow && ground[1].contains(&down) {
                true => ground[0].clone(),
                false => 0. ..0.,
            };
            let from = figure.start.min(match shaded.is_empty() {
                true => usize::MAX,
                false => shaded.start.max(0.) as usize,
            });
            let to = figure.end.max(shaded.end.max(0.) as usize + 1);
            let some = from / finer..to.div_ceil(finer).min(across);
            let pixels = &mut pixels.as_chunks_mut::<4>().0[some.clone()];
            for (at, pixel) in some.zip(pixels) {
                let x = at * finer;
                let mut sum = [0u32; 4];
                if figure.contains(&x) {
                    let at = y * self.wide + x - self.left;
                    if finer == 1 && self.colours[at][3] == 255 {
                        let [red, green, blue, _] = self.colours[at];
                        *pixel = [blue, green, red, 255];
                        continue;
                    }
                    for row in 0..finer {
                        for colour in &self.colours[at + row * self.wide..][..finer] {
                            let clear = u32::from(colour[3]);
                            for (sum, part) in sum.iter_mut().zip(&colour[..3]) {
                                *sum += u32::from(*part) * clear;
                            }
                            sum[3] += clear;
                        }
                    }
                }
                // Most of it is whole.
                if sum[3] == whole {
                    let part = |at: usize| ((sum[at] + whole / 2) / whole) as u8;
                    *pixel = [part(2), part(1), part(0), 255];
                    continue;
                }
                let most = whole as f32;
                let cover = sum[3] as f32 / most;
                let shade = match shaded.contains(&half(x)) {
                    true => view.shade(half(x), down) * (1. - cover),
                    false => 0.,
                };
                let all = cover + shade;
                if all <= 0. {
                    continue;
                }
                // The shadow is black, so it only thins the colour.
                let part = |at: usize| (sum[at] as f32 / most / all).round() as u8;
                *pixel = [part(2), part(1), part(0), (all * 255.).round() as u8];
            }
        }
    }

    fn triangle(
        &mut self,
        corners: [Point; 3],
        ends: [[f32; 2]; 3],
        paint: impl Fn([f32; 2]) -> Option<([u8; 4], f32)>,
    ) {
        let [a, b, c] = corners;
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-6 {
            return;
        }
        let least = |k: usize| a[k].min(b[k]).min(c[k]);
        let most = |k: usize| a[k].max(b[k]).max(c[k]);
        let top = (least(1) - 0.5).ceil().max(self.first as f32) as usize;
        let bottom = (most(1) + 0.5).floor().max(0.) as usize;
        let (from, to) = (self.left as f32, (self.left + self.wide) as f32);
        let (from, to) = (least(0).max(from), most(0).min(to));
        // How much of each corner is in a point: so much more with each step
        // across.
        let edges = [(b, c), (c, a), (a, b)];
        let steps = edges.map(|(p, q)| (p[1] - q[1]) / area);
        for y in top..bottom.min(self.first + self.rows) {
            let py = y as f32 + 0.5;
            let starts =
                edges.map(|(p, q)| ((q[0] - p[0]) * (py - p[1]) + (q[1] - p[1]) * p[0]) / area);
            // Where the row goes in and out, a hair over, so that no gap
            // shows between two.
            let (mut left, mut right) = (from, to);
            for (start, step) in starts.into_iter().zip(steps) {
                let edge = (-1e-4 - start) / step;
                if step > 0. {
                    left = left.max(edge);
                } else if step < 0. {
                    right = right.min(edge);
                } else if start < -1e-4 {
                    right = left - 1.;
                }
            }
            let left = (left - 0.5).ceil().max(0.) as usize;
            let right = (right + 0.5).floor().max(0.) as usize;
            for x in left..right.min(self.left + self.wide) {
                let px = x as f32 + 0.5;
                let parts: [f32; 3] = std::array::from_fn(|k| starts[k] + steps[k] * px);
                let near: f32 = (0..3).map(|k| parts[k] * corners[k][2]).sum();
                let at = (y - self.first) * self.wide + x - self.left;
                if near <= self.near[at] {
                    continue;
                }
                let end = std::array::from_fn(|way| {
                    let each = (0..3).map(|k| parts[k] * corners[k][2] * ends[k][way]);
                    each.sum::<f32>() / near
                });
                let Some((mut colour, light)) = paint(end) else {
                    continue;
                };
                for part in &mut colour[..3] {
                    *part = (f32::from(*part) * light).min(255.) as u8;
                }
                if colour[3] < 255 {
                    let mut under = Rgba(self.colours[at]);
                    image::Pixel::blend(&mut under, &Rgba(colour));
                    colour = under.0;
                }
                self.near[at] = near;
                self.colours[at] = colour;
            }
        }
    }
}

/// How the figure is turned, and how that settles.
#[derive(Clone, Debug)]
pub struct Turning {
    yaw: f32,
    pitch: f32,
    speed: f32,
    /// Where it turns to by itself, till it's taken hold of.
    goal: Option<f32>,
    tilt: f32,
    lift: f32,
    roll: f32,
    held: Option<f32>,
}

impl Turning {
    /// Turning to the front, from a little to the side.
    pub fn new(animate: bool) -> Turning {
        Turning {
            yaw: FRONT - if animate { 1.3 } else { 0. },
            pitch: TILT,
            speed: 0.,
            goal: Some(FRONT),
            tilt: TILT,
            lift: 0.1,
            roll: 0.,
            held: None,
        }
    }

    pub fn pose(&self) -> Pose {
        Pose {
            yaw: self.yaw,
            pitch: self.pitch,
            lift: self.lift,
            roll: self.roll,
            tall: 21.,
            wide: 13.5,
            shadow: true,
            quick: false,
        }
    }

    /// Turns it to its front, or its back.
    pub fn face(&mut self, back: bool) {
        let to = if back { BACK } else { FRONT };
        // The short way round.
        self.goal = Some(to + ((self.yaw - to) / TAU).round() * TAU);
        self.tilt = TILT;
    }

    pub fn hold(&mut self) {
        (self.goal, self.speed, self.held) = (None, 0., Some(0.));
    }

    /// Dragged by as much, in the time since the last.
    pub fn drag(&mut self, across: f32, down: f32, time: f32) {
        if let Some(speed) = &mut self.held {
            let by = across * 0.0115;
            self.yaw += by;
            self.pitch = (self.pitch + down * 0.008).clamp(TILTS.0, TILTS.1);
            *speed = (*speed * 0.5 + by / time.max(0.004) * 0.5).clamp(-14., 14.);
        }
    }

    /// Let go: it carries on, unless it was held still first.
    pub fn let_go(&mut self, still: f32) {
        if let Some(speed) = self.held.take() {
            self.speed = if still > 0.09 { 0. } else { speed };
        }
    }

    /// By the arrow keys: a part of a turn, or a tilt.
    pub fn turn(&mut self, across: f32, up: f32) {
        self.tilt = match self.goal {
            None => self.pitch,
            Some(_) => self.tilt,
        };
        self.tilt = (self.tilt + up * 0.2).clamp(TILTS.0, TILTS.1);
        self.goal = Some(self.goal.unwrap_or(self.yaw) + across * PI / 4.);
    }

    /// Whether it still moves, `time` later.
    pub fn step(&mut self, time: f32, animate: bool) -> bool {
        let time = time.min(0.05);
        if let Some(held) = &mut self.held {
            self.speed += (*held - self.speed) * (1. - (-time * 18.).exp());
            *held *= (-time * 14.).exp();
        } else if let Some(goal) = self.goal {
            if !animate {
                (self.yaw, self.pitch, self.speed) = (goal, self.tilt, 0.);
            }
            let steps = (time / 0.008).ceil().max(1.);
            let each = time / steps;
            for _ in 0..steps as u32 {
                self.speed += (49. * (goal - self.yaw) - 14. * self.speed) * each;
                self.yaw += self.speed * each;
                self.pitch += (self.tilt - self.pitch) * (1. - (-each * 8.).exp());
            }
            if (goal - self.yaw).abs() < 0.001 && self.speed.abs() < 0.01 {
                (self.yaw, self.speed) = (goal, 0.);
            }
            if (self.tilt - self.pitch).abs() < 0.001 {
                self.pitch = self.tilt;
            }
        } else {
            self.yaw += self.speed * time;
            self.speed *= (-time * 2.6).exp();
            if !animate || self.speed.abs() < 0.02 {
                self.speed = 0.;
            }
        }
        // Its cape swings out as it turns.
        let settle = 1. - (-time * 6.).exp();
        let lift = 0.1 + (self.speed.abs() * 0.055).min(0.55);
        let roll = (-self.speed * 0.03).clamp(-0.3, 0.3);
        self.lift += (lift - self.lift) * settle;
        self.roll += (roll - self.roll) * settle;
        let hangs = (lift - self.lift).abs() < 0.002 && (roll - self.roll).abs() < 0.002;
        let there = self
            .goal
            .is_none_or(|goal| goal == self.yaw && self.pitch == self.tilt);
        if hangs {
            // Quite still, so it isn't drawn again.
            (self.lift, self.roll) = (lift, roll);
        }
        !(hangs && there && self.speed == 0. && self.held.is_none())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Red in front, blue behind, everything else green.
    fn skin() -> RgbaImage {
        RgbaImage::from_fn(64, 64, |x, y| match (x, y) {
            (8..16, 8..16) => Rgba([255, 0, 0, 255]),
            (24..32, 8..16) => Rgba([0, 0, 255, 255]),
            (32.., 0..16) | (_, 32..48) | (0..16, 48..) | (48.., 48..) => Rgba([0; 4]),
            _ => Rgba([0, 255, 0, 255]),
        })
    }

    fn face_of(yaw: f32) -> [u8; 4] {
        let pose = Pose {
            yaw,
            pitch: 0.,
            tall: 21.,
            wide: 13.5,
            ..Pose::small()
        };
        let drawn = Dressed::new(skin(), false).draw(None, pose, 100, 160);
        // The head's middle: 12 above the figure's.
        drawn.get_pixel(50, 80 - 46).0
    }

    #[test]
    fn its_face_is_in_front() {
        let [blue, green, red, alpha] = face_of(0.);
        assert!(
            red > 200 && green == 0 && blue == 0 && alpha == 255,
            "{red}"
        );
        let [blue, _, red, _] = face_of(PI);
        assert!(blue > 100 && red == 0);
    }

    #[test]
    fn its_cape_hangs_behind() {
        let cape = RgbaImage::from_pixel(64, 32, Rgba([255, 255, 255, 255]));
        let drawn = |yaw: f32| {
            let pose = Pose {
                yaw,
                ..Pose::small()
            };
            let drawn = Dressed::new(skin(), true).draw(Some(&cape), pose, 100, 160);
            drawn
                .pixels()
                .filter(|pixel| pixel.0[0] > 60 && pixel.0[2] > 60)
                .count()
        };
        assert!(drawn(PI) > 1000);
        // Its edges only, past the body.
        assert!(drawn(0.) < drawn(PI) / 4);
    }

    #[test]
    fn it_comes_to_rest() {
        let mut turning = Turning::new(true);
        let frames = (0..600)
            .take_while(|_| turning.step(1. / 60., true))
            .count();
        assert!((20..300).contains(&frames), "{frames}");
        assert_eq!(turning.pose().yaw, FRONT);
        turning.hold();
        turning.drag(200., 0., 0.016);
        turning.let_go(0.);
        assert!(turning.step(1. / 60., true));
        turning.face(true);
        turning.step(1. / 60., false);
        assert_eq!(
            (turning.pose().yaw - BACK).rem_euclid(TAU).round() as i32 % 6,
            0
        );
    }
}
