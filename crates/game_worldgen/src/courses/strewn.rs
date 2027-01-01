//! Pools that no course springs from (`docs/specs/geography.md` mechanism 7): one at most in each square
//! of a grid of its kind, where the land is flat enough and nothing else of the fluid is near.
//!
//! They are laid last, on the land as the courses leave it, and never where the courses changed it
//! (`course_relief`): what a pool is then felt as by the fields would move the land under it.
//!
//! The kinds come one after the other, and the squares of a kind row by row: where two pools would be
//! too near each other the first is there. So a kind changes nothing of those before it.

use std::collections::BTreeMap;

use game_content::worldgen::{CourseHead, CoursePool, FieldGraph};
use game_voxel::WORLD_HALF_EXTENT;

use super::heads::{COMPASS, Draws, beside, lobes};
use super::{BATCH, Courses, LEVEL_PARTS, Pool};
use crate::fields::Program;
use crate::hash;

/// Side of a cell of [`Taken`], in blocks.
const CELL: i32 = 128;
/// Where the land of a pool is read: its middle, half way and its edge.
pub(super) const PLACES: usize = 1 + 2 * COMPASS.len();

/// A kind of pool, ready to be strewn.
pub(super) struct Kind {
    salt: u64,
    cell: i32,
    shape: CourseHead,
    mask: Option<Program<1>>,
}

impl Kind {
    /// `None` with a field that does not exist (a validated file has none).
    pub(super) fn new(seed: u64, graph: &FieldGraph, pool: &CoursePool) -> Option<Self> {
        let mask = match &pool.mask {
            Some(mask) => Some(Program::new(seed, graph, [graph.field(mask)?])),
            None => None,
        };
        Some(Self {
            salt: hash::salt(&pool.name),
            cell: pool.cell as i32,
            shape: pool.as_head(),
            mask,
        })
    }

    /// The middles it tries, each with what is left to draw, in order.
    fn tries(&self, seed: u64) -> Vec<((i32, i32), Draws)> {
        let side = 2 * WORLD_HALF_EXTENT / self.cell;
        let tries = (0..side).flat_map(|row| (0..side).map(move |column| (column, row)));
        let mut tries: Vec<((i32, i32), Draws)> = tries
            .filter_map(|(column, row)| {
                let mut draws = Draws(hash::column(seed, self.salt, column, row));
                if draws.next() >= self.shape.chance {
                    return None;
                }
                let mut along = |cell: i32| {
                    let within = (draws.next() * self.cell as f32) as i32;
                    cell * self.cell - WORLD_HALF_EXTENT + within
                };
                Some(((along(column), along(row)), draws))
            })
            .collect();
        if let Some(mask) = &self.mask {
            let mut allowed = Vec::with_capacity(tries.len());
            for batch in tries.chunks(BATCH) {
                let at = |i: usize| batch.get(i).map(|&(middle, _)| middle).unwrap_or_default();
                let xs: [i32; BATCH] = std::array::from_fn(|i| at(i).0);
                let zs: [i32; BATCH] = std::array::from_fn(|i| at(i).1);
                let [mask] = mask.run(&xs, &zs);
                allowed.extend(mask.iter().take(batch.len()).map(|&value| value > 0.0));
            }
            let mut allowed = allowed.into_iter();
            tries.retain(|_| allowed.next().unwrap_or(false));
        }
        tries
    }
}

/// The pools of `kinds` beside what `courses` holds, `apart` blocks at least from all of it and from one
/// another, over `sea_level`. `land` gives the height of some places, before the courses changed it and
/// after.
pub(super) fn pools(
    kinds: &[Kind],
    seed: u64,
    courses: &Courses,
    apart: f32,
    sea_level: i32,
    land: impl Fn(&[(i32, i32); PLACES]) -> [[f32; 2]; PLACES],
) -> Box<[Pool]> {
    let mut taken = Taken::of(courses);
    let mut found = Vec::new();
    for (i, kind) in kinds.iter().enumerate() {
        for (middle, mut draws) in kind.tries(seed) {
            let (least, most) = kind.shape.radius;
            let radius = least + (most - least) * draws.next();
            let fits = [radius, 0.5 * (least + radius), least]
                .into_iter()
                .find_map(|radius| {
                    let around = |blocks: f32| COMPASS.map(|way| beside(middle, way, blocks));
                    let far = radius + apart;
                    if !taken.is_clear(middle, far) {
                        return None;
                    }
                    let floods = |&(x, z): &(i32, i32)| courses.floods(x, z);
                    if around(radius).iter().chain(&around(far)).any(floods) {
                        return None;
                    }
                    let mut places = [middle; PLACES];
                    let edges = around(0.5 * radius).into_iter().chain(around(radius));
                    for (place, edge) in places.iter_mut().skip(1).zip(edges) {
                        *place = edge;
                    }
                    let heights = land(&places);
                    if heights.iter().any(|[was, is]| (was - is).abs() >= 1.0) {
                        return None;
                    }
                    let heights = heights.map(|[_, is]| is.floor() as i32);
                    let low = heights.into_iter().fold(i32::MAX, i32::min);
                    let high = heights.into_iter().fold(i32::MIN, i32::max);
                    let level = low - 1;
                    (level > sea_level && (high - low) as f32 <= kind.shape.uneven)
                        .then_some((radius, level))
                });
            let Some((radius, level)) = fits else {
                continue;
            };
            taken.add(middle, middle, radius);
            found.push(Pool {
                node: Pool::ALONE,
                kind: i,
                x: middle.0,
                z: middle.1,
                radius,
                level: level * LEVEL_PARTS,
                depth: kind.shape.depth,
                core: kind.shape.core * radius,
                lobes: lobes(&kind.shape, middle, radius, &mut draws),
            });
        }
    }
    found.into()
}

/// What fluid is where, by squares of [`CELL`] blocks: each body in every square it touches.
struct Taken {
    /// From one end to the other, and how far its edge is from that line.
    bodies: Vec<((i32, i32), (i32, i32), f32)>,
    cells: BTreeMap<(i32, i32), Vec<u32>>,
}

/// The squares from `(x0, z0)` to `(x1, z1)`, `far` blocks wider.
fn cells((x0, z0): (i32, i32), (x1, z1): (i32, i32), far: f32) -> impl Iterator<Item = (i32, i32)> {
    let far = far.ceil() as i32 + 1;
    let span =
        move |a: i32, b: i32| (a.min(b) - far).div_euclid(CELL)..=(a.max(b) + far).div_euclid(CELL);
    span(z0, z1).flat_map(move |row| span(x0, x1).map(move |column| (column, row)))
}

impl Taken {
    fn of(courses: &Courses) -> Self {
        let mut taken = Self {
            bodies: Vec::new(),
            cells: BTreeMap::new(),
        };
        for reach in courses.reaches() {
            let half = 0.5 * reach.from.width.max(reach.to.width);
            let (from, to) = (&reach.from, &reach.to);
            taken.add((from.x, from.z), (to.x, to.z), half);
        }
        for pool in courses.pools() {
            taken.add((pool.x, pool.z), (pool.x, pool.z), pool.radius);
        }
        taken
    }

    fn add(&mut self, from: (i32, i32), to: (i32, i32), half: f32) {
        let body = self.bodies.len() as u32;
        self.bodies.push((from, to, half));
        for cell in cells(from, to, half) {
            self.cells.entry(cell).or_default().push(body);
        }
    }

    /// Whether everything is farther than `far` blocks from `middle`, in the world.
    fn is_clear(&self, middle: (i32, i32), far: f32) -> bool {
        let border = WORLD_HALF_EXTENT - far.ceil() as i32 - 1;
        if middle.0.abs() >= border || middle.1.abs() >= border {
            return false;
        }
        // One that is nearer touches a square that `far` around the middle touches too.
        let near = cells(middle, middle, far).filter_map(|cell| self.cells.get(&cell));
        !near.flatten().any(|&body| {
            self.bodies
                .get(body as usize)
                .is_some_and(|&(from, to, half)| super::heads::away(middle, from, to) < far + half)
        })
    }
}

#[cfg(test)]
mod tests;
