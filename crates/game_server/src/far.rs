//! The far view (ADR 0046): the server builds surface tiles of the world
//! around each player who asks and streams them to it, after the full chunks, on the far
//! channel (`game_net::FarChannel`).
//!
//! - `rings.rs` (pure): which tiles a far view of a radius holds ([`desired_tiles`]: a
//!   quadtree cut of the disc, fine near, coarse far, each chunk column once).
//! - `stream.rs` (pure state): [`TileStream`] on each connected link, the twin of the chunk
//!   stream: the radius the client asked for (`SetFarView`, clamped, capped, rate limited),
//!   the tiles it holds, the in-flight window freed by `TileAck`, unloads only once their
//!   replacements are sent.
//! - `surface.rs`: [`ServerSurface`], of each realm: tile revisions bumped by edits after a delay,
//!   the builds in flight, and this run's edited block columns with their stored rows
//!   (`column_surface`, written in the tick's batch).
//! - `works.rs`: [`FarWorks`], for all the realms: the threads and the bounded cache of built tiles.
//! - `build.rs`: a tile build on the generation pool ([`TileGenerator`]: exact at level 1,
//!   estimated above, then the edited columns applied); `edits.rs`: the new top of a block
//!   column an edit changed, from the loaded chunks; `cache.rs`: the cache.
//! - `systems.rs`: the Bevy side (one plugin, [`plugin`], below).
//!
//! The client never names a tile (INV-18): the server picks them around its own position of
//! the player. Tiles share the link's byte budget (what the full chunks left each tick) and
//! have their own window; a client that never asks gets none. Builds run off the tick (INV-09)
//! and only for tiles a stream waits for or an edit changed (INV-30): an idle world without
//! far views builds nothing.

mod build;
mod cache;
mod edits;
mod rings;
mod stream;
mod surface;
mod systems;
mod works;

use crate::realm::{MainState as _, keeps_open};
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_protocol::FAR_VIEW_MAX;

pub use build::TileGenerator;
pub use rings::{desired_tiles, tile_columns};
pub use stream::TileStream;
pub use surface::ServerSurface;
pub(crate) use systems::{spawn_tile_builds, stream_tiles, update_surface};
pub use works::FarWorks;

/// Default largest far view radius granted, in chunks, on a dedicated server (the owner's
/// default until a load test measures more, ADR 0046). Server setting `far_view_radius`; the
/// integrated server grants up to [`FAR_VIEW_MAX`] unless it is set.
pub const DEFAULT_FAR_VIEW_RADIUS: u8 = 64;
/// Range of `far_view_radius`: 0 turns the far view off.
pub const FAR_VIEW_RADIUS_RANGE: RangeInclusive<u8> = 0..=FAR_VIEW_MAX;
/// Default tiles sent and not acknowledged per client. Server setting `far_window`.
pub const DEFAULT_FAR_WINDOW: usize = 64;
/// Range of `far_window`: at most about 1.3 MB in flight per client (tiles of 0.65 to 1.3 KB,
/// prototype P0).
pub const FAR_WINDOW_RANGE: RangeInclusive<usize> = 1..=1_024;
/// Default built tiles kept in memory (about 5 MB at 1.3 KB a tile). Server setting
/// `far_tile_cache`.
pub const DEFAULT_FAR_TILE_CACHE: usize = 4_096;
/// Range of `far_tile_cache`.
pub const FAR_TILE_CACHE_RANGE: RangeInclusive<usize> = 64..=65_536;
/// Default tile builds started per server tick (240 a second at 30 Hz: a fresh far view of
/// radius 64 in about four seconds). Server setting `far_builds_per_tick`.
pub const DEFAULT_FAR_BUILDS_PER_TICK: usize = 8;
/// Range of `far_builds_per_tick`.
pub const FAR_BUILDS_PER_TICK_RANGE: RangeInclusive<usize> = 1..=256;
/// Default tile builds in flight. Server setting `far_max_build_tasks`.
pub const DEFAULT_FAR_MAX_BUILD_TASKS: usize = 32;
/// Range of `far_max_build_tasks`.
pub const FAR_MAX_BUILD_TASKS_RANGE: RangeInclusive<usize> = 1..=1_024;
/// Default threads of the far view's own pool. Tile builds never run on the chunk generation
/// pool: its executor is one FIFO, so tiles queued there made the chunks around the players
/// wait behind them (the `game` binary's tests showed it: joins past two minutes in debug).
/// One thread keeps the far view's cost a fixed share of the machine. Server setting
/// `far_build_threads`.
pub const DEFAULT_FAR_BUILD_THREADS: usize = 1;
/// Range of `far_build_threads`.
pub const FAR_BUILD_THREADS_RANGE: RangeInclusive<usize> = 1..=16;
/// Name of the far view pool's threads.
pub const FAR_THREAD_NAME: &str = "far tiles";
/// Default time between an edit changing a tile and the tile's new build, in milliseconds:
/// edits within it are sent as one build (ADR 0046: a coalescing delay of 1 to 5 s). Server
/// setting `far_edit_delay_ms`.
pub const DEFAULT_FAR_EDIT_DELAY_MS: u32 = 2_000;
/// Range of `far_edit_delay_ms`.
pub const FAR_EDIT_DELAY_MS_RANGE: RangeInclusive<u32> = 0..=60_000;

/// The far view's settings, from the server configuration (`ServerConfig::far_limits`, or
/// `integrated_far_limits` in single player). Each link's [`TileStream`] copies the window and
/// the cap when it connects.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct FarLimits {
    /// Largest radius a client's `SetFarView` is granted, in chunks (0: no far view).
    pub max_radius: u8,
    /// Tiles in flight per client.
    pub window: usize,
    /// Built tiles kept in memory.
    pub cache_tiles: usize,
    /// Tile builds started per server tick.
    pub builds_per_tick: usize,
    /// Tile builds in flight.
    pub max_build_tasks: usize,
    /// Threads of the far view's own pool (tile builds and stored row reads).
    pub build_threads: usize,
    /// Server ticks between an edit changing a tile and its new build (0: the next tick).
    pub edit_delay_ticks: u32,
}

impl Default for FarLimits {
    fn default() -> Self {
        Self {
            max_radius: DEFAULT_FAR_VIEW_RADIUS,
            window: DEFAULT_FAR_WINDOW,
            cache_tiles: DEFAULT_FAR_TILE_CACHE,
            builds_per_tick: DEFAULT_FAR_BUILDS_PER_TICK,
            max_build_tasks: DEFAULT_FAR_MAX_BUILD_TASKS,
            build_threads: DEFAULT_FAR_BUILD_THREADS,
            edit_delay_ticks: edit_delay_ticks(DEFAULT_FAR_EDIT_DELAY_MS),
        }
    }
}

impl FarLimits {
    /// [`Self::window`] within its range.
    #[must_use]
    pub fn window(&self) -> usize {
        self.window
            .clamp(*FAR_WINDOW_RANGE.start(), *FAR_WINDOW_RANGE.end())
    }

    /// [`Self::cache_tiles`] within its range.
    #[must_use]
    pub fn cache_tiles(&self) -> usize {
        self.cache_tiles
            .clamp(*FAR_TILE_CACHE_RANGE.start(), *FAR_TILE_CACHE_RANGE.end())
    }

    /// [`Self::builds_per_tick`] within its range.
    #[must_use]
    pub fn builds_per_tick(&self) -> usize {
        self.builds_per_tick.clamp(
            *FAR_BUILDS_PER_TICK_RANGE.start(),
            *FAR_BUILDS_PER_TICK_RANGE.end(),
        )
    }

    /// [`Self::max_build_tasks`] within its range.
    #[must_use]
    pub fn max_build_tasks(&self) -> usize {
        self.max_build_tasks.clamp(
            *FAR_MAX_BUILD_TASKS_RANGE.start(),
            *FAR_MAX_BUILD_TASKS_RANGE.end(),
        )
    }

    /// [`Self::build_threads`] within its range.
    #[must_use]
    pub fn build_threads(&self) -> usize {
        self.build_threads.clamp(
            *FAR_BUILD_THREADS_RANGE.start(),
            *FAR_BUILD_THREADS_RANGE.end(),
        )
    }
}

/// The server ticks of an edit delay of `ms` milliseconds, rounded up (0 stays 0).
#[must_use]
pub fn edit_delay_ticks(ms: u32) -> u32 {
    if ms == 0 {
        0
    } else {
        crate::ticks::ticks_of_ms(ms)
    }
}

/// The far view in every server (`ServerPlugin`): the settings, the surface, the link's
/// stream at `Connected`, and the systems, in `Update` after `spawn_generation` and
/// `read_intents_without_player` (every intent of the frame read), before
/// `unload_idle_chunks`, off while stopping.
pub(crate) fn plugin(app: &mut App) {
    // Its rows wait for those the database has of the same columns, read off the tick.
    keeps_open::<ServerSurface>(app.world_mut(), ServerSurface::has_unwritten);
    app.init_resource::<FarLimits>()
        .init_main::<ServerSurface>()
        .init_resource::<FarWorks>()
        .init_resource::<crate::world::WorkPlaces>()
        .add_observer(systems::give_tile_stream)
        .add_observer(systems::leave_land)
        .add_observer(FarWorks::forget_realm)
        .add_systems(
            Update,
            (update_surface, stream_tiles, spawn_tile_builds)
                .chain()
                .in_set(crate::schedule::ServerSet::Generate)
                .after(crate::world::spawn_generation)
                .run_if(crate::schedule::running),
        );
}
