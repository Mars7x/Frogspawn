//! The player as a figure, made of the skin and the cape they wear: flat
//! pieces of one colour each, in the order they're drawn over each other. So
//! nothing's worked out for each pixel, and the graphics card can draw them.

use image::{Rgba, RgbaImage};
use std::collections::HashMap;
use std::f32::consts::{PI, TAU};
use std::ops::Range;
use std::path::Path;

/// Turned a little, so it's seen to be solid.
pub const FRONT: f32 = -0.45;
pub const BACK: f32 = PI - 0.5;
// At rest the camera looks slightly down on the figure.
const TILT: f32 = 0.065;
/// How far it can be looked at from above and from below.
const TILTS: (f32, f32) = (-0.5, 0.95);
/// How many times finer a picture is worked out than it's shown, each way: its
/// edges come out smooth.
const FINER: usize = 2;

/// How far, in pixels of the skin, each piece goes under those beside it, so
/// that nothing behind them shows where they meet.
const UNDER: f32 = 0.04;

type Point = [f32; 3];
/// Part of a picture: from the left, from the top, how wide, how tall.
type Part = [f32; 4];

type Colour = [u8; 4];
/// Four corners in a picture, across and down.
pub type Piece = [[f32; 2]; 4];

/// Pieces of one colour, all on one flat side.
struct Sheet {
    out: Point,
    colour: Colour,
    pieces: Vec<[Point; 4]>,
}

/// An opaque box with a separately textured outer box. Transparent
/// texels leave the base visible at any angle, without extruded edges.
#[derive(Default)]
struct Limb {
    sides: Vec<Sheet>,
    tops: Vec<Sheet>,
}

/// A figure in its skin. Its limbs meet at planes and never cross them, so
/// from anywhere there's an order in which each hides only those before it.
pub struct Dressed {
    head: Limb,
    body: Limb,
    /// The one at the left of the picture first, as with the legs.
    arms: [Limb; 2],
    legs: [Limb; 2],
    cape: Option<Limb>,
    rigid: bool,
}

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
}

impl Pose {
    /// As it's shown beside others to choose from.
    pub fn small() -> Pose {
        Pose {
            yaw: FRONT,
            pitch: TILT,
            lift: 0.1,
            roll: 0.,
            // Three logical pixels per texel in the 104-point grid slot.
            // Keep detail on a regular pixel grid at 1x and 2x.
            tall: 104. / 6.,
            wide: 10.5,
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

/// Where the cape hangs from.
const NECK: Point = [0., 24., -2.65];

/// Colours on a grid, those alike and side by side as one: from the left, from
/// the top, how wide, how tall.
fn alike(
    wide: u32,
    tall: u32,
    colour: impl Fn(u32, u32) -> Option<Colour>,
) -> HashMap<Colour, Vec<Part>> {
    let at = |i: u32, j: u32| (j * wide + i) as usize;
    let mut left: Vec<_> = (0..tall)
        .flat_map(|j| (0..wide).map(move |i| (i, j)))
        .map(|(i, j)| colour(i, j))
        .collect();
    let mut found: HashMap<Colour, Vec<Part>> = HashMap::new();
    for (i, j) in (0..tall).flat_map(|j| (0..wide).map(move |i| (i, j))) {
        let Some(colour) = left[at(i, j)] else {
            continue;
        };
        let same = |i: u32, j: u32| left[at(i, j)] == Some(colour);
        let across = (i..wide).take_while(|&x| same(x, j)).count() as u32;
        let down = (j..tall).take_while(|&y| (i..i + across).all(|x| same(x, y)));
        let down = down.count() as u32;
        for (x, y) in (j..j + down).flat_map(|y| (i..i + across).map(move |x| (x, y))) {
            left[at(x, y)] = None;
        }
        let part = [i, j, across, down].map(|part| part as f32);
        found.entry(colour).or_default().push(part);
    }
    found
}

/// A box, with where its points end up.
struct Solid {
    least: Point,
    most: Point,
    /// How far the outer layer stands out on each side, in the order of
    /// `WAYS`. Not where another limb begins.
    grown: [f32; 6],
    joint: Option<Joint>,
}

impl Solid {
    fn size(&self) -> Point {
        std::array::from_fn(|k| self.most[k] - self.least[k])
    }

    /// The point so much of a side from its left and its top, both from 0 to
    /// 1, on the box or on its outer layer.
    fn point(&self, side: usize, right: f32, down: f32, outer: bool) -> Point {
        let [r, d, n] = WAYS[side];
        let point = std::array::from_fn(|k| {
            let end = |way: usize, to: f32| if outer { self.grown[way] * to } else { 0. };
            // Which sides are at the two ends of this way.
            let (low, high) = [(2, 3), (5, 4), (1, 0)][k];
            let (least, most) = (self.least[k] - end(low, 1.), self.most[k] + end(high, 1.));
            let part = match (r[k], d[k], n[k]) {
                (way, 0., 0.) if way != 0. => (right - 0.5) * way + 0.5,
                (0., way, 0.) if way != 0. => (down - 0.5) * way + 0.5,
                (_, _, way) => way * 0.5 + 0.5,
            };
            // Overlap adjacent texels inside a face, never its silhouette.
            least + (most - least) * part.clamp(0., 1.)
        });
        self.joint.map_or(point, |joint| joint.place(point))
    }

    fn way(&self, way: Point) -> Point {
        self.joint.map_or(way, |joint| joint.turn(way))
    }

    /// What's on a side, as `colour` has it.
    fn sheets(
        &self,
        side: usize,
        [_, _, wide, tall]: Part,
        outer: bool,
        colour: impl Fn(u32, u32) -> Option<Colour>,
    ) -> Vec<Sheet> {
        let found = alike(wide as u32, tall as u32, colour);
        let sheets = found.into_iter().map(|(colour, parts)| Sheet {
            out: self.way(WAYS[side][2]),
            colour,
            pieces: parts
                .into_iter()
                .map(|[x, y, w, h]| {
                    // One seen through would be darker where two are.
                    let by = if colour[3] == 255 { UNDER } else { 0. };
                    let (left, top, right, foot) = (x - by, y - by, x + w + by, y + h + by);
                    [(left, top), (right, top), (right, foot), (left, foot)]
                        .map(|(x, y)| self.point(side, x / wide, y / tall, outer))
                })
                .collect(),
        });
        sheets.collect()
    }

    /// Keep the complete base underneath. Its texels don't line up with
    /// those of the larger outer box when viewed at an angle.
    fn limb(&self, skin: &RgbaImage, inner: [f32; 2], outer: [f32; 2]) -> Limb {
        let (inner, outer) = (opened(inner, self.size()), opened(outer, self.size()));
        let mut limb = Limb::default();
        for (side, (under, over)) in inner.into_iter().zip(outer).enumerate() {
            let pixel =
                |[u, v, ..]: Part, i: u32, j: u32| skin.get_pixel(u as u32 + i, v as u32 + j).0;
            let mut sides = self.sheets(side, under, false, |i, j| {
                let [red, green, blue, _] = pixel(under, i, j);
                Some([red, green, blue, 255])
            });
            // One of its colours goes under all of the side, so that nothing
            // behind it shows where pieces meet.
            sides.sort_by_key(|sheet| std::cmp::Reverse(sheet.pieces.len()));
            if let Some(most) = sides.first_mut() {
                let ends = [(0., 0.), (1., 0.), (1., 1.), (0., 1.)];
                most.pieces = vec![ends.map(|(x, y)| self.point(side, x, y, false))];
            }
            limb.sides.extend(sides);
            limb.tops.extend(self.sheets(side, over, true, |i, j| {
                let colour = pixel(over, i, j);
                (colour[3] != 0).then_some(colour)
            }));
        }
        limb
    }
}

/// Cut a textured quadrilateral at the symmetry plane in model space.
/// A cut can leave three to five corners. The renderer accepts quads,
/// so repeat the last corner for triangles and split off a fifth corner.
fn half_wing(quad: [Point; 4], sign: f32) -> Vec<[Point; 4]> {
    let mut points = Vec::with_capacity(5);
    let mut a = quad[3];
    for b in quad {
        if (a[0] * sign >= 0.) != (b[0] * sign >= 0.) {
            let t = a[0] / (a[0] - b[0]);
            points.push([0., a[1] + t * (b[1] - a[1]), a[2] + t * (b[2] - a[2])]);
        }
        if b[0] * sign >= 0. {
            points.push(b);
        }
        a = b;
    }
    match points.as_slice() {
        &[a, b, c] => vec![[a, b, c, c]],
        &[a, b, c, d] => vec![[a, b, c, d]],
        &[a, b, c, d, e] => vec![[a, b, c, d], [a, d, e, e]],
        _ => Vec::new(),
    }
}

/// The plain preview has no atlas for its edges. Extrude only the exposed
/// edges of its stepped outline, including the short ledges near the tips.
fn plain_wing(wing: &Solid, sign: f32) -> Vec<Sheet> {
    const EDGE: Colour = [65, 66, 82, 255];
    let inside = |x: i32, y: i32| {
        let outside = if sign > 0. { 9 - x } else { x };
        (0..10).contains(&x)
            && (0..20).contains(&y)
            && outside + y / 2 >= 3
            && outside + 2 * (19 - y) >= 6
    };
    let mut faces = Vec::new();
    for side in [0, 1] {
        faces.extend(wing.sheets(side, [0., 0., 10., 20.], false, |i, j| {
            let x = if side == 0 { i } else { 9 - i } as i32;
            let y = j as i32;
            if !inside(x, y) {
                return None;
            }
            Some(if !inside(x - 1, y) || !inside(x + 1, y) || y == 0 {
                EDGE
            } else {
                [116, 119, 141, 255]
            })
        }));
    }
    for (side, dx, dy) in [(2, -1, 0), (3, 1, 0), (4, 0, -1), (5, 0, 1)] {
        let mut pieces = Vec::new();
        for y in 0..20 {
            for x in 0..10 {
                if !inside(x, y) || inside(x + dx, y + dy) {
                    continue;
                }
                let u = x + dx.max(0);
                let v = y + dy.max(0);
                let at = |face, u: i32, v: i32| {
                    let right = u as f32 / 10.;
                    wing.point(
                        face,
                        if face == 0 { right } else { 1. - right },
                        v as f32 / 20.,
                        false,
                    )
                };
                let (r, b) = (u + dy.abs(), v + dx.abs());
                pieces.push([at(0, u, v), at(0, r, b), at(1, r, b), at(1, u, v)]);
            }
        }
        faces.push(Sheet {
            out: wing.way(WAYS[side][2]),
            colour: EDGE,
            pieces,
        });
    }
    faces
}

impl Dressed {
    pub fn new(skin: &RgbaImage, slim: bool, cape: Option<&RgbaImage>) -> Dressed {
        let arm = if slim { 3. } else { 4. };
        // The outer layer stands out as much, but for the sides named: the same
        // on limbs that meet, or a sliver of one shows past the other.
        let grown = |by: f32, none: &[usize]| {
            std::array::from_fn(|side| if none.contains(&side) { 0. } else { by })
        };
        let solid = |least: Point, most: Point, grown| Solid {
            least,
            most,
            grown,
            joint: None,
        };
        let hung = |x: f32, side: f32, solid: Solid| Solid {
            joint: Some(Joint {
                at: [x, 22., 0.],
                back: 0.,
                side,
            }),
            ..solid
        };
        let leg = [
            solid([-4., 0., -2.], [0., 12., 2.], grown(0.25, &[3, 4])),
            solid([0., 0., -2.], [4., 12., 2.], grown(0.25, &[2, 4])),
        ];
        let arms = [
            solid([-4. - arm, 12., -2.], [-4., 24., 2.], grown(0.25, &[3, 4])),
            solid([4., 12., -2.], [4. + arm, 24., 2.], grown(0.25, &[2, 4])),
        ];
        let [left, right] = arms;
        let body = solid([-4., 12., -2.], [4., 24., 2.], grown(0.25, &[2, 3, 4, 5]));
        let head = solid([-4., 24., -4.], [4., 32., 4.], [0.5; 6]);
        Dressed {
            head: head.limb(skin, [0., 0.], [32., 0.]),
            body: body.limb(skin, [16., 16.], [16., 32.]),
            arms: [
                hung(-5., -0.05, left).limb(skin, [40., 16.], [40., 32.]),
                hung(5., 0.05, right).limb(skin, [32., 48.], [48., 48.]),
            ],
            legs: [
                leg[0].limb(skin, [0., 16.], [0., 32.]),
                leg[1].limb(skin, [16., 48.], [0., 48.]),
            ],
            rigid: false,
            cape: cape.map(|cape| {
                let solid = solid([-5., 8., -3.65], [5., 24., -2.65], [0.; 6]);
                let mut parts = opened([0., 0.], solid.size());
                // Its outside is behind.
                parts.swap(0, 1);
                let sides = parts.into_iter().enumerate().flat_map(|(side, part)| {
                    solid.sheets(side, part, false, |i, j| {
                        let at = (part[0] as u32 + i, part[1] as u32 + j);
                        Some(cape.get_pixel(at.0, at.1).0).filter(|colour| colour[3] >= 25)
                    })
                });
                Limb {
                    sides: sides.collect(),
                    ..Limb::default()
                }
            }),
        }
    }

    /// Preview only. Folded wings share the cape attachment, with the two
    /// halves mirrored. Older capes without wing pixels use a neutral cloth.
    pub fn with_elytra(mut self, cape: Option<&RgbaImage>) -> Self {
        let mut wings = Limb::default();
        // The two boxes meet at the centre of the back. Clip their
        // intersecting faces there before grouping them for the painter.
        let parts = opened([22., 0.], [10., 20., 2.]);
        let cloth = cape.filter(|image| {
            (2..22).any(|y| {
                (24..34)
                    .chain(36..46)
                    .any(|x| image.get_pixel(x, y)[3] >= 25)
            })
        });
        for sign in [-1., 1.] {
            let wing = Solid {
                least: [-5., 5., if cloth.is_some() { -4.7 } else { -3.6 }],
                most: [5., 25., -1.6],
                joint: Some(Joint {
                    at: [sign * 5., 25., -1.6],
                    side: sign * std::f32::consts::PI / 12.,
                    back: 0.155,
                }),
                grown: [0.; 6],
            };
            let mut faces = Vec::new();
            if let Some(image) = cloth {
                for (texture, part) in parts.into_iter().enumerate() {
                    let side = if sign < 0. && matches!(texture, 2 | 3) {
                        5 - texture
                    } else {
                        texture
                    };
                    faces.extend(wing.sheets(side, part, false, |i, j| {
                        let i = if (sign < 0.) != (side == 5) {
                            part[2] as u32 - 1 - i
                        } else {
                            i
                        };
                        let j = if side == 5 { 1 - j } else { j };
                        let colour = image.get_pixel(part[0] as u32 + i, part[1] as u32 + j).0;
                        (colour[3] >= 25).then_some(colour)
                    }));
                }
            } else {
                faces = plain_wing(&wing, sign);
            }
            for mut face in faces {
                face.pieces = face
                    .pieces
                    .into_iter()
                    .flat_map(|quad| half_wing(quad, sign))
                    .collect();
                if !face.pieces.is_empty() {
                    // Wing textures often leave the inner face empty.
                    // Paint both sides, as for transparent skin overlays.
                    wings.tops.push(face);
                }
            }
        }
        self.rigid = true;
        self.cape = Some(wings);
        self
    }

    /// Everything seen of it in `wide` by `tall`, the farthest first: pieces
    /// of one colour at a time.
    pub fn show(&self, pose: Pose, wide: f32, tall: f32, mut piece: impl FnMut(Colour, &[Piece])) {
        let view = View::new(pose, wide, tall);
        let hung = View {
            hangs: Some(Joint {
                at: NECK,
                back: pose.lift,
                side: pose.roll,
            }),
            ..view
        };
        // Where it's looked at from says what's nearer at each joint.
        let [x, y, z] = view.from;
        let ([left, right], [one, other]) = (&self.arms, &self.legs);
        let legs = if x > 0. { [one, other] } else { [other, one] };
        let mut order: Vec<(&Limb, &View)> = Vec::with_capacity(8);
        let mut add = |now: bool, limb| order.extend(now.then_some((limb, &view)));
        add(y <= 0., &self.head);
        add(x >= 0., left);
        add(x <= 0., right);
        add(y <= 0., &self.body);
        for leg in legs {
            add(true, leg);
        }
        add(y > 0., &self.body);
        add(x < 0., left);
        add(x > 0., right);
        add(y > 0., &self.head);
        if let Some(cape) = &self.cape {
            // Behind all of it, but for the head above it.
            let at = match (z <= 0., y > 0.) {
                (false, true) => 0,
                (false, false) => 1,
                (true, true) => order.len() - 1,
                (true, false) => order.len(),
            };
            order.insert(at, (cape, if self.rigid { &view } else { &hung }));
        }
        let mut pieces = Vec::new();
        for (limb, view) in order {
            limb.show(view, &mut pieces, &mut piece);
        }
    }

    /// A picture of it, `wide` by `tall`.
    pub fn draw(&self, pose: Pose, wide: u32, tall: u32) -> RgbaImage {
        let (w, h) = (
            (wide as usize * FINER) as u32,
            (tall as usize * FINER) as u32,
        );
        let mut fine = RgbaImage::new(w, h);
        self.show(pose, w as f32, h as f32, |colour, pieces| {
            for piece in pieces {
                fill(&mut fine, piece, colour);
            }
        });
        let most = (FINER * FINER) as u32;
        RgbaImage::from_fn(wide, tall, |x, y| {
            let mut sum = [0u32; 4];
            for (i, j) in (0..FINER as u32).flat_map(|i| (0..FINER as u32).map(move |j| (i, j))) {
                let part = fine.get_pixel(x * FINER as u32 + i, y * FINER as u32 + j).0;
                let clear = u32::from(part[3]);
                for (sum, part) in sum.iter_mut().zip([part[0], part[1], part[2], 1]) {
                    *sum += u32::from(part) * clear;
                }
            }
            let clear = sum[3].max(1);
            let part = |at: usize| ((sum[at] + clear / 2) / clear) as u8;
            Rgba([part(0), part(1), part(2), (sum[3] / most) as u8])
        })
    }
}

impl Limb {
    fn show(&self, view: &View, pieces: &mut Vec<Piece>, piece: &mut impl FnMut(Colour, &[Piece])) {
        let mut sheets = |sheets: &[Sheet], back: bool, piece: &mut dyn FnMut(Colour, &[Piece])| {
            for sheet in sheets {
                let light = view.light(sheet.out);
                if light.is_none() == back {
                    let light = light.unwrap_or_else(|| view.lights(sheet.out));
                    pieces.clear();
                    let placed = sheet.pieces.iter();
                    pieces.extend(placed.map(|corners| corners.map(|at| view.place(at))));
                    piece(lit(sheet.colour, light), pieces);
                }
            }
        };
        // The outer box is two-sided. Its far edges can show through
        // transparent texels around the silhouette, but never through skin.
        sheets(&self.tops, true, piece);
        sheets(&self.sides, false, piece);
        sheets(&self.tops, false, piece);
    }
}

fn lit([red, green, blue, clear]: Colour, light: f32) -> Colour {
    let part = |part: u8| (f32::from(part) * light).min(255.) as u8;
    [part(red), part(green), part(blue), clear]
}

/// Fills a piece of a picture.
fn fill(picture: &mut RgbaImage, piece: &Piece, colour: Colour) {
    let most = |k: usize| piece.iter().map(|at| at[k]).fold(f32::MIN, f32::max);
    let least = |k: usize| piece.iter().map(|at| at[k]).fold(f32::MAX, f32::min);
    let rows = (least(1) - 0.5).ceil().max(0.)..(most(1) - 0.5).ceil().min(picture.height() as f32);
    for y in rows.start as u32..rows.end.max(0.) as u32 {
        let down = y as f32 + 0.5;
        // Where the row goes in and out of it.
        let (mut from, mut to) = (f32::MAX, f32::MIN);
        for at in 0..4 {
            let ([px, py], [qx, qy]) = (piece[at], piece[(at + 1) % 4]);
            if (py <= down) != (qy <= down) {
                let x = px + (qx - px) * (down - py) / (qy - py);
                (from, to) = (from.min(x), to.max(x));
            }
        }
        let from = (from - 0.5).ceil().max(0.) as u32;
        for x in from..(to - 0.5).ceil().clamp(0., picture.width() as f32) as u32 {
            image::Pixel::blend(picture.get_pixel_mut(x, y), &Rgba(colour));
        }
    }
}

/// How the world falls on the picture.
#[derive(Clone, Copy)]
struct View {
    /// Pixels to a unit, at the figure's middle.
    unit: f32,
    middle: [f32; 2],
    /// The sine and cosine of each.
    yaw: (f32, f32),
    pitch: (f32, f32),
    /// Unit direction from the figure towards the viewer.
    from: Point,
    /// What all of it hangs from, for a cape.
    hangs: Option<Joint>,
}

// Orthographic projection keeps parallel voxel edges parallel at every
// angle. Visibility, draw order and the ground shadow use the same rays.
impl View {
    fn new(pose: Pose, wide: f32, tall: f32) -> View {
        let (yaw, pitch) = (pose.yaw.sin_cos(), pose.pitch.sin_cos());
        View {
            unit: (tall / pose.tall).min(wide / pose.wide) / 2.,
            middle: [wide / 2., tall / 2.],
            yaw,
            pitch,
            from: [-pitch.1 * yaw.0, pitch.0, pitch.1 * yaw.1],
            hangs: None,
        }
    }

    fn turn(&self, [x, y, z]: Point) -> Point {
        let (sin, cos) = self.yaw;
        let (x, z) = (x * cos + z * sin, z * cos - x * sin);
        let (sin, cos) = self.pitch;
        [x, y * cos - z * sin, y * sin + z * cos]
    }

    /// Where a point is in the picture.
    fn place(&self, at: Point) -> [f32; 2] {
        let [x, y, z] = self.hangs.map_or(at, |joint| {
            let [x, y, z] = joint.place(at);
            // Swung hard, a cape's top would come up into the head, and be
            // drawn over it. It stays under where the two meet.
            [x, y.min(joint.at[1]), z]
        });
        let [x, y, _] = self.turn([x, y - 16., z]);
        [
            self.middle[0] + x * self.unit,
            self.middle[1] - y * self.unit,
        ]
    }

    /// How much light falls on a side, if it's seen from its front.
    fn light(&self, out: Point) -> Option<f32> {
        let out = self.hangs.map_or(out, |joint| joint.turn(out));
        (self.turn(out)[2] > 0.).then(|| self.lights(out))
    }

    /// How much light falls on what faces this way.
    fn lights(&self, out: Point) -> f32 {
        let [x, y, z] = self.turn(out);
        // Never more than its own colour: a pale one would go white.
        (0.69 + 0.28 * (x * -0.36 + y * 0.7 + z * 0.52).max(0.)).min(1.)
    }
}

/// The shadow under a figure shown in `wide` by `tall`: a small picture of it,
/// to be stretched over this much of it, across and down.
pub fn shadow(pose: Pose, wide: f32, tall: f32) -> Option<(RgbaImage, [Range<f32>; 2])> {
    let view = View::new(pose, wide, tall);
    // Gone once it's looked at from under the ground.
    let strength = 0.5 * (pose.pitch.sin() / TILT.sin()).min(1.);
    if strength <= 0. {
        return None;
    }
    let mut ends = [f32::MAX..f32::MIN, f32::MAX..f32::MIN];
    // A box round it: it reaches 13 to its sides and 10 before it.
    for (x, z) in [(-13., -10.), (13., -10.), (13., 10.), (-13., 10.)] {
        let at = view.place([x, -0.05, z]);
        for (end, at) in ends.iter_mut().zip(at) {
            *end = end.start.min(at)..end.end.max(at);
        }
    }
    let [across, down] = &ends;
    const SIZE: (u32, u32) = (48, 24);
    let picture = RgbaImage::from_fn(SIZE.0, SIZE.1, |x, y| {
        let part = |at: u32, of: u32, on: &Range<f32>| {
            on.start + (on.end - on.start) * (at as f32 + 0.5) / of as f32
        };
        let dark = strength * view.shade(part(x, SIZE.0, across), part(y, SIZE.1, down));
        Rgba([0, 0, 0, (dark * 255.).round() as u8])
    });
    Some((picture, ends))
}

impl View {
    /// How much of the shadow is under a point of the picture, up to 1.
    fn shade(&self, x: f32, y: f32) -> f32 {
        // Invert the orthographic projection on the plane just below the feet.
        let (sin, cos) = self.pitch;
        let across = (x - self.middle[0]) / self.unit;
        let ahead = ((y - self.middle[1]) / self.unit - 16.05 * cos) / sin;
        let (sin, cos) = self.yaw;
        let (x, z) = (across * cos - ahead * sin, ahead * cos + across * sin);
        let far = (x / 13.).hypot(z / 10.);
        (1. - far).max(0.).powf(1.6)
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
    /// At rest, facing the front.
    pub fn new() -> Turning {
        Turning {
            yaw: FRONT,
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
        }
    }

    /// Turns it to its front, or its back.
    pub fn face(&mut self, back: bool) {
        let to = if back { BACK } else { FRONT };
        // The short way round.
        self.goal = Some(to + ((self.yaw - to) / TAU).round() * TAU);
        self.tilt = TILT;
    }

    /// Look slightly upward at the fold, keeping both tips in view.
    pub fn face_wings(&mut self) {
        self.face(true);
        self.tilt = -0.115;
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
        let drawn = Dressed::new(&skin(), false, None).draw(pose, 100, 160);
        // The head's middle: 12 above the figure's.
        drawn.get_pixel(50, 80 - 46).0
    }

    #[test]
    fn a_level_face_stays_square_in_both_previews() {
        for pose in [Turning::new().pose(), Pose::small()] {
            let view = View::new(Pose { yaw: 0., ..pose }, 300., 500.);
            let [left, top] = view.place([-4., 32., 4.]);
            let [right, bottom] = view.place([4., 24., 4.]);
            let width = right - left;
            let height = bottom - top;
            assert!((width / height - 1.).abs() < 0.003);
            let waist = view.place([4., 16., 2.])[0] - view.place([-4., 16., 2.])[0];
            assert!((width / waist - 1.).abs() < 0.02);
        }
    }

    #[test]
    fn tilted_head_keeps_equal_parallel_edges() {
        for pitch in [-0.45, 0., 0.8] {
            let view = View::new(
                Pose {
                    yaw: 0.62,
                    pitch,
                    ..Pose::small()
                },
                340.,
                520.,
            );
            let edge = |y, z| {
                let [x, y0] = view.place([-4., y, z]);
                let [u, v] = view.place([4., y, z]);
                (u - x, v - y0)
            };
            let (x, y) = edge(24., 4.);
            let (u, v) = edge(32., -4.);
            assert!((u - x).abs() < 0.001 && (v - y).abs() < 0.001);
        }
    }

    #[test]
    fn its_face_is_in_front() {
        let [red, green, blue, alpha] = face_of(0.);
        assert!(
            red > 200 && green == 0 && blue == 0 && alpha == 255,
            "{red}"
        );
        let [red, _, blue, _] = face_of(PI);
        assert!(blue > 100 && red == 0);
    }

    #[test]
    fn folded_wings_use_the_atlas_without_filling_its_holes() {
        let mut atlas = RgbaImage::new(64, 32);
        atlas.put_pixel(36, 2, Rgba([201, 40, 30, 255]));
        atlas.put_pixel(45, 21, Rgba([50, 200, 60, 255]));
        let model = Dressed::new(&skin(), false, None).with_elytra(Some(&atlas));
        let wings = model.cape.as_ref().unwrap();
        assert_eq!(wings.tops.len(), 4);
        for sheet in &wings.tops {
            // Clipping a single texel across the seam may split it into
            // a quad and a triangle. Neither extends into transparent cloth.
            assert!((1..=2).contains(&sheet.pieces.len()));
            let points = sheet.pieces.iter().flatten();
            let first = sheet.pieces[0][0];
            for p in points {
                let distance = (0..3).map(|i| (p[i] - first[i]).powi(2)).sum::<f32>();
                assert!(distance <= 2.4);
            }
        }
        let pose = Pose {
            yaw: PI,
            ..Pose::small()
        };
        assert_eq!(
            model.draw(pose, 180, 200),
            model.draw(
                Pose {
                    lift: 0.65,
                    roll: 0.2,
                    ..pose
                },
                180,
                200
            )
        );
    }

    #[test]
    fn wings_meet_at_the_spine_without_crossing() {
        let atlas = RgbaImage::from_pixel(64, 32, Rgba([200, 20, 100, 255]));
        let model = Dressed::new(&skin(), false, None).with_elytra(Some(&atlas));
        let mut seam = [false; 2];
        let mut reach = [0f32; 2];
        for sheet in &model.cape.as_ref().unwrap().tops {
            for piece in &sheet.pieces {
                let low = piece.iter().map(|p| p[0]).fold(f32::MAX, f32::min);
                let high = piece.iter().map(|p| p[0]).fold(f32::MIN, f32::max);
                assert!(low >= 0. || high <= 0.);
                let side = usize::from(high > 0.);
                if sheet.out[2] < -0.9 {
                    seam[side] |= piece.iter().any(|p| p[0] == 0. && p[1] > 20.);
                    reach[side] = reach[side].max(low.abs().max(high.abs()));
                }
            }
        }
        assert_eq!(seam, [true, true]);
        assert!((reach[0] - reach[1]).abs() < 0.01 && reach[0] > 9.9);
    }

    #[test]
    fn a_wing_with_only_outer_cloth_stays_visible_in_profile() {
        let mut atlas = RgbaImage::new(64, 32);
        for y in 2..22 {
            for x in 36..46 {
                atlas.put_pixel(x, y, Rgba([255, 0, 255, 255]));
            }
        }
        let model = Dressed::new(&skin(), false, None).with_elytra(Some(&atlas));
        for yaw in [PI / 2., -PI / 2.] {
            let image = model.draw(
                Pose {
                    yaw,
                    pitch: 0.,
                    ..Pose::small()
                },
                330,
                480,
            );
            let rows = image
                .rows()
                .filter(|row| row.clone().any(|p| p[0] > 80 && p[2] > 80 && p[1] == 0))
                .count();
            assert!(rows > 200, "only {rows} rows of cloth visible at {yaw}");
        }
    }

    #[test]
    fn plain_wings_have_a_connected_profile_on_both_sides() {
        let mut model = Dressed::new(&skin(), true, None).with_elytra(None);
        model.head = Limb::default();
        model.body = Limb::default();
        model.arms = Default::default();
        model.legs = Default::default();
        for yaw in [PI / 2., -PI / 2.] {
            let image = model.draw(
                Pose {
                    yaw,
                    pitch: 0.,
                    ..Pose::small()
                },
                330,
                480,
            );
            let mut checked = 0;
            for row in image.rows() {
                let covered: Vec<_> = row.map(|p| p[3] > 100).collect();
                if let Some(left) = covered.iter().position(|&p| p) {
                    let right = covered.iter().rposition(|&p| p).unwrap();
                    assert!(
                        covered[left..=right].iter().all(|&p| p),
                        "split at row {checked}"
                    );
                    checked += 1;
                }
            }
            assert!(checked > 200);
        }
    }

    #[test]
    fn wings_show_in_the_preview_even_without_a_cape() {
        let pose = Pose {
            yaw: PI,
            wide: 16.,
            ..Pose::small()
        };
        let plain = Dressed::new(&skin(), false, None);
        let before = plain.draw(pose, 180, 200);
        let wings = plain.with_elytra(None).draw(pose, 180, 200);
        assert!(
            wings
                .pixels()
                .zip(before.pixels())
                .filter(|(a, b)| a != b)
                .count()
                > 500
        );
    }

    #[test]
    fn its_cape_hangs_behind() {
        let cape = RgbaImage::from_pixel(64, 32, Rgba([255, 255, 255, 255]));
        let drawn = |yaw: f32| {
            let pose = Pose {
                yaw,
                ..Pose::small()
            };
            let drawn = Dressed::new(&skin(), true, Some(&cape)).draw(pose, 100, 160);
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
    fn its_cape_never_shows_through_its_neck() {
        let cape = RgbaImage::from_pixel(64, 32, Rgba([255, 0, 255, 255]));
        let dressed = Dressed::new(&skin(), false, Some(&cape));
        let seen = |[red, green, blue, _]: [u8; 4]| red > 60 && blue > 60 && green == 0;
        for (roll, pitch) in [-0.3, 0., 0.3]
            .into_iter()
            .flat_map(|roll| (-10..=8).map(move |at| (roll, at as f32 / 20.)))
        {
            let pose = Pose {
                yaw: 0.,
                pitch,
                lift: 0.65,
                roll,
                tall: 21.,
                wide: 13.5,
            };
            let drawn = dressed.draw(pose, 270, 420);
            // As wide as its neck, from the top of its head to its feet.
            for (x, y) in (100..170).flat_map(|x| (0..330).map(move |y| (x, y))) {
                let at = drawn.get_pixel(x, y).0;
                assert!(!seen(at), "at {x}, {y}, leant {roll}, from {pitch}");
            }
        }
    }

    #[test]
    fn a_pale_skin_keeps_its_colour() {
        let pale = RgbaImage::from_fn(64, 64, |x, y| match (x, y) {
            (32.., 0..16) | (_, 32..48) | (0..16, 48..) | (48.., 48..) => Rgba([0; 4]),
            _ => Rgba([250, 220, 190, 255]),
        });
        let dressed = Dressed::new(&pale, true, None);
        for (yaw, pitch) in (0..60).map(|at| (at as f32 / 9., (at % 14) as f32 / 10. - 0.5)) {
            let pose = Pose {
                yaw,
                pitch,
                ..Pose::small()
            };
            dressed.show(pose, 100., 160., |[red, green, blue, _], _| {
                let (red, green, blue) = (f32::from(red), f32::from(green), f32::from(blue));
                assert!((green / red - 0.88).abs() < 0.02 && (blue / red - 0.76).abs() < 0.02);
            });
        }
    }

    #[test]
    fn the_overlay_is_a_thin_sheet_with_the_whole_base_behind_it() {
        let mut skin = RgbaImage::new(64, 64);
        skin.put_pixel(8, 8, Rgba([201, 23, 45, 255]));
        skin.put_pixel(40, 8, Rgba([80, 40, 20, 255]));
        skin.put_pixel(20, 36, Rgba([12, 34, 56, 110]));
        for slim in [true, false] {
            let figure = Dressed::new(&skin, slim, None);
            let head = figure.head;
            assert!(head.sides.iter().any(|s| s.colour == [201, 23, 45, 255]));
            for (part, depth, alpha) in [(head, 4.5, 255), (figure.body, 2.25, 110)] {
                assert_eq!(part.tops.len(), 1);
                assert_eq!(part.tops[0].colour[3], alpha);
                assert!(part.tops[0].pieces[0].iter().all(|point| point[2] == depth));
            }
        }
    }

    #[test]
    fn its_pixels_go_under_each_other_where_they_meet() {
        // Half its face is dark, so that goes under all of it. The other half
        // is pale, each pixel its own shade.
        let face = RgbaImage::from_fn(64, 64, |x, y| match (x, y) {
            (8..12, 8..16) => Rgba([200 + (x + 4 * y) as u8 % 32, 255, 255, 255]),
            (12..16, 8..16) if (x + y) % 2 == 0 => Rgba([0, 0, 0, 255]),
            (0..32, 0..16) => Rgba([60, 60, 60, 255]),
            _ => Rgba([0; 4]),
        });
        let head = Dressed::new(&face, false, None).head;
        let front = head.sides.iter().filter(|sheet| sheet.out == [0., 0., 1.]);
        let pale: Vec<_> = front.filter(|sheet| sheet.colour[1] == 255).collect();
        // The graphics card leaves gaps between pieces that only touch: where
        // two pixels meet, each reaches past the other's edge.
        for (x, y) in (1..4).flat_map(|x| (0..8).map(move |y| (x as f32 - 4., y as f32 + 24.5))) {
            let over = |x: f32| {
                let pieces = pale.iter().flat_map(|sheet| &sheet.pieces);
                let reach = |piece: &&[Point; 4], k: usize, at: f32| {
                    let least = piece
                        .iter()
                        .map(|corner| corner[k])
                        .fold(f32::MAX, f32::min);
                    let most = piece
                        .iter()
                        .map(|corner| corner[k])
                        .fold(f32::MIN, f32::max);
                    (least..most).contains(&at)
                };
                pieces
                    .filter(|piece| reach(piece, 0, x) && reach(piece, 1, y))
                    .count()
            };
            assert_eq!((over(x - 0.02), over(x + 0.02)), (2, 2), "at {x}, {y}");
        }
    }

    #[test]
    fn it_comes_to_rest() {
        let mut turning = Turning::new();
        assert!(!turning.step(1. / 60., true), "it's at rest from the first");
        turning.face(true);
        assert!(turning.step(1. / 60., true));
        turning.face(false);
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
