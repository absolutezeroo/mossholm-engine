//! Procedural world generation: a pure function of (seed, block registry, chunk position).
//! No Bevy, no I/O, no clock: chunks can be generated in any order, on any thread, and the
//! same inputs always give the same bytes (checked by golden hashes). The only shared state
//! is a cache of per-column data, itself a pure function of the seed.
//!
//! Plan steps W1-W2 of the report "Serveur réseau et génération procédurale": per block
//! column, four climate noises go through splines to a surface height, and the nearest
//! climate point picks the biome, which picks the surface layers. Sand at and below sea
//! level, and a bedrock floor. Runs on the server only; clients receive chunks.
//! Rules: `crates/game_worldgen/AGENTS.md`.

mod biome;
mod climate;
mod column;
mod hash;
mod noise;
mod spline;

use std::sync::Arc;

pub use biome::Biome;
pub use climate::Climate;
pub use column::Column;

use biome::Layers;
use column::{COLUMNS, ColumnCache, ColumnData, ColumnSampler};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos, WORLD_MIN_Y,
};

/// Columns whose surface is at most `SEA_LEVEL + 1` get sand instead of their biome's layers.
const SEA_LEVEL: i32 = 0;
/// Blocks above the stone: the top block plus `SURFACE_DEPTH - 1` filler blocks.
const SURFACE_DEPTH: i32 = 4;
/// Bedrock fills 1 to `BEDROCK_LAYERS` blocks from `WORLD_MIN_Y`, chosen per column.
const BEDROCK_LAYERS: i32 = 3;
const BEDROCK_TOP: i32 = WORLD_MIN_Y + BEDROCK_LAYERS - 1;

/// Salts name each use of the seed (see `hash::salt`).
const BEDROCK_SALT: u64 = hash::salt("core:bedrock");

/// A block the generator needs is missing from the registry.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("world generation needs block `{0}`, which no loaded pack defines")]
pub struct MissingBlock(pub &'static str);

fn block_id(registry: &BlockRegistry, name: &'static str) -> Result<BlockId, MissingBlock> {
    registry.id_of(name).ok_or(MissingBlock(name))
}

/// Generates chunks for one world. Shareable across threads: generation only takes `&self`.
pub struct WorldGenerator {
    seed: u64,
    sampler: ColumnSampler,
    /// Bounds of every column's surface height, from the splines' ranges.
    min_height: i32,
    max_height: i32,
    columns: ColumnCache,
    blocks: Blocks,
}

/// Blocks resolved by name once, so content packs decide the ids.
#[derive(Clone, Copy)]
struct Blocks {
    stone: BlockId,
    sand: BlockId,
    /// Optional: without it the world floor is stone.
    bedrock: Option<BlockId>,
    /// Surface layers, indexed by `Biome as usize`.
    biomes: [Layers; 3],
}

impl WorldGenerator {
    /// Resolves `core:stone`, `core:sand` and every biome's surface blocks (`core:grass`,
    /// `core:dirt`), all required, and `core:bedrock` (optional) in `registry`.
    pub fn new(seed: u64, registry: &BlockRegistry) -> Result<Self, MissingBlock> {
        let blocks = Blocks {
            stone: block_id(registry, "core:stone")?,
            sand: block_id(registry, "core:sand")?,
            bedrock: registry.id_of("core:bedrock"),
            biomes: biome::resolve_layers(registry)?,
        };
        let sampler = ColumnSampler::new(seed);
        let (min_height, max_height) = sampler.height_bounds();
        Ok(Self {
            seed,
            sampler,
            min_height,
            max_height,
            columns: ColumnCache::default(),
            blocks,
        })
    }

    /// Surface height, biome and climate of the block column `(x, z)`.
    pub fn column(&self, x: i32, z: i32) -> Column {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        self.column_data(chunk).columns[local.index() % COLUMNS]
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
        // Early exits from the global height bounds, before touching any column.
        if y_min > self.max_height {
            return air;
        }
        if !has_bedrock && y_max <= self.min_height - SURFACE_DEPTH {
            return stone;
        }

        // Same early exits with this chunk column's own bounds.
        let columns = self.column_data(pos);
        if y_min > columns.highest {
            return air;
        }
        if !has_bedrock && y_max <= columns.lowest - SURFACE_DEPTH {
            return stone;
        }

        let mut chunk = air;
        for local in LocalPos::all() {
            let column = &columns.columns[local.index() % COLUMNS];
            let block = self.block_at(pos.block(local), column);
            if block != BlockId::AIR {
                chunk.set(local, block);
            }
        }
        chunk.compact();
        chunk
    }

    /// Shared by the 32 vertical chunks of `chunk`'s column (only its x and z count).
    fn column_data(&self, chunk: ChunkPos) -> Arc<ColumnData> {
        self.columns.get(&self.sampler, chunk.x, chunk.z)
    }

    fn block_at(&self, pos: BlockPos, column: &Column) -> BlockId {
        let b = self.blocks;
        let surface = column.height;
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
            let layers = b.biomes[column.biome as usize];
            (layers.top, layers.filler)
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
