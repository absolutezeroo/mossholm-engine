//! What generating cost, counted where the work happens (`reports/Performance regression
//! tooling.md`, stage 1): how many chunk columns were sampled, features drawn, cave fields
//! evaluated, and which exit each chunk took. Unlike a timing, a count is exact and the same
//! on every machine, so a test holds it like a golden: a change that makes each cold chunk
//! sample nine chunk columns instead of one shows the day it lands, with its cause.
//!
//! Counts are relaxed atomic additions (the generator is shared between threads); two threads
//! may both compute a value a cache did not hold yet, so counts are exact only on one thread,
//! which is how the tests read them. They change no output.

use std::sync::atomic::{AtomicU64, Ordering};

/// A copy of the counters, read by [`crate::WorldGenerator::work`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GenerationWork {
    /// `generate_chunk` calls (chunks outside the world included).
    pub chunks: u64,
    /// Chunks answered uniform from the global bounds, before any chunk column is read.
    pub uniform_by_world_bounds: u64,
    /// Chunks answered uniform from their chunk column's terrain and the features' reach.
    pub uniform_by_column_bounds: u64,
    /// Chunks answered air from their chunk column's feature view.
    pub uniform_by_feature_view: u64,
    /// Chunks filled voxel by voxel.
    pub filled: u64,
    /// Chunk columns sampled (`ColumnData`: climate, splines, the density lattice): the
    /// costliest step, cached per chunk column.
    pub column_samples: u64,
    /// Chunk columns whose feature anchors were drawn.
    pub feature_anchor_draws: u64,
    /// Biomes read alone, one per candidate of the drawn anchors that its chance and its groves keep.
    pub biome_samples: u64,
    /// Block columns computed alone for the features' anchors (an anchor and its four neighbours,
    /// once its biome and chance passed): what replaced sampling every
    /// neighbouring chunk column.
    pub anchor_columns: u64,
    /// Chunk columns whose merged feature view was built (it reads the 3×3 chunk columns around).
    pub feature_views: u64,
    /// Cave fields evaluated for a chunk (`Caves::chunk`).
    pub cave_fields: u64,
    /// Chunk columns whose cave entrance candidate was evaluated.
    pub entrance_draws: u64,
    /// Chunk columns whose breached tops were searched in generated chunks.
    pub breached_tops: u64,
    /// Chunks whose cubes were asked for the veins that may reach them (`Veins::near`).
    pub vein_draws: u64,
    /// Chunks of rock alone, of several or with veins laid in it: no block column was sampled to fill
    /// them.
    pub veined: u64,
    /// Chunk columns whose rocks were found (`Rocks::column`); none without a `geology`.
    pub rock_columns: u64,
    /// Far view samples taken from the 2D noises (`TilePath::Estimated`, ADR 0046).
    pub tile_estimates: u64,
    /// Cells of the features' grids read for those samples, whatever they grow.
    pub tile_anchors: u64,
    /// Far view tiles built by the exact path (`TilePath::Exact`).
    pub exact_tiles: u64,
}

/// The live counters a generator keeps.
#[derive(Debug, Default)]
pub(crate) struct WorkCounters {
    pub chunks: AtomicU64,
    pub uniform_by_world_bounds: AtomicU64,
    pub uniform_by_column_bounds: AtomicU64,
    pub uniform_by_feature_view: AtomicU64,
    pub filled: AtomicU64,
    pub column_samples: AtomicU64,
    pub feature_anchor_draws: AtomicU64,
    pub biome_samples: AtomicU64,
    pub anchor_columns: AtomicU64,
    pub feature_views: AtomicU64,
    pub cave_fields: AtomicU64,
    pub entrance_draws: AtomicU64,
    pub breached_tops: AtomicU64,
    pub vein_draws: AtomicU64,
    pub veined: AtomicU64,
    pub rock_columns: AtomicU64,
    pub tile_estimates: AtomicU64,
    pub tile_anchors: AtomicU64,
    pub exact_tiles: AtomicU64,
}

/// One more of `counter`.
pub(crate) fn count(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::Relaxed);
}

impl WorkCounters {
    pub fn read(&self) -> GenerationWork {
        let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
        GenerationWork {
            chunks: read(&self.chunks),
            uniform_by_world_bounds: read(&self.uniform_by_world_bounds),
            uniform_by_column_bounds: read(&self.uniform_by_column_bounds),
            uniform_by_feature_view: read(&self.uniform_by_feature_view),
            filled: read(&self.filled),
            column_samples: read(&self.column_samples),
            feature_anchor_draws: read(&self.feature_anchor_draws),
            biome_samples: read(&self.biome_samples),
            anchor_columns: read(&self.anchor_columns),
            feature_views: read(&self.feature_views),
            cave_fields: read(&self.cave_fields),
            entrance_draws: read(&self.entrance_draws),
            breached_tops: read(&self.breached_tops),
            vein_draws: read(&self.vein_draws),
            veined: read(&self.veined),
            rock_columns: read(&self.rock_columns),
            tile_estimates: read(&self.tile_estimates),
            tile_anchors: read(&self.tile_anchors),
            exact_tiles: read(&self.exact_tiles),
        }
    }
}
