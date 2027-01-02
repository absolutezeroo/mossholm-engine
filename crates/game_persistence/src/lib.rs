//! Persistence of a world: one SQLite file per world (`<world folder>/world.sqlite`, ADR 0006
//! and its amendments), served by a writer thread the tick talks to only through bounded
//! queues (ADR 0024, INV-09). No Bevy: the server wraps [`DbClient`] in a resource.
//!
//! - [`WorldDb::open`]: starts the writer thread, opens the file (PRAGMAs, integrity check,
//!   migrations from `migrations/`, never edited once committed).
//! - [`DbClient`]: [`Request`]s queued with `try_send`, [`Reply`]s drained with `try_recv`;
//!   blocking calls for start-up only.
//! - [`WriterThread`]: flushed and joined after the app has returned.
//!
//! Today the database holds the world's block name table (ADR 0009), `world_meta` (the
//! content hash, the first cheat used, the world's clock; read without opening the world by
//! [`peek_meta`]), the chunk tables ([`ChunkKey`], [`ChunkBlob`]: written by each tick's
//! [`TickBatch`], read by [`ChunkLoads`]; with the chunks' stored sky columns, the
//! chunk columns' stored surface, ADR 0046, and what time makes of their cells, ADR 0053) and the
//! player tables (written by the
//! same [`TickBatch`]; read by [`PlayerLoads`] on the same readers) and
//! the item tables (ADR 0024: what a tick did to items, [`ItemOp`], in the same
//! [`TickBatch`]; a player's stacks come with its load), the creatures of each chunk (ADR 0096), and what mods' scripts keep (ADR 0050:
//! [`ModWrite`] in the same batch, all of it read at start-up).

#![warn(clippy::too_many_arguments)]

mod batch;
mod chunk;
mod creature;
mod database;
mod error;
pub mod failpoints;
mod item;
#[cfg(all(feature = "failpoints", any(test, feature = "test-support")))]
pub mod kill_harness;
mod meta;
mod mod_data;
mod peek;
mod permission;
mod player;
mod probe;
mod realm;
mod request;
mod settings;
#[cfg(test)]
pub(crate) mod test_support;
mod writer;

pub use batch::TickBatch;
pub use chunk::{
    CellWrite, Checkpoint, ChunkBlob, ChunkCodec, ChunkKey, ColumnKey, FluidRecord, FluidWrite,
    JournalEdit, MAX_CELL_DATA_LEN, MAX_FLUID_NAME_LEN, MAX_WORK_NAME_LEN, SURFACE_COLUMNS,
    SavedChunk, SkyRow, SkyWrite, StoredCellData, StoredFluids, StoredTimed, StoredWork,
    SurfaceEntry, SurfaceWrite, TimedRecord, TimedRelease, TimedWrite, WorkRecord, WorkWrite,
};
pub use creature::{
    CreatureIndex, CreatureKey, CreatureRecord, CreatureWrite, LandGiven, LandLack,
    MAX_CHUNK_CREATURES, MAX_CREATURE_DATA_LEN, MAX_CREATURE_NAME_LEN, MAX_CREATURE_SAVED_GAUGES,
    MAX_CREATURE_SAVED_STATUSES, MAX_CREATURE_TRAITS, MAX_CREATURE_TRUSTS, MAX_GONE, MAX_LACK,
    MAX_TRAIT, MAX_TRAIT_NAME_LEN, MAX_TRUST, StoredCreatures, StoredTrait, StoredTrust,
};
pub use database::OpenInfo;
pub use database::clock::{MAX_TICK_META_BYTES, MAX_WORLD_CLOCK};
pub use error::{DbError, HOW_TO_RESTORE, OpenError, SendError};
pub use item::{
    EndingStep, ItemOp, ItemOwner, ItemSlot, LyingPlace, LyingWrite, MAX_CONTAINER_STACKS,
    MAX_INNER_STACKS, MAX_ITEM_NAME_LEN, MAX_LYING_STACKS, MAX_PLAYER_STACKS, MAX_STACK_DATA_LEN,
    MAX_WAITING_STACKS, OwedChunk, OwedGive, OwedWhat, Stack, StoredLying, StoredStack,
    WaitingStack,
};
pub use meta::{MetaChange, MetaKey, RealmMetaChange};
pub use mod_data::{
    MAX_MOD_KEY_LEN, MAX_MOD_PACK_LEN, MAX_MOD_VALUE_LEN, ModEntry, ModSpace, ModWrite,
};
pub use peek::peek_meta;
pub use permission::{
    MAX_CAPABILITY_LEN, MAX_GRANTS, MAX_ROLE_LEN, PermissionActor, PermissionChange,
    StoredCapability, StoredGrants, valid_capability, valid_role,
};
pub use player::{
    CooldownSave, GaugeSave, IdentityKey, IdentityProvider, MAX_ASIDE_SETS, MAX_COOLDOWN_NAME_LEN,
    MAX_COOLDOWN_TICKS, MAX_GAUGE_NAME_LEN, MAX_GAUGE_VALUE, MAX_MODE_NAME_LEN,
    MAX_SAVED_COOLDOWNS, MAX_SAVED_GAUGES, MAX_SAVED_STATUSES, MAX_STATUS_LEFT,
    MAX_STATUS_NAME_LEN, MAX_SUBJECT_LEN, MAX_WAY_PLACES, ModeSave, NewPlayer, PlayerJoin,
    PlayerSave, PlayerSession, PlayerSnapshot, StatusSave, StoredAside, StoredCooldown,
    StoredGauge, StoredMode, StoredStatus, WayPlace, WaySave,
};
pub use probe::{
    AlikeStacks, BACKUP_DATABASE, Backup, BackupCounts, BackupError, LargestStack, TMP_SUFFIX,
    WorldProbe, latest_schema_version, remove_stale_backups, retry_refused, set_meta_before_open,
};
pub use realm::{
    Brought, LeftRealms, MAX_REALM_MEMBERS, NamedRealm, NewRealm, RealmEnds, RealmId, StoredLand,
    StoredRealm,
};
pub use request::{
    Carried, CarriedBy, ChunkKeyPage, KeptName, MAX_CHUNK_KEYS_PAGE, Outcome, Rename, Renaming,
    Reply, Request, RequestId, Rewrite,
};
pub use settings::{
    DEFAULT_BUSY_TIMEOUT_MS, DEFAULT_CHECKPOINT_INTERVAL_SECS, DEFAULT_COMMIT_RETRY_MS,
    DEFAULT_JOURNAL_SIZE_LIMIT_MIB, DEFAULT_QUEUE_CAPACITY, DEFAULT_READ_CONNECTIONS, DbSettings,
    Durability,
};
pub use writer::{
    ChunkLoads, ContainerLoadAnswer, CreatureLoadAnswer, DbClient, LoadAnswer, LyingLoadAnswer,
    MAX_JOURNAL_ROWS, MAX_SURFACE_RECT_SIDE, PendingContainerLoad, PendingCreatureLoad,
    PendingLyingLoad, PendingPlayerLoad, PlayerLoadAnswer, PlayerLoads, PlayerLookup,
    RealmLoadAnswer, RealmRows, SkyAnswer, StoredChunk, StoredPlayer, SurfaceAnswer, TryLoadError,
    WorldDb, WriterThread,
};
#[cfg(any(test, feature = "test-support"))]
pub use writer::{ManualPlayerLoad, ManualPlayerLoads, manual_player_loads};
