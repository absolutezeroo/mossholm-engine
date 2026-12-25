//! Block edit requests (ADR 0014, INV-01/02): each `ClientIntent::EditRequest` is checked
//! against the server's own state, applied through the shared rules (`game_sim::try_edit`),
//! sent as `BlockChanged` to the clients holding the chunk, and answered with an `EditAck` on
//! the `World` channel. The intent reader (`intents::read_intents`) queues each link's requests
//! ([`HeldEdits`]), which wait there until the server has simulated the tick they name (ADR
//! 0070); the edit systems ([`systems`]) then apply them to one [`FrameEdits`], over an
//! [`EditContext`], and settle, journal and send the frame.
//!
//! Checks, in order (first failure wins, each a typed [`EditRejection`]):
//! 1. rate: a token bucket per connection ([`EDIT_BURST`], one token per [`EDIT_REFILL_TICKS`]),
//!    and a second one for presses ([`INTERACT_BURST`]), once the player may press;
//! 2. the connection has a player (the editor is the link's player, never a message field);
//! 3. the targeted block (a placement's **aimed cell**, ADR 0035) is inside the world and its
//!    chunk loaded on the server (an edit never loads or generates anything);
//! 4. reach: the closest point of the targeted block is within its body's reach
//!    (ADR 0055) + [`REACH_SLACK`] of the eyes of the **server's** player;
//! 5. a break of a block that takes time was started long enough before
//!    ([`EditRejection::NotMined`], ADR 0023; `mining`);
//! 6. the cells the edit changes, from the shared resolver (`game_sim::edit_cells`: the aimed
//!    cell, or its neighbour for a placement beside it, then the others of a block of several
//!    cells, ADR 0056), inside the world and loaded; a
//!    refusal names the first only from here on, the aimed cell before (review of B3-2b: the world
//!    beyond the reach is never described), and no other cell;
//! 7. each changed cell's chunk is already modified (by anyone), or there is room for all the new
//!    ones both under `max_modified_chunks` and under the
//!    `max_modified_chunks_per_client` of those in memory first modified by this
//!    **player** (`ChunkResidency::modified_by`: keyed on the `PlayerId`, so a
//!    reconnection frees nothing, INV-20; a modified chunk stays in memory until its edits are
//!    on disk, then unloads and frees its place: `world/unload.rs`);
//! 8. room in the chunk for what the edit makes it owe: a change later
//!    ([`EditRejection::ScheduleFull`]), a block that changes with time
//!    ([`EditRejection::TimedFull`]);
//! 9. saves on and the chunks' cached messages present ([`EditRejection::NotSaving`],
//!    [`EditRejection::NotCached`]), and for a placement in a world without cheats, the block in
//!    the player's inventory ([`EditRejection::NotHeld`], `stock`);
//! 10. `try_edit` with every player's box and the per-connection cooldown, between the ticks the
//!     edits were made at ([`EditLimiter::made_at`]).
//!
//! Line of sight is not checked. A placement beside a block needs that block `SOLID`, but one
//! into a `REPLACEABLE` cell needs nothing of it (ADR 0035), so within reach a modified client
//! can fill such a cell behind a wall. A placement's aim (yaw, pitch, hit
//! point; protocol v14) chooses the state placed (`game_sim::placement_state`) and its hit
//! must lie on the clicked face of the aimed block's selection (`EditError::TargetChanged`):
//! any aim a player could take passes.
// ponytail: no line-of-sight check (building through a 1-block wall within reach, or into a
// replaceable cell behind one, is possible); add a DDA from the server eye to the aimed cell
// if it is abused.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_protocol::WorldToClient;
use game_sim::{Tick, VoxelWorld};
use game_voxel::{BlockId, BlockPos, ChunkPos, ItemTypeId};

mod check;
mod decisions;
mod held;
mod limiter;
mod mining;
mod outcome;
mod requests;
mod settle;
mod stock;
mod systems;
pub(crate) use stock::{BlockStock, PaidBuilding};
pub(crate) use systems::{apply_edit_requests, send_edit_results, settle_edits};

pub(crate) use decisions::EditDecisionSink;
pub use decisions::{EditDecision, ObservedEdit, publish_edit_decisions};
pub(crate) use held::{HeldEdit, HeldEdits, HeldRequest, is_ahead};

use crate::world::{ChunkMessages, EditRecord, changed_chunk_payload, layer_payload};

pub(crate) use check::edit_rights;
pub use check::{EditContext, EditRejection, Editor};
#[cfg(test)]
pub(crate) use check::{check_and_apply, within_reach};
pub use limiter::{
    EDIT_BURST, EDIT_BURST_RANGE, EDIT_REFILL_TICKS, EDIT_REFILL_TICKS_RANGE, EditLimiter,
    EditLimits, INTERACT_BURST, INTERACT_REFILL_TICKS, MAX_EDIT_REQUESTS_PER_FRAME,
    MINING_TOLERANCE_RANGE, MINING_TOLERANCE_TICKS,
};

/// Re-encodes the cached message of chunk `pos` from `world`, its revision unchanged
/// (`world::CurrentBytes`, when a client or a checkpoint needs a changed chunk's bytes), so they
/// get the edited chunk. `false` if the chunk has no cached message or could not be encoded.
pub(crate) fn refresh_cached_payload(
    messages: &mut ChunkMessages,
    world: &VoxelWorld,
    pos: ChunkPos,
) -> bool {
    let Some(chunk) = world.chunk(pos) else {
        return false;
    };
    let Some(WorldToClient::ChunkData {
        payload,
        parts,
        fluids,
        ..
    }) = messages.0.get_mut(&pos)
    else {
        return false;
    };
    match (
        changed_chunk_payload(chunk),
        layer_payload(world.second_layer(pos)),
        layer_payload(world.fluid_layer(pos)),
    ) {
        (Ok(fresh), Ok(fresh_parts), Ok(fresh_fluids)) => {
            *payload = fresh;
            *parts = fresh_parts;
            *fluids = fresh_fluids;
            true
        }
        _ => false,
    }
}

/// Test helper: an edit's frame on chunk `pos` in one call, its cached `ChunkData`'s revision
/// bumped and its payload re-encoded from `world` (the server does it in two steps,
/// [`ChunkMessages::bump_revision`] then `world::CurrentBytes`). The new revision, or `None`
/// if the chunk has no cached message.
#[cfg(test)]
pub(crate) fn bump_cached_chunk(
    messages: &mut ChunkMessages,
    world: &VoxelWorld,
    pos: ChunkPos,
) -> Option<game_voxel::ChunkRevision> {
    let chunk = world.chunk(pos)?;
    let WorldToClient::ChunkData {
        revision, payload, ..
    } = messages.0.get_mut(&pos)?
    else {
        return None;
    };
    // An encoded chunk is at most `MAX_CHUNK_PAYLOAD_LEN` bytes by construction.
    *payload = changed_chunk_payload(chunk).ok()?;
    revision.0 = revision.0.wrapping_add(1);
    Some(*revision)
}

/// The edit limits resource, and the edit systems ([`systems`]) that apply the requests
/// `intents::read_intents` queues.
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<EditLimits>()
        .init_resource::<BlockUpdates>()
        .add_plugins(systems::plugin);
}

/// The connection an edit request came from.
pub(crate) struct Requester<'a> {
    pub link: Entity,
    /// The link is the `game` binary's host ([`crate::HostLink`]): for [`EditDecision::host`].
    pub host: bool,
    /// Its player, `None` if it has none.
    pub editor: Option<Editor>,
    /// The tick its client says it made the edit at ([`EditLimiter::made_at`]).
    pub asked_at: Tick,
    /// Whether its player may pay for what a placement puts down ([`stock`]).
    pub stocked: bool,
    pub limiter: &'a mut EditLimiter,
}

/// The outcome of one frame of edit requests: the accepted edits (journaled, then broadcast
/// as `BlockChanged`), then the acks. A resource the edit systems pass along within a frame
/// ([`systems`]): the last of them leaves it empty.
#[derive(Default, Resource)]
pub(crate) struct FrameEdits {
    /// The accepted edits, in order: the journal rows for `ChunkSaves` and the
    /// `BlockChanged` messages, built when sent ([`block_changed`](outcome::block_changed)).
    records: Vec<EditRecord>,
    /// The chunks the frame changed: their cached bytes are old from now on
    /// ([`FrameEdits::mark_stale`]); a change only bumps its chunk's revision.
    touched: BTreeSet<ChunkPos>,
    /// `(link, seq, None)` if accepted, `(link, seq, Some(cell))` if rejected.
    acks: Vec<(Entity, u32, Option<BlockPos>)>,
    /// The tools the granted breaks used, by player, for the item system to wear.
    tools_used: Vec<(Entity, ItemTypeId)>,
    /// The blocks placed that an item is owed for, by player, for the item system to take.
    placed: Vec<(Entity, BlockId)>,
    /// An edit was applied but could not be journaled (its chunk has no cached message): the
    /// saves must stop, the database would no longer match the world.
    unjournaled: bool,
    /// Settling began ([`FrameEdits::begin_settling`]), and it ended: the frame was handed to the
    /// journal ([`FrameEdits::journal`]). A panic between the two skips the rest of the system, not
    /// of the frame ([`FrameEdits::is_unjournaled`]).
    settling: bool,
    journaled: bool,
    /// The world cannot be saved now (`ChunkSaves::accepts_edits`): every edit is refused
    /// (an edit that is not journaled would be lost, or worse, half saved).
    not_saving: bool,
    /// Every request's decision, in order, when a binary asked for them
    /// ([`FrameEdits::open`]); `None`: nothing recorded.
    decisions: Option<Vec<EditDecision>>,
    /// The frame's collapses (ADR 0045), in order: each a run of `records`, sent as one
    /// `StructureCollapsed` then `BlocksChanged` per chunk ([`FrameEdits::changes_for`]).
    collapses: Vec<Collapsed>,
    /// The frame's flow (ADR 0047), after every collapse: its run of `records`, and its
    /// messages, each with its chunk.
    flow_records: std::ops::Range<usize>,
    flowed: Vec<(ChunkPos, WorldToClient)>,
    /// Cells where the flow made a block or a source, or took one away: the fluid some cells
    /// off may now find another way down.
    reshaped: Vec<BlockPos>,
    /// What came down as the frame settled (ADR 0045), after the flow.
    fallen: Fallen,
    /// What the blocks that answer it are told of the records (ADR 0058).
    answered: Answered,
    /// How strong signals became where they go (ADR 0075), the last of the records.
    signalled: Signalled,
    /// What the blocks that change with time have to do with the records (ADR 0053).
    aged: Aged,
    /// The columns above which the sky opened or closed, by the chunk that is under it
    /// ([`FrameEdits::update_sky`]): of the frame, and of the chunks that came since the last one.
    turned: std::collections::BTreeMap<ChunkPos, game_voxel::ColumnMask>,
}

/// What settling one frame may do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct SettleBudget {
    /// Queued cells judged (`block_updates_per_tick`).
    pub updates: usize,
    /// Cells owed by chunks that loaded, judged after them (`support_catch_up_per_tick`).
    pub catch_up: usize,
    /// What each fall may do.
    pub falls: FallLimits,
    /// Ticks before a push a player is in the way of is tried again (`push_retry_ticks`).
    pub push_retry_ticks: u32,
}

/// One collapse of the frame (ADR 0045): its run of records (the cells it removed), and its
/// messages ([`collapse_messages`](outcome::collapse_messages)), built once for every client.
#[derive(Clone, Debug)]
struct Collapsed {
    records: std::ops::Range<usize>,
    messages: Vec<WorldToClient>,
}

impl FrameEdits {
    /// A frame whose edits are all refused when `not_saving`.
    #[cfg(test)]
    pub(crate) fn new(not_saving: bool) -> Self {
        Self {
            not_saving,
            ..Self::default()
        }
    }

    /// Before each tick's requests: refuses them all when `not_saving`, and records every
    /// decision when `traced` ([`FrameEdits::take_decisions`]). What an earlier tick of the
    /// frame changed stays.
    pub(crate) fn open(&mut self, not_saving: bool, traced: bool) {
        self.not_saving = not_saving;
        if traced {
            self.decisions.get_or_insert_default();
        }
    }

    /// A granted break of `player` was the work of a tool of type `kind`.
    pub(crate) fn used_tool(&mut self, player: Entity, kind: ItemTypeId) {
        self.tools_used.push((player, kind));
    }

    /// The tools used since the last taking.
    pub(crate) fn take_tools_used(&mut self) -> Vec<(Entity, ItemTypeId)> {
        std::mem::take(&mut self.tools_used)
    }

    /// `player` placed one `block` out of its inventory.
    pub(crate) fn placed_block(&mut self, player: Entity, block: BlockId) {
        self.placed.push((player, block));
    }

    /// The blocks placed out of an inventory since the last taking.
    pub(crate) fn take_placed(&mut self) -> Vec<(Entity, BlockId)> {
        std::mem::take(&mut self.placed)
    }

    /// The frame's decisions, in order (empty unless traced, [`FrameEdits::open`]).
    pub(crate) fn take_decisions(&mut self) -> Vec<EditDecision> {
        self.decisions
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// The frame's changes, in order (tests).
    #[cfg(test)]
    pub(crate) fn records(&self) -> impl Iterator<Item = &EditRecord> {
        self.records.iter()
    }

    /// Whether an edit was accepted this frame (a `BlockChanged` to send).
    pub(crate) fn has_changes(&self) -> bool {
        !self.records.is_empty()
    }

    /// Its consequences are being worked out: until [`Self::journal`], the world may hold changes
    /// the journal does not.
    pub(crate) fn begin_settling(&mut self) {
        self.settling = true;
        self.journaled = false;
    }

    /// Whether the frame changed the world, or may have, and never reached the journal: the
    /// system that settles it failed on the way, or did not run.
    pub(crate) fn is_unjournaled(&self) -> bool {
        !self.journaled && (self.settling || self.has_changes())
    }
}

mod around;
mod collapse;
mod falls;
mod flow;
mod marks;
mod pushes;
mod responses;
mod rules;
mod scheduled;
mod signals;
mod spreads;
mod timed;
mod updates;

pub use collapse::CollapseRules;
use falls::Fallen;
pub use falls::{
    DEFAULT_FALL_MAX_COLUMN_CELLS, DEFAULT_FALL_MAX_DISTANCE, DEFAULT_FALL_RETRY_TICKS, FallLimits,
    FallRules, FallUpdates, MAX_FALL_COLUMN_CELLS, MAX_FALL_DISTANCE, MAX_FALL_RETRY_TICKS,
};
pub(crate) use flow::FlowContext;
pub use flow::{
    DEFAULT_FLUID_BORDERS_PER_TICK, DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK,
    DEFAULT_FLUID_UPDATES_PER_TICK, DEFAULT_MAX_WAITING_FLUID_BORDERS, FlowBudget, FlowRules,
    FlowUpdates, Layers, MAX_FLUID_BORDERS_PER_TICK, MAX_FLUID_UPDATES_PER_TICK,
    MAX_WAITING_FLUID_BORDERS,
};

pub use pushes::{DEFAULT_PUSH_RETRY_TICKS, MAX_PUSH_RETRY_TICKS, PushRules, PushUpdates};
use responses::Answered;
pub use responses::{
    DEFAULT_MAX_RESPONSE_CHAIN, DEFAULT_RESPONSES_PER_CHUNK_PER_TICK, DEFAULT_RESPONSES_PER_TICK,
    MAX_RESPONSE_CHAIN, MAX_RESPONSES_PER_TICK, ResponseLimits, ResponseRules, ResponseUpdates,
};
pub use rules::ContentRules;
pub use scheduled::{
    DEFAULT_MAX_SCHEDULED_PER_CHUNK, DEFAULT_REVERT_RETRY_TICKS,
    DEFAULT_SCHEDULED_CHANGES_PER_CHUNK_PER_TICK, DEFAULT_SCHEDULED_CHANGES_PER_TICK,
    MAX_REVERT_RETRY_TICKS, MAX_SCHEDULED_CHANGES_PER_TICK, MAX_SCHEDULED_PER_CHUNK, RevertRules,
    ScheduleLimits, ScheduledChanges,
};

use signals::Signalled;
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
pub const MAX_COLLAPSE_CELLS: usize = game_content::MAX_COLLAPSE_CELLS as usize;

use timed::Aged;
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
#[cfg(test)]
pub(crate) use updates::{MAX_QUEUED_BLOCK_UPDATES, Support, support_of, unsupported};

#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod test_game;
#[cfg(test)]
mod tests;
