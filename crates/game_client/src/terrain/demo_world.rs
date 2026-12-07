//! Temporary client-side terrain, so there is something to play on before chunk streaming.
//!
//! ponytail: replaced by chunks streamed from the server; the client must not generate
//! the world it plays in (the server is authoritative).

use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos};

/// Blocks the demo terrain is made of, resolved by name from the loaded content.
struct DemoBlocks {
    grass: BlockId,
    dirt: BlockId,
    stone: BlockId,
    sand: BlockId,
}

#[derive(Debug, thiserror::Error)]
#[error("the demo terrain needs block `{0}`, which no loaded pack defines")]
pub struct MissingBlock(&'static str);

impl DemoBlocks {
    fn resolve(registry: &BlockRegistry) -> Result<Self, MissingBlock> {
        let id = |name: &'static str| registry.id_of(name).ok_or(MissingBlock(name));
        Ok(Self {
            grass: id("core:grass")?,
            dirt: id("core:dirt")?,
            stone: id("core:stone")?,
            sand: id("core:sand")?,
        })
    }
}

/// Chunks with x and z in `-radius..radius`, y in `-2..2`.
pub fn generate(radius: i32, registry: &BlockRegistry) -> Result<VoxelWorld, MissingBlock> {
    let blocks = DemoBlocks::resolve(registry)?;
    let mut world = VoxelWorld::default();
    for cx in -radius..radius {
        for cz in -radius..radius {
            for cy in -2..2 {
                let pos = ChunkPos::new(cx, cy, cz);
                let mut storage = ChunkStorage::default();
                for local in LocalPos::all() {
                    let block = terrain(pos.block(local), &blocks);
                    if block != BlockId::AIR {
                        storage.set(local, block);
                    }
                }
                storage.compact();
                world.insert_chunk(pos, storage);
            }
        }
    }
    Ok(world)
}

/// Rolling hills from a few sines: deterministic and dependency-free.
fn terrain(pos: BlockPos, blocks: &DemoBlocks) -> BlockId {
    let (x, z) = (pos.x as f32, pos.z as f32);
    let height = (9.0 * (x / 29.0).sin()
        + 7.0 * (z / 23.0).cos()
        + 4.0 * ((x + z) / 11.0).sin()
        + 2.0 * ((x - 2.0 * z) / 7.0).cos()) as i32;
    match pos.y {
        y if y > height => BlockId::AIR,
        y if y == height && height < -8 => blocks.sand,
        y if y == height => blocks.grass,
        y if y > height - 4 => blocks.dirt,
        _ => blocks.stone,
    }
}

const _: () = assert!(CHUNK_SIZE == 32, "demo terrain assumes 32³ chunks");
