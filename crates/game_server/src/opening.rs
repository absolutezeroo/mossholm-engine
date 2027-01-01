//! A world opened, before the app runs: its database, with all that the domains below keep in it
//! ([`open_world_database`], which gives a [`LoadedWorld`]), then what a person has to agree to first: content
//! that is missing (`missing_content.rs`), a land another generator made (`new_land.rs`), chunks that cannot be
//! read around the spawn point (`spawn_repair.rs`). `check.rs` says all of that without opening it, and the rest
//! makes worlds for the measures. The world once open is `world`, below. Start-up only: blocking calls (INV-09).

mod check;
mod database;
pub(crate) mod missing_content;
mod new_land;
mod prefill;
mod renamed;
#[cfg(any(test, feature = "load_test"))]
mod scatter;
mod scene;
mod spawn_repair;

pub use check::{
    ItemOverflow, MixedCell, Overflow, PendingRemoval, StackCheck, WorldCheck, WorldCheckError,
    check_stacks, check_world,
};
pub use database::{
    ContentChange, DatabaseReport, LoadedWorld, OpenedStore, WorldCloser, WorldDatabaseError,
    WorldRules, open_world_database,
};
pub(crate) use database::{log_database, plugin};
pub use missing_content::{
    BACKUPS_DIR, ContentStatus, MissingContentError, RemovalPlan, RemovalReport, apply_removal,
    check_missing_content, content_status, open_world_store,
};
pub use new_land::{NewLand, NewLandError, accept_new_land, new_land};
pub use prefill::prefill_world;
#[cfg(any(test, feature = "load_test"))]
pub use scatter::scatter_players;
pub use scene::{Laid, LaidStack, Scene, Station, lay_scene};
pub use spawn_repair::{DamagedSpawn, SpawnRepairError, damaged_spawn};
pub(crate) use spawn_repair::{repair_spawn, spawn_is_readable};
