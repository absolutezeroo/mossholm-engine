//! The far view's tiles of untouched land (ADR 0046): [`WorldGenerator::surface_tile`] gives a
//! `game_voxel::SurfaceTile` of the generated world, by one of two paths (`TilePath`):
//!
//! - **exact**: each sample's highest generated block seen from afar
//!   (`game_voxel::far::is_seen_from_afar`: not one a body walks through), features included, looked for
//!   down from the highest of all (`feature_tops`) in the column's features drawn on their own, its
//!   terrain and its fluid (a thin stem shows as its cover, `Features::as_shown`): the world as it
//!   is generated, without its chunks but under a cave entrance and on a course (`NearColumn`);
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
use std::sync::Arc;

use game_voxel::{
    BlockId, BlockPos, CHUNK_VOLUME, ChunkPos, LocalPos, SurfaceTile, TILE_SAMPLES, Top,
    WORLD_MIN_Y,
    far::{TileKey, Under},
};

use crate::caves::Tube;
use crate::column::{COLUMNS, ColumnData, ColumnEstimate, NearestCourses};
use crate::features::FeatureView;
use crate::sea::Fluid;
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

    /// Computes part `part` (from 0) of what the exact tile of `key` reads, and keeps it for
    /// [`Self::surface_tile`]; `false` once there is none left. Cold, a tile takes many times
    /// longer than any of its parts: a thread that others wait for can stop between two. It
    /// changes no tile, only what is left to compute.
    pub fn prepare_exact_tile(&self, key: TileKey, part: usize) -> bool {
        let part = i32::try_from(part).unwrap_or(i32::MAX);
        let side = 1_i32 << key.level();
        let (x, z) = (key.x() * side, key.z() * side);
        // The features reach a chunk column from those around it.
        let reach = side + 2;
        let mut before = 0;
        if let Some(features) = &self.features {
            if part < reach * reach {
                self.anchors_in(features, x - 1 + part % reach, z - 1 + part / reach);
                return true;
            }
            before = reach * reach;
        }
        let part = part - before;
        if part < side * side {
            NearColumn::of(self, ChunkPos::new(x + part % side, 0, z + part / side));
            return true;
        }
        false
    }

    fn exact_tile(&self, key: TileKey) -> SurfaceTile {
        self.exact_tile_from(key, false)
    }

    /// The exact tile, every cell read in the generated chunks when `from_chunks`: the same tile,
    /// what the tests hold the other way of reading to.
    fn exact_tile_from(&self, key: TileKey, from_chunks: bool) -> SurfaceTile {
        work::count(&self.work.exact_tiles);
        let mut near: BTreeMap<(i32, i32), NearColumn> = BTreeMap::new();
        let mut chunks: BTreeMap<ChunkPos, Generated> = BTreeMap::new();
        SurfaceTile::from_samples(|sx, sz| {
            let (x, z) = key.sample_column(sx, sz);
            let (chunk, local) = BlockPos::new(x, 0, z).split();
            let near = near
                .entry((chunk.x, chunk.z))
                .or_insert_with(|| NearColumn::of(self, chunk));
            let i = local.index() % COLUMNS;
            let (Some(&highest), Some(&own)) = (near.tops.1.get(i), near.columns.columns.get(i))
            else {
                return (Top::EMPTY, Under::NOTHING);
            };
            // A top an entrance lowered is dry, and its ground is not the column's.
            let whole = near.tube.as_ref().is_none_or(|tube| !tube.breaches(i));
            let fluid = self
                .fluid_over(own.height, own.level, own.course)
                .filter(|_| whole);
            // The block of a cell from the column's top up, and the fluid it stands in. Over ground
            // no entrance opens there is nothing but the features and the fluid: the chunk itself
            // is needed under an entrance, and where a course's surface may flow.
            let mut cell = |y: i32| -> (BlockId, BlockId) {
                let flows = fluid.is_some() && own.course && y <= own.level;
                if from_chunks || !whole || flows {
                    let (holder, inside) = BlockPos::new(x, y, z).split();
                    let chunk = chunks
                        .entry(holder)
                        .or_insert_with(|| self.generate(holder));
                    let around = chunk.fluids.as_ref().map(|fluids| fluids.get(inside));
                    return (chunk.blocks.get(inside), around.unwrap_or(BlockId::AIR));
                }
                if y <= own.height {
                    return (self.top_block_at(&own, x, z), BlockId::AIR);
                }
                let block = near.feature_at(self, BlockPos::new(x, y, z));
                let around = self
                    .fluid_of(own.course)
                    .filter(|held| fluid.is_some() && y <= own.level && held.shares(block));
                (block, around.map_or(BlockId::AIR, Fluid::id))
            };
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
                // A block that reaches the surface of the fluid it stands in is under it.
                let (inside, around) = cell(y);
                height = y;
                block = if around == BlockId::AIR {
                    inside
                } else {
                    around
                };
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
            let lowest = (ground + 1..height)
                .rev()
                .find(|&y| cell(y).0 == BlockId::AIR);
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
        let mut courses = NearestCourses::new(&self.sampler, 0.5 * key.cell() as f32);
        // Row by row: what the land's fields are computed fastest in.
        let rows: Vec<[ColumnEstimate; TILE_SAMPLES]> = (0..TILE_SAMPLES)
            .map(|sz| {
                let columns: [(i32, i32); TILE_SAMPLES] =
                    std::array::from_fn(|sx| key.sample_column(sx, sz));
                let (xs, zs) = (columns.map(|(x, _)| x), columns.map(|(_, z)| z));
                self.sampler.estimates(&xs, &zs, &mut courses)
            })
            .collect();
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
            let ground = self.block_of(self.ground(&column).top, at.0, surface, at.1);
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

/// What the exact path reads of one chunk column, looked up once for its samples: its terrain, its
/// tops, and its features on their own. Generating the chunks that hold the tops gave the same cells
/// with their rock, their caves and their seals, for one or two cells read of each column.
struct NearColumn {
    columns: Arc<ColumnData>,
    /// The sky's tops, and the blocks' ([`WorldGenerator::feature_tops`]).
    tops: Arc<(Box<[i32]>, Box<[i32]>)>,
    tube: Option<Arc<Tube>>,
    view: Option<Arc<FeatureView>>,
    /// The features alone by chunk height, indexed like `LocalPos::index`, drawn when first read.
    drawn: BTreeMap<i32, Box<[BlockId]>>,
}

impl NearColumn {
    fn of(generator: &WorldGenerator, chunk: ChunkPos) -> Self {
        Self {
            columns: generator.column_data(chunk),
            tops: generator.final_tops(chunk.x, chunk.z),
            tube: generator.entrance(chunk),
            view: generator.feature_view(chunk),
            drawn: BTreeMap::new(),
        }
    }

    /// The feature's block at `pos`, a cell of this chunk column above its terrain; air where there
    /// is none.
    fn feature_at(&mut self, generator: &WorldGenerator, pos: BlockPos) -> BlockId {
        let (Some(features), Some(view)) = (&generator.features, &self.view) else {
            return BlockId::AIR;
        };
        let (chunk, local) = pos.split();
        if !chunk.is_in_world() {
            return BlockId::AIR;
        }
        let blocks = self.drawn.entry(chunk.y).or_insert_with(|| {
            // Over the terrain a chunk is air before its features are pasted: so they win the
            // same cells here. What this writes under the terrain's top is never read.
            let mut blocks = vec![BlockId::AIR; CHUNK_VOLUME];
            let origin = chunk.block(LocalPos::default());
            features.paste(view, origin.x, origin.y, origin.z, &mut blocks);
            blocks.into_boxed_slice()
        });
        blocks.get(local.index()).copied().unwrap_or(BlockId::AIR)
    }
}

/// A height as a tile holds it; the generator never leaves the world (`LandOutOfWorld`).
fn clamp_height(height: i32) -> i16 {
    i16::try_from(height).unwrap_or(if height < 0 { i16::MIN } else { i16::MAX })
}

#[cfg(test)]
mod tests;
