//! What makes the land of a realm beside the main one, from what the world keeps of it: a generation as the main land's, in
//! the same memory for all of them, or layers and rooms that compute nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use bevy::prelude::{Entity, World};
use game_content::blocks::FluidRule;
use game_content::items::ItemRegistry;
use game_content::realms::{Generation, KEPT_GENERATION_FORMAT, block_named};
use game_content::skies::{PackSkies, SkyRules};
use game_content::worldgen::{WorldBiomes, WorldgenSettings};
use game_persistence::{RealmId, StoredRealm};
use game_voxel::{BlockId, BlockPos, BlockRegistry, LandEdge, SUB_BLOCK_UNITS, SubBlockPos};
use game_worldgen::{ColumnCaches, FlatLand, GENERATOR_VERSION, LaidLand, WorldGenerator};

use crate::far::TileGenerator;
use crate::realm::{RealmBlocks, open_realm};
use crate::skies::RealmSky;
use crate::world::ChunkGenerator;
use crate::world::spawn::{SPAWN_COLUMN, SpawnPoint, spawn_feet};

/// What a realm has that nothing else begins it with: its land, and where players come in it.
pub struct RealmLand {
    pub generator: ChunkGenerator,
    /// Of its far view: a generator of its own (`TileGenerator`).
    pub tiles: TileGenerator,
    pub spawn: SpawnPoint,
    /// Where it ends: what makes it makes nothing beyond.
    pub edge: LandEdge,
}

/// Opens the realm `number` on `land`, and says its entity. The rest of it is what each plugin and the world begin a
/// realm with (`realm::begins_as`).
pub fn open_land(world: &mut World, number: RealmId, land: RealmLand) -> Entity {
    let RealmLand {
        generator,
        tiles,
        spawn,
        edge,
    } = land;
    let realm = open_realm(world, number);
    if let Some(mut blocks) = world.get_mut::<RealmBlocks>(realm) {
        blocks.0.set_edge(edge);
        blocks.0.set_number(number.get());
    }
    world.entity_mut(realm).insert((generator, tiles, spawn));
    realm
}

/// What the generators of every realm remember of the columns they computed: as much memory for all of them as for one.
pub struct LandColumns {
    /// Of those that make chunks.
    pub chunks: ColumnCaches,
    /// Of those that make far tiles, which must never evict the others'.
    pub tiles: ColumnCaches,
}

impl LandColumns {
    /// Room for `capacity` chunk columns in each.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            chunks: ColumnCaches::new(capacity),
            tiles: ColumnCaches::new(capacity),
        }
    }
}

/// What the packs say today of a realm made before.
#[derive(Clone, Default)]
pub(super) struct Said {
    pub sky: RealmSky,
    pub arrival: Option<BlockPos>,
    /// What makes its land, if it is generated: for the groups its biomes are in.
    pub land: Option<Arc<WorldgenSettings>>,
}

/// Makes the realms of a world, each from what is kept of it, on any thread.
pub struct LandMaker {
    /// The world's blocks.
    pub registry: Arc<BlockRegistry>,
    /// Its item types: what is owed in a realm is some of them.
    pub items: ItemRegistry,
    /// How its fluids spread, by the name of their block.
    pub fluids: BTreeMap<String, FluidRule>,
    pub skies: PackSkies,
    /// Those of every land, by the numbers that what the packs name goes by.
    pub biomes: WorldBiomes,
    pub columns: LandColumns,
}

impl LandMaker {
    /// The land of `realm` as the world keeps it, whatever its pack says now, but for what is `said` that does not make it; where
    /// players come in it is the `arrival`, else the ground nearest the middle. Or why it cannot be made: the packs may have lost a block it is made of.
    ///
    /// The land of an older version of the generator is made by this one where nobody went, as the main land is: the world
    /// would not have opened unless a person agreed to it.
    pub(super) fn make(&self, realm: &StoredRealm, said: &Said) -> Result<RealmLand, String> {
        if realm.land.format != KEPT_GENERATION_FORMAT || realm.generator > GENERATOR_VERSION {
            return Err("its land was made by a newer version of the game".to_owned());
        }
        let text = std::str::from_utf8(&realm.land.data)
            .map_err(|error| format!("the land the world keeps is no text: {error}"))?;
        let (kept, edge) =
            Generation::of_kept(text, &self.registry).map_err(|error| error.to_string())?;
        let land = self.whole(realm.seed, kept, said)?;
        if !edge.holds(land.spawn.0.block()) {
            return Err(match said.arrival {
                Some(_) => "its `arrival` is past the `extent` its land was made with",
                None => {
                    "there is no dry ground near its middle within its `extent`: say its `arrival`"
                }
            }
            .to_owned());
        }
        Ok(RealmLand {
            generator: land.generator.within(edge),
            tiles: land.tiles.within(edge),
            edge,
            ..land
        })
    }

    /// The land `kept`, which goes as far as the world.
    fn whole(&self, seed: u64, kept: Generation, said: &Said) -> Result<RealmLand, String> {
        let (generator, tiles, ground) = match kept {
            Generation::Land(land) => {
                return self.generated(seed, &land.settings, said);
            }
            Generation::Flat { top, layers } => {
                let layers: Vec<(BlockId, u16)> = (layers.iter())
                    .filter_map(|layer| {
                        Some((block_named(&self.registry, &layer.block).ok()?, layer.thick))
                    })
                    .collect();
                let land = FlatLand::new(top, layers);
                let highest = land.highest(|block| block != BlockId::AIR);
                let ground = highest.map_or(top, |(y, _)| y);
                let tiles = TileGenerator::flat(&land, &self.registry);
                let land = ChunkGenerator::flat(Arc::new(land), &self.registry);
                (land, tiles, ground)
            }
            Generation::Plan(plan) => {
                let land = LaidLand::new(plan);
                // Its file says where one comes, as an empty one's.
                (
                    ChunkGenerator::laid(land.clone(), Arc::clone(&self.registry)),
                    TileGenerator::laid(land, Arc::clone(&self.registry)),
                    0,
                )
            }
            Generation::Empty => {
                let land = FlatLand::default();
                let tiles = TileGenerator::flat(&land, &self.registry);
                // Its file says where one comes (`game_content::realms`), unless the file is gone since.
                (
                    ChunkGenerator::flat(Arc::new(land), &self.registry),
                    tiles,
                    0,
                )
            }
        };
        let (x, z) = SPAWN_COLUMN;
        let cell = said
            .arrival
            .unwrap_or(BlockPos::new(x, ground.saturating_add(1), z));
        Ok(RealmLand {
            generator,
            tiles,
            spawn: SpawnPoint(standing_in(cell)),
            edge: LandEdge::WORLD,
        })
    }

    fn generated(
        &self,
        seed: u64,
        settings: &WorldgenSettings,
        said: &Said,
    ) -> Result<RealmLand, String> {
        let generator = |columns| {
            WorldGenerator::with_fluids(seed, settings, &self.registry, &self.fluids)
                .map(|generator| generator.sharing_columns(columns))
                .map_err(|error| error.to_string())
        };
        let chunks = generator(&self.columns.chunks)?;
        let tiles = generator(&self.columns.tiles)?.sharing_courses(&chunks);
        let sky = said.sky.rules(&self.skies).map(|(_, rules)| rules);
        let numbers = self.biomes.numbers_of(settings, said.land.as_deref());
        let feet = said
            .arrival
            .map_or_else(|| spawn_feet(&chunks), standing_in);
        Ok(RealmLand {
            generator: ChunkGenerator::new(Arc::new(chunks))
                .with_biome_numbers(biome_numbers(sky, settings))
                .with_known_biomes(numbers),
            tiles: TileGenerator::new(Arc::new(tiles)),
            spawn: SpawnPoint(feet),
            edge: LandEdge::WORLD,
        })
    }
}

/// The middle of the ground of `cell`.
fn standing_in(cell: BlockPos) -> SubBlockPos {
    let corner = SubBlockPos::from_block(cell);
    let half = SUB_BLOCK_UNITS / 2;
    SubBlockPos::new(corner.x + half, corner.y, corner.z + half)
}

/// The number on the wire of each biome of a land under a sky of these rules (ADR 0019), by its index in the settings the world keeps of it, which may
/// not have those the packs name today.
pub(crate) fn biome_numbers(sky: Option<&SkyRules>, land: &WorldgenSettings) -> Vec<u8> {
    let biomes = land.biomes.iter();
    biomes
        .map(|biome| sky.map_or(0, |sky| sky.biome_number(&biome.name)))
        .collect()
}
