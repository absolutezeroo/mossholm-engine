//! Where a wide course meets the sea it may part in several arms, each on a tongue of low land of its own
//! (`docs/specs/geography.md` mechanism 7): a fan.
//!
//! The arms leave the coast to both sides of the way their course had, and end in the open sea. All of it is at the
//! sea level, where nothing ever stands over what is beside it: no cell of a fan can flow. The land is
//! raised first, then the arms are dug in it as any course is, so none is ever shut in.
//!
//! An arm that would end on land, in a pond, or too near the courses of another mouth, a hollow or a pool is left out; with too few
//! of them the fan is tried smaller, then not at all: the mouth is then as wide as its course.

use game_content::worldgen::{CourseMouth, FieldGraph};

use super::heads::{COMPASS, Draws, beside};
use super::taken::{Taken, systems};
use super::{Courses, Reach};
use crate::fields::Program;
use crate::hash;

/// The widest an arm leaves the way of its course: the tangent of 55 degrees.
const WIDEST: f32 = 1.43;
/// Straight pieces half an arm is measured by.
const PIECES: usize = 8;
/// Blocks along which the land of a fan comes down by one, and how deep it goes on so before it falls.
const SLOPE: f32 = 3.0;
const SHELF: f32 = 8.0;
/// How far past where it stands over the sea that land may still be felt.
const TALUS: f32 = 110.0;
/// How much its shore strays, of how wide it is, and over how many blocks.
const SWAY: f32 = 0.2;
const SWAY_CELL: i32 = 32;
/// Blocks an arm goes on past its land, and the sea that must be open past it.
const PAST: f32 = 24.0;

/// A course in several arms.
#[derive(Clone, PartialEq, Debug)]
pub struct Fan {
    /// Where the last reach of its course begins.
    pub node: u32,
    /// Its kind, by its place in the order they are tried ([`game_content::worldgen::course_mouths`]).
    pub kind: usize,
    /// Where the arms part: where its course comes to the sea.
    pub x: i32,
    pub z: i32,
    /// How wide its course is.
    pub width: f32,
    pub arms: Box<[Arm]>,
    /// How far its land goes on each side of an arm, and how high it stands over the sea.
    spread: f32,
    rise: f32,
    /// Of its shore.
    seed: u64,
}

/// From where a fan parts to the open sea.
#[derive(Clone, PartialEq, Debug)]
pub struct Arm {
    /// Two bends, each from its start through the corner it is pulled to; the second starts where the first
    /// ends.
    pub points: [(i32, i32); 5],
    pub width: f32,
    /// In its middle.
    pub depth: f32,
    /// The line its land is laid along, in blocks from where the fan parts.
    land: Box<[Piece]>,
    /// The least and the most of that line along x, then along z: what is far from them is far from it.
    span: [(f32, f32); 2],
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct Piece {
    from: (f32, f32),
    by: (f32, f32),
}

/// A kind of mouth, ready to be tried.
pub(super) struct Kind {
    salt: u64,
    says: CourseMouth,
    mask: Option<Program<1>>,
}

impl Kind {
    /// `None` with a field that does not exist (a validated file has none).
    pub(super) fn new(seed: u64, graph: &FieldGraph, mouth: &CourseMouth) -> Option<Self> {
        let mask = match &mouth.mask {
            Some(mask) => Some(Program::new(seed, graph, [graph.field(mask)?])),
            None => None,
        };
        Some(Self {
            salt: hash::salt(&mouth.name),
            says: mouth.clone(),
            mask,
        })
    }
}

/// What the fans are laid on.
pub(super) struct Coast<'a> {
    pub(super) seed: u64,
    pub(super) courses: &'a Courses,
    /// Left between a fan and what else shapes the land.
    pub(super) apart: f32,
    /// Whether there is open sea at each place.
    pub(super) sea: &'a dyn Fn(&[(i32, i32)]) -> Vec<bool>,
}

/// The fans of the widest courses first, each of the first of `kinds` that suits its mouth.
pub(super) fn fans(kinds: &[Kind], coast: &Coast<'_>) -> Box<[Fan]> {
    let systems = systems(coast.courses);
    let mut taken = Taken::of(coast.courses);
    let mut mouths: Vec<&Reach> = coast.courses.reaches().iter().collect();
    mouths.retain(|reach| reach.to.outlet);
    mouths.sort_by(|a, b| {
        let widest = b.from.width.total_cmp(&a.from.width);
        widest.then(a.from.node.cmp(&b.from.node))
    });
    let mut found = Vec::new();
    for reach in mouths {
        let system = systems
            .get(&reach.from.node)
            .copied()
            .unwrap_or(reach.from.node);
        let Some(fan) = kinds
            .iter()
            .enumerate()
            .find_map(|(i, kind)| kind.fan(i, reach, system, coast, &taken))
        else {
            continue;
        };
        for (from, to) in fan.lines() {
            taken.add(from, to, fan.half(), system);
        }
        found.push(fan);
    }
    found.into()
}

impl Kind {
    fn fan(
        &self,
        kind: usize,
        reach: &Reach,
        system: u32,
        coast: &Coast<'_>,
        taken: &Taken,
    ) -> Option<Fan> {
        let (from, says) = (&reach.from, &self.says);
        let mut draws = Draws(hash::column(coast.seed, self.salt, from.x, from.z));
        let (chance, size, many) = (draws.next(), draws.next(), draws.next());
        if from.width < says.width_from || chance >= says.chance {
            return None;
        }
        // Where it comes to the sea: the first place under it in the second half of its last reach, where the
        // course lies on the straight line (`channel`), so that it runs into its arms.
        let steps: [(i32, i32); 9] = std::array::from_fn(|i| {
            let along = |a: i32, b: i32| a + (b - a) * (i as i32 + 8) / 16;
            (along(from.x, reach.to.x), along(from.z, reach.to.z))
        });
        let open = (coast.sea)(&steps).into_iter().position(|open| open);
        let (x, z) = open.and_then(|i| steps.get(i).copied())?;
        if let Some(mask) = &self.mask {
            let [value] = mask.at(x, z);
            if value <= 0.0 {
                return None;
            }
        }
        let by = ((reach.to.x - from.x) as f32, (reach.to.z - from.z) as f32);
        let length = (by.0 * by.0 + by.1 * by.1).sqrt().max(1.0);
        let way = (by.0 / length, by.1 / length);
        let (least, most) = says.arms;
        let arms = (least + (many * (most - least + 1) as f32) as u32).min(most);
        let (near, far) = says.reach;
        let largest = near + (far - near) * size;
        [largest, 0.5 * (near + largest), near]
            .into_iter()
            .find_map(|length| {
                let spread = says.spread * length;
                let mut draws = Draws(draws.0);
                let drawn = (0..arms).map(|i| {
                    let turn = (2 * i) as f32 / (arms - 1).max(1) as f32 - 1.0;
                    let loose = 0.6 / arms as f32 * (draws.next() - 0.5);
                    let length = length * (0.85 + 0.15 * draws.next());
                    let bow = 0.2 * length * (draws.next() - 0.5);
                    let width = (says.arm_width * from.width).max(3.0);
                    Arm::new(
                        (x, z),
                        turned(way, WIDEST * (turn + loose)),
                        length,
                        bow,
                        spread,
                        (width, says.depth),
                    )
                });
                let mut fan = Fan {
                    node: from.node,
                    kind,
                    x,
                    z,
                    width: from.width,
                    arms: drawn.collect(),
                    spread,
                    rise: says.rise,
                    seed: hash::splitmix64(self.salt ^ coast.seed),
                };
                let clear = |arm: &Arm| fan.is_clear(arm, system, coast, taken);
                let kept: Vec<Arm> = fan.arms.iter().filter(|arm| clear(arm)).cloned().collect();
                fan.arms = kept.into();
                (fan.arms.len() >= least as usize).then_some(fan)
            })
    }
}

/// A way turned aside by the angle whose tangent is `aside`.
fn turned(way: (f32, f32), aside: f32) -> (f32, f32) {
    let to = (way.0 - way.1 * aside, way.1 + way.0 * aside);
    let length = (to.0 * to.0 + to.1 * to.1).sqrt();
    (to.0 / length, to.1 / length)
}

impl Arm {
    /// From `start`, `length` blocks along `way`, straying by `bow` to one side then to the other; its land
    /// is `spread` wide on each side and ends before it does.
    fn new(
        start: (i32, i32),
        way: (f32, f32),
        length: f32,
        bow: f32,
        spread: f32,
        (width, depth): (f32, f32),
    ) -> Self {
        // Each bend leaves the middle by the line the other comes to it.
        let at = |along: f32, aside: f32| {
            let whole = |v: f32| (v + 0.5).floor() as i32;
            (
                start.0 + whole(way.0 * along - way.1 * aside),
                start.1 + whole(way.1 * along + way.0 * aside),
            )
        };
        let quarter = 0.25 * length;
        let points = [
            start,
            at(quarter, bow),
            at(2.0 * quarter, 0.0),
            at(3.0 * quarter, -bow),
            at(length, 0.0),
        ];
        let mut arm = Self {
            points,
            width,
            depth,
            land: Box::default(),
            span: [(0.0, 0.0); 2],
        };
        let mut left = (length - (1.0 + SWAY) * spread - PAST).max(0.0);
        let own = |p: (i32, i32)| ((p.0 - start.0) as f32, (p.1 - start.1) as f32);
        let mut land = Vec::new();
        for (from, to) in arm.lines() {
            let (from, to) = (own(from), own(to));
            let by = (to.0 - from.0, to.1 - from.1);
            let long = (by.0 * by.0 + by.1 * by.1).sqrt().max(1.0);
            let part = (left / long).min(1.0);
            let by = (by.0 * part, by.1 * part);
            land.push(Piece { from, by });
            left -= long;
            if left <= 0.0 {
                break;
            }
        }
        let span = |axis: fn((f32, f32)) -> f32| {
            let ends = land.iter().map(|piece| (axis(piece.from), axis(piece.by)));
            ends.fold((0.0_f32, 0.0_f32), |(low, high), (from, by)| {
                (low.min(from.min(from + by)), high.max(from.max(from + by)))
            })
        };
        // Every arm starts where the fan parts: 0 is on the line.
        arm.span = [span(|p| p.0), span(|p| p.1)];
        arm.land = land.into();
        arm
    }

    /// The straight lines along it, from where it parts.
    pub(super) fn lines(&self) -> impl Iterator<Item = ((i32, i32), (i32, i32))> + use<> {
        let [a, b, c, d, e] = self.points;
        let places = [[a, b, c], [c, d, e]].into_iter().flat_map(|[a, b, c]| {
            (0..PIECES).map(move |i| {
                let t = i as f32 / PIECES as f32;
                let (q, r) = (2.0 * t * (1.0 - t), t * t);
                // From the first point: small numbers, the same whoever asks.
                let along = |a: i32, b: i32, c: i32| {
                    let of = q * (b - a) as f32 + r * (c - a) as f32;
                    a + (of + 0.5).floor() as i32
                };
                (along(a.0, b.0, c.0), along(a.1, b.1, c.1))
            })
        });
        let places: Vec<(i32, i32)> = places.chain([e]).collect();
        (1..places.len()).filter_map(move |i| Some((*places.get(i - 1)?, *places.get(i)?)))
    }
}

impl Fan {
    /// The straight lines along every arm.
    pub(super) fn lines(&self) -> Vec<((i32, i32), (i32, i32))> {
        self.arms.iter().flat_map(Arm::lines).collect()
    }

    /// The farthest from an arm that its land stands over the sea.
    pub(super) fn land_to(&self) -> f32 {
        (1.0 + SWAY) * self.spread
    }

    /// The farthest from an arm that anything of it is: its land, or its own edge where the arm is the wider.
    pub(super) fn half(&self) -> f32 {
        let widest = self.arms.iter().map(|arm| arm.width).fold(0.0, f32::max);
        self.land_to().max(0.5 * widest)
    }

    /// Whether `arm` ends in the open sea, past the land of all the others, and is away from all that is not
    /// of its system.
    fn is_clear(&self, arm: &Arm, system: u32, coast: &Coast<'_>, taken: &Taken) -> bool {
        let [.., corner, end] = arm.points;
        let by = ((end.0 - corner.0) as f32, (end.1 - corner.1) as f32);
        let long = (by.0 * by.0 + by.1 * by.1).sqrt().max(1.0);
        let past = beside(end, (by.0 / long, by.1 / long), PAST);
        let ends = [end, past];
        if !(coast.sea)(&ends).into_iter().all(|open| open)
            || ends.iter().any(|&(x, z)| self.over(x, z) > -1.0)
        {
            return false;
        }
        // The lines are short: what is between two ends of them is as near as their length.
        let far = self.half() + coast.apart;
        arm.lines().all(|(from, to)| {
            let long = (to.0 - from.0).abs().max((to.1 - from.1).abs());
            let hollow = |at: (i32, i32)| coast.courses.near_hollow(at);
            let mut around = [0.5 * self.half(), self.half()]
                .into_iter()
                .flat_map(|blocks| COMPASS.map(|way| beside(to, way, blocks)));
            taken.is_clear(to, far + long as f32, system) && !hollow(to) && !around.any(hollow)
        })
    }

    /// The first and the last block column its land may reach.
    pub(super) fn reach(&self) -> ((i32, i32), (i32, i32)) {
        let far = (self.land_to() + TALUS).ceil() as i32 + 1;
        let points = self.arms.iter().flat_map(|arm| arm.points);
        points.fold(
            ((self.x, self.z), (self.x, self.z)),
            |(low, high), (x, z)| {
                (
                    (low.0.min(x - far), low.1.min(z - far)),
                    (high.0.max(x + far), high.1.max(z + far)),
                )
            },
        )
    }

    /// How high its land stands over the sea in block column `(x, z)`, negative under it; nothing past
    /// [`Self::reach`], however deep the sea is: a chunk asks only the fans that reach it.
    pub(super) fn over(&self, x: i32, z: i32) -> f32 {
        let p = ((x - self.x) as f32 + 0.5, (z - self.z) as f32 + 0.5);
        // Past that nothing is felt, and a block more than any rounding: an arm as far is not measured.
        let felt = self.land_to() + TALUS;
        let far = felt + 1.0;
        let outside = |at: f32, (low, high): (f32, f32)| at < low - far || at > high + far;
        let near = self.arms.iter().filter(|arm| {
            let [across, along] = arm.span;
            !outside(p.0, across) && !outside(p.1, along)
        });
        let mut nearest = f32::INFINITY;
        for piece in near.flat_map(|arm| &arm.land) {
            let to = (p.0 - piece.from.0, p.1 - piece.from.1);
            let by = piece.by;
            let length2 = (by.0 * by.0 + by.1 * by.1).max(f32::MIN_POSITIVE);
            let t = ((to.0 * by.0 + to.1 * by.1) / length2).clamp(0.0, 1.0);
            let away = (to.0 - by.0 * t, to.1 - by.1 * t);
            nearest = nearest.min(away.0 * away.0 + away.1 * away.1);
        }
        let away = nearest.sqrt();
        if away > felt {
            return f32::NEG_INFINITY;
        }
        let inside = self.spread * (1.0 + SWAY * self.sway(x, z)) - away;
        let high = inside / SLOPE;
        if high < -SHELF {
            // Falls to whatever the sea has there.
            SLOPE * 2.0 * (high + SHELF) - SHELF
        } else {
            high.min(self.rise)
        }
    }

    /// A smooth chance, -1 to 1.
    fn sway(&self, x: i32, z: i32) -> f32 {
        let (column, row) = (x.div_euclid(SWAY_CELL), z.div_euclid(SWAY_CELL));
        let at = |dx: i32, dz: i32| {
            let draw = hash::column(self.seed, self.seed, column + dx, row + dz);
            (draw >> 40) as f32 / (1_u64 << 23) as f32 - 1.0
        };
        let part = |v: i32| {
            let t = (v.rem_euclid(SWAY_CELL) as f32 + 0.5) / SWAY_CELL as f32;
            t * t * (3.0 - 2.0 * t)
        };
        let (u, v) = (part(x), part(z));
        let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
        mix(mix(at(0, 0), at(1, 0), u), mix(at(0, 1), at(1, 1), u), v)
    }
}

#[cfg(test)]
mod tests;
