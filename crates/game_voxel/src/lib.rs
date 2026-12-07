//! Pure voxel data: coordinates (`ChunkPos`, `BlockPos`, fixed-point `SubBlockPos`), `BlockId`,
//! paletted chunk storage, meshing, ambient occlusion and the block raycast.
//! No Bevy, to stay fast to build and test.
//!
//! Format and conventions: `docs/adr/0005-chunk-format.md`, rules: `crates/game_voxel/AGENTS.md`.

mod codec;
mod coords;
mod fixed;
mod mesher;
mod raycast;
mod storage;

pub use codec::{CHUNK_FORMAT_VERSION, DecodeError};
pub use coords::{
    BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, LocalPos, WORLD_HALF_EXTENT, WORLD_MAX_Y,
    WORLD_MIN_Y,
};
pub use fixed::{Aabb, SUB_BLOCK_SHIFT, SUB_BLOCK_UNITS, SubBlockPos};
pub use mesher::{ChunkMesh, PaddedChunk, mesh_naive};
pub use raycast::{Face, RayHit, raycast};
pub use storage::{BlockId, ChunkStorage, Paletted};
