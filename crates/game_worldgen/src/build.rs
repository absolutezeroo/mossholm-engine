//! A generator built from its settings: their check against the block registry, every name
//! resolved once, and the heights the land may take.

use std::collections::BTreeMap;
use std::sync::Arc;

use game_content::{blocks::FluidRule, worldgen::WorldgenSettings};
use game_voxel::{BlockRegistry, WORLD_MIN_Y, far::is_seen_from_afar, light::is_sky_blocker};

use crate::caches::{ColumnCache, SharedColumns};
use crate::caves::{Caves, Land, Tube};
use crate::column::{ColumnData, ColumnSampler, Held};
use crate::courses::Spread;
use crate::features::{Anchor, FeatureView, Features};
use crate::ground::Cover;
use crate::rocks::{RockColumn, Rocks};
use crate::sea::{Beside, Fluid, Sea, Seal};
use crate::veins::{SIGHT, Veins};
use crate::{Blocks, Floor, WorldGenError, WorldGenerator, biome, block_id, hash, work};

/// The column caches of several generators ([`WorldGenerator::sharing_columns`]): as much memory for all of them as one
/// alone would take.
pub struct ColumnCaches {
    columns: Arc<SharedColumns<ColumnData>>,
    seals: Arc<SharedColumns<Box<[Seal]>>>,
    besides: Arc<SharedColumns<Box<[Beside]>>>,
    anchors: Arc<SharedColumns<Box<[Anchor]>>>,
    entrances: Arc<SharedColumns<Option<Arc<Tube>>>>,
    tops: Arc<SharedColumns<(Box<[i32]>, Box<[i32]>)>>,
    views: Arc<SharedColumns<FeatureView>>,
    rocks: Arc<SharedColumns<RockColumn>>,
}

impl ColumnCaches {
    /// Caches of `capacity` chunk columns each (at least 1), for all the generators together.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            columns: Arc::new(SharedColumns::new(capacity)),
            seals: Arc::new(SharedColumns::new(capacity)),
            besides: Arc::new(SharedColumns::new(capacity)),
            anchors: Arc::new(SharedColumns::new(capacity)),
            entrances: Arc::new(SharedColumns::new(capacity)),
            tops: Arc::new(SharedColumns::new(capacity)),
            views: Arc::new(SharedColumns::new(capacity)),
            rocks: Arc::new(SharedColumns::new(capacity)),
        }
    }
}

impl WorldGenerator {
    /// The same generator keeping its columns in `caches`, beside the others that share them: each is sure of half an
    /// equal part, and the rest goes to who computed last. Changes memory and speed, never the output.
    #[must_use]
    pub fn sharing_columns(mut self, caches: &ColumnCaches) -> Self {
        self.columns = ColumnCache::of(&caches.columns);
        self.seals = ColumnCache::of(&caches.seals);
        self.besides = ColumnCache::of(&caches.besides);
        self.anchors = ColumnCache::of(&caches.anchors);
        self.entrances = ColumnCache::of(&caches.entrances);
        self.tops = ColumnCache::of(&caches.tops);
        self.views = ColumnCache::of(&caches.views);
        self.rock_columns = ColumnCache::of(&caches.rocks);
        self
    }

    /// Validates `settings` against `registry` (`game_content::worldgen::validate_worldgen`: every
    /// block it names must exist), resolves those blocks and checks that the terrain fits in
    /// the world's height. For settings whose courses hold nothing, or without any:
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
        let errors = game_content::worldgen::validate_worldgen(settings, registry);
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
            rules: game_content::worldgen::surface_order(&settings.surface)
                .into_iter()
                .map(|rule| Cover::new(rule, registry))
                .collect::<Result<_, WorldGenError>>()?,
        };
        let graph = settings.field_graph().map_err(WorldGenError::Invalid)?;
        let sea = settings
            .sea
            .as_ref()
            .map(|sea| Sea::new(sea, settings.sea_level, registry))
            .transpose()?;
        // What the courses hold, if anything, and how it spreads.
        let course_fluid = settings
            .course_fluid()
            .map(|name| Ok::<_, WorldGenError>((name, Fluid::new(name, registry)?)))
            .transpose()?;
        let held = match (&settings.courses, &course_fluid) {
            (Some(courses), Some((name, fluid))) => {
                let rule = registry
                    .block_type(fluid.id())
                    .and_then(|block| fluids.get(registry.type_name(block)?))
                    .ok_or_else(|| WorldGenError::MissingFlow((*name).to_owned()))?;
                let level = |same: bool| {
                    let sea = sea.as_ref()?;
                    ((sea.fluid().id() == fluid.id()) == same).then_some(settings.sea_level)
                };
                Some(Held {
                    spread: Spread {
                        drop_off: rule.spread.drop_off,
                        renewable: rule.spread.renewable.map(|r| (r.sources, r.needs_support)),
                        // 1 to 7 (validated).
                        ramp: courses.ramp as u8,
                    },
                    sea: level(true),
                    foreign_sea: level(false),
                })
            }
            _ => None,
        };
        let sampler = ColumnSampler::new(seed, settings, &graph, held);
        // Within the world, features included (validated), which also bounds the size of the
        // density lattice of a chunk column.
        let (min_height, max_height) = settings.land_heights(&graph);
        let rocks = settings.geology.as_ref();
        let rocks = rocks.map(|geology| Rocks::new(seed, geology, &graph, registry));
        let rocks = rocks.transpose()?.flatten();
        let mut every_rock = vec![blocks.default_block];
        every_rock.extend(rocks.iter().flat_map(Rocks::blocks));
        every_rock.sort_unstable();
        every_rock.dedup();
        let features = Features::new(
            seed,
            &settings.features,
            &settings.biomes,
            settings.sea.is_some(),
            &every_rock,
            registry,
        )?;
        let biome_names: Box<[String]> = settings.biomes.iter().map(|b| b.name.clone()).collect();
        let veins = Veins::new(
            seed,
            &settings.veins,
            &every_rock,
            settings
                .geology
                .as_ref()
                .map_or(&[], |geology| &geology.rocks),
            &graph,
            &settings.biomes,
            registry,
        )?;
        let land = Land {
            graph: &graph,
            biomes: &settings.biomes,
            geology: settings.geology.as_ref(),
        };
        let caves = settings.caves.as_ref();
        let caves = caves.map(|caves| Caves::new(seed, caves, land, registry));
        let mut caves = caves.transpose()?;
        if let Some(caves) = &mut caves
            && veins.as_ref().is_some_and(Veins::may_open)
        {
            caves.see(SIGHT);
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
            deepest_layers: settings.deepest_layers(),
            biome_names,
            features,
            rocks,
            rock_columns: ColumnCache::default(),
            veins,
            caves,
            course_fluid: course_fluid
                .map(|(_, fluid)| fluid)
                .filter(|_| held.is_some_and(|held| held.sea.is_none())),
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
            seen_from_afar: registry
                .ids()
                .map(|id| is_seen_from_afar(registry, id))
                .collect(),
            views: ColumnCache::default(),
            work: work::WorkCounters::default(),
        })
    }
}
