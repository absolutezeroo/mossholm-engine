//! Fluid over the hollows that the pass leaves to fill (`docs/specs/worldgen.md` step R4): a
//! still body whose shore is where the land comes up to its level.
//!
//! The pass only knows nodes. Around the flooded ones the land is read every [`STEP`] blocks, in
//! tiles; between, it is taken as straight. Farther from them than the next node may be, the
//! fluid ends whatever the land does: a gap too narrow for the pass to see is closed by a rim
//! instead of letting it out.

use std::collections::BTreeMap;

use super::{Hollow, LEVEL_PARTS};

/// Side of a tile, in blocks: chunk columns do not cross it.
const SIDE: i32 = 64;
/// Blocks between two places where the land is read.
const STEP: i32 = 8;
/// Places along a tile's side, both ends included.
const POINTS: usize = (SIDE / STEP) as usize + 1;
/// The same with one more place all around, for the slopes.
const WIDE: usize = POINTS + 2;
/// How far from a flooded node its fluid lies as the land says, in nodes: past the middle of the
/// widest gap between four of them.
const OWN: f32 = 1.05;
/// Where it ends at the latest, its bed coming up from [`OWN`] on: that far, give or take
/// [`SWAY`], or a gap would be closed by a straight line from one node to the next.
const REACH: f32 = 1.3;
const SWAY: f32 = 0.2;
/// How far the bed strays from the land, in blocks: on the smooth slopes of the pass's land, bays
/// and islets instead of a shore drawn with a ruler.
const SHOALS: f32 = 1.0;
/// Blocks over which the land beyond is taken to rise by one.
const RIM: f32 = 8.0;

/// Every hollow of a world, by where it is.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Basins {
    /// By column and row of tiles.
    tiles: BTreeMap<(i32, i32), Tile>,
}

/// A square of land with fluid in it or near.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Tile {
    /// Its first block column.
    from: (i32, i32),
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

/// A block column in or beside a hollow.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Shore {
    /// About how far the shore is, in blocks, negative in the fluid.
    pub(super) edge: f32,
    pub(super) level: i32,
    pub(super) depth: i32,
}

impl Basins {
    /// The fluid over `hollows`, nodes `grid` blocks apart, felt as far as `blend` (at most
    /// [`SIDE`]) from its shore. `heights` gives the land under any places, `sway` a smooth noise
    /// from −1 to 1.
    pub(super) fn new(
        hollows: &[Hollow],
        grid: u32,
        blend: f32,
        heights: impl Fn(&[(i32, i32)]) -> Vec<f32>,
        sway: impl Fn(i32, i32) -> f32,
    ) -> Self {
        let far = (grid as f32 * (REACH + SWAY) + blend).ceil() as i32;
        let mut near: BTreeMap<(i32, i32), Vec<&Hollow>> = BTreeMap::new();
        for hollow in hollows {
            let span = |v: i32| (v - far).div_euclid(SIDE)..=(v + far).div_euclid(SIDE);
            for tile in span(hollow.z).flat_map(|row| span(hollow.x).map(move |x| (x, row))) {
                near.entry(tile).or_default().push(hollow);
            }
        }
        let place = |(column, row): (i32, i32), i: usize| {
            let along = |tile: i32, i: usize| tile * SIDE + (i as i32 - 1) * STEP;
            (along(column, i % WIDE), along(row, i / WIDE))
        };
        let places: Vec<(i32, i32)> = near
            .keys()
            .flat_map(|&tile| (0..WIDE * WIDE).map(move |i| place(tile, i)))
            .collect();
        let heights = heights(&places);
        let tiles: BTreeMap<(i32, i32), Tile> = near
            .into_iter()
            .zip(heights.chunks_exact(WIDE * WIDE))
            .filter_map(|((tile, around), heights)| {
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
                    let land = land - SHOALS * sway;
                    let reach = REACH + SWAY * sway;
                    let nodes = |nodes: f32| nodes * grid as f32;
                    let rim = (nodes(OWN), nodes(reach));
                    rimmed(level as f32 - land, nearest.sqrt(), rim)
                });
                let places = std::array::from_fn(|i| {
                    let own = i % POINTS + 1 + (i / POINTS + 1) * WIDE;
                    let at = |i: usize| over.get(i).copied().unwrap_or_default();
                    let across = (at(own + 1) - at(own - 1), at(own + WIDE) - at(own - WIDE));
                    Over {
                        by: at(own),
                        slope: (across.0 * across.0 + across.1 * across.1).sqrt()
                            / (2 * STEP) as f32,
                    }
                });
                let from = (tile.0 * SIDE, tile.1 * SIDE);
                let tile_of = Tile {
                    from,
                    level,
                    places,
                };
                Some((tile, tile_of))
            })
            .collect();
        // Past the tiles beside the fluid nothing feels it.
        let wet: Vec<(i32, i32)> = tiles
            .iter()
            .filter(|(_, tile)| tile.places.iter().any(|over| over.by > 0.0))
            .map(|(&at, _)| at)
            .collect();
        let felt: std::collections::BTreeSet<(i32, i32)> = wet
            .into_iter()
            .flat_map(|(x, z)| (-1..=1).flat_map(move |i| (-1..=1).map(move |j| (x + i, z + j))))
            .collect();
        Self {
            tiles: tiles
                .into_iter()
                .filter(|(at, _)| felt.contains(at))
                .collect(),
        }
    }

    /// Block column `(x, z)`, `None` far from every hollow.
    pub(super) fn at(&self, (x, z): (i32, i32)) -> Option<Shore> {
        self.around((x, z), (x, z))
            .find_map(|tile| tile.beside(x, z))
    }

    /// The tiles of the block columns from `(x0, z0)` to `(x1, z1)`.
    pub(super) fn around(
        &self,
        (x0, z0): (i32, i32),
        (x1, z1): (i32, i32),
    ) -> impl Iterator<Item = &Tile> {
        let (first, last) = (x0.div_euclid(SIDE), x1.div_euclid(SIDE));
        (z0.div_euclid(SIDE)..=z1.div_euclid(SIDE))
            .flat_map(move |row| (first..=last).map(move |column| (column, row)))
            .filter_map(|at| self.tiles.get(&at))
    }
}

/// How far the fluid stands over land that would leave `over`, that far from the nearest flooded
/// node: its bed comes up from `own` on, out of it at `reach`.
fn rimmed(over: f32, away: f32, (own, reach): (f32, f32)) -> f32 {
    if over <= 0.0 || away <= own {
        over
    } else if away < reach {
        over * (reach - away) / (reach - own)
    } else {
        (reach - away) / RIM
    }
}

impl Tile {
    /// Block column `(x, z)`, `None` when it is in another tile.
    pub(super) fn beside(&self, x: i32, z: i32) -> Option<Shore> {
        let (x, z) = (x.checked_sub(self.from.0)?, z.checked_sub(self.from.1)?);
        if !(0..SIDE).contains(&x) || !(0..SIDE).contains(&z) {
            return None;
        }
        let first = (x / STEP) as usize + (z / STEP) as usize * POINTS;
        let at = |i: usize| self.places.get(first + i).copied();
        let (a, b) = (at(0)?, at(1)?);
        let (c, d) = (at(POINTS)?, at(POINTS + 1)?);
        // The middle of the column, from 0 to 1 between two places.
        let part = |v: i32| ((v % STEP) as f32 + 0.5) / STEP as f32;
        let (u, v) = (part(x), part(z));
        let mix = |from: f32, to: f32, t: f32| from + (to - from) * t;
        let read = |of: fn(Over) -> f32| mix(mix(of(a), of(b), u), mix(of(c), of(d), u), v);
        let over = read(|over| over.by);
        // How steep it is there says how far its shore is. Read between the places too: the
        // land around would break where it jumps.
        let slope = read(|over| over.slope);
        Some(Shore {
            edge: -over / slope.max(1.0 / 256.0),
            level: self.level,
            depth: ((over + 0.5).floor() as i32).max(1),
        })
    }
}

#[cfg(test)]
mod tests;
