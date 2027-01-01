//! What is strewn over the ground and the sea, block column by block column
//! (`features.scatters`): each column of a chunk column asks the scatters of its biome in the
//! file's order, reading itself alone.

use game_content::worldgen::{BiomeSettings, FeatureScatter, ScatterBase, Span};
use game_voxel::{BlockId, BlockRegistry, CHUNK_SIZE, light::is_sky_blocker};

use super::{Groves, Surface, splitmix, unit, unknown};
use crate::biome::Biome;
use crate::column::{Column, ColumnData};
use crate::noise::Noise2d;
use crate::{WorldGenError, block_id, hash};

/// The scatters of a generator, resolved.
pub(super) struct Scatters {
    scatters: Box<[Scatter]>,
    /// By biome index: the scatters on the ground, then those on the sea, in the file's order.
    of_biome: Box<[[Box<[u8]>; 2]]>,
    /// Whether the world has a sea: without one, ground under its level is ground like another.
    sea: bool,
}

struct Scatter {
    salt: u64,
    chance: f32,
    groves: Option<Groves>,
    /// Empty: any.
    ground: Box<[BlockId]>,
    /// The cells of the sea over the ground it takes; `None`: none.
    depth: Option<(i32, i32)>,
    on: ScatterBase,
    stacks: Box<[StackKind]>,
    /// The sum of the stacks' weights, at least 1.
    total: u32,
}

struct StackKind {
    block: BlockId,
    top: BlockId,
    block_stops_sky: bool,
    top_stops_sky: bool,
    height: (i32, i32),
    weight: u32,
}

/// A stack in a block column: its cells `bottom` to `top`.
pub(crate) struct Stack {
    /// `x + 32 z`.
    pub(crate) column: u16,
    pub(crate) bottom: i32,
    pub(crate) top: i32,
    block: BlockId,
    head: BlockId,
    block_stops_sky: bool,
    head_stops_sky: bool,
}

impl Stack {
    /// Its block at height `y`, one of its cells.
    pub(crate) fn at(&self, y: i32) -> BlockId {
        if y == self.top { self.head } else { self.block }
    }

    /// Its highest cell that stops the sky, if one does.
    pub(crate) fn sky_top(&self) -> Option<i32> {
        if self.head_stops_sky {
            Some(self.top)
        } else {
            (self.block_stops_sky && self.top > self.bottom).then_some(self.top - 1)
        }
    }
}

impl Scatters {
    /// Resolves `settings` (validated); in a world without a `sea` none that needs one is kept.
    pub(super) fn new(
        seed: u64,
        settings: &[FeatureScatter],
        biomes: &[BiomeSettings],
        sea: bool,
        registry: &BlockRegistry,
    ) -> Result<Self, WorldGenError> {
        let scatters = settings
            .iter()
            .map(|scatter| {
                let stacks = scatter
                    .stacks
                    .iter()
                    .map(|stack| {
                        let block = block_id(registry, &stack.block)?;
                        let top = stack
                            .top
                            .as_ref()
                            .map_or(Ok(block), |top| block_id(registry, top))?;
                        Ok(StackKind {
                            block,
                            top,
                            block_stops_sky: is_sky_blocker(registry, block),
                            top_stops_sky: is_sky_blocker(registry, top),
                            height: (stack.height.min, stack.height.max),
                            weight: stack.weight,
                        })
                    })
                    .collect::<Result<Box<[_]>, WorldGenError>>()?;
                Ok(Scatter {
                    salt: hash::salt(&scatter.salt),
                    chance: scatter.chance,
                    groves: scatter.groves.as_ref().map(|groves| Groves {
                        noise: Noise2d::new(seed, &groves.noise),
                        low: groves.low,
                        high: groves.high,
                    }),
                    ground: scatter
                        .ground
                        .iter()
                        .map(|name| block_id(registry, name))
                        .collect::<Result<_, _>>()?,
                    depth: scatter.depth.map(|Span { min, max }| (min, max)),
                    on: scatter.on,
                    total: stacks.iter().map(|stack| stack.weight).sum::<u32>().max(1),
                    stacks,
                })
            })
            .collect::<Result<Box<[_]>, WorldGenError>>()?;
        for name in settings.iter().flat_map(|scatter| &scatter.biomes) {
            if !biomes.iter().any(|biome| biome.is_named(name)) {
                return Err(unknown("biome", name));
            }
        }
        let of_biome = biomes
            .iter()
            .map(|biome| {
                [true, false].map(|ground| {
                    settings
                        .iter()
                        .enumerate()
                        .filter(|(_, scatter)| {
                            let mut names = scatter.biomes.iter();
                            names.any(|name| biome.is_named(name))
                        })
                        .filter(|(_, scatter)| (scatter.on == ScatterBase::Ground) == ground)
                        .filter(|(_, scatter)| sea || scatter.depth.is_none())
                        // At most 64 (validated).
                        .filter_map(|(i, _)| u8::try_from(i).ok())
                        .collect()
                })
            })
            .collect();
        Ok(Self {
            scatters,
            of_biome,
            sea,
        })
    }

    /// The stacks of the chunk column whose first block column is `origin`, over its `columns`:
    /// `taken` is the lowest and the highest cell a feature takes in each, if one does.
    pub(super) fn stacks(
        &self,
        seed: u64,
        origin: (i32, i32),
        columns: &ColumnData,
        surface: &impl Surface,
        taken: &[Option<(i32, i32)>],
    ) -> Box<[Stack]> {
        let mut found = Vec::new();
        for (i, (column, &taken)) in columns.columns.iter().zip(taken).enumerate() {
            let Some([ground, sea]) = self.of_biome.get(usize::from(column.biome.0)) else {
                continue;
            };
            // What flows in a course is exact, cell by cell.
            if column.course || (ground.is_empty() && sea.is_empty()) {
                continue;
            }
            let Ok(index) = u16::try_from(i) else {
                continue;
            };
            let (x, z) = (
                origin.0 + i as i32 % CHUNK_SIZE,
                origin.1 + i as i32 / CHUNK_SIZE,
            );
            let deep = self.depth(column);
            let under = taken.map_or(i32::MAX, |(lowest, _)| lowest.saturating_sub(1));
            // What lies on the sea passes over a feature that stays below its level.
            let over = match taken {
                Some((_, highest)) if highest < column.level => i32::MAX,
                _ => under,
            };
            // The sea's first: what stands on the ground stops under it.
            let mut below = i32::MAX;
            for (list, free) in [(sea, over), (ground, under)] {
                let free = free.min(below);
                let mut drawn = list
                    .iter()
                    .filter_map(|&scatter| self.scatters.get(usize::from(scatter)));
                let stack = drawn
                    .find_map(|scatter| scatter.draw(seed, (x, z), (column, deep), free, surface));
                if let Some((bottom, top, kind)) = stack
                    && !surface.breached(x, z)
                {
                    below = bottom - 1;
                    found.push(Stack {
                        column: index,
                        bottom,
                        top,
                        block: kind.block,
                        head: kind.top,
                        block_stops_sky: kind.block_stops_sky,
                        head_stops_sky: kind.top_stops_sky,
                    });
                }
            }
        }
        found.into_boxed_slice()
    }

    /// How many cells of the sea lie over the ground of `column`.
    fn depth(&self, column: &Column) -> i32 {
        if self.sea {
            column.level.saturating_sub(column.height).max(0)
        } else {
            0
        }
    }

    /// Whether something may lie on the sea in `biome`.
    pub(super) fn cover_the_sea(&self, biome: Biome) -> bool {
        let of = self.of_biome.get(usize::from(biome.0));
        of.is_some_and(|[_, sea]| !sea.is_empty())
    }

    /// What lies on the sea in block column `at`, features left out: its highest cell and its
    /// block there. `column` may be an estimate, on no course.
    pub(super) fn on_the_sea(
        &self,
        seed: u64,
        at: (i32, i32),
        column: &Column,
        surface: &impl Surface,
    ) -> Option<(i32, BlockId)> {
        let [_, sea] = self.of_biome.get(usize::from(column.biome.0))?;
        let place = (column, self.depth(column));
        let (_, top, kind) = sea
            .iter()
            .filter_map(|&scatter| self.scatters.get(usize::from(scatter)))
            .find_map(|scatter| scatter.draw(seed, at, place, i32::MAX, surface))?;
        Some((top, kind.top))
    }
}

impl Scatter {
    /// Its stack in block column `at`, `deep` cells under the sea, if it leaves one there: its
    /// lowest and highest cells, `free` the highest it may take.
    fn draw(
        &self,
        seed: u64,
        at: (i32, i32),
        (column, deep): (&Column, i32),
        free: i32,
        surface: &impl Surface,
    ) -> Option<(i32, i32, &StackKind)> {
        // Cheapest first: a hash, the column, its blocks, a noise.
        let roll = hash::column(seed, self.salt, at.0, at.1);
        // Written so a chance that is not a number keeps nothing.
        let kept = |chance: f32| unit(roll) < chance;
        if !kept(self.chance) {
            return None;
        }
        let (shallowest, deepest) = self.depth.unwrap_or((0, 0));
        if !(shallowest..=deepest).contains(&deep) {
            return None;
        }
        let (x, z) = at;
        if !self.ground.is_empty() && !self.ground.contains(&surface.surface_block(column, x, z)) {
            return None;
        }
        if let Some(groves) = &self.groves {
            let dense = (groves.noise.sample(x, z) - groves.low) / (groves.high - groves.low);
            if !kept(self.chance * dense.clamp(0.0, 1.0)) {
                return None;
            }
        }
        let choice = splitmix(roll);
        let mut left = (choice % u64::from(self.total)) as u32;
        let kind = self.stacks.iter().find(|stack| {
            let here = left < stack.weight;
            left = left.saturating_sub(stack.weight);
            here
        })?;
        let (min, max) = kind.height;
        let height = min + (splitmix(choice) % (max - min + 1).max(1) as u64) as i32;
        let (bottom, limit) = match self.on {
            ScatterBase::Ground if self.depth.is_some() => {
                (column.height + 1, free.min(column.level))
            }
            ScatterBase::Ground => (column.height + 1, free),
            ScatterBase::SeaTop => (column.level, free),
            ScatterBase::OverSea => (column.level + 1, free),
        };
        let top = (bottom + height - 1).min(limit);
        (top - bottom + 1 >= min).then_some((bottom, top, kind))
    }
}
