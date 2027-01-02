//! What blocks do on their own, as the content says it: fall, push, flow, answer, change with time,
//! spread, carry a signal. Here are each mechanism's rules, resolved on the world's ids, and its state:
//! what is owed, where and when. Making the changes is the work of a frame of edits (`edit::frame`).
//!
//! This domain stands under the two that use it, and names neither: `world` asks what a chunk that
//! arrives owes ([`ContentRules`]) and tells when it leaves, `edit` asks what is due and writes it.
//!
//! # A mechanism more
//!
//! 1. Its component, parsed and checked by `game_content`, in `ServerRules`.
//! 2. Its module here: its rules (what a type does, and `scan`, what a chunk owes as it comes), its
//!    state, a [`Mechanism`], and its bounds, a [`Bounded`].
//! 3. A field of [`ContentRules`], [`BlockUpdates`], [`MechanismLimits`] and, if a chunk that comes
//!    owes it something, [`ChunkOwes`]. From there the compiler names every place left: all of them take
//!    these structs apart without `..`.
//! 4. Its step in a frame (`edit/frame/`), called at its place in `edit::systems::settle_edits`: the
//!    order there is a rule of the game, so it is written by hand.
//! 5. Its settings, in the `server_settings!` table.

use std::sync::Arc;

use game_voxel::ChunkPos;

pub(crate) mod around;
pub(crate) mod collapse;
pub(crate) mod falls;
pub(crate) mod flow;
mod leads;
mod limits;
pub(crate) mod marks;
pub(crate) mod matches;
pub(crate) mod movers;
pub(crate) mod networks;
pub(crate) mod pushes;
mod record;
pub(crate) mod reservoirs;
pub(crate) mod responses;
mod rules;
pub(crate) mod scheduled;
pub(crate) mod senses;
pub(crate) mod signals;
pub(crate) mod spreads;
pub(crate) mod timed;
mod touch;
pub(crate) mod trace;
pub(crate) mod updates;

/// The state of a mechanism: what blocks are owed, in memory only. All of it is found again by the
/// `scan` of its rules when a chunk comes back, or kept by the world's database.
pub(crate) trait Mechanism {
    /// What the content says, resolved on the world's ids.
    type Rules;

    /// From now on it follows `rules`.
    fn follow(&mut self, rules: &Arc<Self::Rules>);

    /// `chunk` left the world: nothing is owed there any more, nor waits there.
    fn unloaded(&mut self, chunk: ChunkPos);
}

/// The bounds of a mechanism, as the settings give them.
pub(crate) trait Bounded: Copy + Default {
    /// Each value within its code bounds, whoever wrote it.
    fn clamped(self) -> Self;
}

pub use collapse::CollapseRules;
pub use falls::{
    DEFAULT_FALL_MAX_COLUMN_CELLS, DEFAULT_FALL_MAX_DISTANCE, DEFAULT_FALL_RETRY_TICKS, FallLimits,
    FallRules, FallUpdates, MAX_FALL_COLUMN_CELLS, MAX_FALL_DISTANCE, MAX_FALL_RETRY_TICKS,
};
pub use flow::{
    DEFAULT_FLUID_BORDERS_PER_TICK, DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK,
    DEFAULT_FLUID_UPDATES_PER_TICK, DEFAULT_MAX_WAITING_FLUID_BORDERS, FlowBudget, FlowRules,
    FlowUpdates, Layers, MAX_FLUID_BORDERS_PER_TICK, MAX_FLUID_UPDATES_PER_TICK,
    MAX_WAITING_FLUID_BORDERS,
};

pub(crate) use leads::Lead;
pub use leads::LeadRules;
pub use limits::MechanismLimits;
pub(crate) use limits::{SettleBudget, TickBudget};
pub use matches::{
    DEFAULT_STRUCTURE_CELLS_PER_TICK, MAX_STRUCTURE_CELLS_PER_TICK, MatchLimits, MatchRules,
    MatchUpdates,
};
pub use movers::{MoverRules, MoverUpdates};
pub use pushes::{DEFAULT_PUSH_RETRY_TICKS, MAX_PUSH_RETRY_TICKS, PushRules, PushUpdates};
pub use record::EditRecord;
pub use reservoirs::{
    DEFAULT_FLUID_MOVES_PER_TICK, MAX_FLUID_MOVES_PER_TICK, ReservoirLimits, ReservoirRules,
    ReservoirUpdates,
};
pub(crate) use responses::BodiesStruck;
pub use responses::{
    DEFAULT_MAX_RESPONSE_CHAIN, DEFAULT_RESPONSES_PER_CHUNK_PER_TICK, DEFAULT_RESPONSES_PER_TICK,
    MAX_RESPONSE_CHAIN, MAX_RESPONSES_PER_TICK, ResponseLimits, ResponseRules, ResponseUpdates,
};
pub use rules::ContentRules;
pub(crate) use rules::{
    BlockContainers, BlockScreens, BlockScripts, BlockWorks, BlocksKeeping, PackWorks,
};
pub use scheduled::{
    DEFAULT_MAX_SCHEDULED_PER_CHUNK, DEFAULT_REVERT_RETRY_TICKS,
    DEFAULT_SCHEDULED_CHANGES_PER_CHUNK_PER_TICK, DEFAULT_SCHEDULED_CHANGES_PER_TICK,
    MAX_REVERT_RETRY_TICKS, MAX_SCHEDULED_CHANGES_PER_TICK, MAX_SCHEDULED_PER_CHUNK, RevertRules,
    ScheduleLimits, ScheduledChanges,
};
pub use senses::{SenseRules, SenseUpdates};
pub use touch::{HarmKind, TouchRules};

pub use signals::{
    DEFAULT_SIGNAL_CELLS_PER_TICK, DEFAULT_SIGNAL_NETWORK_MAX_CELLS, MAX_SIGNAL_CELLS_PER_TICK,
    MAX_SIGNAL_NETWORK_MAX_CELLS, SignalLimits, SignalRules, SignalUpdates,
};
pub use spreads::{
    DEFAULT_MAX_SPREADS_PER_CHUNK, DEFAULT_SPREAD_CHANGES_PER_CHUNK_PER_TICK,
    DEFAULT_SPREAD_CHANGES_PER_TICK, DEFAULT_SPREAD_CHECKS_PER_TICK, MAX_SPREAD_CHANGES_PER_TICK,
    MAX_SPREAD_CHECKS_PER_TICK, MAX_SPREADS_PER_CHUNK, SpreadLimits, SpreadRules, SpreadUpdates,
};

/// The code ceiling of `collapse_max_cells` (ADR 0045): the content's own bound.
pub const MAX_COLLAPSE_CELLS: usize = game_content::blocks::MAX_COLLAPSE_CELLS as usize;

pub(crate) use timed::TimedRows;
pub use timed::{
    DEFAULT_TIMED_CHANGES_PER_CHUNK_PER_TICK, DEFAULT_TIMED_CHANGES_PER_TICK,
    DEFAULT_TIMED_CHECKS_PER_TICK, DEFAULT_TIMED_MAX_UNLOADED_TICKS,
    DEFAULT_TIMED_RECORDS_PER_CHUNK, MAX_TIMED_CHANGES_PER_TICK, MAX_TIMED_CHECKS_PER_TICK,
    MAX_TIMED_MAX_UNLOADED_TICKS, MAX_TIMED_RECORDS_PER_CHUNK, TimedArrival, TimedLimits,
    TimedRules, TimedUpdates, TimedWorld,
};
pub(crate) use updates::ArrivesIn;
pub use updates::{
    BlockCounters, BlockUpdates, ChunkOwes, DEFAULT_BLOCK_UPDATES_PER_TICK,
    DEFAULT_SUPPORT_CATCH_UP_PER_TICK, MAX_BLOCK_UPDATES_PER_TICK, MAX_SUPPORT_CATCH_UP_PER_TICK,
    MIN_BLOCK_UPDATES_PER_TICK,
};
pub(crate) use updates::{Judges, Support, dependents, support_of};
#[cfg(test)]
pub(crate) use updates::{MAX_QUEUED_BLOCK_UPDATES, unsupported};

pub(crate) use around::OpenSky;
