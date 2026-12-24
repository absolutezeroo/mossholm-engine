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
//! 4. reach: the closest point of the targeted block is within [`EDIT_REACH`] +
//!    [`REACH_SLACK`] of the eye of the **server's** player position;
//! 5. the cells the edit changes, from the shared resolver (`game_sim::edit_cells`: the aimed
//!    cell, or its neighbour for a placement beside it, then the others of a block of several
//!    cells, ADR 0056), inside the world and loaded; a
//!    refusal names the first only from here on, the aimed cell before (review of B3-2b: the world
//!    beyond the reach is never described), and no other cell;
//! 6. each changed cell's chunk is already modified (by anyone), or there is room for all the new
//!    ones both under `max_modified_chunks` and under the
//!    `max_modified_chunks_per_client` of those in memory first modified by this
//!    **player** (`ChunkResidency::modified_by`, step S4c-5c: keyed on the `PlayerId`, so a
//!    reconnection frees nothing, INV-20; a modified chunk stays in memory until its edits are
//!    on disk, then unloads and frees its place: `world/unload.rs`);
//! 7. room in the chunk for what the edit makes it owe: a change later
//!    ([`EditRejection::ScheduleFull`]), a block that changes with time
//!    ([`EditRejection::TimedFull`]);
//! 8. saves on and the chunks' cached messages present ([`EditRejection::NotSaving`],
//!    [`EditRejection::NotCached`]);
//! 9. `try_edit` with every player's box and the per-connection cooldown, between the ticks the
//!    edits were made at ([`EditLimiter::made_at`]).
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
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_protocol::{
    BoundedList, ChangedCell, Edit, EditResult, MAX_CHANGED_CELLS, PlayerId, WorldToClient,
};
use game_sim::{
    Applied, EDIT_COOLDOWN_TICKS, EDIT_REACH, EYE_HEIGHT, EditCooldown, EditError, Tick,
    VoxelWorld, obstructs_player, stands_at, try_edit_by,
};
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, Face, Loss, SUB_BLOCK_UNITS,
    SubBlockPos,
};

mod decisions;
mod held;
mod systems;

pub(crate) use decisions::EditDecisionSink;
pub use decisions::{EditDecision, ObservedEdit, publish_edit_decisions};
pub(crate) use held::{HeldEdit, HeldEdits};

use crate::streaming::ChunkStream;
use crate::world::{
    ChunkMessages, ChunkResidency, ChunkSaves, EditRecord, ModifiedCaps, StaleChunks,
    changed_chunk_payload, layer_payload,
};

/// Default edit requests one connection may send in a burst. An honest client sends at most
/// one per [`EDIT_COOLDOWN_TICKS`] (its own cooldown), so a full bucket only absorbs network
/// jitter. Server setting `edit_burst`.
pub const EDIT_BURST: u32 = 10;

/// Default ticks per token added back to the bucket: the edit cooldown, so a client that
/// respects it never runs dry. Server setting `edit_refill_ticks`.
pub const EDIT_REFILL_TICKS: u32 = EDIT_COOLDOWN_TICKS;

/// Ranges of `edit_burst` and `edit_refill_ticks`: proposed bounds, to measure with bots
/// (ADR 0020 open points).
pub const EDIT_BURST_RANGE: RangeInclusive<u32> = 1..=1_000;
pub const EDIT_REFILL_TICKS_RANGE: RangeInclusive<u32> = 1..=3_000;

/// Default presses (`Edit::Interact`) one connection may send in a burst, each also an edit
/// (ADR 0041): a press costs every client in view a remesh and a relight. Server setting
/// `interact_burst`.
pub const INTERACT_BURST: u32 = 10;

/// Default ticks per press given back: the edit cooldown, so a client that respects it never
/// sees a press undone. Server setting `interact_refill_ticks`: larger, presses are rarer than
/// other edits.
pub const INTERACT_REFILL_TICKS: u32 = EDIT_COOLDOWN_TICKS;

/// Edit requests read per connection and per server frame; the rest are dropped unanswered
/// and counted (bounded work whatever a client floods; a frame applies at most what a link may
/// have waiting, `MAX_HELD_EDITS`). The
/// client resolves a dropped request with the ack of a later one. Default and code ceiling
/// of the server setting `max_edit_requests_per_frame` (it may lower it, never raise it).
pub const MAX_EDIT_REQUESTS_PER_FRAME: usize = 8;

/// The edit rate limits, from the server configuration (defaults: the constants above).
/// A resource; each connection's [`EditLimiter`] copies it when the client connects.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct EditLimits {
    /// Bucket size, at least 1.
    pub burst: u32,
    /// Ticks per token added back, at least 1.
    pub refill_ticks: u32,
    /// The bucket of presses, spent on top of the edit's, at least 1.
    pub interact_burst: u32,
    /// Ticks per press added back, at least 1.
    pub interact_refill_ticks: u32,
    /// Requests read per connection and frame, capped by [`MAX_EDIT_REQUESTS_PER_FRAME`].
    pub max_requests_per_frame: usize,
}

impl Default for EditLimits {
    fn default() -> Self {
        Self {
            burst: EDIT_BURST,
            refill_ticks: EDIT_REFILL_TICKS,
            interact_burst: INTERACT_BURST,
            interact_refill_ticks: INTERACT_REFILL_TICKS,
            max_requests_per_frame: MAX_EDIT_REQUESTS_PER_FRAME,
        }
    }
}

/// Reach tolerance on top of [`EDIT_REACH`], in 1/4096 block: one block, for latency and
/// for the client measuring from its predicted position (Minecraft's 1-block precedent).
pub const REACH_SLACK: i32 = SUB_BLOCK_UNITS;

/// Why the server refused an edit. The world and the limiter's cooldown are unchanged.
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
pub enum EditRejection {
    #[error("edit rate limit exceeded")]
    RateLimited,
    #[error("the connection has no player")]
    NoPlayer,
    /// The player's rights lack the capability the edit needs (ADR 0041: `mossholm.build` to
    /// place and break, `mossholm.interact` to interact).
    #[error("the player may not do this")]
    Forbidden,
    #[error("block {0:?} is outside the world")]
    OutOfWorld(BlockPos),
    #[error("chunk of block {0:?} is not loaded on the server")]
    NotLoaded(BlockPos),
    #[error("block {0:?} is out of reach")]
    OutOfReach(BlockPos),
    #[error("chunk {0:?} would be modified past the server's cap of modified chunks")]
    ModifiedChunksFull(ChunkPos),
    #[error("chunk {0:?} would be modified past the player's quota of modified chunks")]
    ModifiedChunkQuota(ChunkPos),
    #[error(transparent)]
    Rule(#[from] EditError),
    #[error("the world is not being saved (its database is behind or failed)")]
    NotSaving,
    /// The server holds the chunk but no cached message for it: an invariant broken (the two
    /// are loaded together). Refused **before** anything is applied, so an accepted edit is
    /// always one whose change can be broadcast and journaled (audit F02-A).
    #[error("chunk {0:?} has no cached message on the server")]
    NotCached(ChunkPos),
    /// The edit would leave a state owed a later change in a chunk that holds the most it may
    /// (ADR 0052): a block is never pressed without its revert.
    #[error("chunk {0:?} holds the most scheduled changes it may")]
    ScheduleFull(ChunkPos),
    /// The edit would put a block that changes as time passes in a chunk that keeps something of the
    /// most of them it may (ADR 0053): none is set that would stay as it is.
    #[error("chunk {0:?} holds the most blocks that change with time it may")]
    TimedFull(ChunkPos),
}

/// How long after its tick an edit still counts for that tick in the cooldown (half a second):
/// a packet lost and sent again. Later than that, it counts for the last tick this allows. It is
/// also what a client that lies about its ticks gains: after a pause, the edits this many ticks
/// hold accepted together (three), never a faster rate.
const MAX_EDIT_LATENESS_TICKS: u32 = game_sim::TICK_HZ / 2;

/// Server, on each connected client's link entity: its edit rate limit, cooldown and
/// counters. Inserted when the client connects.
#[derive(Component, Clone, Debug)]
#[require(HeldEdits)]
pub struct EditLimiter {
    edits: Bucket,
    presses: Bucket,
    cooldown: EditCooldown,
    /// The last request's `seq`.
    last_seq: Option<u32>,
    /// Edits applied.
    pub accepted: u32,
    /// Edits refused (and answered with `EditResult::Rejected`).
    pub rejected: u32,
    /// Requests over [`MAX_EDIT_REQUESTS_PER_FRAME`], sent again, or past those a link may have
    /// waiting ([`HeldEdits`]), dropped unanswered.
    pub dropped: u32,
}

impl EditLimiter {
    /// A full bucket of `limits.burst` at `now`.
    pub fn new(now: Tick, limits: &EditLimits) -> Self {
        Self {
            edits: Bucket::full(now, limits.burst, limits.refill_ticks),
            presses: Bucket::full(now, limits.interact_burst, limits.interact_refill_ticks),
            cooldown: EditCooldown::default(),
            last_seq: None,
            accepted: 0,
            rejected: 0,
            dropped: 0,
        }
    }

    /// Whether request `seq` comes after the last one, which it then is: a request sent again is
    /// no request. Without this a press could be replayed each time its revert brings back the
    /// state it expects (ADR 0041). The `seq` wraps, so after is within half its range.
    pub(crate) fn is_new(&mut self, seq: u32) -> bool {
        let new = self
            .last_seq
            .is_none_or(|last| (1..=u32::MAX / 2).contains(&seq.wrapping_sub(last)));
        if new {
            self.last_seq = Some(seq);
        }
        new
    }

    /// Takes an edit's token if any.
    fn take_token(&mut self, now: Tick) -> bool {
        self.edits.take(now)
    }

    /// The tick an edit applied at `now` counts for in the cooldown, its client saying it made
    /// it at `asked_at`. The client measured the cooldown between the ticks of its clicks: two
    /// clicks it rightly spaced may be applied closer (the first came late), and measured
    /// between their arrivals the second would be refused. The client's word buys nothing: the
    /// token bucket, in server ticks, bounds the rate; here the tick is never after `now`,
    /// before [`MAX_EDIT_LATENESS_TICKS`] ago, nor before the last accepted edit's.
    fn made_at(&self, asked_at: Tick, now: Tick) -> Tick {
        let before = |tick: Tick| now.0.wrapping_sub(tick.0);
        // Half the range and more is a tick to come, not one long gone.
        let late = match before(asked_at) {
            late if late > u32::MAX / 2 => 0,
            late => late.min(MAX_EDIT_LATENESS_TICKS),
        };
        let since_last = self.cooldown.last_edit().map_or(late, before);
        Tick(now.0.wrapping_sub(late.min(since_last)))
    }
}

/// A token bucket refilled in ticks.
#[derive(Clone, Copy, Debug)]
struct Bucket {
    tokens: u32,
    burst: u32,
    /// At least 1 (a division).
    refill_ticks: u32,
    refilled_at: Tick,
}

impl Bucket {
    /// `burst` tokens at `now`.
    const fn full(now: Tick, burst: u32, refill_ticks: u32) -> Self {
        Self {
            tokens: burst,
            burst,
            refill_ticks: if refill_ticks == 0 { 1 } else { refill_ticks },
            refilled_at: now,
        }
    }

    /// Refills for the ticks elapsed since the last refill, then takes a token if any.
    /// `wrapping_sub`: correct across the tick wrap-around.
    fn take(&mut self, now: Tick) -> bool {
        let refills = now.0.wrapping_sub(self.refilled_at.0) / self.refill_ticks;
        if refills > 0 {
            self.tokens = self.tokens.saturating_add(refills).min(self.burst);
            self.refilled_at = Tick(
                self.refilled_at
                    .0
                    .wrapping_add(refills.wrapping_mul(self.refill_ticks)),
            );
        }
        let Some(left) = self.tokens.checked_sub(1) else {
            return false;
        };
        self.tokens = left;
        true
    }
}

/// Whether the closest point of `block` is within `reach` (1/4096 block) of `eye`. Integer
/// math: exact for in-world values; saturating, so any input gives an answer, never an
/// overflow (a saturated distance is out of reach).
pub fn within_reach(eye: [i64; 3], block: BlockPos, reach: i32) -> bool {
    let unit = i64::from(SUB_BLOCK_UNITS);
    let axis = |eye: i64, block: i32| {
        let min = i64::from(block) * unit;
        let d = eye.saturating_sub(eye.clamp(min, min + unit));
        d.saturating_mul(d)
    };
    let distance_squared = axis(eye[0], block.x)
        .saturating_add(axis(eye[1], block.y))
        .saturating_add(axis(eye[2], block.z));
    distance_squared <= i64::from(reach) * i64::from(reach)
}

/// The eye of a player whose feet are at `feet`.
fn eye(feet: SubBlockPos) -> [i64; 3] {
    [
        i64::from(feet.x),
        i64::from(feet.y) + i64::from(EYE_HEIGHT),
        i64::from(feet.z),
    ]
}

/// The player who edits: its feet (the server's position) and its id (whose quota counts).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Editor {
    pub feet: SubBlockPos,
    pub player: PlayerId,
    /// Whether its rights hold `mossholm.build` (placing, breaking) and `mossholm.interact`
    /// (ADR 0041), checked before the reach; `false` when its rights are unknown (fail closed).
    pub may_build: bool,
    pub may_interact: bool,
}

/// What an edit is checked against and applied to: the server's world and the state the rules
/// read, for one frame of requests.
pub struct EditContext<'a> {
    pub world: &'a mut VoxelWorld,
    pub registry: &'a BlockRegistry,
    /// Every player's box: `try_edit` never places a block inside one.
    pub players: &'a [Aabb],
    /// The modified chunks (rule 6); an accepted edit marks its chunk.
    pub residency: &'a mut ChunkResidency,
    /// The caps of the modified chunks (rule 6).
    pub caps: ModifiedCaps,
    pub now: Tick,
    /// The scheduled changes and the most a chunk may hold (ADR 0052); `None`: no block is owed
    /// any.
    pub scheduled: Option<(&'a ScheduledChanges, usize)>,
    /// The blocks that change as time passes (ADR 0053); `None`: there are none.
    pub timed: Option<&'a TimedUpdates>,
}

/// Checks `edit` from `editor` (`None` if the connection has no player), made at `ctx.now`, and
/// applies it to `ctx.world`. Pure: the whole rule set of the handler, testable without a
/// network.
pub fn check_and_apply(
    ctx: &mut EditContext<'_>,
    edit: Edit,
    editor: Option<Editor>,
    limiter: &mut EditLimiter,
) -> Result<Applied, EditRejection> {
    check(ctx, edit, editor, limiter)?;
    let actor = editor.map(|editor| editor_box(&editor));
    Ok(try_edit_by(
        ctx.world,
        ctx.registry,
        edit,
        ctx.players,
        actor.as_ref(),
        &mut limiter.cooldown,
        ctx.now,
    )?)
}

/// What `rights` allow an editor (ADR 0041): `(may_build, may_interact)`, from `mossholm.build`
/// and `mossholm.interact`; unknown rights, or no `ServerRights`, allow nothing (fail closed).
pub(crate) fn edit_rights(
    server: Option<&crate::commands::ServerRights>,
    rights: Option<&crate::commands::Rights>,
) -> (bool, bool) {
    let holds = |name: &str| {
        server
            .and_then(|server| server.capabilities.id(name))
            .zip(rights)
            .is_some_and(|(id, rights)| rights.capabilities.contains(id))
    };
    (holds(crate::roles::BUILD), holds(crate::roles::INTERACT))
}

/// The editor's collision box at its server-side feet: what an interact opens away from
/// (ADR 0041).
fn editor_box(editor: &Editor) -> Aabb {
    Aabb::from_feet(
        editor.feet,
        game_sim::PLAYER_HALF_WIDTH,
        game_sim::PLAYER_HEIGHT,
    )
}

/// The checks of `edit` up to the modified-chunk caps (module doc, 1 to 6), nothing applied;
/// the cell it changes when they pass (of a block of several cells, the one it names), and the
/// chunks of all of them. That cell (a placement's destination, ADR 0035) depends
/// on the world: it is decided only **after** the reach, so a refusal before it names nothing
/// but the message's own aimed cell (review of B3-2b: naming the destination of an
/// out-of-reach or rate-limited placement told any client whether a loaded block far away was
/// full and the cell beyond it free, an x-ray of other players' surroundings). The resolver
/// also runs only once a token was taken.
fn check(
    ctx: &EditContext<'_>,
    edit: Edit,
    editor: Option<Editor>,
    limiter: &mut EditLimiter,
) -> Result<(BlockPos, BTreeSet<ChunkPos>), EditRejection> {
    if !limiter.take_token(ctx.now) {
        return Err(EditRejection::RateLimited);
    }
    let editor = editor.ok_or(EditRejection::NoPlayer)?;
    let allowed = match edit {
        Edit::Interact { .. } => editor.may_interact,
        Edit::Place { .. } | Edit::Break { .. } | Edit::BreakPart { .. } => editor.may_build,
    };
    if !allowed {
        return Err(EditRejection::Forbidden);
    }
    if matches!(edit, Edit::Interact { .. }) && !limiter.presses.take(ctx.now) {
        return Err(EditRejection::RateLimited);
    }
    let targeted = edit.targeted();
    // `game_sim::try_edit` checks this again: here first, on purpose, so that the reach is
    // never measured against a cell that is not there (an out-of-world or unloaded target is
    // its own rejection, never "out of reach").
    if !targeted.is_in_world() {
        return Err(EditRejection::OutOfWorld(targeted));
    }
    if ctx.world.block(targeted).is_none() {
        return Err(EditRejection::NotLoaded(targeted));
    }
    if !within_reach(eye(editor.feet), targeted, EDIT_REACH + REACH_SLACK) {
        return Err(EditRejection::OutOfReach(targeted));
    }
    // The cells the edit changes (ADR 0035: a placement's destination, the aimed cell or its
    // neighbour, decided by the shared resolver, which also checks it is in the world and
    // loaded; ADR 0056: with it, the other cells of its block): the caps are on their chunks,
    // for all of them or none.
    let cells =
        game_sim::edit_cells(ctx.world, ctx.registry, edit, ctx.players).map_err(|error| {
            match error {
                // The same rejections as for the target: where the edit lands is not there.
                EditError::OutOfWorld(pos) => EditRejection::OutOfWorld(pos),
                EditError::NotLoaded(pos) => EditRejection::NotLoaded(pos),
                other => EditRejection::Rule(other),
            }
        })?;
    let chunks: BTreeSet<ChunkPos> = cells.iter().map(|cell| cell.chunk()).collect();
    let mut new = chunks
        .iter()
        .copied()
        .filter(|&chunk| !ctx.residency.is_modified(chunk));
    if let Some(chunk) = new.next() {
        let added = new.count().saturating_add(1);
        if ctx.residency.modified_len().saturating_add(added) > ctx.caps.global {
            return Err(EditRejection::ModifiedChunksFull(chunk));
        }
        let held = ctx.residency.modified_by(editor.player);
        if held.saturating_add(added) > ctx.caps.per_client {
            return Err(EditRejection::ModifiedChunkQuota(chunk));
        }
    }
    if let Some((scheduled, max)) = ctx.scheduled
        && let Some(chunk) = scheduled.refuses(ctx.world, ctx.registry, edit, &cells, max)
    {
        return Err(EditRejection::ScheduleFull(chunk));
    }
    if let Some(timed) = ctx.timed
        && let Some(chunk) = timed.refuses(ctx.registry, edit, &cells)
    {
        return Err(EditRejection::TimedFull(chunk));
    }
    // An edit always changes the cell it names.
    let cell = cells.first().copied().unwrap_or(targeted);
    Ok((cell, chunks))
}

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
    pub limiter: &'a mut EditLimiter,
}

/// The outcome of one frame of edit requests: the accepted edits (journaled, then broadcast
/// as `BlockChanged`), then the acks. A resource the edit systems pass along within a frame
/// ([`systems`]): the last of them leaves it empty.
#[derive(Default, Resource)]
pub(crate) struct FrameEdits {
    /// The accepted edits, in order: the journal rows for `ChunkSaves` (step S4b-4) and the
    /// `BlockChanged` messages, built when sent ([`block_changed`]).
    records: Vec<EditRecord>,
    /// The chunks the frame changed: their cached bytes are old from now on
    /// ([`FrameEdits::mark_stale`]); a change only bumps its chunk's revision.
    touched: BTreeSet<ChunkPos>,
    /// `(link, seq, None)` if accepted, `(link, seq, Some(cell))` if rejected.
    acks: Vec<(Entity, u32, Option<BlockPos>)>,
    /// An edit was applied but could not be journaled (its chunk has no cached message): the
    /// saves must stop, the database would no longer match the world.
    unjournaled: bool,
    /// The world cannot be saved now (`ChunkSaves::accepts_edits`): every edit is refused
    /// (an edit that is not journaled would be lost, or worse, half saved).
    not_saving: bool,
    /// Every request's decision, in order, when a binary asked for them
    /// ([`FrameEdits::open`], audit D12 O02-c); `None`: nothing recorded.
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
    /// What came down as the frame settled (ADR 0045, step K12), after the flow.
    fallen: Fallen,
    /// What the blocks that answer it are told of the records (ADR 0058).
    answered: Answered,
    /// What the blocks that change with time have to do with the records (ADR 0053, step K16).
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
/// messages ([`collapse_messages`]), built once for every client.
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

    /// The frame's decisions, in order (empty unless traced, [`FrameEdits::open`]).
    pub(crate) fn take_decisions(&mut self) -> Vec<EditDecision> {
        self.decisions
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default()
    }

    /// Checks and applies request `seq` of `from`, updating the cached chunk in `messages`;
    /// the change made, when accepted (a break may bring a structure down:
    /// [`FrameEdits::collapse_from`]). Each cell it changes is a change of the frame; one ack
    /// answers for all of them.
    pub(crate) fn request(
        &mut self,
        ctx: &mut EditContext<'_>,
        messages: &mut ChunkMessages,
        from: Requester<'_>,
        seq: u32,
        edit: Edit,
    ) -> Option<Applied> {
        let Requester {
            link,
            host,
            editor,
            asked_at,
            limiter,
        } = from;
        // What the server reads when it decides (audit D12 O02-c), only when asked for.
        let mut observed = None;
        // A refusal names a cell, with the server's block there: the aimed one (from the
        // message alone) until the checks decided the cell the edit changes, that one after
        // (`check`: never before the reach, or the answer would describe the world far away).
        let (result, cell) = match check(ctx, edit, editor, limiter) {
            Err(rejection) => (Err(rejection), edit.targeted()),
            Ok((cell, chunks)) => {
                if self.decisions.is_some() {
                    observed = ctx.world.cell(cell).map(|held| ObservedEdit {
                        pos: cell,
                        cell: held,
                        revision: messages.revision(cell.chunk()),
                    });
                }
                let uncached = chunks.into_iter().find(|&chunk| {
                    ctx.world.chunk(chunk).is_some() && messages.revision(chunk).is_none()
                });
                let result = if self.not_saving {
                    Err(EditRejection::NotSaving)
                } else if let Some(chunk) = uncached {
                    // Checked before anything is applied: an edit is accepted only when its
                    // change can be broadcast (audit F02-A). Never expected (world and cache
                    // load together).
                    error!(?chunk, "a loaded chunk has no cached message: edit refused");
                    Err(EditRejection::NotCached(chunk))
                } else {
                    let actor = editor.map(|editor| editor_box(&editor));
                    let made_at = limiter.made_at(asked_at, ctx.now);
                    try_edit_by(
                        ctx.world,
                        ctx.registry,
                        edit,
                        ctx.players,
                        actor.as_ref(),
                        &mut limiter.cooldown,
                        made_at,
                    )
                    .map_err(EditRejection::from)
                };
                (result, cell)
            }
        };
        if let Some(decisions) = self.decisions.as_mut() {
            decisions.push(EditDecision {
                link,
                host,
                seq,
                edit,
                refusal: result.as_ref().err().copied(),
                observed,
                rank: decisions.len(),
            });
        }
        let mut made = None;
        let rejected = match result {
            Ok(applied) => {
                limiter.accepted = limiter.accepted.saturating_add(1);
                for change in applied.cells() {
                    // First: the edit is in `world`, the chunk must not unload before it is saved.
                    ctx.residency
                        .mark_modified_by(change.pos.chunk(), editor.map(|editor| editor.player));
                    if change.old == change.new {
                        self.answered.fluid_alone(self.records.len());
                    }
                    self.record(messages, change.pos, change.new, change.new_fluid);
                }
                if matches!(edit, Edit::Interact { .. }) {
                    self.answered.pressed(applied.pos);
                }
                made = Some(applied);
                None
            }
            Err(rejection) => {
                limiter.rejected = limiter.rejected.saturating_add(1);
                // Each `warn` at most once (per server, per connection): a `warn` per request
                // would be a DoS vector.
                match rejection {
                    EditRejection::ModifiedChunksFull(_) if ctx.residency.alert_full() => warn!(
                        modified = ctx.residency.modified_len(),
                        max_modified_chunks = ctx.caps.global,
                        "operator alert: the server holds the most modified chunks it may \
                         (an idle one unloads once its edits are on disk); edits that would \
                         modify a new chunk are refused for every player"
                    ),
                    EditRejection::ModifiedChunkQuota(_)
                        if let Some(editor) = editor
                            && ctx.residency.warn_quota_once(editor.player) =>
                    {
                        warn!(
                            ?link,
                            player_id = editor.player.get(),
                            quota = ctx.caps.per_client,
                            "a player used up its quota of modified chunks in memory: its \
                             edits of unmodified chunks are refused until some unload"
                        );
                    }
                    _ => {}
                }
                debug!(?link, seq, ?edit, %rejection, "edit rejected");
                Some(cell)
            }
        };
        self.acks.push((link, seq, rejected));
        made
    }

    /// After the accepted break `applied` by `editor` (ADR 0045): when it broke a member of a
    /// structure ([`CollapseRules`]), every part no longer held falls in this frame, as one
    /// event: all or nothing against the modified chunks' bounds (each chunk it changes either
    /// modified already, or room for all of them, under the server's cap and the editor's
    /// quota), every cell a change of the frame (revision, journal row, sky), sent as one
    /// `StructureCollapsed` then `BlocksChanged` per chunk. Past the cap, or refused, only the
    /// broken cell broke. Bounded by the cap: the flood and the stamps read at most a few
    /// cells per cell of it, all in loaded chunks.
    pub(crate) fn collapse_from(
        &mut self,
        ctx: &mut EditContext<'_>,
        messages: &mut ChunkMessages,
        rules: &mut CollapseRules,
        applied: &Applied,
        editor: Option<Editor>,
        max_cells: usize,
    ) {
        // What a break writes: nothing, or what the block leaves in its place (ADR 0033), which
        // holds the structure or not as any block there does.
        let left = ctx.registry.left_by(applied.old.first, Loss::Broken);
        let broke = [BlockId::AIR, left].map(Cell::single);
        if rules.is_empty() || !broke.contains(&applied.new) || applied.old.second != BlockId::AIR {
            return;
        }
        let world = &*ctx.world;
        let plan = rules.plan(
            ctx.registry,
            applied.pos,
            applied.old.first,
            max_cells,
            |pos| world.cell(pos),
        );
        let cells: Vec<BlockPos> = match plan {
            Plan::Nothing => return,
            Plan::OverCap => {
                rules.over_cap = rules.over_cap.saturating_add(1);
                debug!(cut = ?applied.pos, "a structure past its cap: only the cut broke");
                return;
            }
            Plan::Falls { members, owned } => members.into_iter().chain(owned).collect(),
        };
        let chunks: BTreeSet<ChunkPos> = cells.iter().map(|pos| pos.chunk()).collect();
        let new = chunks
            .iter()
            .filter(|&&chunk| !ctx.residency.is_modified(chunk))
            .count();
        let within_quota = editor.is_none_or(|editor| {
            ctx.residency.modified_by(editor.player).saturating_add(new) <= ctx.caps.per_client
        });
        let admitted = within_quota
            && ctx.residency.modified_len().saturating_add(new) <= ctx.caps.global
            // Checked before anything changes, as for an edit (audit F02-A).
            && chunks.iter().all(|&chunk| messages.revision(chunk).is_some());
        if !admitted {
            rules.not_admitted = rules.not_admitted.saturating_add(1);
            debug!(
                cut = ?applied.pos,
                cells = cells.len(),
                chunks = chunks.len(),
                "a collapse past the modified chunks' bounds: only the cut broke"
            );
            return;
        }
        let start = self.records.len();
        for &pos in &cells {
            if ctx.world.set_block(pos, BlockId::AIR).is_none() {
                continue;
            }
            ctx.residency
                .mark_modified_by(pos.chunk(), editor.map(|editor| editor.player));
            // An emptied cell keeps its fluid (ADR 0047).
            let fluid = ctx.world.fluid(pos).unwrap_or(BlockId::AIR);
            self.record(messages, pos, Cell::single(BlockId::AIR), fluid);
        }
        rules.made = rules.made.saturating_add(1);
        rules.cells = rules.cells.saturating_add(cells.len() as u64);
        self.collapsed(
            start,
            WorldToClient::StructureCollapsed {
                cut: applied.pos,
                toward: toward(applied.pos, editor),
                seed: collapse_seed(applied.pos, ctx.now),
            },
        );
    }

    /// The records from `start` on are one collapse, told by `event`.
    fn collapsed(&mut self, start: usize, event: WorldToClient) {
        let records = self.records.get(start..).unwrap_or_default();
        self.collapses.push(Collapsed {
            messages: collapse_messages(event, records),
            records: start..self.records.len(),
        });
    }

    /// The change of `pos` to `cell` holding `fluid` (air for none), applied to the world: its chunk's revision bumped (its
    /// cached payload is old from then on, [`FrameEdits::mark_stale`]) and its record
    /// kept for the journal and the `BlockChanged`. The caller checked the chunk is cached.
    fn record(&mut self, messages: &mut ChunkMessages, pos: BlockPos, cell: Cell, fluid: BlockId) {
        let chunk = pos.chunk();
        match messages.bump_revision(chunk) {
            Some(revision) => {
                self.touched.insert(chunk);
                self.records.push(EditRecord {
                    pos,
                    revision,
                    block: cell.first,
                    second: cell.second,
                    fluid,
                });
            }
            None => {
                error!(
                    ?pos,
                    "changed chunk has no cached message: change not broadcast"
                );
                self.unjournaled = true;
            }
        }
    }

    /// The frame's consequences (step B1-10b, audit D03 "end of the tick", owner's choice of
    /// 2026-12-17): the cells standing on each **direct** change of the frame (the players'
    /// edits; `updates::dependents`, step B3-5a) are judged now, after every edit of the frame,
    /// whatever the budget, so whether a block breaks never depends on the server's load (and a
    /// support removed and put back within one frame holds it); this is bounded by the edits,
    /// themselves rate limited. A break queues the cells standing on it: the longer cascades go
    /// through `updates`, at most `budget.updates` checks a tick, each judged when checked. A
    /// break is a change of the frame (chunk marked modified, revision bumped, journal row,
    /// `BlockChanged`). Nothing while the world cannot be saved: every cell waits in the queue.
    ///
    /// A block that falls (step K12, ADR 0045) is judged from the queue only, each block brought
    /// down counting as one check: those whose turn has come first, with half of the
    /// checks, then the queue. So is a block that pushes (step K22, ADR 0057), each cell it changes
    /// counting as one: those whose turn has come take half of what the falls left, and the queue
    /// has one check at least. `bodies`: the players' boxes, which no block comes in.
    pub(crate) fn settle(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        budget: SettleBudget,
        bodies: &[Aabb],
    ) {
        let changed: Vec<BlockPos> = self.records.iter().map(|record| record.pos).collect();
        updates.wake_pushes(ctx.world, &changed, Judges::Queue);
        if self.not_saving {
            for &pos in &changed {
                updates.changed(ctx.world, ctx.registry, pos);
            }
            return;
        }
        // The cells whose needed face touches a direct change (step B3-5a), judged on the
        // frame's final world.
        let direct: BTreeSet<BlockPos> = self
            .records
            .iter()
            .flat_map(|record| updates::dependents(ctx.world, ctx.registry, record.pos))
            .collect();
        updates.push_falling(ctx.world, ctx.registry, &changed);
        let start = self.records.len();
        let settling = Settling {
            falls: std::sync::Arc::clone(&updates.falls.rules),
            limits: budget.falls,
            pushes: std::sync::Arc::clone(&updates.pushes.rules),
            push_retry_ticks: budget.push_retry_ticks,
            bodies: Bodies::new(bodies),
        };
        for pos in direct {
            if self.break_if_unsupported(ctx, updates, bodies, pos) {
                updates.changed(ctx.world, ctx.registry, pos);
            }
        }
        let mut left = budget.updates;
        let mut turns = left.div_ceil(2);
        for pos in updates.falls.turns.due(ctx.now, turns) {
            if turns == 0 {
                // The falls before it took the tick's share: at the next one.
                updates.falls.turns.add(pos, ctx.now);
                continue;
            }
            let cost = self.come_down(ctx, updates, &settling, pos, true, Judges::Queue);
            turns = turns.saturating_sub(cost);
            left = left.saturating_sub(cost);
        }
        // One at least, however much the falls took.
        let mut turns = left.div_ceil(2).max(budget.updates.min(1));
        for pos in updates.pushes.turns.due(ctx.now, turns) {
            if turns == 0 {
                updates.pushes.turns.add(pos, ctx.now);
                continue;
            }
            let cost = match updates.pushes.turn(pos, ctx.now) {
                Some(waited) => self.push_on(ctx, updates, &settling, pos, waited, Judges::Queue),
                None => 1,
            };
            turns = turns.saturating_sub(cost);
            left = left.saturating_sub(cost);
        }
        // Whatever the turns took, the queue goes on.
        left = left.max(budget.updates.min(1));
        while left > 0
            && let Some(pos) = updates.next()
        {
            left = left.saturating_sub(self.judge(ctx, updates, &settling, pos, Judges::Queue));
        }
        // Then the checks owed by chunks that loaded (ADR 0038), with a budget of their own:
        // never ahead of the players' cascades. Their consequences stay in the catch-up.
        let caught_up = self.records.len();
        let mut left = budget.catch_up;
        while left > 0
            && let Some(pos) = updates.catch_up.next()
        {
            updates.catch_up.checks = updates.catch_up.checks.saturating_add(1);
            left = left.saturating_sub(self.judge(ctx, updates, &settling, pos, Judges::CatchUp));
        }
        // Each change may free a block that pushes, or be one: judged from the next tick on.
        let settled = [
            (start..caught_up, Judges::Queue),
            (caught_up..self.records.len(), Judges::CatchUp),
        ];
        for (records, judges) in settled {
            let records = self.records.get(records).unwrap_or_default();
            let changed: Vec<BlockPos> = records.iter().map(|record| record.pos).collect();
            updates.wake_pushes(ctx.world, &changed, judges);
        }
        self.tell_falls(start);
    }

    /// Judges the block at `pos`: it breaks when it lost its support, makes its next step when it
    /// pushes and is not where it wants to be, or comes down when nothing is under it. What stood
    /// on it is then to be judged by `judges`. What it cost of the tick's checks, at least one
    /// ([`Self::push_on`], [`Self::come_down`]).
    fn judge(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        settling: &Settling<'_>,
        pos: BlockPos,
        judges: Judges,
    ) -> usize {
        if self.break_if_unsupported(ctx, updates, settling.bodies.boxes(), pos) {
            if judges == Judges::CatchUp {
                updates.catch_up.breaks = updates.catch_up.breaks.saturating_add(1);
            }
            updates.left(ctx.world, ctx.registry, &[pos], judges);
            return 1;
        }
        let cell = ctx.world.cell(pos);
        if cell.is_some_and(|cell| settling.pushes.owes(cell)) {
            return self.push_on(ctx, updates, settling, pos, false, judges);
        }
        self.come_down(ctx, updates, settling, pos, false, judges)
    }

    /// Breaks the block at `pos` if it lost its support or a part beside it of the block it is a
    /// part of (`updates::support_of`), leaving what its
    /// type names in its place where that stands and holds none of the `bodies`, within the
    /// modified chunks' memory bound; whether it broke (the caller queues the cells standing on
    /// it: the cascade queue, or the catch-up for a caught-up break). A cell whose needed
    /// neighbour is not loaded waits for it (`SupportCatchUp::park`); one the cap refuses is
    /// held until a modified chunk unloads (`SupportCatchUp::hold`).
    fn break_if_unsupported(
        &mut self,
        ctx: &mut FlowContext<'_>,
        updates: &mut BlockUpdates,
        bodies: &[Aabb],
        pos: BlockPos,
    ) -> bool {
        match support_of(ctx.world, ctx.registry, pos) {
            Support::Lost => {}
            Support::Unknown(chunk) => {
                updates.catch_up.park(pos, chunk);
                return false;
            }
            Support::Nothing | Support::Stands => return false,
        }
        let old = ctx.world.block(pos).unwrap_or(BlockId::AIR);
        let mut left = ctx.registry.left_by(old, Loss::Unsupported);
        match stands_at(ctx.world, ctx.registry, left, pos) {
            Ok(true) => {}
            // Known once that chunk is there, as the support of the block itself.
            Err(EditError::NotLoaded(across)) => {
                updates.catch_up.park(pos, across.chunk());
                return false;
            }
            Ok(false) | Err(_) => left = BlockId::AIR,
        }
        if left != BlockId::AIR
            && obstructs_player(ctx.world, ctx.registry, pos, Cell::single(left), bodies)
        {
            left = BlockId::AIR;
        }
        let chunk = pos.chunk();
        // The modified chunks' memory bound holds for breaks too: one that would modify a new
        // chunk past it is not made (counted); the cell is held and judged again when a
        // modified chunk unloads (ADR 0038).
        if !ctx.residency.is_modified(chunk) && ctx.residency.modified_len() >= ctx.caps.global {
            updates.capped = updates.capped.saturating_add(1);
            // Judged again when a modified chunk unloads (ADR 0038), never on a timer.
            updates.catch_up.hold(pos);
            return false;
        }
        // Checked before the world changes, as for an edit (audit F02-A).
        if ctx.messages.revision(chunk).is_none() {
            error!(
                ?chunk,
                "a loaded chunk has no cached message: block left unbroken"
            );
            return false;
        }
        // An emptied cell keeps its fluid (ADR 0047).
        let cell = Cell::single(left);
        let Some((_, [_, fluid])) = ctx.world.write_cell(ctx.registry, pos, cell) else {
            return false;
        };
        updates.broken = updates.broken.saturating_add(1);
        debug!(?pos, ?old, ?left, "block broken for want of a support");
        // As an edit: the chunk must not unload before the break is saved.
        ctx.residency.mark_modified_by(chunk, None);
        self.record(ctx.messages, pos, cell, fluid);
        true
    }

    /// Marks each chunk the frame changed (after `settle`, before the journal and any send): its
    /// cached bytes are encoded again when a client or a checkpoint needs them, never here
    /// (INV-09: a chunk that changes at every tick would be compressed at every tick).
    pub(crate) fn mark_stale(&mut self, stale: &mut StaleChunks) {
        for chunk in std::mem::take(&mut self.touched) {
            stale.mark(chunk);
        }
    }

    /// Test helper: each chunk the frame changed re-encoded at once, for the tests that read the
    /// cached messages right after a frame.
    #[cfg(test)]
    pub(crate) fn encode(&mut self, messages: &mut ChunkMessages, world: &VoxelWorld) {
        for chunk in std::mem::take(&mut self.touched) {
            assert!(
                refresh_cached_payload(messages, world, chunk),
                "{chunk:?} could not be encoded"
            );
        }
    }

    /// Hands the frame's accepted edits to `saves`, before anything is sent: they are
    /// committed with this tick (`commit_chunk_saves`). An edit applied but not journaled
    /// halts the saves.
    pub(crate) fn journal(&self, saves: &mut ChunkSaves, checkpoint_edits: usize, now: Tick) {
        saves.record(self.records.iter().copied(), checkpoint_edits, now);
        if self.unjournaled {
            saves.halt("an applied edit could not be journaled");
        }
    }

    /// Tells the sky the frame's changed cells (ADR 0042 step L5): a column that starts or
    /// stops holding a blocker changes the masks of the loaded chunks below it.
    pub(crate) fn update_sky(
        &mut self,
        sky: &mut crate::world::ServerSky,
        world: &VoxelWorld,
        registry: &BlockRegistry,
        messages: &mut ChunkMessages,
    ) {
        for record in &self.records {
            sky.cell_changed(world, registry, record.pos);
        }
        sky.flush(messages);
        // Taken in any case: what no block reads is not kept for a later tick.
        self.turned = sky.take_turned();
    }

    /// Tells the far view the frame's changed cells (ADR 0046 "Updates"): each block column
    /// whose top changed gets its new top and its tiles dirty from `now`. After
    /// [`Self::update_sky`]: the open sky it reads is the frame's.
    pub(crate) fn update_surface(
        &self,
        surface: &mut crate::far::ServerSurface,
        world: &VoxelWorld,
        sky: &crate::world::ServerSky,
        now: game_sim::Tick,
    ) {
        let changed = self.records.iter().map(|record| record.pos);
        // And those time changed before their chunk came, which no record says.
        let arrived = self.aged.arrived().iter().copied();
        surface.cells_changed(world, sky, changed.chain(arrived), now);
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

    /// The changes of the frame for a client with `stream`: those in chunks it holds (has
    /// or is receiving). A queued chunk goes out later at its latest revision; a client
    /// without a stream holds nothing.
    pub(crate) fn changes_for(
        &self,
        stream: Option<&ChunkStream>,
    ) -> std::vec::IntoIter<WorldToClient> {
        let holds = |chunk: ChunkPos| stream.is_some_and(|s| s.holds(chunk));
        let mut out = Vec::new();
        let mut next = 0;
        let singles = |range: std::ops::Range<usize>, out: &mut Vec<WorldToClient>| {
            out.extend(
                self.records
                    .get(range)
                    .unwrap_or_default()
                    .iter()
                    .filter(|record| holds(record.pos.chunk()))
                    .map(block_changed),
            );
        };
        for collapse in &self.collapses {
            singles(next..collapse.records.start, &mut out);
            if let Some((event, cells)) = collapse.messages.split_first() {
                let held = |message: &&WorldToClient| match message {
                    WorldToClient::BlocksChanged { chunk, .. } => holds(*chunk),
                    _ => false,
                };
                let mut cells = cells.iter().filter(held).cloned().peekable();
                if cells.peek().is_some() {
                    out.push(event.clone());
                    out.extend(cells);
                }
            }
            next = collapse.records.end;
        }
        if !self.flow_records.is_empty() {
            singles(next..self.flow_records.start, &mut out);
            let held = self.flowed.iter().filter(|(chunk, _)| holds(*chunk));
            out.extend(held.map(|(_, message)| message.clone()));
            next = self.flow_records.end;
        }
        let settled = self.fallen.settled();
        if !settled.is_empty() {
            singles(next..settled.start, &mut out);
            self.fallen.told(holds, &mut out);
            next = settled.end;
        }
        singles(next..self.records.len(), &mut out);
        out.into_iter()
    }

    /// The acks, sent after every change of the frame. A refusal's `actual` is read from
    /// `world` after the whole frame: an edit accepted later in the frame on the same cell
    /// reaches the client before this ack, so the ack must carry that edit's block. It is air
    /// unless the editor holds the chunk (`holds(link, chunk)`): a client is never told about
    /// a chunk it was not sent.
    pub(crate) fn acks<'a>(
        &'a self,
        world: &'a VoxelWorld,
        holds: impl Fn(Entity, ChunkPos) -> bool + 'a,
    ) -> impl Iterator<Item = (Entity, WorldToClient)> + 'a {
        self.acks.iter().map(move |&(link, seq, rejected)| {
            let result = match rejected {
                None => EditResult::Accepted,
                Some(pos) => {
                    let (actual, fluid) = holds(link, pos.chunk())
                        .then(|| world.cell(pos).zip(world.fluid(pos)))
                        .flatten()
                        .unwrap_or((Cell::single(BlockId::AIR), BlockId::AIR));
                    EditResult::Rejected {
                        pos,
                        actual: actual.first,
                        actual_second: actual.second,
                        actual_fluid: fluid,
                    }
                }
            };
            (link, WorldToClient::EditAck { seq, result })
        })
    }
}

/// A collapse's messages (ADR 0045): `event`, its `StructureCollapsed`, then per chunk (in
/// `ChunkPos` order) its cells in `BlocksChanged` of at most `MAX_CHANGED_CELLS`, each carrying
/// the revision of its last cell (a chunk's records come in revision order). A client gets those
/// of the chunks it holds, and the event with them ([`FrameEdits::changes_for`]).
fn collapse_messages(event: WorldToClient, records: &[EditRecord]) -> Vec<WorldToClient> {
    let mut by_chunk: std::collections::BTreeMap<ChunkPos, Vec<&EditRecord>> =
        std::collections::BTreeMap::new();
    for record in records {
        by_chunk.entry(record.pos.chunk()).or_default().push(record);
    }
    let mut out = vec![event];
    for (chunk, records) in by_chunk {
        out.extend(blocks_changed(chunk, &records));
    }
    out
}

/// The `BlocksChanged` of `records`, changes of `chunk` in revision order: at most
/// `MAX_CHANGED_CELLS` cells each, carrying the revision of its last cell.
fn blocks_changed(chunk: ChunkPos, records: &[&EditRecord]) -> impl Iterator<Item = WorldToClient> {
    records.chunks(MAX_CHANGED_CELLS).filter_map(move |part| {
        let cells: Vec<ChangedCell> = part
            .iter()
            .filter_map(|record| {
                let index = u16::try_from(record.pos.split().1.index()).ok()?;
                Some(ChangedCell {
                    index,
                    block: record.block,
                })
            })
            .collect();
        Some(WorldToClient::BlocksChanged {
            chunk,
            revision: part.last()?.revision,
            cells: BoundedList::new(cells)?,
        })
    })
}

/// The side a structure cut at `cut` falls to: away from its editor, along the axis it
/// stands farther on (east without an editor).
fn toward(cut: BlockPos, editor: Option<Editor>) -> Face {
    let Some(editor) = editor else {
        return Face::PosX;
    };
    let feet = editor.feet.block();
    let (dx, dz) = (
        i64::from(cut.x) - i64::from(feet.x),
        i64::from(cut.z) - i64::from(feet.z),
    );
    match (dx.abs() >= dz.abs(), dx >= 0, dz >= 0) {
        (true, true, _) => Face::PosX,
        (true, false, _) => Face::NegX,
        (false, _, true) => Face::PosZ,
        (false, _, false) => Face::NegZ,
    }
}

/// A collapse's draw for its animation: a hash of where and when it fell.
fn collapse_seed(cut: BlockPos, now: Tick) -> u32 {
    (cut.x as u32).wrapping_mul(0x9E37_79B1)
        ^ (cut.y as u32).wrapping_mul(0x85EB_CA77)
        ^ (cut.z as u32).wrapping_mul(0xC2B2_AE3D)
        ^ now.0
}

/// The `BlockChanged` of an accepted edit, built when it is sent; a `CellChanged` when the
/// cell holds two parts (step M4).
fn block_changed(record: &EditRecord) -> WorldToClient {
    if record.second == BlockId::AIR {
        WorldToClient::BlockChanged {
            pos: record.pos,
            block: record.block,
            revision: record.revision,
        }
    } else {
        WorldToClient::CellChanged {
            pos: record.pos,
            first: record.block,
            second: record.second,
            revision: record.revision,
        }
    }
}

mod around;
mod collapse;
mod falls;
mod flow;
mod marks;
mod pushes;
mod responses;
mod scheduled;
mod spreads;
mod timed;
mod updates;

pub use collapse::{CollapseRules, Plan};
use falls::{Bodies, Fallen, Settling};
pub use falls::{
    DEFAULT_FALL_MAX_COLUMN_CELLS, DEFAULT_FALL_MAX_DISTANCE, DEFAULT_FALL_RETRY_TICKS, FallLimits,
    FallRules, FallUpdates, MAX_FALL_COLUMN_CELLS, MAX_FALL_DISTANCE, MAX_FALL_RETRY_TICKS,
};
pub(crate) use flow::FlowContext;
pub use flow::{
    DEFAULT_FLUID_BORDERS_PER_TICK, DEFAULT_FLUID_UPDATES_PER_CHUNK_PER_TICK,
    DEFAULT_FLUID_UPDATES_PER_TICK, FlowBudget, FlowRules, FlowUpdates, Layers,
    MAX_FLUID_BORDERS_PER_TICK, MAX_FLUID_UPDATES_PER_TICK,
};

pub use pushes::{
    DEFAULT_PUSH_RETRY_TICKS, MAX_PUSH_RETRY_TICKS, MAX_WATCHED_CELLS, PushRules, PushUpdates,
};
use responses::Answered;
pub use responses::{
    DEFAULT_MAX_RESPONSE_CHAIN, DEFAULT_RESPONSES_PER_CHUNK_PER_TICK, DEFAULT_RESPONSES_PER_TICK,
    MAX_QUEUED_RESPONSES, MAX_QUEUED_RESPONSES_PER_CHUNK, MAX_RESPONSE_CHAIN,
    MAX_RESPONSES_PER_TICK, ResponseLimits, ResponseRules, ResponseUpdates,
};
pub use scheduled::{
    DEFAULT_MAX_SCHEDULED_PER_CHUNK, DEFAULT_REVERT_RETRY_TICKS,
    DEFAULT_SCHEDULED_CHANGES_PER_CHUNK_PER_TICK, DEFAULT_SCHEDULED_CHANGES_PER_TICK,
    MAX_REVERT_RETRY_TICKS, MAX_SCHEDULED_CHANGES_PER_TICK, MAX_SCHEDULED_PER_CHUNK, Revert,
    RevertRules, ScheduleLimits, ScheduledChanges,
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
use updates::Judges;
pub use updates::{
    BlockUpdates, DEFAULT_BLOCK_UPDATES_PER_TICK, DEFAULT_SUPPORT_CATCH_UP_PER_TICK,
    MAX_BLOCK_UPDATES_PER_TICK, MAX_QUEUED_BLOCK_UPDATES, MAX_SUPPORT_CATCH_UP_PER_TICK,
    MIN_BLOCK_UPDATES_PER_TICK, Support, SupportCatchUp, support_of, unsupported,
};

#[cfg(test)]
mod parts_tests;
#[cfg(test)]
mod test_game;
#[cfg(test)]
mod tests;
