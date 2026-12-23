//! Procedural world generation: a pure function of (seed, settings, block registry, chunk
//! position). The settings come from the content pack's `worldgen.ron`
//! ([`game_content::WorldgenSettings`]).
//! No Bevy, no I/O, no clock: chunks can be generated in any order, on any thread, and the
//! same inputs always give the same bytes (checked by golden hashes). The only shared state
//! is a cache of per-column data, itself a pure function of the seed.
//!
//! Plan steps W1-W3 of the report "Network server and procedural generation": per block
//! column, the pack's fields (`fields`) give a climate, a surface height and an amplitude; a 3D
//! density in a band around that surface, sampled on a coarse lattice, adds overhangs and
//! small cliffs (`density`). The nearest climate point picks the biome, which picks the
//! surface layers. Shore blocks at and below sea level, and a world floor. Runs on the server
//! only; clients receive chunks. Rules: `crates/game_worldgen/AGENTS.md`.

mod biome;
mod caves;
mod climate;
mod column;
mod courses;
mod density;
mod far;
mod features;
mod fields;
mod hash;
mod noise;
mod overview;
mod sea;
mod spline;
mod surface;
mod work;

use std::collections::BTreeMap;
use std::sync::Arc;

pub use biome::Biome;
pub use climate::Climate;
pub use column::{Column, ColumnEstimate, DEFAULT_COLUMN_CACHE};
pub use courses::{Courses, Hollow, LEVEL_PARTS, Pool, Reach, Stop};
pub use far::TilePath;
pub use fields::FieldSampler;
pub use hash::splitmix64;
pub use overview::{Overview, shade};
pub use sea::Generated;
pub use work::GenerationWork;

use biome::Layers;
use caves::{CaveChunk, Caves, Tube};
use column::{COLUMNS, ColumnCache, ColumnData, ColumnSampler};
use courses::Spread;
use density::LatticeColumn;
use features::{Anchor, FeatureView, Features, Surface};
use game_content::{ContentError, FluidRule, WorldgenSettings};
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, CHUNK_VOLUME, ChunkPos, ChunkStorage, LocalPos,
    WORLD_MAX_Y, WORLD_MIN_Y, is_sky_blocker,
};
use sea::{Beside, Sea, Seal, Wet};

/// Version of the generator's **code** (passes, noise library, splines, hashing): what the
/// settings of `worldgen.ron` (and their own `version`) cannot say. A world records the
/// version it was created with (`world.ron`, ADR 0020 step C2) and a build refuses to open a
/// world whose version is not in [`SUPPORTED_GENERATOR_VERSIONS`], so unmodified terrain never
/// silently changes next to saved terrain.
///
/// Bump it with any intended change of generated chunks for the same seed and settings (the
/// goldens of `tests/generate.rs` move): the new version replaces the old one in
/// [`SUPPORTED_GENERATOR_VERSIONS`] unless the old algorithm is kept behind a version switch.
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
    /// The settings break a rule of `game_content::validate_worldgen`.
    #[error("invalid world generation settings:{}", .0.iter().map(|e| format!("\n  - {e}")).collect::<String>())]
    Invalid(Vec<ContentError>),
    /// The shape's fields and the density band reach beyond the world's height.
    #[error(
        "terrain spans y {lowest}..={highest}, beyond the world's {WORLD_MIN_Y}..{WORLD_MAX_Y}"
    )]
    OutOfWorld { lowest: i32, highest: i32 },
    /// Courses hold the sea's fluid where it would flow, and how it flows is not known.
    #[error("world generation lays courses of `{0}`, and no loaded pack says how it flows")]
    MissingFlow(String),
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
    /// `max_height` are air (the shape's bounds plus the density band).
    min_height: i32,
    max_height: i32,
    columns: ColumnCache,
    blocks: Blocks,
    sea_level: i32,
    /// Surface layers: a solid block right under air is the top block, the next
    /// `surface_depth - 1` solid blocks under it are filler. Applies under every air gap, so
    /// the ground under an overhang gets its layers too. 1 to 32 (validated).
    surface_depth: i32,
    /// Biome names, indexed by `Biome`.
    biome_names: Box<[String]>,
    /// Features (step W5); `None` when the settings place none: chunks are then exactly the
    /// terrain, as before features existed.
    features: Option<Features>,
    /// Caves (`caves`); `None` without a `caves` section: chunks are then exactly as before.
    caves: Option<Caves>,
    /// The sea (`sea`); `None` without one: chunks are then exactly as before.
    sea: Option<Sea>,
    /// Per chunk column, the highest cave cell fluid allows each column (`Self::seals`).
    seals: ColumnCache<Box<[Seal]>>,
    /// Per chunk column, what each column's neighbours may hold (`Self::beside`).
    besides: ColumnCache<Box<[Beside]>>,
    /// Per chunk column, the features anchored there (`Features::anchors`).
    anchors: ColumnCache<Box<[Anchor]>>,
    /// Per chunk column, the cave entrance anchored there (`Caves::entrance`, step C10).
    entrances: ColumnCache<Option<Arc<Tube>>>,
    /// Per chunk column, its tops once entrances lowered the breached ones (sky, then any).
    tops: ColumnCache<(Box<[i32]>, Box<[i32]>)>,
    /// Whether each block id stops the sky (`game_voxel::is_sky_blocker`), by id.
    sky_blockers: Box<[bool]>,
    /// Per chunk column, the features reaching it and its tops (`Features::view`).
    views: ColumnCache<FeatureView>,
    /// What generating has cost so far ([`Self::work`]).
    work: work::WorkCounters,
}

/// Blocks resolved by name once, so content packs decide the ids.
struct Blocks {
    /// `default_block` of the settings: the terrain below the surface layers.
    default_block: BlockId,
    /// `shore_block` of the settings: top and filler near sea level.
    shore_block: BlockId,
    /// Optional: without it the world floor is the default block.
    floor: Option<Floor>,
    /// Surface layers, indexed by `Biome`.
    biomes: Box<[Layers]>,
    /// Top and filler of each surface rule, in the order they are asked ([`Column::rule`]);
    /// `None` keeps the filler of the column's biome or shore.
    rules: Box<[(BlockId, Option<BlockId>)]>,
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
    /// Validates `settings` against `registry` (`game_content::validate_worldgen`: every
    /// block it names must exist), resolves those blocks and checks that the terrain fits in
    /// the world's height. For settings without courses, or without a sea to fill them:
    /// [`Self::with_fluids`] builds any.
    pub fn new(
        seed: u64,
        settings: &WorldgenSettings,
        registry: &BlockRegistry,
    ) -> Result<Self, WorldGenError> {
        Self::with_fluids(seed, settings, registry, &BTreeMap::new())
    }

    /// [`Self::new`] for any settings: `fluids` are the packs' rules by block type name
    /// (`game_content`'s), which say how what a course holds would flow, so that nothing of it
    /// does.
    pub fn with_fluids(
        seed: u64,
        settings: &WorldgenSettings,
        registry: &BlockRegistry,
        fluids: &BTreeMap<String, FluidRule>,
    ) -> Result<Self, WorldGenError> {
        let errors = game_content::validate_worldgen(settings, registry);
        if !errors.is_empty() {
            return Err(WorldGenError::Invalid(errors));
        }
        let floor = match &settings.floor {
            Some(b) => Some(Floor {
                block: block_id(registry, &b.block)?,
                max_layers: b.max_layers,
                top: WORLD_MIN_Y + b.max_layers - 1,
                salt: hash::salt(&b.salt),
            }),
            None => None,
        };
        let blocks = Blocks {
            default_block: block_id(registry, &settings.default_block)?,
            shore_block: block_id(registry, &settings.shore_block)?,
            floor,
            biomes: biome::resolve_layers(&settings.biomes, registry)?,
            rules: game_content::surface_order(&settings.surface)
                .into_iter()
                .map(|rule| {
                    let filler = rule.filler.as_ref();
                    let filler = filler.map(|name| block_id(registry, name)).transpose()?;
                    Ok((block_id(registry, &rule.top)?, filler))
                })
                .collect::<Result<_, WorldGenError>>()?,
        };
        let graph = settings.field_graph().map_err(WorldGenError::Invalid)?;
        let sea = settings
            .sea
            .as_ref()
            .map(|sea| Sea::new(sea, settings.sea_level, registry))
            .transpose()?;
        let spread = match (&settings.courses, &settings.sea, &sea) {
            (Some(courses), Some(named), Some(sea)) => {
                let rule = registry
                    .block_type(sea.fluid().id())
                    .and_then(|block| fluids.get(registry.type_name(block)?))
                    .ok_or_else(|| WorldGenError::MissingFlow(named.fluid.clone()))?;
                Some(Spread {
                    drop_off: rule.spread.drop_off,
                    renewable: rule.spread.renewable.map(|r| (r.sources, r.needs_support)),
                    // 1 to 7 (validated).
                    ramp: courses.ramp as u8,
                })
            }
            _ => None,
        };
        let sampler = ColumnSampler::new(seed, settings, &graph, spread);
        let (min_height, max_height) = sampler.height_bounds();
        let features = Features::new(seed, &settings.features, &settings.biomes, registry)?;
        // A feature's anchor is above its column's top, its highest cell `up` above the anchor.
        let highest = max_height + features.as_ref().map_or(0, |f| 1 + f.up);
        // Also bounds the size of the density lattice of a chunk column.
        if min_height < WORLD_MIN_Y || highest >= WORLD_MAX_Y {
            return Err(WorldGenError::OutOfWorld {
                lowest: min_height,
                highest,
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
            surface_depth: settings.surface_depth,
            biome_names: settings.biomes.iter().map(|b| b.name.clone()).collect(),
            features,
            caves: settings
                .caves
                .as_ref()
                .map(|caves| Caves::new(seed, caves, registry))
                .transpose()?,
            sea,
            seals: ColumnCache::default(),
            besides: ColumnCache::default(),
            anchors: ColumnCache::default(),
            entrances: ColumnCache::default(),
            tops: ColumnCache::default(),
            sky_blockers: registry
                .ids()
                .map(|id| is_sky_blocker(registry, id))
                .collect(),
            views: ColumnCache::default(),
            work: work::WorkCounters::default(),
        })
    }

    /// What this generator has done since it was built: chunk columns sampled, features drawn,
    /// exits taken ([`GenerationWork`]). Exact on one thread; changes no output.
    #[must_use]
    pub fn work(&self) -> GenerationWork {
        self.work.read()
    }

    /// The same generator with a column cache of `capacity` chunk columns (at least 1;
    /// [`DEFAULT_COLUMN_CACHE`] otherwise). Changes memory and speed, never the output.
    #[must_use]
    pub fn with_column_cache(mut self, capacity: usize) -> Self {
        self.columns = ColumnCache::new(capacity);
        self.seals = ColumnCache::new(capacity);
        self.besides = ColumnCache::new(capacity);
        self.anchors = ColumnCache::new(capacity);
        self.entrances = ColumnCache::new(capacity);
        self.tops = ColumnCache::new(capacity);
        self.views = ColumnCache::new(capacity);
        self
    }

    /// Name of a biome (`ns:biome`), `None` for an index outside the settings' table.
    pub fn biome_name(&self, biome: Biome) -> Option<&str> {
        self.biome_names
            .get(usize::from(biome.0))
            .map(String::as_str)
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
        caves.biome_index(&climate, top, y)
    }

    /// The watercourses of the whole world, `None` without any in the settings: computed anew at
    /// each call, about a second of work. What the chunks read of them is computed once, when the
    /// first one needs it.
    #[must_use]
    pub fn courses(&self) -> Option<Courses> {
        self.sampler.courses().map(|land| land.plan().run())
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

    /// The highest generated sky blocker of each column of chunk column `(x, z)` (in
    /// chunks), indexed `x + 32 z` like [`LocalPos::index`] in a layer: what the server's sky
    /// predicts for a chunk never saved (ADR 0042, the open sky). Every terrain solid stops
    /// the sky, and so does a feature's block that hides a vertical face (an opaque one; a
    /// cutout block that lets light through does not, ADR 0042 amendment of 2026-12-20).
    /// A column a cave entrance breaches (step C10) has its top where the generated chunks
    /// put it: found by generating them, down from its terrain top.
    #[must_use]
    pub fn column_tops(&self, x: i32, z: i32) -> Vec<i32> {
        self.final_tops(x, z).0.to_vec()
    }

    /// The highest generated block of each column of chunk column `(x, z)` (in chunks),
    /// terrain or feature (its cutout blocks included), indexed like [`Self::column_tops`]: a
    /// column whose value is its terrain top (`Column::height`) holds no feature above it.
    /// A column a cave entrance breaches never equals its terrain top: neither features nor the
    /// spawn take it.
    #[must_use]
    pub fn feature_tops(&self, x: i32, z: i32) -> Vec<i32> {
        self.final_tops(x, z).1.to_vec()
    }

    /// The sky and the feature tops of chunk column `(x, z)`, breached columns found in the
    /// generated chunks (cached per chunk column).
    fn final_tops(&self, x: i32, z: i32) -> Arc<(Box<[i32]>, Box<[i32]>)> {
        self.tops.get(x, z, || {
            let chunk = ChunkPos::new(x, 0, z);
            let columns = self.column_data(chunk);
            let (mut sky, mut any): (Vec<i32>, Vec<i32>) = match self.feature_view(chunk) {
                Some(view) => (view.sky_tops.to_vec(), view.tops.to_vec()),
                None => {
                    let heights: Vec<i32> = columns.columns.iter().map(|c| c.height).collect();
                    (heights.clone(), heights)
                }
            };
            if let Some(tube) = self.entrance(chunk) {
                work::count(&self.work.breached_tops);
                self.breached_tops(chunk, &columns, &tube, &mut sky, &mut any);
            }
            (sky.into_boxed_slice(), any.into_boxed_slice())
        })
    }

    /// Lowers `sky` and `any` for each column `tube` breaches to its highest generated sky
    /// blocker and block (a feature above the terrain top, a stem or its cover, stays the top),
    /// generating the chunks down from the highest breached top until each is found.
    fn breached_tops(
        &self,
        chunk: ChunkPos,
        columns: &ColumnData,
        tube: &Tube,
        sky: &mut [i32],
        any: &mut [i32],
    ) {
        // (column, its terrain top, sky still to find, any still to find)
        let mut open: Vec<(usize, i32, bool, bool)> = (0..COLUMNS)
            .filter(|&i| tube.breaches(i))
            .filter_map(|i| {
                let height = columns.columns.get(i)?.height;
                let sky_open = sky.get(i).is_some_and(|&top| top <= height);
                let any_open = any.get(i).is_some_and(|&top| top <= height);
                (sky_open || any_open).then_some((i, height, sky_open, any_open))
            })
            .collect();
        for &(i, _, sky_open, any_open) in &open {
            // Nothing found: below the world.
            if sky_open && let Some(top) = sky.get_mut(i) {
                *top = WORLD_MIN_Y - 1;
            }
            if any_open && let Some(top) = any.get_mut(i) {
                *top = WORLD_MIN_Y - 1;
            }
        }
        let Some(highest) = open.iter().map(|&(_, height, _, _)| height).max() else {
            return;
        };
        let mut layer = highest.div_euclid(CHUNK_SIZE);
        while !open.is_empty() && layer >= WORLD_MIN_Y.div_euclid(CHUNK_SIZE) {
            let pos = ChunkPos::new(chunk.x, layer, chunk.z);
            let storage = self.generate_chunk(pos);
            let y_min = layer * CHUNK_SIZE;
            open.retain_mut(|(i, height, sky_open, any_open)| {
                let local = (*i % CHUNK_SIZE as usize) as i32;
                let local_z = (*i / CHUNK_SIZE as usize) as i32;
                for y in (y_min..=(*height).min(y_min + CHUNK_SIZE - 1)).rev() {
                    let Some(at) = LocalPos::new(local as u16, (y - y_min) as u16, local_z as u16)
                    else {
                        continue;
                    };
                    let block = storage.get(at);
                    if *any_open && block != BlockId::AIR {
                        if let Some(top) = any.get_mut(*i) {
                            *top = y;
                        }
                        *any_open = false;
                    }
                    let blocks_sky = self
                        .sky_blockers
                        .get(usize::from(block.0))
                        .copied()
                        .unwrap_or(true);
                    if *sky_open && blocks_sky {
                        if let Some(top) = sky.get_mut(*i) {
                            *top = y;
                        }
                        *sky_open = false;
                    }
                    if !*sky_open && !*any_open {
                        return false;
                    }
                }
                true
            });
            layer -= 1;
        }
    }

    /// The cave entrance anchored in chunk column `pos` (step C10), `None` without one.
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
        self.has_fluid().then(|| self.level_at(x, z))
    }

    /// Whether fluid lies on the land anywhere.
    #[must_use]
    pub fn has_fluid(&self) -> bool {
        self.sea.is_some()
    }

    /// [`Column::level`] of the block column `(x, z)`.
    fn level_at(&self, x: i32, z: i32) -> i32 {
        self.column(x, z).level
    }

    /// Whether a cave entrance breaches block column `(x, z)`'s top (step C10): its top cell
    /// is carved, so no feature grows there and its top is found in the generated chunks.
    #[must_use]
    pub fn breached(&self, x: i32, z: i32) -> bool {
        let (chunk, local) = BlockPos::new(x, 0, z).split();
        self.entrance(chunk)
            .is_some_and(|tube| tube.breaches(local.index() % COLUMNS))
    }

    /// The blocks of the chunk at `pos` alone, without the sea in it ([`Self::generate`]): for
    /// what reads blocks only (tops, maps, tests).
    #[must_use]
    pub fn generate_chunk(&self, pos: ChunkPos) -> ChunkStorage {
        self.generate(pos).blocks
    }

    /// The chunk at `pos`, each layer compacted (canonical bytes): its blocks, and its fluids if
    /// it holds any. Chunks outside the world are air.
    #[must_use]
    pub fn generate(&self, pos: ChunkPos) -> Generated {
        work::count(&self.work.chunks);
        // Wholly terrain air: the sea's up to its level.
        let air = || Generated {
            blocks: ChunkStorage::Uniform(BlockId::AIR),
            fluids: self.sea.as_ref().and_then(|sea| sea.over_air(pos)),
        };
        let deep = Generated::dry(ChunkStorage::Uniform(self.blocks.default_block));
        if !pos.is_in_world() {
            work::count(&self.work.uniform_by_world_bounds);
            return Generated::dry(ChunkStorage::Uniform(BlockId::AIR));
        }
        let y_min = pos.block(LocalPos::default()).y;
        let y_max = y_min + CHUNK_SIZE - 1;
        let depth = self.surface_depth;
        let has_floor = self.blocks.floor.is_some_and(|b| y_min <= b.top);
        // Early exits from the global bounds, before touching any column. A block is the default
        // one when it and the `surface_depth` blocks above it are solid.
        // A feature reaches at most `1 + up` above its column's top.
        let above = self.features.as_ref().map_or(0, |f| 1 + f.up);
        if y_min > self.max_height + above {
            work::count(&self.work.uniform_by_world_bounds);
            return air();
        }
        // Below every surface and under the caves' band (or without caves): solid. A floor
        // cover lies one cell under the band's bottom (review of C6 to C8: a band bottom on a
        // chunk border lost it), hence the cell of margin.
        let below_caves = self
            .caves
            .as_ref()
            .is_none_or(|caves| y_max + 1 < caves.bottom());
        if !has_floor && y_max + depth <= self.min_height && below_caves {
            work::count(&self.work.uniform_by_world_bounds);
            return deep;
        }

        // Same early exits with this chunk column's own bounds. A chunk without terrain air
        // holds no feature (they write into air only). A feature reaching this chunk column is
        // anchored in one of the 3×3 around it, on a column at most that one's highest.
        let columns = self.column_data(pos);
        // Only a chunk above its own terrain can be air for want of a feature: below its highest
        // top the bound is never passed, so the neighbours' columns are not sampled for it
        // (eight chunk columns' climate and density: the cold cost of features).
        if y_min > columns.highest {
            let highest_anchor_ground = if self.features.is_some() {
                pos.neighbourhood()
                    .into_iter()
                    .filter(|neighbour| neighbour.y == pos.y)
                    .map(|neighbour| self.column_data(neighbour).highest)
                    .max()
                    .unwrap_or(columns.highest)
            } else {
                columns.highest
            };
            if y_min > highest_anchor_ground + above {
                work::count(&self.work.uniform_by_column_bounds);
                return air();
            }
        }
        // Below its columns' terrain, solid unless a cave may be there (`caves` proves it).
        let cave = self.caves.as_ref().and_then(|caves| {
            work::count(&self.work.cave_fields);
            // The seals matter to a chunk that may meet fluid only. (Beside a cliff of more than
            // 16 cells a chunk above may carve what the one below seals: a cut cave, never wet.)
            let near_fluid = self.sea.is_some() && y_min - 16 <= columns.level;
            let seals = if near_fluid && y_max + 16 >= self.min_height {
                self.seals(pos)
            } else {
                None
            };
            let seals = seals.as_ref().map(|seals| &***seals);
            caves.chunk(pos, &columns, true, self.entrance(pos).as_ref(), seals)
        });
        if !has_floor && y_max + depth <= columns.solid_up_to && cave.is_none() {
            work::count(&self.work.uniform_by_column_bounds);
            return deep;
        }
        // Features write only into terrain air, and every column is solid up to `solid_up_to`:
        // a chunk wholly below it holds no feature cell, so it never builds the features' view
        // (which samples the 3×3 chunk columns around).
        let view = if y_max <= columns.solid_up_to {
            None
        } else {
            self.feature_view(pos)
        };
        if y_min > view.as_ref().map_or(columns.highest, |view| view.highest) {
            work::count(&self.work.uniform_by_feature_view);
            return air();
        }
        work::count(&self.work.filled);
        self.fill_chunk(pos, &columns, view.as_deref(), cave.as_ref())
    }

    /// The features reaching chunk column `pos` and its tops, `None` without features.
    fn feature_view(&self, pos: ChunkPos) -> Option<Arc<FeatureView>> {
        let features = self.features.as_ref()?;
        Some(self.views.get(pos.x, pos.z, || {
            work::count(&self.work.feature_views);
            let columns = self.column_data(pos);
            features.view(pos.x, pos.z, &columns, |cx, cz| {
                self.anchors.get(cx, cz, || {
                    work::count(&self.work.feature_anchor_draws);
                    features.anchors(self.seed, cx, cz, self)
                })
            })
        }))
    }

    /// Every voxel of the chunk, without early exits: the terrain, the features of `view` into its
    /// air, then the caves of `cave` (carved after stratification: a cave floor keeps the rock
    /// the layers gave it; feature cells never reach the band, written above each column's band).
    fn fill_chunk(
        &self,
        pos: ChunkPos,
        columns: &ColumnData,
        view: Option<&FeatureView>,
        cave: Option<&CaveChunk>,
    ) -> Generated {
        // Written column by column, top down, then built in one pass: never `set` (a palette
        // search per write) and `compact` (a pass over every voxel) on a growing storage.
        let mut blocks = vec![BlockId::AIR; CHUNK_VOLUME];
        let y_min = pos.block(LocalPos::default()).y;
        let y_max = y_min + CHUNK_SIZE - 1;
        // Fluid fills terrain air, never a cave's: marked before anything else is written.
        let sea = self.sea.as_ref();
        let mut wet = sea.and_then(|_| Wet::new(y_min, columns.level));
        let mut noise = LatticeColumn::default();
        let surface_depth = self.surface_depth;
        for local in LocalPos::all().take(COLUMNS) {
            let i = local.index();
            let BlockPos { x, z, .. } = pos.block(local);
            let (top, filler) = self.layers(&columns.columns[i]);
            let course = columns.courses.as_ref().and_then(|of| *of.get(i)?);
            // The highest cell of the chunk its still fluid may fill.
            let still = y_max.min(course.map_or(columns.columns[i].level, |course| course.still));
            if let (Some(course), Some(sea), Some(wet)) = (&course, sea, &mut wet) {
                wet.flow(i, y_min, course, sea.fluid());
            }
            let shape = columns.shapes[i];
            // Starting `surface_depth` blocks above the chunk sees every air block that
            // decides a layer inside it.
            let y_top = y_max + surface_depth;
            let (lo, hi) = (y_min.max(shape.band_bottom()), y_top.min(shape.band_top()));
            if lo <= hi {
                columns.lattice.column(x, z, lo, hi, &mut noise);
            }
            // Solid blocks counted down from the last air block above (`surface_depth` when
            // there is none within reach).
            let mut depth = surface_depth;
            for y in (y_min..=y_top).rev() {
                if !shape.is_solid(y, || noise.sample(y)) {
                    depth = 0;
                    if let Some(wet) = &mut wet
                        && y <= still
                    {
                        wet.set(local.index(), y - y_min);
                    }
                    continue;
                }
                depth = (depth + 1).min(surface_depth + 1);
                if y > y_max {
                    continue;
                }
                let block = match self.blocks.floor {
                    Some(b) if y <= b.top && y <= b.top_at(self.seed, x, z) => b.block,
                    _ if depth == 1 => top,
                    _ if depth <= surface_depth => filler,
                    _ => self.blocks.default_block,
                };
                // `y - y_min` is in 0..32 and `local` is in the y = 0 layer.
                let index = local.index() + (y - y_min) as usize * COLUMNS;
                if let Some(cell) = blocks.get_mut(index) {
                    *cell = block;
                }
            }
        }
        if let (Some(features), Some(view)) = (&self.features, view) {
            let origin = pos.block(LocalPos::default());
            features.paste(view, origin.x, origin.y, origin.z, &mut blocks);
        }
        let mut pooled = None;
        if let (Some(caves), Some(cave)) = (&self.caves, cave) {
            // No terrain air anywhere is as low as `min_height`, and the caves are read at most 16
            // cells above the chunk.
            let beside =
                (caves.have_pools() && y_max + 16 >= self.min_height).then(|| self.beside(pos));
            pooled = caves.apply(
                cave,
                pos.block(LocalPos::default()),
                columns,
                beside.as_ref().map(|beside| &***beside),
                &mut blocks,
                true,
            );
        }
        // The sea lies in terrain air and the pools in caves: no cell is both's.
        let mut marked: Vec<(&sea::Fluid, &[u32])> = Vec::new();
        if let (Some(sea), Some(wet)) = (&self.sea, &wet) {
            marked.push((sea.fluid(), wet.columns()));
        }
        if let Some(pooled) = &pooled {
            marked.extend(pooled.0.iter().map(|(fluid, cells)| (*fluid, &**cells)));
        }
        let fluids = sea::layer(&marked, wet.as_ref(), &blocks);
        Generated {
            blocks: ChunkStorage::from_fn(|at| blocks[at.index()]),
            fluids,
        }
    }

    /// The highest cave cell each block column of chunk column `pos` may hold in a world with a
    /// sea, `None` without one ([`sea::seal`]): from its own and its side neighbours' terrain
    /// bands and levels.
    fn seals(&self, pos: ChunkPos) -> Option<Arc<Box<[Seal]>>> {
        self.sea.as_ref()?;
        Some(self.seals.get(pos.x, pos.z, || {
            let columns = self.column_data(pos);
            let beside = self.beside(pos);
            (0..COLUMNS)
                .zip(beside.iter())
                .filter_map(|(i, &beside)| Some(sea::seal(columns.beside(i)?, beside)))
                .collect()
        }))
    }

    /// What the four side neighbours of each block column of chunk column `pos` may hold, from 2D
    /// noises alone but beside a course.
    fn beside(&self, pos: ChunkPos) -> Arc<Box<[Beside]>> {
        self.besides.get(pos.x, pos.z, || {
            let columns = self.column_data(pos);
            let origin = ChunkPos::new(pos.x, 0, pos.z).block(LocalPos::default());
            // Beside a course no column stands alone: its whole chunk column gives it.
            let around = [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(dx, dz)| {
                let chunk = ChunkPos::new(pos.x + dx, 0, pos.z + dz);
                let course = self.sampler.may_meet_course(chunk.x, chunk.z);
                (dx, dz, course.then(|| self.column_data(chunk)))
            });
            // A column of this chunk column, or one just beside it.
            let at = |lx: i32, lz: i32| {
                let (dx, dz) = (lx.div_euclid(CHUNK_SIZE), lz.div_euclid(CHUNK_SIZE));
                let i =
                    (lx.rem_euclid(CHUNK_SIZE) + CHUNK_SIZE * lz.rem_euclid(CHUNK_SIZE)) as usize;
                let held = if (dx, dz) == (0, 0) {
                    Some(&columns)
                } else {
                    around
                        .iter()
                        .find(|side| (side.0, side.1) == (dx, dz))
                        .and_then(|side| side.2.as_ref())
                };
                held.and_then(|columns| columns.beside(i))
                    .unwrap_or_else(|| self.sampler.beside(origin.x + lx, origin.z + lz))
            };
            (0..COLUMNS as i32)
                .map(|i| {
                    let (lx, lz) = (i % CHUNK_SIZE, i / CHUNK_SIZE);
                    let [a, b, c, d] =
                        [(1, 0), (-1, 0), (0, 1), (0, -1)].map(|(dx, dz)| at(lx + dx, lz + dz));
                    a.and(b).and(c).and(d)
                })
                .collect()
        })
    }

    /// Shared by the 32 vertical chunks of `chunk`'s column (only its x and z count).
    fn column_data(&self, chunk: ChunkPos) -> Arc<ColumnData> {
        self.columns.get(chunk.x, chunk.z, || {
            work::count(&self.work.column_samples);
            self.sampler.chunk_column(chunk.x, chunk.z)
        })
    }

    /// The block the terrain writes at a column's top (`Column::height`): the floor's block
    /// where the floor reaches it, else the column's top layer (a top solid block has air above
    /// it).
    fn top_block_at(&self, column: &Column, x: i32, z: i32) -> BlockId {
        match self.blocks.floor {
            Some(b) if column.height <= b.top && column.height <= b.top_at(self.seed, x, z) => {
                b.block
            }
            _ => self.layers(column).0,
        }
    }

    /// Top and filler blocks of a column: those of the surface rule covering it, else the shore
    /// block up to one above its level (the biome's own, or the settings'), else its biome's.
    fn layers(&self, column: &Column) -> (BlockId, BlockId) {
        let (top, filler) = self.biome_layers(column);
        let rule = column
            .rule
            .and_then(|rule| self.blocks.rules.get(usize::from(rule)));
        match rule {
            Some(&(top, own)) => (top, own.unwrap_or(filler)),
            None => (top, filler),
        }
    }

    /// [`Self::layers`] without the surface rules.
    fn biome_layers(&self, column: &Column) -> (BlockId, BlockId) {
        let b = &self.blocks;
        match b.biomes.get(usize::from(column.biome.0)) {
            Some(layers) if column.height > column.level.saturating_add(1) => {
                (layers.top, layers.filler)
            }
            Some(layers) => {
                let own = layers
                    .shore
                    .filter(|&(_, depth)| column.height >= column.level.saturating_sub(depth));
                let shore = own.map_or(b.shore_block, |(block, _)| block);
                (shore, shore)
            }
            None => (b.shore_block, b.shore_block),
        }
    }
}

impl Surface for WorldGenerator {
    fn biome(&self, x: i32, z: i32) -> Biome {
        work::count(&self.work.biome_samples);
        self.sampler.biome(x, z)
    }

    fn climate(&self, x: i32, z: i32) -> climate::Climate {
        self.sampler.climate(x, z)
    }

    fn column(&self, x: i32, z: i32) -> Column {
        work::count(&self.work.anchor_columns);
        if self
            .sampler
            .may_meet_course(x.div_euclid(CHUNK_SIZE), z.div_euclid(CHUNK_SIZE))
        {
            // Beside a course no column stands alone.
            WorldGenerator::column(self, x, z)
        } else {
            self.sampler.exact_column(x, z)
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
mod tests {
    use super::*;

    /// The points of the frozen settings' base height.
    pub(crate) fn base_points(
        settings: &mut WorldgenSettings,
    ) -> &mut Vec<game_content::SplinePoint> {
        match settings.fields.get_mut("core:base_height") {
            Some(game_content::FieldNode::Spline { points, .. }) => points,
            other => panic!("core:base_height is no spline: {other:?}"),
        }
    }

    /// The frozen settings the golden hashes were computed with (`tests/data`).
    pub(crate) fn settings() -> WorldgenSettings {
        game_content::parse_worldgen(include_str!("../tests/data/worldgen.ron")).unwrap()
    }

    pub(crate) fn generator() -> WorldGenerator {
        WorldGenerator::new(42, &settings(), &registry()).unwrap()
    }

    /// The blocks the frozen settings name: air, then full opaque cubes.
    pub(crate) fn registry() -> BlockRegistry {
        let defs = [
            "mossholm:air",
            "mossholm_survival:stone",
            "mossholm_survival:dirt",
            "mossholm_survival:grass_block",
            "mossholm_survival:sand",
            "mossholm_survival:bedrock",
        ]
        .iter()
        .enumerate()
        .map(|(i, name)| game_voxel::BlockDef {
            name: (*name).to_owned(),
            flags: if i == 0 {
                game_voxel::BlockFlags::default()
            } else {
                game_voxel::BlockFlags::SOLID.union(game_voxel::BlockFlags::OPAQUE)
            },
            color: [0; 3],
        })
        .collect();
        BlockRegistry::new(defs).unwrap()
    }

    /// The biome-only path gives the biome and climate of the full sample, bit for bit: what
    /// lets a feature candidate skip the land's height.
    #[test]
    fn a_biome_read_alone_is_the_columns() {
        let generator = generator();
        for i in 0..4_000 {
            let (x, z) = (i * 137 - 270_000, i * -211 + 400_000);
            let full = generator.sampler.estimate(x, z);
            assert_eq!(generator.sampler.biome(x, z), full.biome, "({x}, {z})");
            assert_eq!(generator.sampler.climate(x, z), full.climate, "({x}, {z})");
        }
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
                assert_eq!(
                    fast,
                    generator.fill_chunk(pos, &columns, None, None).blocks,
                    "{pos:?}"
                );
                match fast {
                    ChunkStorage::Uniform(_) => exits += 1,
                    _ => mixed += 1,
                }
            }
        }
        assert!(exits > 0 && mixed > 0, "{exits} uniform, {mixed} mixed");
    }

    /// Forests step F1b: a block column computed alone (its own four node columns over its
    /// own band) is bit for bit the one its chunk column's lattice gives, over whole chunk
    /// columns of plains, mountains with overhangs and sea floor, across negative coordinates.
    #[test]
    fn a_column_alone_is_the_lattices_column() {
        let generator = generator();
        for (cx, cz) in [(0, 0), (-1, -1), (-31, 7), (3, -9), (12, 40)] {
            let data = generator.column_data(ChunkPos::new(cx, 0, cz));
            for (i, expected) in data.columns.iter().enumerate() {
                let (x, z) = (cx * 32 + (i % 32) as i32, cz * 32 + (i / 32) as i32);
                let alone = generator.sampler.exact_column(x, z);
                assert_eq!(alone.height, expected.height, "({x}, {z})");
                assert_eq!(alone, *expected, "({x}, {z})");
            }
        }
    }

    /// The 2D estimate is the column's own climate and biome, and its surface lies within the
    /// density's band around the real top (a survey can trust it without generating).
    #[test]
    fn an_estimate_agrees_with_its_column() {
        let generator = generator();
        for (x, z) in [(0, 0), (-966, 240), (517, -1033), (-31, 7), (4000, 4000)] {
            let estimate = generator.estimate(x, z);
            let column = generator.column(x, z);
            assert_eq!(estimate.climate, column.climate, "({x}, {z})");
            assert_eq!(estimate.biome, column.biome, "({x}, {z})");
            let (chunk, local) = BlockPos::new(x, 0, z).split();
            let data = generator.column_data(chunk);
            let shape = &data.shapes[local.index() % COLUMNS];
            assert_eq!(estimate.surface, shape.surface, "({x}, {z})");
            assert!(
                (shape.band_bottom() - 1..=shape.band_top()).contains(&column.height),
                "({x}, {z}): top {} outside the band around {}",
                column.height,
                estimate.surface
            );
        }
    }

    /// A column's top is the highest block the generator writes there: solid at the top,
    /// air everywhere above it (the server's sky reads the tops for chunks never saved).
    #[test]
    fn column_tops_are_the_highest_generated_blocks() {
        let generator = generator();
        for (cx, cz) in [(0, 0), (3, -9), (-31, 7)] {
            let tops = generator.column_tops(cx, cz);
            assert_eq!(tops.len(), COLUMNS);
            for (lx, lz) in [(0_u16, 0_u16), (5, 17), (31, 31), (12, 3)] {
                let top = tops[usize::from(lx + 32 * lz)];
                let x = cx * 32 + i32::from(lx);
                let z = cz * 32 + i32::from(lz);
                assert_eq!(top, generator.column(x, z).height);
                let block = |y: i32| {
                    let (chunk, local) = BlockPos::new(x, y, z).split();
                    generator.generate_chunk(chunk).get(local)
                };
                assert_ne!(block(top), BlockId::AIR, "({x}, {top}, {z})");
                for y in top + 1..top + 70 {
                    assert_eq!(block(y), BlockId::AIR, "({x}, {y}, {z})");
                }
            }
        }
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
    /// right under air is the top block, one with air 2 to `surface_depth` blocks above is
    /// filler, any other solid block is the default block.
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
                let expected = match (1..=generator.surface_depth).find(|&d| !solid(p.y + d)) {
                    _ if !solid(p.y) => BlockId::AIR,
                    Some(1) => top,
                    Some(_) => filler,
                    None => generator.blocks.default_block,
                };
                assert_eq!(chunk.get(local), expected, "{p:?}");
            }
        }
    }
}
