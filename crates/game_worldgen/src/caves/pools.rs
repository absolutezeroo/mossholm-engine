//! Cave pools (ADR 0047): still fluid lying in the caves, from
//! `caves.pools` (`game_content::worldgen::CavePools`).
//!
//! **A pool is a shape, not a cave.** Each height of a family has a 2D noise: where it is above
//! the threshold, a bowl reaches from the surface down, deeper as the noise rises. Whether a cell
//! lies in a bowl is a function of the seed and the settings alone, so every chunk that asks
//! about a cell, its own or its neighbour's, gets the same answer without reading any cave.
//!
//! **Still by construction.** A cave cell in a bowl holds the fluid only when its four sides and
//! the `bed` cells under it lie in a bowl of the same fluid, and no terrain air can be beside
//! it. Any other cave cell in a bowl **stays rock**. A cell of fluid is then beside and above
//! only rock and more of its fluid: nothing flows, and two fluids never touch. Over it lies cave
//! air, rock or another pool's bed.
//!
//! The rock a bowl keeps is taken out of the cave field before anything reads it, so floors,
//! ceilings and decorations grow on it as on any other. An entrance that would cross a bowl is
//! not sited: a pool never plugs one.

use game_content::worldgen::{CavePools, FieldGraph, NoiseSettings};
use game_voxel::{BlockPos, BlockRegistry, CHUNK_SIZE};

use crate::WorldGenError;
use crate::column::COLUMNS;
use crate::fields::Mask;
use crate::noise::Noise2d;
use crate::sea::{Beside, Fluid};

use super::Tube;
use super::places::{held, held_between};

/// Block columns read along x or z: a chunk column's and one more on each side.
const SIDE: usize = CHUNK_SIZE as usize + 2;

/// The pools of a generator, resolved.
pub(crate) struct Pools {
    fluids: Box<[Fluid]>,
    /// Where each family is.
    masks: Box<[Mask]>,
    /// In the settings' order: the first holding a cell wins it.
    levels: Box<[Level]>,
    bed: i32,
}

/// One height of a family.
struct Level {
    /// Index in `Pools::fluids`.
    fluid: usize,
    /// Index in `Pools::masks`.
    mask: usize,
    /// Its highest cell of fluid.
    surface: i32,
    depth: i32,
    bed: i32,
    noise: Noise2d,
    threshold: f32,
    rim: f32,
}

/// The bowls over one chunk column, at the heights asked for.
pub(crate) struct Bowls<'a>(Vec<Bowl<'a>>);

struct Bowl<'a> {
    level: &'a Level,
    /// The lowest cell of the bowl per block column (`x + 1 + 34 (z + 1)`), above the surface
    /// where there is none.
    bottoms: Vec<i32>,
}

/// The cells of fluid in one chunk's caves: per fluid, bit `y` of entry `x + 32 z`.
pub(crate) struct Pooled<'a>(pub(crate) Vec<(&'a Fluid, Box<[u32]>)>);

/// The entry of block column `(x, z)`, each -1 to 32.
fn padded(x: i32, z: i32) -> usize {
    (x + 1) as usize + SIDE * (z + 1) as usize
}

impl Pools {
    /// `None` without a pool: the caves are then exactly as before.
    pub(crate) fn new(
        seed: u64,
        settings: &[CavePools],
        graph: &FieldGraph,
        registry: &BlockRegistry,
    ) -> Result<Option<Self>, WorldGenError> {
        let mut levels = Vec::new();
        let mut fluids: Vec<Fluid> = Vec::new();
        for (mask, pools) in settings.iter().enumerate() {
            let fluid = Fluid::new(&pools.fluid, registry)?;
            // Two families of one fluid are one body where they meet.
            let fluid = fluids
                .iter()
                .position(|known| known.id() == fluid.id())
                .unwrap_or_else(|| {
                    fluids.push(fluid);
                    fluids.len() - 1
                });
            let heights = pools.surfaces.lowest..=pools.surfaces.highest;
            // At least 16 (validated); `max` keeps `step_by` from panicking.
            for (i, surface) in heights
                .step_by(pools.surfaces.every.max(1) as usize)
                .enumerate()
            {
                let noise = NoiseSettings {
                    salt: format!("{}#{i}", pools.noise.salt),
                    ..pools.noise.clone()
                };
                levels.push(Level {
                    fluid,
                    mask,
                    surface,
                    depth: pools.depth,
                    bed: pools.bed,
                    noise: Noise2d::new(seed, &noise),
                    threshold: pools.threshold,
                    rim: pools.rim,
                });
            }
        }
        Ok((!levels.is_empty()).then(|| Self {
            bed: levels.iter().map(|level| level.bed).max().unwrap_or(0),
            fluids: fluids.into_boxed_slice(),
            masks: (settings.iter())
                .map(|pools| Mask::new(seed, graph, pools.mask.as_deref()))
                .collect(),
            levels: levels.into_boxed_slice(),
        }))
    }

    /// The bowls that decide the cells from `lo` to `hi` over the chunk column whose corner is
    /// `(x0, z0)`, `None` when no bowl holds any of them.
    pub(crate) fn bowls(&self, x0: i32, z0: i32, lo: i32, hi: i32) -> Option<Bowls<'_>> {
        // A cell's bed is read below it.
        let lo = lo - self.bed;
        let bowls: Vec<Bowl<'_>> = self
            .levels
            .iter()
            .filter(|level| level.surface >= lo && level.surface - level.depth < hi)
            .filter_map(|level| {
                let mut any = false;
                let mut bottoms: Vec<i32> = (0..SIDE * SIDE)
                    .map(|i| {
                        let (x, z) = ((i % SIDE) as i32 - 1, (i / SIDE) as i32 - 1);
                        let bottom = level.bottom(x0 + x, z0 + z);
                        any |= bottom <= level.surface;
                        bottom
                    })
                    .collect();
                // Told of no place there, the bowl is not: every chunk that asks reads the field alike, so a cell at the
                // edge of the place has a side that is in no bowl, and stays rock.
                if any && let Some(there) = self.held(level, x0, z0) {
                    let of = bottoms.iter_mut().zip(there);
                    for (bottom, _) in of.filter(|(_, is_there)| !is_there) {
                        *bottom = level.surface + 1;
                    }
                    any = bottoms.iter().any(|&bottom| bottom <= level.surface);
                }
                any.then_some(Bowl { level, bottoms })
            })
            .collect();
        (!bowls.is_empty()).then_some(Bowls(bowls))
    }

    /// Which of the block columns a bowl of `level` is read in its family is told of, `None` for all.
    fn held(&self, level: &Level, x0: i32, z0: i32) -> Option<Box<[bool]>> {
        let mask = self.masks.get(level.mask)?;
        held(mask, (x0, z0), -1, SIDE)
    }

    /// Takes the rock the pools keep out of `field` (a chunk's caves, bit 0 of each entry at
    /// height `base`) and gives the fluid of the chunk's own cells, `reach` bits up. `beside`:
    /// per column, the lowest terrain air its side neighbours may hold; `None` when none can be
    /// this low.
    pub(crate) fn fill(
        &self,
        field: &mut [u64],
        origin: (i32, i32),
        base: i32,
        reach: i32,
        beside: Option<&[Beside]>,
    ) -> Option<Pooled<'_>> {
        let window = CHUNK_SIZE + 2 * reach;
        let bowls = self.bowls(origin.0, origin.1, base, base + window - 1)?;
        let mut wet: Vec<(&Fluid, Box<[u32]>)> = self
            .fluids
            .iter()
            .map(|fluid| (fluid, vec![0; COLUMNS].into_boxed_slice()))
            .collect();
        for (i, bits) in field.iter_mut().enumerate().take(COLUMNS) {
            if *bits == 0 {
                continue;
            }
            let (x, z) = (i as i32 % CHUNK_SIZE, i as i32 / CHUNK_SIZE);
            let open_from = beside
                .and_then(|beside| beside.get(i))
                .map_or(i32::MAX, |beside| beside.open);
            for bowl in &bowls.0 {
                let Some(bottom) = bowl.bottom(x, z) else {
                    continue;
                };
                for y in bottom.max(base)..=bowl.level.surface.min(base + window - 1) {
                    let bit = 1_u64 << (y - base);
                    // A cell of an earlier bowl is that one's.
                    if *bits & bit == 0 || !bowls.owner(x, y, z).is_some_and(|b| b.is(bowl)) {
                        continue;
                    }
                    let fluid = bowl.level.fluid;
                    let held = |x, y, z| bowls.fluid(x, y, z) == Some(fluid);
                    let closed = y < open_from
                        && [(1, 0), (-1, 0), (0, 1), (0, -1)]
                            .iter()
                            .all(|&(dx, dz)| held(x + dx, y, z + dz))
                        && (1..=bowl.level.bed).all(|under| held(x, y - under, z));
                    if !closed {
                        *bits &= !bit;
                        continue;
                    }
                    let dy = y - base - reach;
                    if (0..CHUNK_SIZE).contains(&dy)
                        && let Some(column) =
                            wet.get_mut(fluid).and_then(|(_, cells)| cells.get_mut(i))
                    {
                        *column |= 1 << dy;
                    }
                }
            }
        }
        wet.retain(|(_, columns)| columns.iter().any(|&bits| bits != 0));
        (!wet.is_empty()).then_some(Pooled(wet))
    }

    /// Whether a bowl or the rock under it is in the cells from `from` to `to`, where its family is told to be.
    pub(crate) fn may_be_in(&self, from: BlockPos, to: BlockPos) -> bool {
        let mut levels = self.levels.iter().filter(|level| {
            level.surface >= from.y && level.surface - level.depth - level.bed < to.y
        });
        let places = |level: &Level| {
            let all = || (from.z..=to.z).flat_map(|z| (from.x..=to.x).map(move |x| (x, z)));
            let is_bowl = |(x, z): (i32, i32)| {
                let bottom = level.bottom(x, z);
                bottom <= level.surface && bottom - level.bed <= to.y
            };
            // The field after the noise: most families have no bowl there, and some are everywhere.
            all().any(is_bowl)
                && self.masks.get(level.mask).is_none_or(|mask| {
                    let there = held_between(mask, (from.x, from.z), (to.x, to.z));
                    there.is_none_or(|there| {
                        all()
                            .zip(there)
                            .any(|(at, is_there)| is_there && is_bowl(at))
                    })
                })
        };
        levels.any(places)
    }

    /// Whether `tube`, in the chunk column whose corner is `(x0, z0)`, carves a cell of a bowl.
    pub(crate) fn meet(&self, tube: &Tube, x0: i32, z0: i32) -> bool {
        let Some(bowls) = self.bowls(x0, z0, tube.y_lo, tube.y_hi) else {
            return false;
        };
        (0..COLUMNS).any(|i| {
            let (x, z) = (i as i32 % CHUNK_SIZE, i as i32 / CHUNK_SIZE);
            bowls.0.iter().any(|bowl| {
                bowl.bottom(x, z).is_some_and(|bottom| {
                    (bottom..=bowl.level.surface).any(|y| tube.contains(i, y))
                })
            })
        })
    }
}

impl Level {
    /// The lowest cell of its bowl in block column `(x, z)`, above the surface without one.
    fn bottom(&self, x: i32, z: i32) -> i32 {
        let over = self.noise.sample(x, z) - self.threshold;
        // Written so a noise that is not a number makes no pool.
        let inside = over > 0.0;
        if !inside {
            return self.surface + 1;
        }
        let full = (over / self.rim).min(1.0);
        self.surface - (full * (self.depth - 1) as f32) as i32
    }
}

impl Bowl<'_> {
    /// Its lowest cell in block column `(x, z)`, each -1 to 32; `None` outside it.
    fn bottom(&self, x: i32, z: i32) -> Option<i32> {
        let bottom = self.bottoms.get(padded(x, z)).copied()?;
        (bottom <= self.level.surface).then_some(bottom)
    }

    fn is(&self, other: &Self) -> bool {
        std::ptr::eq(self.level, other.level)
    }
}

impl Bowls<'_> {
    /// The first bowl holding cell `(x, y, z)`, x and z -1 to 32 in the chunk column.
    fn owner(&self, x: i32, y: i32, z: i32) -> Option<&Bowl<'_>> {
        self.0.iter().find(|bowl| {
            y <= bowl.level.surface && bowl.bottom(x, z).is_some_and(|bottom| y >= bottom)
        })
    }

    /// The fluid of the bowl holding that cell.
    fn fluid(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        self.owner(x, y, z).map(|bowl| bowl.level.fluid)
    }
}

#[cfg(test)]
mod tests;
