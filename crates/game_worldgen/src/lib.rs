//! Procedural world generation: a pure function of (seed, settings, block registry, chunk
//! position). The settings come from the content pack's `worldgen.ron`
//! ([`game_content::WorldgenSettings`]).
//! No Bevy, no I/O, no clock: chunks can be generated in any order, on any thread, and the
//! same inputs always give the same bytes (checked by golden hashes). The only shared state
//! is a cache of per-column data, itself a pure function of the seed.
//!
//! Plan steps W1-W3 of the report "Serveur réseau et génération procédurale": per block
//! column, four climate noises go through splines to a surface height and a roughness; a 3D
//! density in a band around that surface, sampled on a coarse lattice, adds overhangs and
//! small cliffs (`density`). The nearest climate point picks the biome, which picks the
//! surface layers. Sand at and below sea level, and a bedrock floor. Runs on the server
//! only; clients receive chunks. Rules: `crates/game_worldgen/AGENTS.md`.

mod biome;
mod climate;
mod column;
mod density;
mod hash;
mod noise;
mod spline;

use std::sync::Arc;

pub use biome::Biome;
pub use climate::Climate;
pub use column::{Column, DEFAULT_COLUMN_CACHE};

use biome::Layers;
use column::{COLUMNS, ColumnCache, ColumnData, ColumnSampler};
use density::LatticeColumn;
use game_content::{ContentError, WorldgenSettings};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos, WORLD_MAX_Y,
    WORLD_MIN_Y,
};
/// Surface layers: a solid block right under air is the top block, the next
/// `SURFACE_DEPTH - 1` solid blocks under it are filler. Applies under every air gap, so the
/// ground under an overhang gets its layers too.
const SURFACE_DEPTH: i32 = 4;
/// Bedrock fills 1 to `BEDROCK_LAYERS` blocks from `WORLD_MIN_Y`, chosen per column.
const BEDROCK_LAYERS: i32 = 3;
const BEDROCK_TOP: i32 = WORLD_MIN_Y + BEDROCK_LAYERS - 1;

/// Salts name each use of the seed (see `hash::salt`).
const BEDROCK_SALT: u64 = hash::salt("core:bedrock");

/// Why a generator could not be built.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum WorldGenError {
    /// A block the generator needs is missing from the registry.
    #[error("world generation needs block `{0}`, which no loaded pack defines")]
    MissingBlock(String),
    /// The settings break a rule of `game_content::validate_worldgen`.
    #[error("invalid world generation settings:{}", .0.iter().map(|e| format!("\n  - {e}")).collect::<String>())]
    Invalid(Vec<ContentError>),
    /// The splines and the density band reach beyond the world's height.
    #[error(
        "terrain spans y {lowest}..={highest}, beyond the world's {WORLD_MIN_Y}..{WORLD_MAX_Y}"
    )]
    OutOfWorld { lowest: i32, highest: i32 },
}

fn block_id(registry: &BlockRegistry, name: &str) -> Result<BlockId, WorldGenError> {
    registry
        .id_of(name)
        .ok_or_else(|| WorldGenError::MissingBlock(name.to_owned()))
}

/// Generates chunks for one world. Shareable across threads: generation only takes `&self`.
pub struct WorldGenerator {
    seed: u64,
    sampler: ColumnSampler,
    /// In every column, blocks at or below `min_height` are solid and blocks above
    /// `max_height` are air (splines' ranges plus the density band).
    min_height: i32,
    max_height: i32,
    columns: ColumnCache,
    blocks: Blocks,
    /// Columns whose top block is at most `sea_level + 1` get sand instead of their
    /// biome's layers.
    sea_level: i32,
    /// Biome names, indexed by `Biome`.
    biome_names: Box<[String]>,
}

/// Blocks resolved by name once, so content packs decide the ids.
struct Blocks {
    stone: BlockId,
    sand: BlockId,
    /// Optional: without it the world floor is stone.
    bedrock: Option<BlockId>,
    /// Surface layers, indexed by `Biome`.
    biomes: Box<[Layers]>,
}

impl WorldGenerator {
    /// Resolves `core:stone` and `core:sand` (required) and `core:bedrock` (optional) in
    /// `registry`, then validates `settings` against it (`game_content::validate_worldgen`,
    /// biome blocks included) and checks that the terrain fits in the world's height.
    pub fn new(
        seed: u64,
        settings: &WorldgenSettings,
        registry: &BlockRegistry,
    ) -> Result<Self, WorldGenError> {
        let stone = block_id(registry, "core:stone")?;
        let sand = block_id(registry, "core:sand")?;
        let errors = game_content::validate_worldgen(settings, registry);
        if !errors.is_empty() {
            return Err(WorldGenError::Invalid(errors));
        }
        let blocks = Blocks {
            stone,
            sand,
            bedrock: registry.id_of("core:bedrock"),
            biomes: biome::resolve_layers(&settings.biomes, registry)?,
        };
        let sampler = ColumnSampler::new(seed, settings);
        let (min_height, max_height) = sampler.height_bounds();
        // Also bounds the size of the density lattice of a chunk column.
        if min_height < WORLD_MIN_Y || max_height >= WORLD_MAX_Y {
            return Err(WorldGenError::OutOfWorld {
                lowest: min_height,
                highest: max_height,
            });
        }
        Ok(Self {
            seed,
            sampler,
            min_height,
            max_height,
            columns: ColumnCache::default(),
            blocks,
            sea_level: settings.sea_level,
            biome_names: settings.biomes.iter().map(|b| b.name.clone()).collect(),
        })
    }

    /// The same generator with a column cache of `capacity` chunk columns (at least 1;
    /// [`DEFAULT_COLUMN_CACHE`] otherwise). Changes memory and speed, never the output.
    #[must_use]
    pub fn with_column_cache(mut self, capacity: usize) -> Self {
        self.columns = ColumnCache::new(capacity);
        self
    }

    /// Name of a biome (`core:plains`), `None` for an index outside the settings' table.
    pub fn biome_name(&self, biome: Biome) -> Option<&str> {
        self.biome_names
            .get(usize::from(biome.0))
            .map(String::as_str)
    }

    /// Top solid block, biome and climate of the block column `(x, z)`.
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
        // Early exits from the global bounds, before touching any column. A block is stone
        // when it and the `SURFACE_DEPTH` blocks above it are solid.
        if y_min > self.max_height {
            return air;
        }
        if !has_bedrock && y_max + SURFACE_DEPTH <= self.min_height {
            return stone;
        }

        // Same early exits with this chunk column's own bounds.
        let columns = self.column_data(pos);
        if y_min > columns.highest {
            return air;
        }
        if !has_bedrock && y_max + SURFACE_DEPTH <= columns.solid_up_to {
            return stone;
        }
        self.fill_chunk(pos, &columns)
    }

    /// Every voxel of the chunk, without early exits.
    fn fill_chunk(&self, pos: ChunkPos, columns: &ColumnData) -> ChunkStorage {
        let mut chunk = ChunkStorage::Uniform(BlockId::AIR);
        let y_min = pos.block(LocalPos::default()).y;
        let y_max = y_min + CHUNK_SIZE - 1;
        let mut noise = LatticeColumn::default();
        for local in LocalPos::all().take(COLUMNS) {
            let i = local.index();
            let BlockPos { x, z, .. } = pos.block(local);
            let (top, filler) = self.layers(&columns.columns[i]);
            let shape = columns.shapes[i];
            // Starting `SURFACE_DEPTH` blocks above the chunk sees every air block that
            // decides a layer inside it.
            let y_top = y_max + SURFACE_DEPTH;
            let (lo, hi) = (y_min.max(shape.band_bottom()), y_top.min(shape.band_top()));
            if lo <= hi {
                columns.lattice.column(x, z, lo, hi, &mut noise);
            }
            // Solid blocks counted down from the last air block above (`SURFACE_DEPTH` when
            // there is none within reach).
            let mut depth = SURFACE_DEPTH;
            for y in (y_min..=y_top).rev() {
                if !shape.is_solid(y, || noise.sample(y)) {
                    depth = 0;
                    continue;
                }
                depth = (depth + 1).min(SURFACE_DEPTH + 1);
                if y > y_max {
                    continue;
                }
                let block = match self.blocks.bedrock {
                    Some(bedrock) if y <= BEDROCK_TOP && y <= self.bedrock_top(x, z) => bedrock,
                    _ if depth == 1 => top,
                    _ if depth <= SURFACE_DEPTH => filler,
                    _ => self.blocks.stone,
                };
                // `y - y_min` is in 0..32 and `local` is in the y = 0 layer.
                let index = local.index() + (y - y_min) as usize * COLUMNS;
                if let Some(at) = LocalPos::from_index(index as u16) {
                    chunk.set(at, block);
                }
            }
        }
        chunk.compact();
        chunk
    }

    /// Shared by the 32 vertical chunks of `chunk`'s column (only its x and z count).
    fn column_data(&self, chunk: ChunkPos) -> Arc<ColumnData> {
        self.columns.get(&self.sampler, chunk.x, chunk.z)
    }

    /// Top and filler blocks of a column: sand near sea level, else its biome's.
    fn layers(&self, column: &Column) -> (BlockId, BlockId) {
        let b = &self.blocks;
        match b.biomes.get(usize::from(column.biome.0)) {
            Some(layers) if column.height > self.sea_level.saturating_add(1) => {
                (layers.top, layers.filler)
            }
            _ => (b.sand, b.sand),
        }
    }

    /// Highest bedrock block of the column: `WORLD_MIN_Y` plus 0 to `BEDROCK_LAYERS - 1`.
    fn bedrock_top(&self, x: i32, z: i32) -> i32 {
        let h = hash::column(self.seed, BEDROCK_SALT, x, z);
        // The remainder is below BEDROCK_LAYERS, so the cast is lossless.
        WORLD_MIN_Y + (h % BEDROCK_LAYERS as u64) as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The frozen settings the golden hashes were computed with (`tests/data`).
    pub(crate) fn settings() -> WorldgenSettings {
        game_content::parse_worldgen(include_str!("../tests/data/worldgen.ron")).unwrap()
    }

    fn generator() -> WorldGenerator {
        let defs = [
            "core:air",
            "core:stone",
            "core:dirt",
            "core:grass",
            "core:sand",
        ]
        .iter()
        .map(|name| game_voxel::BlockDef {
            name: (*name).to_owned(),
            flags: game_voxel::BlockFlags::SOLID,
            color: [0; 3],
        })
        .collect();
        WorldGenerator::new(42, &settings(), &BlockRegistry::new(defs).unwrap()).unwrap()
    }

    /// The early exits never change a chunk: every uniform chunk they return is what the
    /// full fill gives, across whole chunk columns (mountains, plains, sea floor).
    #[test]
    fn early_exits_agree_with_the_full_fill() {
        let generator = generator();
        let (mut exits, mut mixed) = (0, 0);
        for (cx, cz) in [(0, 0), (3, -9), (-4, 1), (-2, 4), (2, -2)] {
            let columns = generator.column_data(ChunkPos::new(cx, 0, cz));
            for cy in -6..6 {
                let pos = ChunkPos::new(cx, cy, cz);
                let fast = generator.generate_chunk(pos);
                assert_eq!(fast, generator.fill_chunk(pos, &columns), "{pos:?}");
                match fast {
                    ChunkStorage::Uniform(_) => exits += 1,
                    _ => mixed += 1,
                }
            }
        }
        assert!(exits > 0 && mixed > 0, "{exits} uniform, {mixed} mixed");
    }

    /// Mountains get overhangs: column (-966, 240), in chunk column (-31, 7), has air under
    /// its top solid block (seed 42: top at 11, air at -16).
    #[test]
    fn overhangs_exist() {
        let generator = generator();
        let columns = generator.column_data(ChunkPos::new(-31, 0, 7));
        let i = 26 + 32 * 16;
        let top = columns.columns[i].height;
        let solid = |y| columns.is_solid(i, -966, y, 240);
        assert!(solid(top) && !solid(top + 1));
        assert!(
            (top - 40..top).any(|y| !solid(y)),
            "no air under the top {top}"
        );
    }

    /// Surface layers follow the air above each block, under overhangs too: a solid block
    /// right under air is the top block, one with air 2 to `SURFACE_DEPTH` blocks above is
    /// filler, any other solid block is stone.
    #[test]
    fn layers_follow_the_air_above_each_block() {
        let generator = generator();
        for pos in [
            ChunkPos::new(-31, 0, 7),
            ChunkPos::new(-31, -1, 7),
            ChunkPos::new(0, 0, 0),
            ChunkPos::new(3, 1, -9),
            ChunkPos::new(-1, 0, -1),
        ] {
            let columns = generator.column_data(pos);
            let chunk = generator.generate_chunk(pos);
            for local in LocalPos::all() {
                let i = local.index() % COLUMNS;
                let p = pos.block(local);
                let solid = |y| columns.is_solid(i, p.x, y, p.z);
                let (top, filler) = generator.layers(&columns.columns[i]);
                let expected = match (1..=SURFACE_DEPTH).find(|&d| !solid(p.y + d)) {
                    _ if !solid(p.y) => BlockId::AIR,
                    Some(1) => top,
                    Some(_) => filler,
                    None => generator.blocks.stone,
                };
                assert_eq!(chunk.get(local), expected, "{p:?}");
            }
        }
    }
}
