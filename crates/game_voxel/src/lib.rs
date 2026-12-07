//! Pure voxel data: coordinates (`ChunkPos`, `BlockPos`), `BlockId`, paletted chunk storage,
//! meshing and ambient occlusion. No Bevy, to stay fast to build and test.
//!
//! Format and conventions: `docs/adr/0005-chunk-format.md`, rules: `crates/game_voxel/AGENTS.md`.
