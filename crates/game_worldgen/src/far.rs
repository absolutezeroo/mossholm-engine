//! The far view's tiles of untouched land (ADR 0046): [`WorldGenerator::surface_tile`] gives a
//! `game_voxel::SurfaceTile` of the generated world, by one of two paths (`TilePath`):
//!
//! - **exact**: each sample's highest generated block seen from afar
//!   (`game_voxel::far::is_seen_from_afar`: not one a body walks through), features included, looked for
//!   down from the highest of all (`feature_tops`) in the generated chunks: the world as it is
//!   generated, the near level's (about 3 ms a level 1 tile, prototype P0);
//! - **estimated**: each sample's 2D surface (`estimate`) and the top block its biome's layers
//!   give it, no chunk column sampled and no cache touched (about 0.3 ms a tile at every level;
//!   bare ground, within a block of the exact top on average).
//!
//! Under a sea (`crate::sea`) or a course, both give its surface where the ground lies below it,
//! or what is strewn on the sea there (`Features::on_the_sea`);
//! the estimated path shows a wide enough course at least one sample wide, or it would come and go
//! along its way.
//!
//! The server corrects both with the columns players edited (`game_server`); the exact path
//! fills the generator's column caches like chunk generation does, so the server builds tiles
//! with a generator of its own.

use std::collections::BTreeMap;

use game_voxel::{
    BlockId, BlockPos, ChunkPos, SurfaceTile, TILE_SAMPLES, Top, WORLD_MIN_Y, far::TileKey,
};

use crate::column::{ColumnEstimate, NearestCourses};
use crate::{Generated, WorldGenerator, work};

/// How a tile of untouched land is built.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TilePath {
    /// Every sample's highest generated block seen from afar: the world as generated (features
    /// included).
    Exact,
    /// Every sample's 2D surface and its biome's top block: no feature, no 3D density.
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
        SurfaceTile::from_fn(|sx, sz| {
            let (x, z) = key.sample_column(sx, sz);
            let (chunk, local) = BlockPos::new(x, 0, z).split();
            let column = tops
                .entry((chunk.x, chunk.z))
                .or_insert_with(|| self.feature_tops(chunk.x, chunk.z));
            let Some(&highest) = column.get(local.index() % (TILE_SAMPLES * TILE_SAMPLES)) else {
                return Top::EMPTY;
            };
            let own = self.column(x, z);
            let breached = self.breached(x, z);
            // The terrain's own top is taken whatever it is; an entrance took it away.
            let lowest = if breached { WORLD_MIN_Y } else { own.height };
            let mut found = Top::EMPTY;
            for height in (lowest.min(highest)..=highest).rev() {
                // A top an entrance lowered under the level is dry.
                if let Some(surface) = self.fluid_over(height, own.level, own.course)
                    && !breached
                {
                    return surface;
                }
                let (holder, inside) = BlockPos::new(x, height, z).split();
                let chunk = chunks
                    .entry(holder)
                    .or_insert_with(|| self.generate(holder));
                // A block that reaches the surface of the fluid it stands in is under it.
                let fluid = chunk.fluids.as_ref().map(|fluids| fluids.get(inside));
                found = Top {
                    height: clamp_height(height),
                    block: fluid
                        .filter(|&fluid| fluid != BlockId::AIR)
                        .unwrap_or_else(|| chunk.blocks.get(inside)),
                };
                if self.is_seen_from_afar(found.block) {
                    break;
                }
            }
            found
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
        SurfaceTile::from_fn(|sx, sz| {
            work::count(&self.work.tile_estimates);
            let Some(estimate) = rows.get(sz).and_then(|row| row.get(sx)) else {
                return Top::EMPTY;
            };
            let ColumnEstimate {
                climate,
                biome,
                surface,
                ..
            } = *estimate;
            let fluid = self.fluid_over(surface, estimate.level, estimate.course);
            let strewn = self
                .features
                .as_ref()
                .filter(|features| !estimate.course && features.cover_the_sea(biome));
            if let Some(fluid) = fluid
                && strewn.is_none()
            {
                return fluid;
            }
            let (x, z) = key.sample_column(sx, sz);
            let column = self
                .sampler
                .covered(x, z, surface, biome, climate, courses.around(x, z));
            if let Some(fluid) = fluid {
                let on_it = strewn
                    .and_then(|features| features.on_the_sea(self.seed, (x, z), &column, self))
                    .filter(|&(_, block)| self.is_seen_from_afar(block));
                return on_it.map_or(fluid, |(top, block)| Top {
                    height: clamp_height(top),
                    block,
                });
            }
            Top {
                height: clamp_height(estimate.surface),
                block: self.layers(&column).0,
            }
        })
    }
}

/// A height as a tile holds it; the generator never leaves the world (`LandOutOfWorld`).
fn clamp_height(height: i32) -> i16 {
    i16::try_from(height).unwrap_or(if height < 0 { i16::MIN } else { i16::MAX })
}

#[cfg(test)]
mod tests;
