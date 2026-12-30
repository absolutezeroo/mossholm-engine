//! The world's database (`<world folder>/world.sqlite`) as the tick has it: what its requests and its loads are
//! asked through, and how it is opened. `opening` opens it, above.

use bevy::prelude::*;
use game_persistence::{ChunkLoads, DbClient, DbSettings, PlayerLoads};

/// The world's database file, next to `world.ron`.
pub const DATABASE_FILE: &str = "world.sqlite";

/// The tick's side of the world database: requests queued with `try_send`, replies drained
/// once per tick (by `opening::database`). Never a blocking call in a system.
#[derive(Resource, Debug)]
pub struct WorldDatabase(pub DbClient);

/// The world database's chunk loads, cloned into each acquire task (`world/acquire.rs`):
/// a load is awaited on the generation pool, never in a system. Absent (tests), chunks are
/// only generated.
#[derive(Resource, Clone, Debug)]
pub struct WorldLoads(pub ChunkLoads);

/// The world database's player loads, started by the joins without waiting and
/// polled once per tick. Absent (tests), players are never loaded: each identity
/// is a new player for the run.
#[derive(Resource, Clone, Debug)]
pub struct WorldPlayerLoads(pub PlayerLoads);

/// How a world's database is opened (`ServerConfig::world_store_settings`).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WorldStoreSettings {
    pub database: DbSettings,
    /// The ticks a chunk that was away catches up at most, for its blocks that change with time and the weather.
    pub timed_max_unloaded_ticks: u32,
    /// The blocks of a chunk that change with time, at most.
    pub timed_records_per_chunk: usize,
    /// What one transaction of a removal of missing content rewrites, in bytes.
    pub removal_batch_bytes: usize,
}
