//! The world generator as the server holds it, shared by the generation tasks.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use bevy::prelude::*;
use game_content::worldgen::BiomeNumbers;
use game_profiler::Measure;
use game_protocol::{BIOME_COLUMNS, ChunkBiomes, WorldToClient};
use game_voxel::light::is_sky_blocker;
use game_voxel::{
    BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, ChunkRevision, ChunkStorage, LandEdge,
};
use game_worldgen::{ColumnShare, FlatLand, LaidLand, WorldGenerator};

use crate::world::acquire::ChunkCells;
use crate::world::sky::ColumnTops;
use crate::world::{ChunkPayloadError, chunk_data_at};

/// A chunk's cells made, then its message: encoded and compressed.
static GENERATE: Measure = Measure::new("world.generate");
static ENCODE: Measure = Measure::new("world.encode");

/// The function that generates a chunk: the world generator in the server, a stand-in in
/// tests (one that blocks, to show that the tick does not). Cheap to clone (an `Arc`).
#[derive(Component, Clone)]
pub struct ChunkGenerator {
    generate: Arc<dyn Fn(ChunkPos) -> ChunkCells + Send + Sync>,
    /// The top solid block of each column of a chunk column, for the sky (ADR 0042);
    /// `None`: a stand-in whose chunks never loaded block no sky.
    tops: Option<Arc<TopsFn>>,
    /// The biomes of a block (the debug overlay's lines); `None` for a stand-in.
    biomes: Option<Arc<BiomesFn>>,
    /// The biome of each column of a chunk column, by their indices in the world's settings;
    /// `None` for a stand-in.
    columns: Option<Arc<ColumnsFn>>,
    /// By that index, the biome's number on the wire (`SkyRules::biome_number`); empty: a world
    /// whose sky names none.
    numbers: Arc<[u8]>,
    /// What it keeps of the columns it computed; `None` for one that computes none.
    kept: Option<Arc<dyn Fn() -> ColumnShare + Send + Sync>>,
}

/// The biomes of a block, by the numbers that the lands of the world share (`game_content::worldgen::WorldBiomes`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct BlockBiomes {
    /// Its column's, among those of the surface.
    pub surface: Option<u16>,
    /// Its own, among those of the caves, when it lies deep enough to have one.
    pub cave: Option<u16>,
}

/// See [`ChunkGenerator::biomes_at`].
type BiomesFn = dyn Fn(BlockPos) -> BlockBiomes + Send + Sync;

/// The tops of chunk column `(x, z)`, indexed `x + 32 z` (see [`ChunkGenerator::with_tops`]).
type TopsFn = dyn Fn(i32, i32) -> ColumnTops + Send + Sync;

/// The biomes of chunk column `(x, z)`, indexed `x + 32 z` (see [`ChunkGenerator::name_biomes`]).
type ColumnsFn = dyn Fn(i32, i32) -> Vec<game_worldgen::Biome> + Send + Sync;

impl ChunkGenerator {
    /// [`WorldGenerator::generate`]: takes `&self`, safe on any thread; the sky reads
    /// its [`WorldGenerator::column_tops`].
    pub fn new(generator: Arc<WorldGenerator>) -> Self {
        let tops = Arc::clone(&generator);
        let biomes = Arc::clone(&generator);
        let columns = Arc::clone(&generator);
        let kept = Arc::clone(&generator);
        Self {
            generate: Arc::new(move |pos| generator.generate(pos).into()),
            tops: Some(Arc::new(move |x, z| tops.column_tops(x, z).into())),
            biomes: Some(Arc::new(move |BlockPos { x, y, z }| BlockBiomes {
                surface: Some(biomes.estimate(x, z).biome.0.into()),
                cave: biomes
                    .cave_biome_at(x, y, z)
                    .and_then(|index| u16::try_from(index).ok()),
            })),
            columns: Some(Arc::new(move |x, z| columns.column_biomes(x, z))),
            numbers: Arc::default(),
            kept: Some(Arc::new(move || kept.column_share())),
        }
    }

    /// A flat land, made of the blocks of `registry`: it has no biome, and computes nothing by column.
    pub fn flat(land: Arc<FlatLand>, registry: &BlockRegistry) -> Self {
        let highest = land.highest(|block| is_sky_blocker(registry, block));
        let top = highest.map_or(i32::MIN, |(y, _)| y);
        let tops: ColumnTops = vec![top; (CHUNK_SIZE * CHUNK_SIZE) as usize].into();
        Self::from_fn(move |pos| land.generate_chunk(pos)).with_tops(move |_, _| Arc::clone(&tops))
    }

    /// Rooms laid one by one, made of the blocks of `registry`: likewise.
    pub fn laid(land: LaidLand, registry: Arc<BlockRegistry>) -> Self {
        let rooms = land.clone();
        Self::from_fn(move |pos| rooms.generate_chunk(pos)).with_tops(move |x, z| {
            let columns = (0..CHUNK_SIZE).flat_map(|dz| (0..CHUNK_SIZE).map(move |dx| (dx, dz)));
            let tops = columns.map(|(dx, dz)| {
                let (x, z) = (x * CHUNK_SIZE + dx, z * CHUNK_SIZE + dz);
                let highest = land.highest(x, z, |block| is_sky_blocker(&registry, block));
                highest.map_or(i32::MIN, |(y, _)| y)
            });
            tops.collect()
        })
    }

    /// This generator up to `edge`: nothing beyond, and no work for it.
    #[must_use]
    pub fn within(mut self, edge: LandEdge) -> Self {
        if edge == LandEdge::WORLD {
            return self;
        }
        let generate = self.generate;
        self.generate = Arc::new(move |pos| {
            if edge.holds_chunks(pos.x, pos.z) {
                generate(pos)
            } else {
                ChunkStorage::default().into()
            }
        });
        if let Some(tops) = self.tops.take() {
            let none: ColumnTops = vec![i32::MIN; (CHUNK_SIZE * CHUNK_SIZE) as usize].into();
            self.tops = Some(Arc::new(move |x, z| {
                if edge.holds_chunks(x, z) {
                    tops(x, z)
                } else {
                    Arc::clone(&none)
                }
            }));
        }
        self
    }

    /// Any generation function (blocks alone); it must return a compacted chunk (see `chunk_data`). Its
    /// chunks never loaded block no sky unless [`Self::with_tops`] says where they do.
    pub fn from_fn(generate: impl Fn(ChunkPos) -> ChunkStorage + Send + Sync + 'static) -> Self {
        Self {
            generate: Arc::new(move |pos| generate(pos).into()),
            tops: None,
            biomes: None,
            columns: None,
            numbers: Arc::default(),
            kept: None,
        }
    }

    /// What it has of the columns the generators keep together.
    pub(crate) fn columns_kept(&self) -> ColumnShare {
        (self.kept.as_ref()).map_or_else(ColumnShare::default, |kept| kept())
    }

    /// The biomes of a block, from its own column alone (microseconds); none for a stand-in
    /// generator.
    #[must_use]
    pub fn biomes_at(&self, pos: BlockPos) -> BlockBiomes {
        self.biomes
            .as_ref()
            .map_or_else(BlockBiomes::default, |biomes| biomes(pos))
    }

    /// This generator naming its biomes ([`Self::biomes_at`]) by `numbers`, those of its land among the biomes of every land.
    /// Without it, by their place in its own.
    #[must_use]
    pub fn with_known_biomes(mut self, numbers: BiomeNumbers) -> Self {
        let Some(own) = self.biomes.take() else {
            return self;
        };
        let number = |numbers: &[Option<u16>], own: Option<u16>| {
            numbers.get(usize::from(own?)).copied().flatten()
        };
        self.biomes = Some(Arc::new(move |pos| {
            let BlockBiomes { surface, cave } = own(pos);
            BlockBiomes {
                surface: number(&numbers.surface, surface),
                cave: number(&numbers.caves, cave),
            }
        }));
        self
    }

    /// This generator with `tops`: the top solid block of each column of chunk column
    /// `(x, z)`, indexed `x + 32 z` (its generated chunks must agree: every solid at or below
    /// it, nothing above).
    #[must_use]
    pub fn with_tops(
        mut self,
        tops: impl Fn(i32, i32) -> ColumnTops + Send + Sync + 'static,
    ) -> Self {
        self.tops = Some(Arc::new(tops));
        self
    }

    /// This generator telling clients the biomes of `numbers`: by a biome's index in the world's
    /// settings, its number on the wire, 0 for one the sky does not name.
    #[must_use]
    pub fn with_biome_numbers(mut self, numbers: Vec<u8>) -> Self {
        let named = numbers.iter().any(|&number| number != 0);
        self.numbers = if named {
            numbers.into()
        } else {
            Arc::default()
        };
        self
    }

    /// Writes the biomes of its columns in a chunk's message (ADR 0019), generated or saved: one
    /// function of the seed for both, read from the columns the generator keeps. Nothing for a
    /// stand-in, a world whose sky names no biome, and a generator that panics.
    pub(crate) fn name_biomes(&self, message: &mut WorldToClient) {
        let WorldToClient::ChunkData { pos, biomes, .. } = message else {
            return;
        };
        let Some(columns) = self.columns.as_ref().filter(|_| !self.numbers.is_empty()) else {
            return;
        };
        let (x, z) = (pos.x, pos.z);
        let Ok(found) = catch_unwind(AssertUnwindSafe(|| columns(x, z))) else {
            return;
        };
        let mut numbers = [0; BIOME_COLUMNS];
        for (number, biome) in numbers.iter_mut().zip(found) {
            *number = self.numbers.get(usize::from(biome.0)).copied().unwrap_or(0);
        }
        *biomes = ChunkBiomes::of(&numbers);
    }

    /// Chunk `pos`, generated on the calling thread.
    pub(crate) fn generate(&self, pos: ChunkPos) -> ChunkCells {
        (self.generate)(pos)
    }

    /// The tops of chunk column `(x, z)` on the calling thread; `None` without them or when the
    /// generator panicked (the sky then predicts no blocker there).
    pub(crate) fn tops(&self, x: i32, z: i32) -> Option<ColumnTops> {
        let tops = self.tops.as_ref()?;
        catch_unwind(AssertUnwindSafe(|| tops(x, z))).ok()
    }
}

/// Why a chunk could not be generated. Both are bugs; the chunk is then never loaded.
#[derive(Debug, thiserror::Error)]
pub enum GenerationError {
    #[error("the generator panicked")]
    Panicked,
    #[error(transparent)]
    Payload(#[from] ChunkPayloadError),
}

/// Generates and encodes chunk `pos`. A panic in either is caught: on the server, a bug at
/// some far coordinate must fail that chunk, not end the game (the panic hook still prints
/// it). `AssertUnwindSafe`: after a panic, only the generator's column cache may be left
/// behind, a memo of a pure function whose lock recovers from poisoning (`game_worldgen`).
pub(crate) fn generate(
    generator: &ChunkGenerator,
    pos: ChunkPos,
) -> Result<(ChunkCells, WorldToClient), GenerationError> {
    catch_unwind(AssertUnwindSafe(|| {
        let item = [pos.x, pos.y, pos.z];
        let chunk = {
            let _scope = GENERATE.scope_of(item);
            generator.generate(pos)
        };
        let _scope = ENCODE.scope_of(item);
        chunk_data_at(pos, &chunk, ChunkRevision(0)).map(|message| (chunk, message))
    }))
    .map_err(|_| GenerationError::Panicked)
    .and_then(|encoded| encoded.map_err(GenerationError::from))
}
