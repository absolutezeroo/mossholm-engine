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
//!    [`EditRejection::NotCached`]), and for a placement, the block in
//!    the player's inventory ([`EditRejection::NotHeld`], `stock`), and that what a fluid taken or poured makes
//!    of the item in hand has room there ([`EditRejection::NoRoom`]);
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

use crate::mechanisms::signals::HeardSignal;
use crate::mechanisms::trace::{MechanismTrace, Notes};
use crate::mechanisms::{BlockUpdates, MechanismLimits};
use crate::protected::Areas;
use bevy::prelude::*;
use game_content::blocks::BodyDeed;
use game_protocol::{Edit, ParticlesStarted, PlayerId, SoundStarted, WorldToClient};
use game_sim::{Applied, Tick};
#[cfg(test)]
use game_voxel::registry::BlockType;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, ItemTypeId};

mod check;
mod decisions;
mod gone;
mod held;
mod holds;
mod judge;
mod limiter;
mod means;
mod mining;
mod outcome;
mod requests;
mod settle;
mod stock;
mod systems;
pub use stock::AsksNoInventory;
pub(crate) use stock::{
    AskingHand, AskingStack, BlockStock, Carried, HandStock, InUse, OwedUses, RoomStock, ToolStock,
    UseStock, WorkCost, Worked,
};
pub(crate) use systems::{apply_edit_requests, send_edit_results, settle_edits, wake_creatures};

pub(crate) use decisions::EditDecisionSink;
pub use decisions::{EditDecision, ObservedEdit, publish_edit_decisions};
pub(crate) use gone::{Breaker, Gives, Gone};
pub(crate) use held::{HeldEdit, HeldEdits, HeldRequest};
pub(crate) use holds::EditHolds;
pub(crate) use judge::{Ask, Doing, EditJudge, Judge, Moving};
pub(crate) use means::Unmet;

use crate::mechanisms::EditRecord;
use crate::world::{BlockData, BlockFluids, BlockWork, ChunkSaves, DataGone};
#[cfg(test)]
use crate::world::{ChunkMessages, changed_chunk_payload};
#[cfg(test)]
use game_sim::VoxelWorld;

pub(crate) use check::reaches;
pub use check::{EditContext, EditRejection, Editor};
#[cfg(test)]
pub(crate) use check::{check_and_apply, within_reach};
pub use limiter::{
    EDIT_BURST, EDIT_BURST_RANGE, EDIT_REFILL_TICKS, EDIT_REFILL_TICKS_RANGE, EditLimiter,
    EditLimits, INTERACT_BURST, INTERACT_REFILL_TICKS, MAX_EDIT_REQUESTS_PER_FRAME,
    MINING_TOLERANCE_RANGE, MINING_TOLERANCE_TICKS,
};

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
        .init_resource::<MechanismLimits>()
        .init_resource::<MechanismTrace>()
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
    /// What its player, or what is in hand, keeps it from ([`means`]).
    pub unmet: Option<Unmet>,
    /// The areas mods protect, when a server has any.
    pub areas: Option<&'a Areas>,
    /// Who may refuse an edit the rules would take, when a server has one.
    pub judge: Option<&'a mut (dyn Judge + 'static)>,
    /// The blocks that hold stacks, when the server has any.
    pub holds: Option<&'a mut EditHolds>,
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
    /// How many of `records` the data of the blocks has been told of.
    data_followed: usize,
    /// What blocks that went or changed type kept, for what they give.
    data_gone: Vec<DataGone>,
    /// The chunks the frame changed: their cached bytes are old from now on
    /// ([`FrameEdits::mark_stale`]); a change only bumps its chunk's revision.
    touched: BTreeSet<ChunkPos>,
    /// `(link, seq, None)` if accepted, `(link, seq, Some(cell))` if rejected.
    acks: Vec<(Entity, u32, Option<BlockPos>)>,
    /// The tools the granted breaks used, by player, for the item system to wear.
    tools_used: Vec<(Entity, ItemTypeId)>,
    /// The blocks placed that an item is owed for, by player, and whether the one in the hand
    /// with data paid: for the item system to take.
    placed: Vec<(Entity, BlockId, bool)>,
    /// What the blocks worked cost, for the item system to take.
    worked: Vec<Worked>,
    /// The blocks that went, for the item system to give what comes out of them.
    gone: Vec<Gone>,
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
    /// How many of the records what is kept of the blocks that count follows.
    sensed: usize,
    /// How many of the records what is kept of the structures players build follows.
    matched: usize,
    /// The same for the blocks that move stacks.
    moved: usize,
    /// The same for those that keep a fluid, and for what they hold.
    kept: usize,
    fluids_followed: usize,
    /// How many of the last records are fluids that blocks took or made, for the flow to tell.
    poured: usize,
    /// The effects of particles its rules started, in order.
    particles: Vec<ParticlesStarted>,
    /// And the sounds.
    sounds: Vec<SoundStarted>,
    /// What they did to players.
    struck: Vec<(PlayerId, BodyDeed)>,
    /// What players did with blocks, for the mods' scripts.
    deeds: Vec<Deed>,
    /// Those that broke or placed a block, for who hears them: the deeds are taken by the scripts.
    at_work: Vec<PlayerId>,
    /// The blocks a signal changed, for the mods' scripts they name.
    reached: Vec<Reached>,
    /// The cores whose structure came or went, as [`Reached`].
    built: Vec<Built>,
    /// The cells whose blocks changed, in the order made, for the mods' scripts.
    changed: Vec<CellChanged>,
    /// While set, what a change is marked with: one a script asked for as it heard of blocks,
    /// then of a network.
    quiet: bool,
    unnetworked: bool,
    /// What was decided where somebody watches.
    notes: Notes,
    /// The columns above which the sky opened or closed, by the chunk that is under it
    /// ([`FrameEdits::update_sky`]): of the frame, and of the chunks that came since the last one.
    turned: std::collections::BTreeMap<ChunkPos, game_voxel::chunk::ColumnMask>,
}

/// A cell whose blocks changed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct CellChanged {
    pub(crate) pos: BlockPos,
    pub(crate) was: Cell,
    pub(crate) now: Cell,
    /// Its chunk's, once it changed.
    pub(crate) revision: ChunkRevision,
    /// Kept from the blocks' own events: a script asked for it as it heard of one.
    pub(crate) quiet: bool,
    /// Its networks tell nobody of it: a script asked for it as it heard of one of them.
    pub(crate) unnetworked: bool,
}

/// What a player did with a block.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Did {
    Broke,
    Placed,
    Used,
}

/// An accepted edit of a player, as the mods' scripts hear it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Deed {
    pub did: Did,
    pub player: PlayerId,
    /// The cell the edit named.
    pub pos: BlockPos,
    /// What the cell held before.
    pub was: BlockId,
    /// The block broken, or what there is of the one placed or used.
    pub block: BlockId,
    /// Its chunk's, once this was done.
    pub revision: ChunkRevision,
}

/// A block a signal changed, as the script it names hears it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Reached {
    /// Its first cell.
    pub pos: BlockPos,
    pub was: BlockId,
    pub block: BlockId,
    /// Its chunk's, once it changed.
    pub revision: ChunkRevision,
    pub signal: HeardSignal,
}

/// A core whose structure came or went, as the script it names hears it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Built {
    pub pos: BlockPos,
    pub was: BlockId,
    pub block: BlockId,
    /// Its chunk's, once it changed.
    pub revision: ChunkRevision,
    /// How the structure stands, in quarter turns, and whether the other way round; `None`: no more.
    pub stands: Option<(u8, bool)>,
}

impl Deed {
    /// What `edit`, accepted as `applied`, did of `player`, `revision` being the chunk's after it.
    pub(crate) fn of(
        edit: Edit,
        player: PlayerId,
        applied: &Applied,
        revision: ChunkRevision,
    ) -> Self {
        let parts = |cell: Cell| [cell.first, cell.second];
        // The part of `one` that `other` does not have: all of a plain cell, the half that
        // went or came of a mixed one.
        let only = |one: Cell, other: Cell| {
            let of_one = parts(one).into_iter();
            of_one
                .filter(|block| *block != BlockId::AIR)
                .find(|block| !parts(other).contains(block))
                .unwrap_or(one.first)
        };
        let (did, block) = match edit {
            Edit::Break { .. } | Edit::BreakPart { .. } => {
                (Did::Broke, only(applied.old, applied.new))
            }
            Edit::Place { .. } => (Did::Placed, only(applied.new, applied.old)),
            Edit::Interact { .. } => (Did::Used, applied.new.first),
            Edit::Scoop { .. } => (Did::Broke, applied.old_fluid),
            Edit::Pour { .. } => (Did::Placed, applied.new_fluid),
        };
        let was = match edit {
            Edit::Scoop { .. } => applied.old_fluid,
            _ => applied.old.first,
        };
        Self {
            did,
            player,
            pos: applied.pos,
            was,
            block,
            revision,
        }
    }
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

    /// The players that broke or placed a block in the frame.
    pub(crate) fn at_work(&self) -> &[PlayerId] {
        &self.at_work
    }

    /// Keeps what a player did, for the mods' scripts and the creatures around.
    pub(crate) fn did(&mut self, deed: Deed) {
        match deed.did {
            Did::Broke | Did::Placed => self.at_work.push(deed.player),
            Did::Used => {}
        }
        self.deeds.push(deed);
    }

    /// The blocks with a script that a signal changed since the last taking.
    pub(crate) fn take_reached(&mut self) -> Vec<Reached> {
        std::mem::take(&mut self.reached)
    }

    /// The cells whose blocks changed since the last taking.
    pub(crate) fn take_changed(&mut self) -> Vec<CellChanged> {
        std::mem::take(&mut self.changed)
    }

    /// Whether the changes made from now on are kept from the blocks' own events, and from
    /// their networks'.
    pub(crate) fn quietly(&mut self, quiet: bool, unnetworked: bool) {
        self.quiet = quiet;
        self.unnetworked = unnetworked;
    }

    /// The cores whose structure came or went since the last taking.
    pub(crate) fn take_built(&mut self) -> Vec<Built> {
        std::mem::take(&mut self.built)
    }

    /// What players did since the last taking.
    pub(crate) fn take_deeds(&mut self) -> Vec<Deed> {
        std::mem::take(&mut self.deeds)
    }

    /// What its rules started, taken.
    pub(crate) fn take_particles(&mut self) -> Vec<ParticlesStarted> {
        std::mem::take(&mut self.particles)
    }

    pub(crate) fn take_struck(&mut self) -> Vec<(PlayerId, BodyDeed)> {
        std::mem::take(&mut self.struck)
    }

    pub(crate) fn take_sounds(&mut self) -> Vec<SoundStarted> {
        std::mem::take(&mut self.sounds)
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

    /// `player` placed one `block` out of its inventory, with the data of the stack in its hand
    /// when `held`.
    pub(crate) fn placed_block(&mut self, player: Entity, block: BlockId, held: bool) {
        self.placed.push((player, block, held));
    }

    /// A player worked a block with what it holds.
    pub(crate) fn worked_block(&mut self, worked: Worked) {
        self.worked.push(worked);
    }

    /// What the blocks worked since the last taking cost.
    pub(crate) fn take_worked(&mut self) -> Vec<Worked> {
        std::mem::take(&mut self.worked)
    }

    /// The block of `pos`, of the type `kind`, went with `data`.
    #[cfg(test)]
    pub(crate) fn lose_data(&mut self, pos: BlockPos, kind: BlockType, data: &[u8]) {
        self.data_gone.push(DataGone {
            pos,
            kind,
            data: data.into(),
        });
    }

    /// What blocks that went or changed type kept since the last taking.
    pub(crate) fn take_data_gone(&mut self) -> Vec<DataGone> {
        std::mem::take(&mut self.data_gone)
    }

    /// The blocks placed out of an inventory since the last taking.
    pub(crate) fn take_placed(&mut self) -> Vec<(Entity, BlockId, bool)> {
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

    /// Takes from `data` what the blocks changed since the last call kept, when their type
    /// changed: before data is written, and before the frame is journaled.
    pub(crate) fn follow_block_data(
        &mut self,
        data: &mut BlockData,
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        let new = self.records.get(self.data_followed..).unwrap_or_default();
        self.data_gone.extend(data.follow(new, registry, saves));
        self.data_followed = self.records.len();
    }

    /// Takes from `work` what the blocks the frame changed were at, when their type changed: once, before
    /// the frame is journaled.
    pub(crate) fn follow_block_work(
        &self,
        work: &mut BlockWork,
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        work.follow(&self.records, registry, saves);
    }

    /// Takes from `fluids` what the blocks changed since the last call held, when their type changed: before
    /// some is moved, and before the frame is journaled.
    pub(crate) fn follow_block_fluids(
        &mut self,
        fluids: &mut BlockFluids,
        registry: &BlockRegistry,
        saves: &mut ChunkSaves,
    ) {
        let new = self.records.get(self.fluids_followed..).unwrap_or_default();
        fluids.follow(new, registry, saves);
        self.fluids_followed = self.records.len();
    }

    /// Whether the frame changed the world, or may have, and never reached the journal: the
    /// system that settles it failed on the way, or did not run.
    pub(crate) fn is_unjournaled(&self) -> bool {
        !self.journaled && (self.settling || self.has_changes())
    }
}

mod frame;

use frame::{Aged, Answered, Fallen, Signalled};
pub(crate) use frame::{Counts, CreatureWorks, FlowContext, Held, NotSet, Work, WorksOn};

#[cfg(test)]
mod parts_tests;
#[cfg(test)]
pub(crate) mod test_game;
#[cfg(test)]
mod tests;
