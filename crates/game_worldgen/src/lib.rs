//! Procedural world generation: a pure function of (seed, settings, block registry, chunk
//! position). The settings come from the content pack's `worldgen.ron`
//! ([`game_content::worldgen::WorldgenSettings`]).
//! No Bevy, no I/O, no clock: chunks can be generated in any order, on any thread, and the
//! same inputs always give the same bytes (checked by golden hashes). The only shared state
//! is a cache of per-column data, itself a pure function of the seed.
//!
//! Plan of the report "Network server and procedural generation": per block
//! column, the pack's fields (`fields`) give a climate, a surface height and an amplitude; a 3D
//! density in a band around that surface, sampled on a coarse lattice, adds overhangs and
//! small cliffs (`density`). The nearest climate point picks the biome, which picks the
//! surface layers. Shore blocks at and below sea level, and a world floor. Runs on the server
//! only; clients receive chunks. Rules: `crates/game_worldgen/AGENTS.md`.

#![warn(clippy::too_many_arguments)]

mod biome;
mod build;
mod caches;
mod caves;
mod chunk;
mod climate;
mod column;
mod courses;
mod density;
mod far;
mod features;
mod field_sampler;
mod fields;
mod flat;
mod ground;
mod hash;
mod laid;
mod noise;
mod overview;
mod pieces;
mod places;
mod rocks;
mod sea;
mod spline;
mod surface;
mod tops;
mod veins;
mod work;

use std::sync::Arc;

pub use biome::Biome;
pub use build::ColumnCaches;
pub use caches::{ColumnShare, DEFAULT_COLUMN_CACHE};
pub use climate::Climate;
pub use column::{Column, ColumnEstimate};
pub use courses::{Arm, Courses, Fan, Hollow, LEVEL_PARTS, Pool, Reach, Stop, Watersheds};
pub use far::TilePath;
pub use field_sampler::FieldSampler;
pub use flat::FlatLand;
pub use hash::splitmix64;
pub use laid::LaidLand;
pub use overview::{Overview, shade};
pub use pieces::{Draws, PIECE, PIECE_MARGIN, PIECE_TRIES, piece_seed};
pub use sea::Generated;
pub use work::GenerationWork;

use biome::Layers;
use caches::ColumnCache;
use caves::{Above, Caves, Tube};
use column::{COLUMNS, ColumnData, ColumnSampler};
use features::{Anchor, FeatureView, Features, Surface};
use game_content::ContentError;
use game_voxel::{BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, WORLD_MIN_Y};
use ground::{Cover, Ground, Matter};
use rocks::{RockColumn, Rocks};
use sea::{Beside, Fluid, Sea, Seal};
use veins::Veins;

/// Version of the generator's **code** (passes, noise library, splines, hashing): what the
/// settings of `worldgen.ron` (and their own `version`) cannot say. A world records the
/// version it was created with (`world.ron`, ADR 0020), and one whose version is not in
/// [`SUPPORTED_GENERATOR_VERSIONS`] opens only once a person agreed to a seam (ADR 0020, amendment
/// of 2026-12-25): unmodified terrain never silently changes next to saved terrain.
///
/// Bump it with any intended change of generated chunks for the same seed and settings (the
/// goldens of `tests/generate.rs` move, and their test
/// `moved_goldens_ask_for_a_new_generator_version` asks for it): a correction counts too. The new
/// version replaces the old one in [`SUPPORTED_GENERATOR_VERSIONS`] unless the old algorithm is
/// kept behind a version switch.
pub const GENERATOR_VERSION: u32 = 3;

/// The generator algorithm versions this build can generate: only [`GENERATOR_VERSION`]
/// until a release keeps an old algorithm for existing worlds.
pub const SUPPORTED_GENERATOR_VERSIONS: &[u32] = &[GENERATOR_VERSION];

/// Why a generator could not be built.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum WorldGenError {
    /// A block the generator needs is missing from the registry.
    #[error("world generation needs block `{0}`, which no loaded pack defines")]
    MissingBlock(String),
    /// The settings break a rule of `game_content::worldgen::validate_worldgen`.
    #[error("invalid world generation settings:{}", .0.iter().map(|e| format!("\n  - {e}")).collect::<String>())]
    Invalid(Vec<ContentError>),
    /// Courses hold a fluid where it would flow, and how it flows is not known.
    #[error("world generation lays courses of `{0}`, and no loaded pack says how it flows")]
    MissingFlow(String),
}

/// The block `name`: one that no pack has any more is missing, though its world keeps its number.
fn block_id(registry: &BlockRegistry, name: &str) -> Result<BlockId, WorldGenError> {
    registry
        .id_of(name)
        .filter(|&id| !registry.is(id, BlockFlags::UNKNOWN))
        .ok_or_else(|| WorldGenError::MissingBlock(name.to_owned()))
}

/// Generates chunks for one world. Shareable across threads: generation only takes `&self`.
pub struct WorldGenerator {
    seed: u64,
    sampler: ColumnSampler,
    /// In every column, blocks at or below `min_height` are solid and blocks above
    /// `max_height` are air (the shape's bounds plus the density band).
    min_height: i32,
    max_height: i32,
    columns: ColumnCache<ColumnData>,
    blocks: Blocks,
    sea_level: i32,
    /// Surface layers: a solid block right under air is the top block, the next
    /// `surface_depth - 1` solid blocks under it are filler. Applies under every air gap, so
    /// the ground under an overhang gets its layers too. 1 to 32 (validated). Where a biome or a rule
    /// has `layers` of its own, those say how deep they go ([`Ground`]).
    surface_depth: i32,
    /// The deepest of them all, 1 to 32 (validated): a block with as many solid blocks above it is rock.
    deepest_layers: i32,
    /// Biome names, indexed by `Biome`.
    biome_names: Box<[String]>,
    /// Features; `None` when the settings place none: chunks are then exactly the
    /// terrain, as before features existed.
    features: Option<Features>,
    /// Caves (`caves`); `None` without a `caves` section: chunks are then exactly as before.
    caves: Option<Caves>,
    /// Which rock lies where (`geology`); `None` without one: the default block everywhere.
    rocks: Option<Rocks>,
    /// Per chunk column, its rocks.
    rock_columns: ColumnCache<RockColumn>,
    /// The veins laid in the rock (`veins`); `None` without any: deep chunks are then uniform.
    veins: Option<Veins>,
    /// The sea (`sea`); `None` without one: chunks are then exactly as before.
    sea: Option<Sea>,
    /// What the courses hold when it is not the sea's fluid.
    course_fluid: Option<Fluid>,
    /// Per chunk column, the highest cave cell fluid allows each column (`Self::seals`).
    seals: ColumnCache<Box<[Seal]>>,
    /// Per chunk column, what each column's neighbours may hold (`Self::beside`).
    besides: ColumnCache<Box<[Beside]>>,
    /// Per chunk column, the features anchored there (`Features::anchors`).
    anchors: ColumnCache<Box<[Anchor]>>,
    /// Per chunk column, the cave entrance anchored there (`Caves::entrance`).
    entrances: ColumnCache<Option<Arc<Tube>>>,
    /// Per chunk column, its tops once entrances lowered the breached ones (sky, then any).
    tops: ColumnCache<(Box<[i32]>, Box<[i32]>)>,
    /// Whether each block id stops the sky (`game_voxel::light::is_sky_blocker`), by id.
    sky_blockers: Box<[bool]>,
    /// Whether each block id shows in the far view (`game_voxel::far::is_seen_from_afar`), by id.
    seen_from_afar: Box<[bool]>,
    /// Per chunk column, the features reaching it and its tops (`Features::view`).
    views: ColumnCache<FeatureView>,
    /// What generating has cost so far ([`Self::work`]).
    work: work::WorkCounters,
}

/// Blocks resolved by name once, so content packs decide the ids.
struct Blocks {
    /// `default_block` of the settings: the terrain below the surface layers, where no `geology` says
    /// another.
    default_block: BlockId,
    /// `shore_block` of the settings: top and filler near sea level.
    shore_block: BlockId,
    /// Optional: without it the world floor is the default block.
    floor: Option<Floor>,
    /// Surface layers, indexed by `Biome`.
    biomes: Box<[Layers]>,
    /// What each surface rule covers its columns with, in the order they are asked ([`Column::rule`]).
    rules: Box<[Cover]>,
}

/// The world floor, resolved from `FloorSettings`.
#[derive(Clone, Copy)]
struct Floor {
    block: BlockId,
    /// 1 to 32 (validated).
    max_layers: i32,
    /// Highest y the floor can reach: `WORLD_MIN_Y + max_layers - 1`.
    top: i32,
    /// `hash::salt` of the settings' salt name.
    salt: u64,
}

impl Floor {
    /// Highest floor block of the column: `WORLD_MIN_Y` plus 0 to `max_layers - 1`.
    fn top_at(self, seed: u64, x: i32, z: i32) -> i32 {
        let h = hash::column(seed, self.salt, x, z);
        // `max_layers` is 1 to 32 (validated), so the modulus is non-zero and the remainder
        // fits in an `i32`.
        WORLD_MIN_Y + (h % self.max_layers as u64) as i32
    }
}

impl WorldGenerator {
    /// What this generator has done since it was built: chunk columns sampled, features drawn,
    /// exits taken ([`GenerationWork`]). Exact on one thread; changes no output.
    #[must_use]
    pub fn work(&self) -> GenerationWork {
        self.work.read()
    }

    /// The same generator with a column cache of `capacity` chunk columns (at least 1;
    /// [`DEFAULT_COLUMN_CACHE`] otherwise). Changes memory and speed, never the output.
    #[must_use]
    pub fn with_column_cache(self, capacity: usize) -> Self {
        self.sharing_columns(&ColumnCaches::new(capacity))
    }

    /// What it has of the caches it shares ([`Self::sharing_columns`]).
    #[must_use]
    pub fn column_share(&self) -> ColumnShare {
        self.columns.share()
    }

    /// Name of a biome (`ns:biome`), `None` for an index outside the settings' table.
    pub fn biome_name(&self, biome: Biome) -> Option<&str> {
        self.biome_names
            .get(usize::from(biome.0))
            .map(String::as_str)
    }

    /// The province of the block column `(x, z)`, by its name; `None` in a world without a `geology`.
    #[must_use]
    pub fn province(&self, x: i32, z: i32) -> Option<&str> {
        let rocks = self.rocks.as_ref()?;
        rocks.name(rocks.province(x, z))
    }

    /// Climate, biome and 2D surface of the block column `(x, z)`, from its 2D noises alone:
    /// no chunk column is computed or cached (a survey of thousands of columns, the
    /// `worldmap` census). Its climate and biome are [`Self::column`]'s.
    pub fn estimate(&self, x: i32, z: i32) -> ColumnEstimate {
        self.sampler.estimate(x, z)
    }

    /// The cave biome of the block `(x, y, z)`, by its index in the settings' table: what covers a
    /// cave there, whether one is open or not. `None` above the ground, where no biome's depth
    /// window holds it, and without cave biomes. No chunk column is computed or cached.
    #[must_use]
    pub fn cave_biome_at(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let caves = self.caves.as_ref()?;
        let (climate, top) = self.sampler.climate_and_top(x, z);
        // Asked only for who asks: both are noises more.
        let (asks_biome, asks_province) = caves.ask();
        let biome = asks_biome.then(|| self.sampler.estimate(x, z).biome);
        let rocks = self.rocks.as_ref().filter(|_| asks_province);
        let above = Above {
            climate: &climate,
            top,
            biome: biome.unwrap_or(Biome(0)),
            province: rocks.map(|rocks| rocks.province(x, z)),
        };
        caves.biome_index(&above, y)
    }

    /// The watercourses of the whole world, `None` without any in the settings: computed anew at
    /// each call, about a second of work. What the chunks read of them is computed once, when the
    /// first one needs it.
    #[must_use]
    pub fn courses(&self) -> Option<Courses> {
        self.sampler.courses().map(|land| land.plan().run())
    }

    /// Which land drains where, `None` without courses in the settings: for a map, computed anew at each call.
    #[must_use]
    pub fn watersheds(&self) -> Option<Watersheds> {
        self.sampler.courses().map(|land| land.plan().watersheds())
    }

    /// The same generator reading the courses `other` found, or will find: that pass over the
    /// world then runs once for both. `other` must have the same seed and settings.
    #[must_use]
    pub fn sharing_courses(mut self, other: &Self) -> Self {
        if let Some(courses) = other.sampler.courses() {
            self.sampler.share_courses(Arc::clone(courses));
        }
        self
    }

    /// Top solid block, biome and climate of the block column `(x, z)`.
    pub fn column(&self, x: i32, z: i32) -> Column {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        self.column_data(chunk).columns[local.index() % COLUMNS]
    }

    /// The biome of each column of chunk column `(x, z)` (in chunks), indexed `x + 32 z` as
    /// [`Self::column_tops`]: what its chunks were generated with.
    #[must_use]
    pub fn column_biomes(&self, x: i32, z: i32) -> Vec<Biome> {
        let data = self.column_data(ChunkPos::new(x, 0, z));
        data.columns.iter().map(|column| column.biome).collect()
    }

    /// The cave entrance anchored in chunk column `pos`, `None` without one.
    fn entrance(&self, pos: ChunkPos) -> Option<Arc<Tube>> {
        let caves = self.caves.as_ref()?;
        self.entrances
            .get(pos.x, pos.z, || {
                work::count(&self.work.entrance_draws);
                caves
                    .entrance(pos.x, pos.z, || self.column_data(pos), || self.seals(pos))
                    .map(Arc::new)
            })
            .as_ref()
            .clone()
    }

    /// The highest cell fluid fills over the block column `(x, z)` when its ground is lower,
    /// `None` in a world without any.
    #[must_use]
    pub fn fluid_level(&self, x: i32, z: i32) -> Option<i32> {
        let column = self.column(x, z);
        self.fluid_of(column.course).map(|_| column.level)
    }

    /// Whether a block column holds fluid up to its level where its ground is lower: in a `course`
    /// ([`Column::course`], [`ColumnEstimate::course`]) its own, elsewhere the sea.
    #[must_use]
    pub fn holds_fluid(&self, course: bool) -> bool {
        self.fluid_of(course).is_some()
    }

    /// Whether fluid lies on the land anywhere.
    fn has_fluid(&self) -> bool {
        self.sea.is_some() || self.course_fluid.is_some()
    }

    /// What lies in a block column under its level, in a course or not.
    fn fluid_of(&self, course: bool) -> Option<&Fluid> {
        let own = self.course_fluid.as_ref().filter(|_| course);
        own.or_else(|| self.sea.as_ref().map(Sea::fluid))
    }

    /// Whether a cave entrance breaches block column `(x, z)`'s top: its top cell
    /// is carved, so no feature grows there and its top is found in the generated chunks.
    #[must_use]
    pub fn breached(&self, x: i32, z: i32) -> bool {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        self.entrance(chunk)
            .is_some_and(|tube| tube.breaches(local.index() % COLUMNS))
    }

    /// Shared by the 32 vertical chunks of `chunk`'s column (only its x and z count).
    fn column_data(&self, chunk: ChunkPos) -> Arc<ColumnData> {
        self.columns.get(chunk.x, chunk.z, || {
            work::count(&self.work.column_samples);
            self.sampler.chunk_column(chunk.x, chunk.z)
        })
    }

    /// Whether block column `(x, z)` is known without its chunk column: beside a course, none is.
    fn stands_alone(&self, x: i32, z: i32) -> bool {
        let (cx, cz) = (x.div_euclid(CHUNK_SIZE), z.div_euclid(CHUNK_SIZE));
        !self.sampler.may_meet_course(cx, cz)
    }

    /// The block the terrain writes at a column's top (`Column::height`): the floor's block
    /// where the floor reaches it, else the column's top layer (a top solid block has air above
    /// it).
    fn top_block_at(&self, column: &Column, x: i32, z: i32) -> BlockId {
        match self.blocks.floor {
            Some(b) if column.height <= b.top && column.height <= b.top_at(self.seed, x, z) => {
                b.block
            }
            _ => self.block_of(self.ground(column).top, x, column.height, z),
        }
    }

    /// The block of what the ground is made of, in the cell `(x, y, z)`.
    fn block_of(&self, matter: Matter, x: i32, y: i32, z: i32) -> BlockId {
        matter.block().unwrap_or_else(|| {
            let rocks = self.rocks.as_ref();
            rocks.map_or(self.blocks.default_block, |rocks| rocks.alone(x, y, z))
        })
    }

    /// The blocks of a column down to the rock: those of the surface rule covering it, else the shore
    /// block up to one above its level (the biome's own, or the settings'), else its biome's. A rule
    /// that says nothing of what is under its top keeps what was there.
    fn ground(&self, column: &Column) -> Ground<'_> {
        let own = self.biome_ground(column);
        let rule = column
            .rule
            .and_then(|rule| self.blocks.rules.get(usize::from(rule)));
        let Some(Cover {
            top,
            filler,
            layers,
        }) = rule
        else {
            return own;
        };
        match (Ground::layered(*top, layers), filler) {
            (Some(layered), _) => layered,
            (None, Some(filler)) => Ground::filled(*top, *filler, self.surface_depth),
            (None, None) => own.under(*top),
        }
    }

    /// [`Self::ground`] without the surface rules.
    fn biome_ground(&self, column: &Column) -> Ground<'_> {
        let b = &self.blocks;
        let filled = |top, filler| Ground::filled(top, filler, self.surface_depth);
        let shore_block = Matter::Block(b.shore_block);
        match b.biomes.get(usize::from(column.biome.0)) {
            Some(layers) if layers.under || column.height > column.level.saturating_add(1) => {
                Ground::layered(layers.top, &layers.layers)
                    .unwrap_or_else(|| filled(layers.top, layers.filler))
            }
            Some(layers) => {
                let own = layers
                    .shore
                    .filter(|&(_, depth)| column.height >= column.level.saturating_sub(depth));
                let shore = own.map_or(shore_block, |(matter, _)| matter);
                filled(shore, shore)
            }
            None => filled(shore_block, shore_block),
        }
    }
}

impl Surface for WorldGenerator {
    fn land_biome(&self, x: i32, z: i32) -> Biome {
        work::count(&self.work.biome_samples);
        self.sampler.land_biome(x, z)
    }

    fn land_biomes_in(&self, from: (i32, i32), to: (i32, i32)) -> Option<Box<[bool]>> {
        Some(self.sampler.land_biomes_in(from, to))
    }

    fn land_is_of(&self, x: i32, z: i32, biomes: &[bool]) -> bool {
        work::count(&self.work.biome_samples);
        self.sampler.land_is_of(x, z, biomes)
    }

    fn biome(&self, x: i32, z: i32) -> Biome {
        work::count(&self.work.biome_samples);
        self.sampler.estimate(x, z).biome
    }

    fn climate(&self, x: i32, z: i32) -> climate::Climate {
        self.sampler.climate(x, z)
    }

    fn column(&self, x: i32, z: i32) -> Column {
        work::count(&self.work.anchor_columns);
        if self.stands_alone(x, z) {
            self.sampler.exact_column(x, z)
        } else {
            WorldGenerator::column(self, x, z)
        }
    }

    fn height(&self, x: i32, z: i32) -> i32 {
        work::count(&self.work.anchor_columns);
        if self.stands_alone(x, z) {
            self.sampler.exact_height(x, z)
        } else {
            WorldGenerator::column(self, x, z).height
        }
    }

    fn surface_block(&self, column: &Column, x: i32, z: i32) -> BlockId {
        self.top_block_at(column, x, z)
    }

    fn breached(&self, x: i32, z: i32) -> bool {
        WorldGenerator::breached(self, x, z)
    }
}

#[cfg(test)]
mod tests;
