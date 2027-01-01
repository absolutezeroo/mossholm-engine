//! What fluid is near any place, for the fields that ask (`game_content::worldgen::CourseValue`,
//! `docs/specs/geography.md` mechanism 5): how far its edge is, how high it stands, how wide the
//! course is and how far its mouth. Found once for the whole world, at the corners of squares of 64
//! blocks, and straight between: for what is drawn in hundreds of blocks. A column's own course is
//! `channel`'s, exact.
//!
//! Each corner takes the nearest of the fluids, handed on from corner to corner in two sweeps over
//! the world; the distance itself is measured each time, never added up.

use game_content::worldgen::{CourseValue, MAX_COURSE_WIDTH, MOUTH_FAR};
use game_voxel::WORLD_HALF_EXTENT;

use super::{Courses, LEVEL_PARTS, Pool, Reach};

/// Blocks between two corners.
const SQUARE: i32 = 64;
/// Corners along the world's side, both ends included.
const CORNERS: usize = (2 * WORLD_HALF_EXTENT / SQUARE) as usize + 1;
/// Values a corner keeps.
const VALUES: usize = CourseValue::ALL.len();
/// The place of [`CourseValue::Mouth`] in it, and the most it grows from a corner to the next, in blocks.
const MOUTH: usize = 3;
const LEAP: u16 = 1024;
/// Parts of a block a corner keeps, and the lowest level it can.
const PARTS: f32 = 4.0;
const LOWEST: f32 = -8192.0;
/// What a corner keeps is so much of each value, in [`CourseValue::ALL`]'s order, and counts from there: exact, powers
/// of two.
const ONE: [f32; VALUES] = [1.0 / PARTS, 1.0 / PARTS, 1.0 / PARTS, 1.0];
const ZERO: [f32; VALUES] = [0.0, LOWEST, 0.0, 0.0];
/// No fluid.
const NONE: u32 = u32::MAX;

/// A piece of course, or a round body of fluid (both ends are then one).
#[derive(Clone, Copy, PartialEq, Debug)]
struct Body {
    from: End,
    to: End,
}

#[derive(Clone, Copy, PartialEq, Debug)]
struct End {
    x: f32,
    z: f32,
    /// From its middle to its edge.
    half: f32,
    level: f32,
    /// What a field reads: 0 for what is no course.
    width: f32,
    mouth: f32,
}

impl Body {
    fn round(x: i32, z: i32, radius: f32, level: i32) -> Self {
        let end = End {
            x: x as f32,
            z: z as f32,
            half: radius,
            level: level as f32 / LEVEL_PARTS as f32,
            width: 0.0,
            mouth: MOUTH_FAR,
        };
        Self { from: end, to: end }
    }

    /// From `(x, z)` to its edge, and where along it that is, 0 to 1.
    fn beside(&self, x: f32, z: f32) -> (f32, f32) {
        let (a, b) = (&self.from, &self.to);
        let by = (b.x - a.x, b.z - a.z);
        let to = (x - a.x, z - a.z);
        let length2 = by.0 * by.0 + by.1 * by.1;
        let along = if length2 > 0.0 {
            ((to.0 * by.0 + to.1 * by.1) / length2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let away = (to.0 - by.0 * along, to.1 - by.1 * along);
        let middle = (away.0 * away.0 + away.1 * away.1).sqrt();
        let half = a.half + (b.half - a.half) * along;
        ((middle - half).max(0.0), along)
    }
}

/// What fluid is near every corner of the world.
pub(super) struct Near {
    /// In [`CourseValue::ALL`]'s order, row by row.
    corners: Box<[[u16; VALUES]]>,
}

/// What there is where no fluid is near.
pub(crate) fn far_from_all(near: u32, sea_level: i32) -> [f32; VALUES] {
    [near as f32, sea_level as f32, 0.0, MOUTH_FAR]
}

impl Near {
    /// The fluids of `courses`, felt as far as `near` blocks.
    pub(super) fn new(courses: &Courses, near: u32, sea_level: i32) -> Self {
        let bodies = bodies(courses, sea_level);
        let mut nearest = vec![(NONE, near as f32); CORNERS * CORNERS];
        // Every corner of the squares a body lies in.
        for (body, i) in bodies.iter().zip(0..) {
            let span = |a: f32, b: f32, half: f32| {
                let corner =
                    |v: f32| ((v as i32 + WORLD_HALF_EXTENT).div_euclid(SQUARE)).max(0) as usize;
                let last = CORNERS - 1;
                corner(a.min(b) - half).min(last)..=(corner(a.max(b) + half) + 1).min(last)
            };
            let half = body.from.half.max(body.to.half);
            let columns = span(body.from.x, body.to.x, half);
            for row in span(body.from.z, body.to.z, half) {
                for column in columns.clone() {
                    offer(&mut nearest, &bodies, (column, row), i);
                }
            }
        }
        // Down then up, each row both ways: a corner has then heard of what lies on every side.
        for row in 0..CORNERS {
            hand_on(&mut nearest, &bodies, row, row.checked_sub(1));
        }
        for row in (0..CORNERS).rev() {
            hand_on(
                &mut nearest,
                &bodies,
                row,
                Some(row + 1).filter(|&row| row < CORNERS),
            );
        }
        let none = far_from_all(near, sea_level);
        let corners = nearest
            .into_iter()
            .enumerate()
            .map(|(i, (body, distance))| {
                let values = bodies.get(body as usize).map_or(none, |body| {
                    let (x, z) = place(i % CORNERS, i / CORNERS);
                    let (_, along) = body.beside(x, z);
                    let mix = |of: fn(&End) -> f32| {
                        let (from, to) = (of(&body.from), of(&body.to));
                        from + (to - from) * along
                    };
                    [
                        distance,
                        mix(|e| e.level),
                        mix(|e| e.width),
                        mix(|e| e.mouth),
                    ]
                });
                kept(values)
            })
            .collect();
        let mut near = Self { corners };
        near.soften_mouths();
        near
    }

    /// Keeps the way to the end from leaping within one square: from a course near its own end to a pool, which
    /// has none, whatever number a field looks for would be crossed right beside the corner, all along the
    /// square's side, as if ruled.
    fn soften_mouths(&mut self) {
        let was: Vec<u16> = self.corners.iter().map(|corner| corner[MOUTH]).collect();
        for (i, corner) in self.corners.iter_mut().enumerate() {
            let (column, row) = (i % CORNERS, i / CORNERS);
            let around = |at: usize| at.saturating_sub(1)..=(at + 1).min(CORNERS - 1);
            let beside = around(row).flat_map(|row| {
                let columns = around(column);
                columns.map(move |column| column + row * CORNERS)
            });
            let least = beside.filter_map(|at| was.get(at)).min();
            let most = least.map_or(u16::MAX, |least| least.saturating_add(LEAP));
            corner[MOUTH] = corner[MOUTH].min(most);
        }
    }

    /// In [`CourseValue::ALL`]'s order, in block column `(x, z)`; outside the world, as at its edge.
    pub(super) fn at(&self, x: i32, z: i32) -> [f32; VALUES] {
        let inside =
            |v: i32| v.clamp(-WORLD_HALF_EXTENT, WORLD_HALF_EXTENT - 1) + WORLD_HALF_EXTENT;
        let (x, z) = (inside(x), inside(z));
        let first = (x / SQUARE) as usize + (z / SQUARE) as usize * CORNERS;
        // Exact: sixty-fourths.
        let part = |v: i32| (v % SQUARE) as f32 / SQUARE as f32;
        let (u, v) = (part(x), part(z));
        // The corner and the one beside it: every column of the world asks, and the two share a line of the cache.
        let pair = |i: usize| match self.corners.get(first + i..first + i + 2) {
            Some(&[a, b]) => mix(read(a), read(b), u),
            _ => ZERO,
        };
        mix(pair(0), pair(CORNERS), v)
    }
}

/// From `from` to `to`, never past either, whatever the rounding. All the values at once: no branch, so that the
/// compiler does them together.
fn mix(from: [f32; VALUES], to: [f32; VALUES], by: f32) -> [f32; VALUES] {
    std::array::from_fn(|value| {
        let (from, to) = (from[value], to[value]);
        let (low, high) = if to < from { (to, from) } else { (from, to) };
        let mixed = from + (to - from) * by;
        let mixed = if mixed < low { low } else { mixed };
        if mixed > high { high } else { mixed }
    })
}

/// The place of corner `(column, row)`.
fn place(column: usize, row: usize) -> (f32, f32) {
    let along = |corner: usize| (corner as i32 * SQUARE - WORLD_HALF_EXTENT) as f32;
    (along(column), along(row))
}

/// Gives the corner at `(column, row)` the body `body` if it is nearer than what it has.
fn offer(nearest: &mut [(u32, f32)], bodies: &[Body], (column, row): (usize, usize), body: u32) {
    let (Some(own), Some(offered)) = (
        nearest.get_mut(column + row * CORNERS),
        bodies.get(body as usize),
    ) else {
        return;
    };
    if own.0 == body {
        return;
    }
    let (x, z) = place(column, row);
    let (distance, _) = offered.beside(x, z);
    if distance < own.1 {
        *own = (body, distance);
    }
}

/// Offers to each corner of `row` what those beside it have, in the row `before` and in its own.
fn hand_on(nearest: &mut [(u32, f32)], bodies: &[Body], row: usize, before: Option<usize>) {
    let has = |nearest: &[(u32, f32)], column: usize, row: usize| {
        nearest
            .get(column + row * CORNERS)
            .map_or(NONE, |own| own.0)
    };
    for column in 0..CORNERS {
        if let Some(before) = before {
            for beside in column.saturating_sub(1)..=(column + 1).min(CORNERS - 1) {
                let body = has(nearest, beside, before);
                offer(nearest, bodies, (column, row), body);
            }
        }
        if let Some(beside) = column.checked_sub(1) {
            let body = has(nearest, beside, row);
            offer(nearest, bodies, (column, row), body);
        }
    }
    for column in (0..CORNERS - 1).rev() {
        let body = has(nearest, column + 1, row);
        offer(nearest, bodies, (column, row), body);
    }
}

/// `values` as a corner keeps them, whole.
fn kept([distance, level, width, mouth]: [f32; VALUES]) -> [u16; VALUES] {
    // Within the type: `as` stops at its ends.
    let parts = |v: f32| (v * PARTS + 0.5) as u16;
    [
        parts(distance),
        parts(level - LOWEST),
        parts(width.min(MAX_COURSE_WIDTH)),
        mouth.min(MOUTH_FAR) as u16,
    ]
}

/// The values of a corner that keeps `kept` of them.
fn read(kept: [u16; VALUES]) -> [f32; VALUES] {
    std::array::from_fn(|value| f32::from(kept[value]) * ONE[value] + ZERO[value])
}

/// Every fluid of `courses`, the same order for the same world.
fn bodies(courses: &Courses, sea_level: i32) -> Vec<Body> {
    // From the sea up: what is below is known.
    let mut to_the_sea = std::collections::BTreeMap::new();
    let mut bodies = Vec::with_capacity(courses.reaches().len() + courses.pools().len());
    for Reach { from, to } in courses.reaches() {
        let by = ((to.x - from.x) as f32, (to.z - from.z) as f32);
        let length = (by.0 * by.0 + by.1 * by.1).sqrt();
        let below = to_the_sea.get(&to.node).copied().unwrap_or(0.0_f32);
        to_the_sea.insert(from.node, below + length);
        let end = |stop: &super::Stop, mouth: f32| End {
            x: stop.x as f32,
            z: stop.z as f32,
            half: 0.5 * stop.width,
            level: stop.level as f32 / LEVEL_PARTS as f32,
            width: stop.width,
            mouth,
        };
        bodies.push(Body {
            from: end(from, below + length),
            to: end(to, below),
        });
    }
    let hollows = courses.hollows().iter();
    bodies.extend(hollows.map(|h| Body::round(h.x, h.z, 0.5 * courses.grid() as f32, h.level)));
    let round = |pool: &Pool| Body::round(pool.x, pool.z, pool.radius, pool.level);
    bodies.extend(courses.pools().iter().map(round));
    bodies.extend(courses.lone_pools().iter().map(round));
    for fan in courses.fans() {
        for arm in &fan.arms {
            let lines: Vec<_> = arm.lines().collect();
            let length = |&(from, to): &((i32, i32), (i32, i32))| {
                let by = ((to.0 - from.0) as f32, (to.1 - from.1) as f32);
                (by.0 * by.0 + by.1 * by.1).sqrt()
            };
            let mut left: f32 = lines.iter().map(length).sum();
            for line in &lines {
                let end = |(x, z): (i32, i32), mouth: f32| End {
                    x: x as f32,
                    z: z as f32,
                    half: 0.5 * arm.width,
                    level: sea_level as f32,
                    // Of the course they are all of: what it makes of its banks does not shrink as it parts.
                    width: fan.width,
                    mouth,
                };
                let below = (left - length(line)).max(0.0);
                bodies.push(Body {
                    from: end(line.0, left),
                    to: end(line.1, below),
                });
                left = below;
            }
        }
    }
    bodies
}

#[cfg(test)]
mod tests;
