//! The world at startup: the spawn point on top of the generated column at the world origin,
//! and the spawn area around it, each chunk loaded from the world database or, never saved,
//! generated ([`ServerWorld::open`]), then pinned (never unloaded).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use bevy::ecs::component::Mutable;
use bevy::prelude::*;
use game_persistence::{ChunkLoads, DbError};
use game_sim::{Blocks, Tick, VoxelWorld};
use game_voxel::{BlockPos, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos, chunk::ColumnMask};
use game_worldgen::WorldGenerator;

use super::acquire::SavedBlocks;
use super::acquire::{Acquired, UnreadableChunk, acquire_blocking};
use super::block_data::{BlockData, LoadedData};
use super::block_fluid::{BlockFluids, LoadedFluids};
use super::block_work::{BlockWork, LoadedWork};
use super::cylinder::cylinder;
use super::generation::{GenerationError, save_arrival, world_blockers};
use super::sky::{ServerSky, SkyFacts};
use super::{
    ChunkGenerator, ChunkMessages, ChunkResidency, ChunkSaves, DEFAULT_CHECKPOINT_EDITS,
    WorldLimits,
};
use crate::mechanisms::{ArrivesIn, BlockUpdates, ChunkOwes};
use crate::realm::{MainState as _, RealmBlocks};

/// Block column players spawn on: the world origin.
// ponytail: a constant, computed again at every start (same seed and settings, same spot);
// `world.ron` (step C2 of `docs/specs/0020-configuration.md`) may record it once spawn
// points can be chosen.
const SPAWN_COLUMN: (i32, i32) = (0, 0);

/// Default radius, in chunks, of the area made ready at startup around the spawn chunk
/// ([`spawn_area`]): wide enough that the client can draw the 3 x 3 chunk columns around a
/// new player (each needs its 26 neighbours) without waiting for generation. Server setting
/// `spawn_pregen_radius`.
pub const DEFAULT_SPAWN_PREGEN_RADIUS: i32 = 3;
/// Code ceiling of `spawn_pregen_radius`: the spawn area is loaded or generated synchronously
/// at startup (201 columns of 17 layers at 8).
pub const MAX_SPAWN_PREGEN_RADIUS: i32 = 8;

/// Feet position of a newly spawned player, before `session::placement` lifts it onto what was
/// built there.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub struct SpawnPoint(pub SubBlockPos);

/// The world at startup: the generator, the spawn point and the spawn area, each chunk loaded
/// from the world database or, never saved, generated ([`ServerWorld::open`]).
pub struct ServerWorld {
    /// The spawn area's blocks.
    pub voxels: VoxelWorld,
    /// The spawn area's chunks as `ChunkData` messages, each at its revision (0 when
    /// generated, the saved one when loaded).
    pub messages: ChunkMessages,
    /// Where new players stand.
    pub spawn: SpawnPoint,
    /// Generates the rest of the world on demand.
    pub generator: ChunkGenerator,
    /// The chunks made ready at startup, kept loaded for good (pinned) so that every new
    /// player spawns on terrain at once, like Minecraft's spawn chunks.
    pub spawn_area: BTreeSet<ChunkPos>,
    /// The spawn chunks read back from the world database, with their journal rows.
    pub on_disk: Vec<(ChunkPos, usize)>,
    /// What each spawn chunk owes the world it enters, in `ChunkPos` order.
    pub owes: Vec<(ChunkPos, ChunkOwes)>,
    /// What each spawn chunk tells the sky (ADR 0042), in `ChunkPos` order: given to
    /// the [`ServerSky`] when the world goes into the app.
    pub sky: Vec<(ChunkPos, SkyFacts)>,
    /// What the blocks of the spawn chunks read back keep for mods, of the work they do alone, and of
    /// fluids, taken in with them.
    pub data: Vec<(ChunkPos, LoadedData, LoadedWork, LoadedFluids)>,
}

/// Takes in what the blocks of the spawn chunks keep, in an app that was given the world's blocks.
fn insert_block_data(
    app: &mut App,
    voxels: &VoxelWorld,
    stored: Vec<(ChunkPos, LoadedData, LoadedWork, LoadedFluids)>,
) {
    let world = app.world_mut();
    let Some(blocks) = world.get_resource::<Blocks>().cloned() else {
        return;
    };
    let mut data = taken::<BlockData>(world);
    let mut work = taken::<BlockWork>(world);
    let mut fluids = taken::<BlockFluids>(world);
    let mut saves = world.get_resource_or_init::<ChunkSaves>();
    for (pos, stored, worked, held) in stored {
        data.arrived(pos, stored, voxels, &blocks, &mut saves);
        work.arrived(pos, worked, voxels, &blocks, &mut saves);
        fluids.arrived(pos, held, voxels, &blocks, &mut saves);
    }
    world
        .insert_main(data)
        .insert_main(work)
        .insert_main(fluids);
}

/// The state of the main realm, to be put back changed; a new one if it has none.
fn taken<T: Component<Mutability = Mutable> + Default>(world: &mut World) -> T {
    (world.main_state_mut::<T>())
        .map(|mut state| std::mem::take(&mut *state))
        .unwrap_or_default()
}

/// How far from [`SPAWN_COLUMN`], in blocks, the spawn looks for a column no feature covers:
/// a feature's largest reach (ADR 0015 amendment of 2026-12-20), a bound of the content format,
/// not a setting.
const SPAWN_SEARCH_RADIUS: i32 = game_content::worldgen::MAX_FEATURE_REACH;

/// The spawn point, at the centre of its block, standing on the generated surface of the
/// column nearest [`SPAWN_COLUMN`] that no feature covers ([`nearest_clear`]): never
/// inside a generated feature.
pub fn spawn_feet(generator: &WorldGenerator) -> SubBlockPos {
    spawn_feet_near(generator, SPAWN_COLUMN)
}

/// How far, and by how many blocks at a time, the spawn looks for land when its column lies
/// under the sea ([`nearest_land`]): 2D noises alone, a few milliseconds at worst.
const LAND_SEARCH: (i32, i32) = (4096, 32);

/// The column nearest `origin`, on a grid of `step` blocks out to `radius`, that `dry` accepts,
/// ring by ring (squares of growing half side, in x then z order); `origin` itself when it is
/// dry, or when nothing is.
fn nearest_land(
    origin: (i32, i32),
    (radius, step): (i32, i32),
    dry: impl Fn(i32, i32) -> bool,
) -> (i32, i32) {
    (0..=radius / step)
        .flat_map(|ring| {
            (-ring..=ring).flat_map(move |dx| {
                // The whole side at the ring's two ends, else its two cells.
                let stride = if dx.abs() == ring { 1 } else { 2 * ring };
                (-ring..=ring)
                    .step_by(usize::try_from(stride.max(1)).unwrap_or(1))
                    .map(move |dz| (dx, dz))
            })
        })
        .map(|(dx, dz)| (origin.0 + dx * step, origin.1 + dz * step))
        .find(|&(x, z)| dry(x, z))
        .unwrap_or(origin)
}

/// [`spawn_feet`] searching around `origin`, or around the land nearest to it when it lies under
/// the sea: a column under the sea, one a feature covers or a cave entrance breaches (its top is
/// not its terrain's) is never taken.
pub(crate) fn spawn_feet_near(generator: &WorldGenerator, origin: (i32, i32)) -> SubBlockPos {
    // The generated surface, whatever players built over it since: `session::placement` looks at
    // the blocks of the moment when it puts a player here.
    // The highest cell of fluid over a column, lower than anything without one.
    let fluid = |x, z| generator.fluid_level(x, z).unwrap_or(i32::MIN);
    // Above the shore, so that the density's relief (which the estimate leaves out) rarely
    // drowns the column found.
    let origin = nearest_land(origin, LAND_SEARCH, |x, z| {
        let land = generator.estimate(x, z);
        !generator.holds_fluid(land.course) || land.surface > land.level.saturating_add(1)
    });
    let mut tops: BTreeMap<(i32, i32), Vec<i32>> = BTreeMap::new();
    let (x, feet, z) = nearest_clear(
        origin,
        SPAWN_SEARCH_RADIUS,
        |x, z| generator.column(x, z).height,
        |x, z| {
            let (chunk, local) = BlockPos::new(x, 0, z).split();
            tops.entry((chunk.x, chunk.z))
                .or_insert_with(|| generator.feature_tops(chunk.x, chunk.z))
                .get(local.index())
                .copied()
                // Under fluid: its surface is the highest thing there, never clear ground.
                .map(|top| top.max(fluid(x, z)))
                // Never reached: 1,024 tops for 1,024 columns. Read as clear ground.
                .unwrap_or_else(|| generator.column(x, z).height)
        },
    );
    let corner = SubBlockPos::from_block(BlockPos::new(x, feet, z));
    let half = SUB_BLOCK_UNITS / 2;
    SubBlockPos::new(corner.x + half, corner.y, corner.z + half)
}

/// `(x, feet y, z)` of the column nearest `origin` (by squared distance, then x, then z)
/// within `radius` blocks whose highest generated block (`top`) is its terrain top
/// (`terrain`): nothing of a feature above it, so the player stands in air. A deterministic
/// order, so every start picks the same column. When every column there is covered, `origin`
/// itself, standing on its highest block (a feature's top is taken as solid).
fn nearest_clear(
    origin: (i32, i32),
    radius: i32,
    terrain: impl Fn(i32, i32) -> i32,
    mut top: impl FnMut(i32, i32) -> i32,
) -> (i32, i32, i32) {
    let mut candidates: Vec<(i32, i32, i32)> = (-radius..=radius)
        .flat_map(|dz| (-radius..=radius).map(move |dx| (dx * dx + dz * dz, dx, dz)))
        .filter(|&(distance, ..)| distance <= radius * radius)
        .collect();
    candidates.sort_unstable();
    for (_, dx, dz) in candidates {
        let (x, z) = (origin.0 + dx, origin.1 + dz);
        let ground = terrain(x, z);
        if top(x, z) == ground {
            return (x, ground + 1, z);
        }
    }
    let (x, z) = origin;
    (x, top(x, z).saturating_add(1), z)
}

/// Why the spawn area could not be made. A saved spawn chunk that cannot be read stops the
/// start: generating it again would replace the players' work with fresh terrain (a person may
/// ask for exactly that, `spawn_repair.rs`), and leaving it out, as elsewhere, would keep every
/// player who appears there frozen at the edge of a hole.
#[derive(Debug, thiserror::Error)]
pub enum SpawnAreaError {
    #[error("spawn chunk {pos:?} could not be generated: {error}")]
    Generation {
        pos: ChunkPos,
        error: GenerationError,
    },
    /// Every one of them, in [`spawn_area`] order: a repair is asked for once.
    #[error("{}: restore a backup of the world", unreadable_text(chunks))]
    Unreadable {
        chunks: Vec<(ChunkPos, UnreadableChunk)>,
    },
    #[error("saved spawn chunk {pos:?} could not be loaded ({error}): try again")]
    Load { pos: ChunkPos, error: DbError },
}

/// How many unreadable chunks a message names before "and N more".
const NAMED_CHUNKS: usize = 4;

/// `2 saved chunks around the spawn point cannot be read: (0, 1, 0) (why), ...`.
pub(crate) fn unreadable_text(chunks: &[(ChunkPos, UnreadableChunk)]) -> String {
    let named: Vec<String> = chunks
        .iter()
        .take(NAMED_CHUNKS)
        .map(|(pos, error)| format!("({}, {}, {}) ({error})", pos.x, pos.y, pos.z))
        .collect();
    let mut text = format!(
        "{} saved chunk{} around the spawn point cannot be read: {}",
        chunks.len(),
        if chunks.len() == 1 { "" } else { "s" },
        named.join(", ")
    );
    let more = chunks.len().saturating_sub(NAMED_CHUNKS);
    if more > 0 {
        text.push_str(&format!(" and {more} more"));
    }
    text
}

impl ServerWorld {
    /// Puts the spawn point on top of the generated column [`SPAWN_COLUMN`], then generates
    /// the [`spawn_area`] of `pregen_radius` around its chunk, synchronously. The rest of the
    /// world is generated on demand. No world database: tests only. Never use it for an app
    /// that has a `WorldDatabase`: it would generate over the saved spawn chunks, and their
    /// next edit's checkpoint would replace what was saved (use [`ServerWorld::open`]).
    pub fn new(generator: WorldGenerator, pregen_radius: i32) -> Result<Self, SpawnAreaError> {
        Self::build(generator, pregen_radius, None, &SavedBlocks::Any)
    }

    /// [`ServerWorld::new`] for a world with a database: each chunk of the
    /// spawn area is loaded first (`load_blocking`, start-up only), at its saved revision, and
    /// generated only when it was never saved, by the acquire rule (`acquire.rs`). Chunks
    /// that cannot be read stop the start, all named: never generated over. `saved`: the world's
    /// registry (a saved chunk's ids and mixed cells are checked against it).
    pub fn open(
        generator: WorldGenerator,
        pregen_radius: i32,
        loads: &ChunkLoads,
        saved: &SavedBlocks,
    ) -> Result<Self, SpawnAreaError> {
        Self::build(generator, pregen_radius, Some(loads), saved)
    }

    fn build(
        generator: WorldGenerator,
        pregen_radius: i32,
        loads: Option<&ChunkLoads>,
        saved: &SavedBlocks,
    ) -> Result<Self, SpawnAreaError> {
        let feet = spawn_feet(&generator);
        let generator = ChunkGenerator::new(Arc::new(generator));
        let mut voxels = VoxelWorld::default();
        let mut messages = BTreeMap::new();
        let mut on_disk = Vec::new();
        let mut data = Vec::new();
        let mut owes = Vec::new();
        let mut sky = Vec::new();
        let mut unreadable = Vec::new();
        let area = spawn_area(feet.block().chunk(), pregen_radius);
        for &pos in &area {
            let (chunk, message, owed, facts) =
                match acquire_blocking(pos, loads, &generator, saved) {
                    Acquired::Generated {
                        chunk,
                        message,
                        owes,
                        sky,
                    } => (chunk, message, owes, sky),
                    Acquired::Loaded {
                        chunk,
                        message,
                        journal_rows,
                        data: stored,
                        work: worked,
                        held,
                        owes,
                        sky,
                    } => {
                        on_disk.push((pos, journal_rows));
                        data.push((pos, stored, worked, held));
                        (chunk, message, owes, sky)
                    }
                    Acquired::Failed(error) => {
                        return Err(SpawnAreaError::Generation { pos, error });
                    }
                    Acquired::Quarantined(error) => {
                        unreadable.push((pos, error));
                        continue;
                    }
                    Acquired::Retry(error) => {
                        return Err(SpawnAreaError::Load { pos, error });
                    }
                };
            messages.insert(pos, message);
            chunk.insert_into(&mut voxels, pos);
            owes.push((pos, owed));
            sky.push((pos, facts));
        }
        if !unreadable.is_empty() {
            return Err(SpawnAreaError::Unreadable { chunks: unreadable });
        }
        Ok(Self {
            voxels,
            messages: ChunkMessages(messages),
            spawn: SpawnPoint(feet),
            generator,
            spawn_area: area.into_iter().collect(),
            on_disk,
            owes,
            sky,
            data,
        })
    }

    /// The biomes of `numbers` ([`ChunkGenerator::with_biome_numbers`]) named to clients, in the
    /// spawn area's chunks as in those to come.
    #[must_use]
    pub fn with_biome_numbers(mut self, numbers: Vec<u8>) -> Self {
        self.generator = self.generator.with_biome_numbers(numbers);
        for message in self.messages.0.values_mut() {
            self.generator.name_biomes(message);
        }
        self
    }

    /// Inserts the world into the server app: the blocks, the cached messages, the spawn
    /// point, the generator and the spawn area pinned; tells `ChunkSaves` which spawn chunks
    /// are on disk and which were generated (each gets its first save).
    pub fn insert_into(self, app: &mut App) {
        let mut saves = app.world_mut().get_resource_or_init::<ChunkSaves>();
        // The spawn chunks read back from the database: their next edit needs no checkpoint.
        for &(pos, journal_rows) in &self.on_disk {
            saves.mark_on_disk(pos, journal_rows);
        }
        // The others were generated: explored, each gets its first save from the checkpoint
        // scheduler (a spawn chunk is pinned, so this only guards against generator drift).
        for &pos in &self.spawn_area {
            saves.mark_explored(pos);
        }
        insert_block_data(app, &self.voxels, self.data);
        // Those with stacks lying in them have them read in the first ticks.
        if let Some(mut lying) = app.world_mut().get_resource_mut::<crate::lying::Lying>() {
            for &(pos, _) in &self.owes {
                lying.arrived(pos);
            }
        }
        // And their creatures.
        if let Some(mut creatures) =
            (app.world_mut()).get_resource_mut::<crate::creatures::Creatures>()
        {
            for &(pos, _) in &self.owes {
                creatures.arrived(pos);
            }
        }
        // What the spawn chunks owe, every one of them already in: a border between two of them is
        // judged on both sides (ADR 0038), the others wait for their neighbour. Caught up in the
        // first ticks, under the budgets; what time did of them is saved with the first tick.
        let limits = app.world().get_resource::<WorldLimits>();
        let checkpoint_edits =
            limits.map_or(DEFAULT_CHECKPOINT_EDITS, WorldLimits::checkpoint_edits);
        let now = Tick::default();
        let mut updates = app.world_mut().get_resource_or_init::<BlockUpdates>();
        for (pos, owed) in &self.owes {
            updates.chunk_arrived(
                *pos,
                owed,
                ArrivesIn {
                    world: &self.voxels,
                    revision: &|at| self.messages.revision(at),
                    // Whatever the bound on them: a spawn chunk never unloads, so a border left
                    // out would never come back, and the area is small.
                    waiting_borders: usize::MAX,
                    now,
                },
                |chunk| !chunk.is_in_world(),
            );
        }
        let (candidates, waiting) = (updates.catch_up.candidates(), updates.catch_up.waiting());
        let mut saves = app.world_mut().resource_mut::<ChunkSaves>();
        for (pos, owed) in self.owes {
            save_arrival(&mut saves, pos, owed.timed, checkpoint_edits, now);
        }
        if candidates > 0 {
            // Blocks that stopped standing while the world was closed (a stop before their
            // consequences, a content change): they fall in the first ticks.
            info!(
                candidates,
                waiting, "support checks owed by the spawn area: caught up in the first ticks"
            );
        }
        // The spawn chunks' masks: every one in first, whatever the order (each arrival sets
        // the loaded chunks below it). Blockers the acquire could not compute (no registry:
        // tests) are read from the app's `Blocks`.
        let mut messages = self.messages;
        let mut sky = ServerSky::default();
        {
            let registry = app.world().get_resource::<Blocks>().map(|blocks| &blocks.0);
            for (pos, facts) in self.sky {
                let blockers = facts.blockers.unwrap_or_else(|| {
                    registry.map_or(ColumnMask::EMPTY, |registry| {
                        world_blockers(&self.voxels, registry, pos)
                    })
                });
                sky.integrate(pos, blockers, facts, &mut messages);
            }
        }
        // Nobody holds a chunk yet: nothing to tell.
        sky.take_changes();
        app.insert_main(sky)
            .insert_main(RealmBlocks(self.voxels))
            .insert_main(messages)
            .insert_main(self.spawn)
            .insert_main(self.generator)
            .insert_main(ChunkResidency::pinned(self.spawn_area));
    }
}

/// The chunks made ready at startup around the spawn chunk `centre`: the [`cylinder`] of
/// `radius` chunks and half-height `radius` (`dx² + dz² <= radius²`, `|dy| <= radius`), in
/// the world, in `ChunkPos` order. A negative radius is empty; one above
/// [`MAX_SPAWN_PREGEN_RADIUS`] counts as that ceiling.
pub fn spawn_area(centre: ChunkPos, radius: i32) -> Vec<ChunkPos> {
    if radius < 0 {
        return Vec::new();
    }
    let radius = radius.min(MAX_SPAWN_PREGEN_RADIUS);
    let mut area = cylinder(centre, radius, radius);
    area.sort_unstable();
    area
}

#[cfg(test)]
mod tests;
