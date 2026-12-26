//! The far view's tiles of untouched land (ADR 0046): [`WorldGenerator::surface_tile`] gives a
//! `game_voxel::SurfaceTile` of the generated world, by one of two paths (`TilePath`):
//!
//! - **exact**: each sample's highest generated block seen from afar
//!   (`game_voxel::far::is_seen_from_afar`: not one a body walks through), features included, looked for
//!   down from the highest of all (`feature_tops`) in the generated chunks (a thin stem shows as
//!   its cover, `Features::as_shown`): the world as it is generated, the near level's (about 3 ms
//!   a level 1 tile, prototype P0);
//! - **estimated**: each sample's 2D surface (`estimate`) and the top block its biome's layers
//!   give it, or what stands over it (`Features::crown_over`: the features the grids place around,
//!   as high as the sample's ground puts them); no chunk column sampled and no cache touched. The
//!   ground is within a block of the exact top on average.
//!
//! Under a sea (`crate::sea`) or a course, both give its surface where the ground lies below it,
//! or what is strewn on the sea there (`Features::on_the_sea`), and the ground's block under a
//! surface that shows; the estimated path shows a wide enough course at least one sample wide, or
//! it would come and go along its way.
//!
//! The exact path also gives the ground under what hangs over it (`Under::hanging`), read down the
//! generated column; from level 2 on, too far for it to be seen, the estimated one does not.
//!
//! The server corrects both with the columns players edited (`game_server`); the exact path
//! fills the generator's column caches like chunk generation does, so the server builds tiles
//! with a generator of its own.

use std::collections::BTreeMap;

use game_voxel::{
    BlockId, BlockPos, ChunkPos, SurfaceTile, TILE_SAMPLES, Top, WORLD_MIN_Y,
    far::{TileKey, Under},
};

use crate::column::{ColumnEstimate, NearestCourses};
use crate::{Generated, WorldGenerator, work};

/// How a tile of untouched land is built.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TilePath {
    /// Every sample's highest generated block seen from afar: the world as generated (features
    /// included).
    Exact,
    /// Every sample's 2D surface with its biome's top block, or the feature over it: no 3D density.
    Estimated,
}

impl WorldGenerator {
    /// The surface tile of `key` in the generated world, by `path`.
    #[must_use]
    pub fn surface_tile(&self, key: TileKey, path: TilePath) -> SurfaceTile {
        match path {
            TilePath::Exact => self.exact_tile(key),
            TilePath::Estimated => self.estimated_tile(key),
        }
    }

    fn exact_tile(&self, key: TileKey) -> SurfaceTile {
        work::count(&self.work.exact_tiles);
        let mut tops: BTreeMap<(i32, i32), Vec<i32>> = BTreeMap::new();
        let mut chunks: BTreeMap<ChunkPos, Generated> = BTreeMap::new();
        SurfaceTile::from_samples(|sx, sz| {
            let (x, z) = key.sample_column(sx, sz);
            let (chunk, local) = BlockPos::new(x, 0, z).split();
            let column = tops
                .entry((chunk.x, chunk.z))
                .or_insert_with(|| self.feature_tops(chunk.x, chunk.z));
            let Some(&highest) = column.get(local.index() % (TILE_SAMPLES * TILE_SAMPLES)) else {
                return (Top::EMPTY, Under::NOTHING);
            };
            let own = self.column(x, z);
            // A top an entrance lowered is dry, and its ground is not the column's.
            let whole = !self.breached(x, z);
            let fluid = self
                .fluid_over(own.height, own.level, own.course)
                .filter(|_| whole);
            // The terrain's own top is taken whatever it is; an entrance took it away.
            let lowest = if whole { own.height } else { WORLD_MIN_Y };
            let (mut height, mut block) = (highest, BlockId::AIR);
            for y in (lowest.min(highest)..=highest).rev() {
                if let Some(surface) = fluid
                    && y < own.level
                {
                    let bottom = self.top_block_at(&own, x, z);
                    return (surface, Under::seen_through(bottom));
                }
                let (holder, inside) = BlockPos::new(x, y, z).split();
                let chunk = chunks
                    .entry(holder)
                    .or_insert_with(|| self.generate(holder));
                // A block that reaches the surface of the fluid it stands in is under it.
                let around = chunk.fluids.as_ref().map(|fluids| fluids.get(inside));
                height = y;
                block = around
                    .filter(|&fluid| fluid != BlockId::AIR)
                    .unwrap_or_else(|| chunk.blocks.get(inside));
                if self.is_seen_from_afar(block) {
                    break;
                }
            }
            let features = self.features.as_ref();
            let top = Top {
                height: clamp_height(height),
                block: features.map_or(block, |features| features.as_shown(block)),
            };
            // What grows up to the surface is seen as the fluid: over the ground, like the rest.
            if fluid == Some(top) {
                return (top, Under::seen_through(self.top_block_at(&own, x, z)));
            }
            // What the column stands on: its fluid's surface, else its ground.
            let ground = fluid.map_or(own.height, |surface| i32::from(surface.height));
            if !whole || height <= ground {
                return (top, Under::NOTHING);
            }
            // Down to the first cell of air: what stands on the ground has none. What may stand
            // lower still, under a crown over another, is left out.
            let lowest = (ground + 1..height).rev().find(|&y| {
                let (holder, inside) = BlockPos::new(x, y, z).split();
                let chunk = chunks
                    .entry(holder)
                    .or_insert_with(|| self.generate(holder));
                chunk.blocks.get(inside) == BlockId::AIR
            });
            let under = lowest.map_or(Under::NOTHING, |air| {
                let block =
                    fluid.map_or_else(|| self.top_block_at(&own, x, z), |surface| surface.block);
                Under::hanging(height - air, air - ground, block)
            });
            (top, under)
        })
    }

    fn is_seen_from_afar(&self, block: BlockId) -> bool {
        let seen = self.seen_from_afar.get(usize::from(block.0));
        seen.copied().unwrap_or(true)
    }

    /// The fluid's surface over a column of `level`, in a `course` or not, whose highest block is
    /// at `height`, if it lies under it.
    fn fluid_over(&self, height: i32, level: i32, course: bool) -> Option<Top> {
        let fluid = self.fluid_of(course).filter(|_| height < level)?;
        Some(Top {
            height: clamp_height(level),
            block: fluid.id(),
        })
    }

    fn estimated_tile(&self, key: TileKey) -> SurfaceTile {
        // Row by row: what the land's fields are computed fastest in.
        let rows: Vec<[ColumnEstimate; TILE_SAMPLES]> = (0..TILE_SAMPLES)
            .map(|sz| {
                let columns: [(i32, i32); TILE_SAMPLES] =
                    std::array::from_fn(|sx| key.sample_column(sx, sz));
                let (xs, zs) = (columns.map(|(x, _)| x), columns.map(|(_, z)| z));
                self.sampler.estimates(&xs, &zs, 0.5 * key.cell() as f32)
            })
            .collect();
        let mut courses = NearestCourses::new(&self.sampler, 0.0);
        SurfaceTile::from_samples(|sx, sz| {
            work::count(&self.work.tile_estimates);
            let Some(estimate) = rows.get(sz).and_then(|row| row.get(sx)) else {
                return (Top::EMPTY, Under::NOTHING);
            };
            let ColumnEstimate {
                climate,
                biome,
                surface,
                ..
            } = *estimate;
            let fluid = self.fluid_over(surface, estimate.level, estimate.course);
            // Nothing stands nor lies in a course.
            let features = self.features.as_ref().filter(|_| !estimate.course);
            let strewn = features.filter(|features| features.cover_the_sea(biome));
            let standing = features.filter(|features| features.show_in(biome));
            let at = key.sample_column(sx, sz);
            let column = self.sampler.covered(
                at,
                surface,
                biome,
                climate,
                courses.around(at.0, at.1),
                estimate.course.then_some(estimate.level),
            );
            let ground = self.layers(&column).0;
            let top = match fluid {
                Some(fluid) => strewn
                    .and_then(|features| features.on_the_sea(self.seed, at, &column, self))
                    .filter(|&(_, block)| self.is_seen_from_afar(block))
                    .map_or(fluid, |(top, block)| Top {
                        height: clamp_height(top),
                        block,
                    }),
                None => Top {
                    height: clamp_height(surface),
                    block: ground,
                },
            };
            let shown = standing
                .and_then(|features| {
                    let count = || work::count(&self.work.tile_anchors);
                    features.crown_over(self.seed, at, &column, ground, count)
                })
                .map(|(height, block)| Top {
                    height: clamp_height(height),
                    block,
                })
                .filter(|crown| crown.height > top.height)
                .unwrap_or(top);
            // The ground shows through the fluid alone, not through what lies on it.
            let under = if fluid == Some(shown) {
                Under::seen_through(ground)
            } else {
                Under::NOTHING
            };
            (shown, under)
        })
    }
}

/// A height as a tile holds it; the generator never leaves the world (`LandOutOfWorld`).
fn clamp_height(height: i32) -> i16 {
    i16::try_from(height).unwrap_or(if height < 0 { i16::MIN } else { i16::MAX })
}

#[cfg(test)]
mod tests;
