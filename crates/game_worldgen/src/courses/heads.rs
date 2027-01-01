//! What courses spring from (`docs/specs/worldgen.md` step R4): a pool dug right upstream of
//! where a course begins, so that none starts from nowhere.
//!
//! The settings list kinds of pools; each beginning takes the first whose chance falls to it and
//! that has room: land that stands near the fluid all around, no other course nor pool close by.
//! A wide one that does not fit is tried smaller, and to both sides, before the next kind is.
//!
//! A course that begins in a hollow springs from the fluid there already.
//!
//! A pool is a round middle with a few lobes and a neck to its course, all within its radius: how
//! many, how wide and how deep is its kind's.

use std::collections::BTreeMap;

use game_content::worldgen::CourseHead;
use game_voxel::WORLD_HALF_EXTENT;

use super::basins::Basins;
use super::{LEVEL_PARTS, Reach, side_of};
use crate::fields::Program;
use crate::hash;

/// Half the square root of 2: the turn from one try to the next, an eighth of a circle.
const EIGHTH: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// The eight directions of the compass, in turn.
pub(super) const COMPASS: [(f32, f32); 8] = [
    (1.0, 0.0),
    (EIGHTH, EIGHTH),
    (0.0, 1.0),
    (-EIGHTH, EIGHTH),
    (-1.0, 0.0),
    (-EIGHTH, -EIGHTH),
    (0.0, -1.0),
    (EIGHTH, -EIGHTH),
];

/// A pool a course springs from.
#[derive(Clone, PartialEq, Debug)]
pub struct Pool {
    /// Where its course begins; [`Self::ALONE`] for a pool without one.
    pub node: u32,
    /// Its kind, by its place in the order they are tried ([`game_content::worldgen::course_heads`]), or laid
    /// ([`game_content::worldgen::course_pools`]) for a pool without a course.
    pub kind: usize,
    /// Its middle.
    pub x: i32,
    pub z: i32,
    /// From its middle to its farthest edge, in blocks.
    pub radius: f32,
    /// Where the fluid stands: as where its course begins.
    pub level: i32,
    /// In its middle.
    pub depth: f32,
    pub(super) core: f32,
    pub(super) lobes: Box<[Lobe]>,
}

impl Pool {
    /// The node of a pool that no course springs from.
    pub const ALONE: u32 = u32::MAX;
}

/// A round end that the middle of a pool stretches to.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Lobe {
    pub(super) x: i32,
    pub(super) z: i32,
    pub(super) radius: f32,
    pub(super) depth: f32,
}

/// What decides where the pools go.
pub(super) struct Heads<'a> {
    /// In the order they are tried.
    pub(super) kinds: &'a [CourseHead],
    /// Of each kind, the field that says where it may be.
    pub(super) masks: &'a [Option<Program<1>>],
    /// Of the world, for these draws alone.
    pub(super) seed: u64,
    pub(super) salt: u64,
    pub(super) grid: u32,
    pub(super) sea_level: i32,
    /// Left between a pool and what else shapes the land.
    pub(super) apart: f32,
}

/// Draws from 0 to 1, one after the other.
pub(super) struct Draws(pub(super) u64);

impl Draws {
    pub(super) fn next(&mut self) -> f32 {
        self.0 = hash::splitmix64(self.0);
        (self.0 >> 40) as f32 / (1_u64 << 24) as f32
    }
}

impl Heads<'_> {
    /// The pools of `reaches`, in the order of the courses they feed, away from the fluid of
    /// `basins`. `ground` gives the height, in whole blocks, of the land under any places.
    pub(super) fn pools(
        &self,
        reaches: &[Reach],
        basins: &Basins,
        ground: impl Fn(&[(i32, i32)]) -> Vec<i32>,
    ) -> Box<[Pool]> {
        if self.kinds.is_empty() {
            return Box::default();
        }
        let from: BTreeMap<u32, &Reach> = reaches.iter().map(|r| (r.from.node, r)).collect();
        let joined: std::collections::BTreeSet<u32> = reaches.iter().map(|r| r.to.node).collect();
        let mut pools: BTreeMap<u32, Pool> = BTreeMap::new();
        let mut order = Vec::new();
        let begins = |r: &&Reach| {
            let hollow = basins.at((r.from.x, r.from.z));
            !joined.contains(&r.from.node) && !hollow.is_some_and(|shore| shore.edge < 0.0)
        };
        for reach in reaches.iter().filter(begins) {
            let level = reach.from.level.div_euclid(LEVEL_PARTS);
            let mut draws = Draws(hash::column(
                self.seed,
                self.salt,
                reach.from.x,
                reach.from.z,
            ));
            let pool = self.kinds.iter().enumerate().find_map(|(kind, head)| {
                // Drawn whatever comes of it: a kind that fits does not move the next ones.
                let (chance, size) = (draws.next(), draws.next());
                let mask = self.masks.get(kind).and_then(Option::as_ref);
                let allowed = || {
                    mask.is_none_or(|mask| {
                        let [value] = mask.at(reach.from.x, reach.from.z);
                        value > 0.0
                    })
                };
                if chance >= head.chance || !allowed() {
                    return None;
                }
                let (least, most) = head.radius;
                let radius = least + (most - least) * size;
                [radius, 0.5 * (least + radius), least]
                    .into_iter()
                    .find_map(|radius| {
                        let middle = self.place(
                            reach,
                            radius,
                            |middle| self.is_clear(middle, radius, reach, &from, &pools, basins),
                            |places| {
                                ground(places).into_iter().all(|height| {
                                    height >= self.sea_level
                                        && (height - level).abs() as f32 <= head.uneven
                                })
                            },
                        )?;
                        Some(Pool {
                            node: reach.from.node,
                            kind,
                            x: middle.0,
                            z: middle.1,
                            radius,
                            level: reach.from.level,
                            depth: head.depth,
                            core: head.core * radius,
                            lobes: lobes(head, middle, radius, &mut draws),
                        })
                    })
            });
            if let Some(pool) = pool {
                order.push(pool.node);
                pools.insert(pool.node, pool);
            }
        }
        order
            .into_iter()
            .filter_map(|node| pools.remove(&node))
            .collect()
    }

    /// The middle of a pool of `radius` whose edge is where `reach` begins: right upstream, or
    /// to one side of it, the first that `clear` and `level` accept.
    fn place(
        &self,
        reach: &Reach,
        radius: f32,
        clear: impl Fn((i32, i32)) -> bool,
        level: impl Fn(&[(i32, i32)]) -> bool,
    ) -> Option<(i32, i32)> {
        let (x, z) = (reach.from.x, reach.from.z);
        let away = ((x - reach.to.x) as f32, (z - reach.to.z) as f32);
        let length = (away.0 * away.0 + away.1 * away.1).sqrt().max(1.0);
        let up = (away.0 / length, away.1 / length);
        let left = (EIGHTH * (up.0 - up.1), EIGHTH * (up.0 + up.1));
        let right = (EIGHTH * (up.0 + up.1), EIGHTH * (up.1 - up.0));
        [up, left, right].into_iter().find_map(|way| {
            let middle = beside((x, z), way, radius);
            let edge = COMPASS.map(|way| beside(middle, way, radius));
            let inside = COMPASS.map(|way| beside(middle, way, 0.5 * radius));
            (clear(middle) && level(&[&[middle], &edge[..], &inside[..]].concat()))
                .then_some(middle)
        })
    }

    /// Whether a pool there is within the world and leaves every course but its own, every pool
    /// and every hollow alone.
    fn is_clear(
        &self,
        middle: (i32, i32),
        radius: f32,
        own: &Reach,
        from: &BTreeMap<u32, &Reach>,
        pools: &BTreeMap<u32, Pool>,
        basins: &Basins,
    ) -> bool {
        let far = radius + self.apart;
        let border = WORLD_HALF_EXTENT - far.ceil() as i32 - 1;
        if middle.0.abs() >= border || middle.1.abs() >= border {
            return false;
        }
        let level = own.from.level.div_euclid(LEVEL_PARTS);
        let floods = |at| {
            basins
                .at(at)
                .is_some_and(|shore| shore.edge < 0.0 && shore.level != level)
        };
        let around = [0.5 * radius, radius, far];
        let mut places = around
            .into_iter()
            .flat_map(|blocks| COMPASS.map(|way| beside(middle, way, blocks)));
        if floods(middle) || places.any(floods) {
            return false;
        }
        let largest = self.kinds.iter().map(|h| h.radius.1).fold(0.0, f32::max);
        // A reach begins at most two nodes away from any of its places; a pool's middle is as far
        // from its node as its edge.
        let nodes = ((far + 2.0 * largest) / self.grid as f32).ceil() as i32 + 2;
        let side = side_of(self.grid) as i32;
        let cell = |v: i32| (v + WORLD_HALF_EXTENT).div_euclid(self.grid as i32);
        let span = |v: i32| (cell(v) - nodes).max(0)..=(cell(v) + nodes).min(side - 1);
        let columns = span(middle.0);
        !span(middle.1).any(|row| {
            let first = (row * side + *columns.start()) as u32;
            let last = (row * side + *columns.end()) as u32;
            from.range(first..=last).any(|(&node, reach)| {
                let half = 0.5 * reach.from.width.max(reach.to.width);
                node != own.from.node && distance(middle, reach) < far + half
            }) || pools.range(first..=last).any(|(_, pool)| {
                let (x, z) = ((pool.x - middle.0) as f32, (pool.z - middle.1) as f32);
                (x * x + z * z).sqrt() < far + pool.radius
            })
        })
    }
}

/// The block column `blocks` from another one.
pub(super) fn beside((x, z): (i32, i32), way: (f32, f32), blocks: f32) -> (i32, i32) {
    let along = |way: f32| (way * blocks + 0.5).floor() as i32;
    (x + along(way.0), z + along(way.1))
}

/// From a place to the straight line of a reach, in blocks.
fn distance(at: (i32, i32), reach: &Reach) -> f32 {
    away(at, (reach.from.x, reach.from.z), (reach.to.x, reach.to.z))
}

/// From a place to the straight line between two others, in blocks.
pub(super) fn away((x, z): (i32, i32), from: (i32, i32), end: (i32, i32)) -> f32 {
    let to = ((x - from.0) as f32, (z - from.1) as f32);
    let by = ((end.0 - from.0) as f32, (end.1 - from.1) as f32);
    let length2 = (by.0 * by.0 + by.1 * by.1).max(1.0);
    let t = ((to.0 * by.0 + to.1 * by.1) / length2).clamp(0.0, 1.0);
    let away = (to.0 - by.0 * t, to.1 - by.1 * t);
    (away.0 * away.0 + away.1 * away.1).sqrt()
}

/// Lobes all around, none like the others: three eighths of a turn from one to the next, so that
/// eight of them all have their own direction.
pub(super) fn lobes(
    kind: &CourseHead,
    middle: (i32, i32),
    radius: f32,
    draws: &mut Draws,
) -> Box<[Lobe]> {
    let first = (draws.next() * 8.0) as usize;
    let (least, most) = kind.lobe_radius;
    let lobe = |i: usize| {
        let own = radius * (least + (most - least) * draws.next());
        let lean = draws.next();
        let way = |eighths: usize| COMPASS[(first + 3 * i + eighths) % 8];
        let (a, b) = (way(0), way(1));
        let (x, z) = beside(
            middle,
            (a.0 + (b.0 - a.0) * lean, a.1 + (b.1 - a.1) * lean),
            radius - own,
        );
        Lobe {
            x,
            z,
            radius: own,
            depth: (kind.lobe_depth * kind.depth).max(1.0),
        }
    };
    (0..kind.lobes as usize).map(lobe).collect()
}

#[cfg(test)]
mod tests;
