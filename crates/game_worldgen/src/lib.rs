//! Procedural world generation: a pure function of (seed, block registry, chunk position).
//! No Bevy, no I/O, no clock, no shared state: chunks can be generated in any order, on any
//! thread, and the same inputs always give the same bytes (checked by golden hashes).
//!
//! First version (plan step W1 of the report "Serveur réseau et génération procédurale"):
//! a 2D heightmap from fractal noise, grass/dirt/stone surface layers, sand at and below sea
//! level, and a bedrock floor. Runs on the server only; clients receive chunks.
//! Rules: `crates/game_worldgen/AGENTS.md`.

mod hash;
mod noise;

use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos, WORLD_MIN_Y,
};
use noise::Noise2d;

/// Surface height (y of a column's top solid block) is `BASE_HEIGHT + floor(noise * AMPLITUDE)`.
const BASE_HEIGHT: i32 = 16;
const AMPLITUDE: i32 = 40;
/// Bounds of every column's surface height: the noise is clamped to `[-1, 1]`.
const MIN_HEIGHT: i32 = BASE_HEIGHT - AMPLITUDE;
const MAX_HEIGHT: i32 = BASE_HEIGHT + AMPLITUDE;
/// Columns whose surface is at most `SEA_LEVEL + 1` get sand instead of grass and dirt.
const SEA_LEVEL: i32 = 0;
/// Blocks above the stone: the top block plus `SURFACE_DEPTH - 1` filler blocks.
const SURFACE_DEPTH: i32 = 4;
/// Bedrock fills 1 to `BEDROCK_LAYERS` blocks from `WORLD_MIN_Y`, chosen per column.
const BEDROCK_LAYERS: i32 = 3;
const BEDROCK_TOP: i32 = WORLD_MIN_Y + BEDROCK_LAYERS - 1;

/// Salts name each use of the seed (see `hash::salt`).
const HEIGHT_SALT: u64 = hash::salt("core:height");
const BEDROCK_SALT: u64 = hash::salt("core:bedrock");

/// A block the generator needs is missing from the registry.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("world generation needs block `{0}`, which no loaded pack defines")]
pub struct MissingBlock(pub &'static str);

/// Generates chunks for one world. Shareable across threads: generation only takes `&self`.
pub struct WorldGenerator {
    seed: u64,
    height: Noise2d,
    blocks: Blocks,
}

/// Blocks resolved by name once, so content packs decide the ids.
#[derive(Clone, Copy)]
struct Blocks {
    stone: BlockId,
    dirt: BlockId,
    grass: BlockId,
    sand: BlockId,
    /// Optional: without it the world floor is stone.
    bedrock: Option<BlockId>,
}

impl WorldGenerator {
    /// Resolves `core:stone`, `core:dirt`, `core:grass`, `core:sand` (required) and
    /// `core:bedrock` (optional) in `registry`.
    pub fn new(seed: u64, registry: &BlockRegistry) -> Result<Self, MissingBlock> {
        let id = |name: &'static str| registry.id_of(name).ok_or(MissingBlock(name));
        let blocks = Blocks {
            stone: id("core:stone")?,
            dirt: id("core:dirt")?,
            grass: id("core:grass")?,
            sand: id("core:sand")?,
            bedrock: registry.id_of("core:bedrock"),
        };
        Ok(Self {
            seed,
            height: Noise2d::fbm(hash::splitmix64(seed ^ HEIGHT_SALT), 1.0 / 128.0, 4),
            blocks,
        })
    }

    /// The chunk at `pos`, compacted (canonical bytes). Chunks outside the world are air.
    pub fn generate_chunk(&self, pos: ChunkPos) -> ChunkStorage {
        let air = ChunkStorage::Uniform(BlockId::AIR);
        let stone = ChunkStorage::Uniform(self.blocks.stone);
        if !pos.is_in_world() {
            return air;
        }
        let y_min = pos.block(LocalPos::default()).y;
        let y_max = y_min + CHUNK_SIZE - 1;
        let has_bedrock = self.blocks.bedrock.is_some() && y_min <= BEDROCK_TOP;
        // Early exits from the global height bounds, before sampling any noise.
        if y_min > MAX_HEIGHT {
            return air;
        }
        if !has_bedrock && y_max <= MIN_HEIGHT - SURFACE_DEPTH {
            return stone;
        }

        // Surface height of each column. The first 32×32 local positions are the y = 0
        // layer, so `heights` is indexed like `LocalPos::index` restricted to that layer.
        let mut heights = [0; (CHUNK_SIZE * CHUNK_SIZE) as usize];
        for (h, local) in heights.iter_mut().zip(LocalPos::all()) {
            let column = pos.block(local);
            *h = self.surface_height(column.x, column.z);
        }
        let lowest = heights.iter().copied().min().unwrap_or(MIN_HEIGHT);
        let highest = heights.iter().copied().max().unwrap_or(MAX_HEIGHT);
        // Same early exits with this chunk's own columns.
        if y_min > highest {
            return air;
        }
        if !has_bedrock && y_max <= lowest - SURFACE_DEPTH {
            return stone;
        }

        let mut chunk = air;
        for local in LocalPos::all() {
            let surface = heights[local.index() % heights.len()];
            let block = self.block_at(pos.block(local), surface);
            if block != BlockId::AIR {
                chunk.set(local, block);
            }
        }
        chunk.compact();
        chunk
    }

    fn surface_height(&self, x: i32, z: i32) -> i32 {
        // `floor` is exact; the noise is in [-1, 1], so the result is in the height bounds.
        BASE_HEIGHT + (self.height.sample(x, z) * AMPLITUDE as f32).floor() as i32
    }

    fn block_at(&self, pos: BlockPos, surface: i32) -> BlockId {
        let b = self.blocks;
        if pos.y > surface {
            return BlockId::AIR;
        }
        if let Some(bedrock) = b.bedrock
            && pos.y <= BEDROCK_TOP
            && pos.y <= self.bedrock_top(pos)
        {
            return bedrock;
        }
        let (top, filler) = if surface <= SEA_LEVEL + 1 {
            (b.sand, b.sand)
        } else {
            (b.grass, b.dirt)
        };
        match pos.y {
            y if y == surface => top,
            y if y > surface - SURFACE_DEPTH => filler,
            _ => b.stone,
        }
    }

    /// Highest bedrock block of the column: `WORLD_MIN_Y` plus 0 to `BEDROCK_LAYERS - 1`.
    fn bedrock_top(&self, pos: BlockPos) -> i32 {
        let h = hash::column(self.seed, BEDROCK_SALT, pos.x, pos.z);
        // The remainder is below BEDROCK_LAYERS, so the cast is lossless.
        WORLD_MIN_Y + (h % BEDROCK_LAYERS as u64) as i32
    }
}
