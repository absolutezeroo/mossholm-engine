//! Pure voxel data: coordinates (`ChunkPos`, `BlockPos`), `BlockId`, paletted chunk storage,
//! meshing and ambient occlusion. No Bevy, to stay fast to build and test.
//!
//! Format and conventions: `docs/adr/0005-chunk-format.md`, rules: `crates/game_voxel/AGENTS.md`.

mod codec;
mod coords;
mod mesher;
mod storage;

pub use codec::{CHUNK_FORMAT_VERSION, DecodeError};
pub use coords::{
    BlockPos, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, LocalPos, WORLD_HALF_EXTENT, WORLD_MAX_Y,
    WORLD_MIN_Y,
};
pub use mesher::{ChunkMesh, PaddedChunk, mesh_naive};
pub use storage::{BlockId, ChunkStorage, Paletted};
