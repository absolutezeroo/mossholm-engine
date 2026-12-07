//! Temporary client-side terrain, so there is something to play on before chunk streaming.
//!
//! ponytail: replaced by chunks streamed from the server; the client must not generate
//! the world it plays in (the server is authoritative).

use game_sim::VoxelWorld;
use game_voxel::{
    AIR_NAME, BlockDef, BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos,
    ChunkStorage, LocalPos, RegistryError,
};

pub const GRASS: BlockId = BlockId(1);
pub const DIRT: BlockId = BlockId(2);
pub const STONE: BlockId = BlockId(3);
pub const SAND: BlockId = BlockId(4);

/// Registry matching the ids above, in id order.
// ponytail: hard-coded demo content until the client receives the registry from the server
// (later content steps).
pub fn registry() -> Result<BlockRegistry, RegistryError> {
    let block = BlockFlags::SOLID
        .union(BlockFlags::OPAQUE)
        .union(BlockFlags::BREAKABLE)
        .union(BlockFlags::PLACEABLE);
    let def = |name: &str, flags: BlockFlags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0, 0, 0],
    };
    BlockRegistry::new(vec![
        def(AIR_NAME, BlockFlags::default()),
        def("core:grass", block),
        def("core:dirt", block),
        def("core:stone", block),
        def("core:sand", block),
    ])
}

/// Chunks with x and z in `-radius..radius`, y in `-2..2`.
pub fn generate(radius: i32) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for cx in -radius..radius {
        for cz in -radius..radius {
            for cy in -2..2 {
                let pos = ChunkPos::new(cx, cy, cz);
                let mut storage = ChunkStorage::default();
                for local in LocalPos::all() {
                    let block = terrain(pos.block(local));
                    if block != BlockId::AIR {
                        storage.set(local, block);
                    }
                }
                storage.compact();
                world.insert_chunk(pos, storage);
            }
        }
    }
    world
}

/// Rolling hills from a few sines: deterministic and dependency-free.
fn terrain(pos: BlockPos) -> BlockId {
    let (x, z) = (pos.x as f32, pos.z as f32);
    let height = (9.0 * (x / 29.0).sin()
        + 7.0 * (z / 23.0).cos()
        + 4.0 * ((x + z) / 11.0).sin()
        + 2.0 * ((x - 2.0 * z) / 7.0).cos()) as i32;
    match pos.y {
        y if y > height => BlockId::AIR,
        y if y == height && height < -8 => SAND,
        y if y == height => GRASS,
        y if y > height - 4 => DIRT,
        _ => STONE,
    }
}

const _: () = assert!(CHUNK_SIZE == 32, "demo terrain assumes 32³ chunks");
