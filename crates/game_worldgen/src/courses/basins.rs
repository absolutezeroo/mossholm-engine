//! Fluid over the hollows that the pass leaves to fill (`docs/specs/worldgen.md` step R4): a
//! still body whose shore is where the land comes up to its level.
//!
//! The pass only knows nodes. Around the flooded ones the land is read eight times as often, in
//! tiles; between, it is taken as straight. Farther from them than the next node may be, the
//! fluid ends whatever the land does: a gap too narrow for the pass to see is closed by a rim
//! instead of letting it out. How far its shores stray is the settings' (`CourseShore`).

use std::collections::BTreeMap;

use game_content::worldgen::{COURSE_SHORE_FROM, CourseShore};
use game_voxel::WORLD_HALF_EXTENT;

use super::{Hollow, LEVEL_PARTS};

/// The least side of a tile, in blocks: chunk columns do not cross one. A tile is as wide as
/// the nodes are apart, when that is more.
const LEAST_SIDE: i32 = 64;
/// Places along a tile's side where the land is read, both ends included.
const POINTS: usize = 9;
/// The same with one more place all around, for the slopes.
const WIDE: usize = POINTS + 2;

/// Every hollow of a world, by where it is.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Basins {
    /// Of a tile, in blocks.
    side: i32,
    /// How far from its shore a hollow still shapes the land.
    blend: f32,
    /// By column and row of tiles.
    tiles: BTreeMap<(i32, i32), Tile>,
    there: There,
}

/// Which tiles of the world there are, a bit for each, row by row. Most places have none, and every column asks:
/// one look at a word, where the map takes a walk down its nodes to say no.
#[derive(Clone, PartialEq, Debug, Default)]
struct There {
    /// Tiles from the middle of the world to its side, and a little past.
    half: i32,
    bits: Box<[u64]>,
}

impl There {
    /// Those of `tiles`, `side` blocks wide.
    fn of<'a>(tiles: impl Iterator<Item = &'a (i32, i32)>, side: i32) -> Self {
        let half = WORLD_HALF_EXTENT / side + 2;
        let all = (4 * half * half) as usize;
        let mut there = Self {
            half,
            bits: vec![0; all.div_ceil(64)].into(),
        };
        for &tile in tiles {
            if let Some((word, bit)) = there.place(tile)
                && let Some(word) = there.bits.get_mut(word)
            {
                *word |= bit;
            }
        }
        there
    }

    /// The word of a tile and its bit in it; `None` outside the world.
    fn place(&self, (column, row): (i32, i32)) -> Option<(usize, u64)> {
        let inside = -self.half..self.half;
        if !inside.contains(&column) || !inside.contains(&row) {
            return None;
        }
        let i = (column + self.half + (row + self.half) * 2 * self.half) as usize;
        Some((i / 64, 1 << (i % 64)))
    }

    /// Whether `tile` may be there: always yes outside the world, which the map knows.
    fn may_have(&self, tile: (i32, i32)) -> bool {
        self.place(tile)
            .is_none_or(|(word, bit)| self.bits.get(word).is_some_and(|word| word & bit != 0))
    }
}

impl Default for Basins {
    fn default() -> Self {
        Self {
            side: LEAST_SIDE,
            blend: 0.0,
            tiles: BTreeMap::new(),
            there: There::default(),
        }
    }
}

/// A square of land with fluid in it or near.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Tile {
    /// Its first block column.
    from: (i32, i32),
    /// Blocks between two places where the land is read.
    step: i32,
    /// The highest cell the fluid fills.
    level: i32,
    /// At each place, row by row.
    places: [Over; POINTS * POINTS],
}

/// The fluid at a place where the land is read.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
struct Over {
    /// How far it stands over the land, in blocks; negative on the shore.
    by: f32,
    /// How steep that is, in blocks a block.
    slope: f32,
}

impl Over {
    /// About how far the shore is, in blocks, negative in the fluid.
    fn edge(self) -> f32 {
        -self.by / self.slope.max(1.0 / 256.0)
    }
}

/// A block column in or beside a hollow.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Shore {
    /// About how far the shore is, in blocks, negative in the fluid.
    pub(super) edge: f32,
    pub(super) level: i32,
    pub(super) depth: i32,
}

impl Basins {
    /// The fluid over `hollows`, nodes `grid` blocks apart, felt as far as `blend` from its
    /// shore. `heights` gives the land under any places, `sway` a smooth noise from −1 to 1 by
    /// which `shape` strays: the bed from the land, and where a gap is closed.
    pub(super) fn new(
        hollows: &[Hollow],
        grid: u32,
        blend: f32,
        shape: &CourseShore,
        heights: impl Fn(&[(i32, i32)]) -> Vec<f32>,
        sway: impl Fn(i32, i32) -> f32,
    ) -> Self {
        let side = LEAST_SIDE.max(grid as i32);
        let step = side / (POINTS as i32 - 1);
        let far = (grid as f32 * (shape.gap + shape.gap_uneven) + blend).ceil() as i32;
        let mut near: BTreeMap<(i32, i32), Vec<&Hollow>> = BTreeMap::new();
        for hollow in hollows {
            let span = |v: i32| (v - far).div_euclid(side)..=(v + far).div_euclid(side);
            for tile in span(hollow.z).flat_map(|row| span(hollow.x).map(move |x| (x, row))) {
                near.entry(tile).or_default().push(hollow);
            }
        }
        let place = |(column, row): (i32, i32), i: usize| {
            let along = |tile: i32, i: usize| tile * side + (i as i32 - 1) * step;
            (along(column, i % WIDE), along(row, i / WIDE))
        };
        // One at a time: a land full of pits has a tile for each part of the world, most of them
        // dry and dropped at once.
        let tiles: BTreeMap<(i32, i32), Tile> = near
            .into_iter()
            .filter_map(|(tile, around)| {
                let places: [(i32, i32); WIDE * WIDE] = std::array::from_fn(|i| place(tile, i));
                let heights = heights(&places);
                let away = |hollow: &Hollow, (x, z): (i32, i32)| {
                    let (x, z) = ((hollow.x - x) as f32, (hollow.z - z) as f32);
                    x * x + z * z
                };
                // Two hollows may meet there: the nearest one has the whole tile.
                let middle = place(tile, WIDE * WIDE / 2);
                let own = around
                    .iter()
                    .min_by(|a, b| away(a, middle).total_cmp(&away(b, middle)))?;
                let level = own.level.div_euclid(LEVEL_PARTS);
                let over: [f32; WIDE * WIDE] = std::array::from_fn(|i| {
                    let (x, z) = place(tile, i);
                    let nearest = around
                        .iter()
                        .filter(|hollow| hollow.level == own.level)
                        .map(|hollow| away(hollow, (x, z)))
                        .fold(f32::INFINITY, f32::min);
                    let sway = sway(x, z).clamp(-1.0, 1.0);
                    let land = heights.get(i).copied().unwrap_or(f32::INFINITY);
                    let land = land - shape.uneven * sway;
                    let nodes = |nodes: f32| nodes * grid as f32;
                    let rim = Rim {
                        own: nodes(COURSE_SHORE_FROM),
                        reach: nodes(shape.gap + shape.gap_uneven * sway),
                        rise: shape.rise,
                    };
                    rim.over(level as f32 - land, nearest.sqrt())
                });
                let places: [Over; POINTS * POINTS] = std::array::from_fn(|i| {
                    let own = i % POINTS + 1 + (i / POINTS + 1) * WIDE;
                    let at = |i: usize| over.get(i).copied().unwrap_or_default();
                    let across = (at(own + 1) - at(own - 1), at(own + WIDE) - at(own - WIDE));
                    Over {
                        by: at(own),
                        slope: (across.0 * across.0 + across.1 * across.1).sqrt()
                            / (2 * step) as f32,
                    }
                });
                // Between them it is never nearer than at the nearest.
                let felt = places.iter().any(|over| over.edge() < blend);
                let from = (tile.0 * side, tile.1 * side);
                let own = Tile {
                    from,
                    step,
                    level,
                    places,
                };
                felt.then_some((tile, own))
            })
            .collect();
        let there = There::of(tiles.keys(), side);
        Self {
            side,
            blend,
            tiles,
            there,
        }
    }

    /// Block column `(x, z)`, `None` far from every hollow.
    pub(super) fn at(&self, (x, z): (i32, i32)) -> Option<Shore> {
        self.around((x, z), (x, z))
            .find_map(|tile| tile.beside(x, z))
    }

    /// Whether a hollow lies over block column `(x, z)` or shapes the land there.
    pub(super) fn is_near(&self, at: (i32, i32)) -> bool {
        self.at(at).is_some_and(|shore| shore.edge < self.blend)
    }

    /// The tiles of the block columns from `(x0, z0)` to `(x1, z1)`.
    pub(super) fn around(
        &self,
        (x0, z0): (i32, i32),
        (x1, z1): (i32, i32),
    ) -> impl Iterator<Item = &Tile> {
        let (first, last) = (x0.div_euclid(self.side), x1.div_euclid(self.side));
        (z0.div_euclid(self.side)..=z1.div_euclid(self.side))
            .flat_map(move |row| (first..=last).map(move |column| (column, row)))
            .filter(|&at| self.there.may_have(at))
            .filter_map(|at| self.tiles.get(&at))
    }
}

/// Where a hollow's fluid ends, whatever the land does, in blocks from the nearest flooded node.
struct Rim {
    /// As far as here the land alone says.
    own: f32,
    /// Its bed, coming up from there on, is out of it here.
    reach: f32,
    /// Blocks over which the land beyond is taken to rise by one.
    rise: f32,
}

impl Rim {
    /// How far the fluid stands over land that would leave `over`, that far `away`.
    fn over(&self, over: f32, away: f32) -> f32 {
        let Self { own, reach, rise } = *self;
        if over <= 0.0 || away <= own {
            over
        } else if away < reach {
            over * (reach - away) / (reach - own)
        } else {
            (reach - away) / rise
        }
    }
}

impl Tile {
    /// Block column `(x, z)`, `None` when it is in another tile.
    pub(super) fn beside(&self, x: i32, z: i32) -> Option<Shore> {
        let (x, z) = (x.checked_sub(self.from.0)?, z.checked_sub(self.from.1)?);
        let side = 0..self.step * (POINTS as i32 - 1);
        if !side.contains(&x) || !side.contains(&z) {
            return None;
        }
        let first = (x / self.step) as usize + (z / self.step) as usize * POINTS;
        let at = |i: usize| self.places.get(first + i).copied();
        let (a, b) = (at(0)?, at(1)?);
        let (c, d) = (at(POINTS)?, at(POINTS + 1)?);
        // The middle of the column, from 0 to 1 between two places.
        let part = |v: i32| ((v % self.step) as f32 + 0.5) / self.step as f32;
        let (u, v) = (part(x), part(z));
        let mix = |from: f32, to: f32, t: f32| from + (to - from) * t;
        let read = |of: fn(Over) -> f32| mix(mix(of(a), of(b), u), mix(of(c), of(d), u), v);
        // How steep it is there says how far its shore is. Read between the places too: the
        // land around would break where it jumps.
        let over = Over {
            by: read(|over| over.by),
            slope: read(|over| over.slope),
        };
        Some(Shore {
            edge: over.edge(),
            level: self.level,
            depth: ((over.by + 0.5).floor() as i32).max(1),
        })
    }
}

#[cfg(test)]
mod tests;
