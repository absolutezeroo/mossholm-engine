//! Pure voxel data: coordinates (`ChunkPos`, `BlockPos`, fixed-point `SubBlockPos`), `BlockId`,
//! paletted chunk storage, meshing, ambient occlusion and the block raycast.
//! No Bevy, to stay fast to build and test.
//!
//! Format and conventions: `docs/adr/0005-chunk-format.md`, rules: `crates/game_voxel/AGENTS.md`.

#![warn(clippy::too_many_arguments)]

pub mod appearance;
mod block_id;
mod cell;
pub mod chunk;
mod emission;
pub mod far;
pub mod fluid;
pub mod interact;
mod item;
pub mod light;
pub mod mesher;
pub mod mining;
pub mod motion;
mod names;
pub mod raycast;
pub mod registry;
pub mod shape;
pub mod spatial;
pub mod surface;
pub mod tiles;

pub use block_id::BlockId;
pub use cell::Cell;
pub use chunk::storage::{ChunkRevision, ChunkStorage};
// At the root for `tests/far_golden.rs`, pinned to its text: they go when its format changes.
pub use far::{SurfaceTile, TILE_SAMPLES, Top};
pub use item::ItemTypeId;
pub use registry::{AIR_NAME, BlockFlags, BlockRegistry};
pub use spatial::coords::{
    BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, LocalPos, WORLD_HALF_EXTENT, WORLD_MAX_Y,
    WORLD_MIN_Y,
};
pub use spatial::edge::LandEdge;
pub use spatial::face::Face;
pub use spatial::fixed::{Aabb, SUB_BLOCK_UNITS, SubBlockPos};
