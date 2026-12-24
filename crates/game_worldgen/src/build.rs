//! A generator built from its settings: their check against the block registry, every name
//! resolved once, and the heights the land may take.

use std::collections::BTreeMap;

use game_content::{FluidRule, WorldgenSettings};
use game_voxel::{BlockRegistry, WORLD_MIN_Y, is_sky_blocker};

use crate::caves::Caves;
use crate::column::{ColumnCache, ColumnSampler};
use crate::courses::Spread;
use crate::features::Features;
use crate::sea::Sea;
use crate::{Blocks, Floor, WorldGenError, WorldGenerator, biome, block_id, hash, work};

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
        // Within the world, features included (validated), which also bounds the size of the
        // density lattice of a chunk column.
        let (min_height, max_height) = settings.land_heights(&graph);
        let features = Features::new(seed, &settings.features, &settings.biomes, registry)?;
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
}
