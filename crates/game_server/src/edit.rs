//! Block edit requests (ADR 0014, INV-01/02): each `ClientIntent::EditRequest` is checked
//! against the server's own state, applied through the shared rules (`game_sim::try_edit`),
//! sent as `BlockChanged` to the clients holding the chunk, and answered with an `EditAck` on
//! the `World` channel. The intent reader [`handle_intents`] also hands each
//! `ClientIntent::ChunkAck` and `ClientIntent::SetViewDistance` to the link's [`ChunkStream`].
//!
//! Checks, in order (first failure wins, each a typed [`EditRejection`]):
//! 1. rate: a token bucket per connection ([`EDIT_BURST`], one token per [`EDIT_REFILL_TICKS`]);
//! 2. the connection has a player (the editor is the link's player, never a message field);
//! 3. the targeted block and the changed cell are inside the world;
//! 4. their chunks are loaded on the server (an edit never loads or generates anything);
//! 5. reach: the closest point of the targeted block is within [`EDIT_REACH`] +
//!    [`REACH_SLACK`] of the eye of the **server's** player position;
//! 6. the changed cell's chunk is already modified (by anyone), or both fewer than
//!    `max_modified_chunks` chunks are modified and this connection modified fewer than
//!    `max_modified_chunks_per_client` (a modified chunk stays in memory until its edits are
//!    on disk: `world/unload.rs`);
//! 7. `try_edit` with every player's box and the per-connection cooldown, in server ticks.
//!
//! Line of sight is not checked: the client does not send a look direction, and the shared
//! rules need a solid support anyway.
// ponytail: no line-of-sight check (building through a 1-block wall within reach is
// possible); add a DDA from the server eye to the targeted block if it is abused.

use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{ClientIntent, Edit, EditResult, WorldToClient};
use game_sim::{
    Applied, Blocks, EDIT_COOLDOWN_TICKS, EDIT_REACH, EYE_HEIGHT, EditCooldown, EditError, SimPos,
    Tick, VoxelWorld, player_aabb, try_edit,
};
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkRevision, SUB_BLOCK_UNITS, SubBlockPos,
};
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageReceiver, MessageSender};

use crate::streaming::ChunkStream;
use crate::world::{
    ChunkMessages, ChunkResidency, ChunkSaves, EditRecord, ModifiedCaps, WorldLimits, chunk_payload,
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

/// Edit requests read per connection and per server frame; the rest are dropped unanswered
/// and counted (bounded work and bounded acks per frame, whatever a client floods). The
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
    /// Requests read per connection and frame, capped by [`MAX_EDIT_REQUESTS_PER_FRAME`].
    pub max_requests_per_frame: usize,
}

impl Default for EditLimits {
    fn default() -> Self {
        Self {
            burst: EDIT_BURST,
            refill_ticks: EDIT_REFILL_TICKS,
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
    #[error("block {0:?} is outside the world")]
    OutOfWorld(BlockPos),
    #[error("chunk of block {0:?} is not loaded on the server")]
    NotLoaded(BlockPos),
    #[error("block {0:?} is out of reach")]
    OutOfReach(BlockPos),
    #[error("chunk {0:?} would be modified past the server's cap of modified chunks")]
    ModifiedChunksFull(ChunkPos),
    #[error("chunk {0:?} would be modified past the connection's quota of modified chunks")]
    ModifiedChunkQuota(ChunkPos),
    #[error(transparent)]
    Rule(#[from] EditError),
    #[error("the world is not being saved (its database is behind or failed)")]
    NotSaving,
}

/// Server, on each connected client's link entity: its edit rate limit, cooldown and
/// counters. Inserted when the client connects.
#[derive(Component, Clone, Debug)]
pub struct EditLimiter {
    tokens: u32,
    burst: u32,
    /// At least 1 (a division).
    refill_ticks: u32,
    refilled_at: Tick,
    cooldown: EditCooldown,
    /// Edits applied.
    pub accepted: u32,
    /// Edits refused (and answered with `EditResult::Rejected`).
    pub rejected: u32,
    /// Requests over [`MAX_EDIT_REQUESTS_PER_FRAME`], dropped unanswered.
    pub dropped: u32,
    /// Chunks this connection modified first: its quota of modified chunks counts them.
    /// Lives with the connection: a reconnection starts at 0 (`world/unload.rs`).
    pub modified_chunks: usize,
    /// Whether this connection was refused an edit for its quota (logged once per
    /// connection at `warn`, then at `debug`).
    pub warned_modified_quota: bool,
}

impl EditLimiter {
    /// A full bucket of `limits.burst` at `now`.
    pub fn new(now: Tick, limits: &EditLimits) -> Self {
        Self {
            tokens: limits.burst,
            burst: limits.burst,
            refill_ticks: limits.refill_ticks.max(1),
            refilled_at: now,
            cooldown: EditCooldown::default(),
            accepted: 0,
            rejected: 0,
            dropped: 0,
            modified_chunks: 0,
            warned_modified_quota: false,
        }
    }

    /// Refills for the ticks elapsed since the last refill, then takes a token if any.
    /// `wrapping_sub`: correct across the tick wrap-around.
    fn take_token(&mut self, now: Tick) -> bool {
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

/// Checks `edit` from the player at `editor` (feet, `None` if the connection has none) and
/// applies it to `world`. `(residency, caps)`: the modified chunks and their caps (rule 6).
/// Pure: the whole rule set of the handler, testable without a network.
#[expect(
    clippy::too_many_arguments,
    reason = "the whole rule set's inputs, passed explicitly to stay pure and testable"
)]
pub fn check_and_apply(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    edit: Edit,
    editor: Option<SubBlockPos>,
    players: &[Aabb],
    limiter: &mut EditLimiter,
    now: Tick,
    (residency, caps): (&ChunkResidency, ModifiedCaps),
) -> Result<Applied, EditRejection> {
    if !limiter.take_token(now) {
        return Err(EditRejection::RateLimited);
    }
    let editor = editor.ok_or(EditRejection::NoPlayer)?;
    let (targeted, cell) = (edit.targeted(), edit.cell());
    // `game_sim::try_edit` checks these two again: here first, on purpose, so that the reach
    // and the modified-chunk caps below are never measured against a cell that is not there
    // (an out-of-world or unloaded target is its own rejection, never "out of reach").
    for pos in [targeted, cell] {
        if !pos.is_in_world() {
            return Err(EditRejection::OutOfWorld(pos));
        }
        if world.block(pos).is_none() {
            return Err(EditRejection::NotLoaded(pos));
        }
    }
    if !within_reach(eye(editor), targeted, EDIT_REACH + REACH_SLACK) {
        return Err(EditRejection::OutOfReach(targeted));
    }
    let chunk = cell.chunk();
    if !residency.is_modified(chunk) {
        if residency.modified_len() >= caps.global {
            return Err(EditRejection::ModifiedChunksFull(chunk));
        }
        if limiter.modified_chunks >= caps.per_client {
            return Err(EditRejection::ModifiedChunkQuota(chunk));
        }
    }
    Ok(try_edit(
        world,
        registry,
        edit,
        players,
        &mut limiter.cooldown,
        now,
    )?)
}

/// Bumps the revision of chunk `pos` in its cached `ChunkData` and re-encodes it from
/// `world`, so a client that gets the chunk later gets the edited chunk. Returns the new
/// revision, or `None` if the chunk has no cached message (never: a chunk is loaded into
/// `VoxelWorld` and `ChunkMessages` together). The caller has marked the chunk modified
/// first ([`ChunkResidency::mark_modified`]): if this fails, the saves halt and a modified
/// chunk is never unloaded again, so the edit is never lost behind older bytes.
// ponytail: a re-encode per edit (a copy of the bit-packed data, no compression yet); encode
// lazily, on the next send, if edit bursts show up in profiles (compression: step S4).
pub(crate) fn bump_cached_chunk(
    messages: &mut ChunkMessages,
    world: &VoxelWorld,
    pos: ChunkPos,
) -> Option<ChunkRevision> {
    let chunk = world.chunk(pos)?;
    let WorldToClient::ChunkData {
        revision, payload, ..
    } = messages.0.get_mut(&pos)?
    else {
        return None;
    };
    // An encoded chunk is at most `MAX_CHUNK_PAYLOAD_LEN` bytes by construction.
    *payload = chunk_payload(chunk).ok()?;
    revision.0 = revision.0.wrapping_add(1);
    Some(*revision)
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<EditLimits>()
        // Off while stopping: the world being saved stops changing.
        .add_systems(Update, handle_intents.run_if(crate::shutdown::running));
}

/// Reads every connected client's intents. Chunk acks go to the link's [`ChunkStream`]
/// ([`ChunkStream::ack`] bounds them), view distance requests too
/// ([`ChunkStream::request_view`]: recorded only, `stream_chunks` applies them under the rate
/// limit). Edit requests: applies the valid ones, sends their
/// `BlockChanged` to every connected client holding the chunk, then sends each editor its
/// acks. On the ordered `World` channel, an editor thus sees the change of its edit before
/// the edit's ack.
pub(crate) fn handle_intents(
    mut links: Query<
        '_,
        '_,
        (Entity, &mut MessageReceiver<ClientIntent>, &mut EditLimiter),
        With<ClientOf>,
    >,
    mut senders: Query<
        '_,
        '_,
        (&mut MessageSender<WorldToClient>, Option<&mut ChunkStream>),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<'_, '_, (&SimPos, Option<&ControlledBy>)>,
    mut world: ResMut<'_, VoxelWorld>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut residency: ResMut<'_, ChunkResidency>,
    blocks: Res<'_, Blocks>,
    tick: Res<'_, Tick>,
    limits: Res<'_, EditLimits>,
    world_limits: Res<'_, WorldLimits>,
    mut saves: ResMut<'_, ChunkSaves>,
) {
    let max_requests = limits
        .max_requests_per_frame
        .min(MAX_EDIT_REQUESTS_PER_FRAME);
    let bodies: Vec<Aabb> = players.iter().map(|(pos, _)| player_aabb(pos.0)).collect();
    let mut frame = FrameEdits {
        not_saving: !saves.accepts_edits(),
        ..FrameEdits::default()
    };
    for (link, mut receiver, mut limiter) in &mut links {
        if !receiver.has_messages() {
            continue;
        }
        let editor = players
            .iter()
            .find(|(_, owner)| owner.is_some_and(|o| o.owner == link))
            .map(|(pos, _)| pos.0);
        let (mut requests, mut acks) = (0_usize, 0_usize);
        for message in receiver.receive() {
            match message {
                ClientIntent::EditRequest { .. } if requests >= max_requests => {
                    limiter.dropped = limiter.dropped.saturating_add(1);
                }
                ClientIntent::EditRequest { seq, edit } => {
                    requests += 1;
                    frame.request(
                        &mut world,
                        &blocks,
                        (&mut messages, &mut residency, world_limits.modified_caps()),
                        &bodies,
                        *tick,
                        (link, editor, &mut limiter),
                        seq,
                        edit,
                    );
                }
                ClientIntent::ChunkAck { count } => {
                    // A link without a stream (not connected yet) has nothing in flight.
                    if let Ok((_, Some(mut stream))) = senders.get_mut(link) {
                        if stream.ack(count, acks) {
                            // Once per link: a `warn` per packet would be a DoS vector.
                            // ponytail: throttle, not disconnect: lightyear 0.31.0 does not
                            // reliably disconnect a single client (#1812, barrier X1).
                            warn!(
                                ?link,
                                excess_acks = stream.excess_acks,
                                dropped_acks = stream.dropped_acks,
                                "abusive chunk acks: chunk stream throttled"
                            );
                        }
                        acks += 1;
                    }
                }
                ClientIntent::SetViewDistance { chunks } => {
                    // Constant work per message: the value replaces the pending one.
                    if let Ok((_, Some(mut stream))) = senders.get_mut(link) {
                        stream.request_view(chunks);
                    } else {
                        // Never for a connected client: its stream is inserted with
                        // `Connected`, before any of its messages is read.
                        debug!(
                            ?link,
                            chunks, "view distance request without a stream ignored"
                        );
                    }
                }
            }
        }
    }
    // Journaled before anything is sent: committed with this tick (`commit_chunk_saves`).
    saves.record(
        frame.journal.drain(..),
        world_limits.checkpoint_edits(),
        *tick,
    );
    if frame.unjournaled {
        saves.halt("an applied edit could not be journaled");
    }
    // ponytail: no disconnection past a rejection threshold yet: lightyear 0.31.0 does not
    // reliably disconnect a single client (#1812, barrier X1). The counters are there for it.
    if !frame.changes.is_empty() {
        for (mut sender, stream) in &mut senders {
            for change in frame.changes_for(stream.as_deref()) {
                sender.send::<WorldChannel>(change.clone());
            }
        }
    }
    let acks: Vec<_> = frame
        .acks(&world, |link, chunk| {
            senders
                .get(link)
                .is_ok_and(|(_, stream)| stream.is_some_and(|s| s.holds(chunk)))
        })
        .collect();
    for (link, ack) in acks {
        if let Ok((mut sender, _)) = senders.get_mut(link) {
            sender.send::<WorldChannel>(ack);
        }
    }
}

/// The outcome of one frame of edit requests: the changes to broadcast, then the acks, and
/// the journal rows of the accepted edits.
#[derive(Default)]
struct FrameEdits {
    changes: Vec<WorldToClient>,
    /// `(link, seq, None)` if accepted, `(link, seq, Some(cell))` if rejected.
    acks: Vec<(Entity, u32, Option<BlockPos>)>,
    /// The accepted edits, in order, for `ChunkSaves` (step S4b-4).
    journal: Vec<EditRecord>,
    /// An edit was applied but could not be journaled (its chunk's bytes could not be
    /// re-encoded): the saves must stop, the database would no longer match the world.
    unjournaled: bool,
    /// The world cannot be saved now (`ChunkSaves::accepts_edits`): every edit is refused
    /// (an edit that is not journaled would be lost, or worse, half saved).
    not_saving: bool,
}

impl FrameEdits {
    /// Checks and applies request `seq` of the connection `(link, editor feet, limiter)`.
    /// `(messages, residency, caps)`: the cache to update and the modified chunks, with their
    /// caps.
    #[expect(
        clippy::too_many_arguments,
        reason = "the handler's whole context, passed explicitly to stay testable"
    )]
    fn request(
        &mut self,
        world: &mut VoxelWorld,
        registry: &BlockRegistry,
        (messages, residency, caps): (&mut ChunkMessages, &mut ChunkResidency, ModifiedCaps),
        players: &[Aabb],
        now: Tick,
        (link, editor, limiter): (Entity, Option<SubBlockPos>, &mut EditLimiter),
        seq: u32,
        edit: Edit,
    ) {
        let result = if self.not_saving {
            Err(EditRejection::NotSaving)
        } else {
            check_and_apply(
                world,
                registry,
                edit,
                editor,
                players,
                limiter,
                now,
                (residency, caps),
            )
        };
        let rejected = match result {
            Ok(applied) => {
                limiter.accepted = limiter.accepted.saturating_add(1);
                // First: the edit is in `world`, the chunk must not unload before it is saved.
                if residency.mark_modified(applied.pos.chunk()) {
                    limiter.modified_chunks = limiter.modified_chunks.saturating_add(1);
                }
                match block_changed(messages, world, applied) {
                    Some(change) => {
                        if let WorldToClient::BlockChanged { revision, .. } = change {
                            self.journal.push(EditRecord {
                                pos: applied.pos,
                                revision,
                                block: applied.new,
                            });
                        }
                        self.changes.push(change);
                    }
                    None => self.unjournaled = true,
                }
                None
            }
            Err(rejection) => {
                limiter.rejected = limiter.rejected.saturating_add(1);
                // Each `warn` at most once (per server, per connection): a `warn` per request
                // would be a DoS vector.
                match rejection {
                    EditRejection::ModifiedChunksFull(_) if residency.alert_full() => warn!(
                        modified = residency.modified_len(),
                        max_modified_chunks = caps.global,
                        "operator alert: the server holds the most modified chunks it may \
                         (an idle one unloads once its edits are on disk); edits that would \
                         modify a new chunk are refused for every player"
                    ),
                    EditRejection::ModifiedChunkQuota(_) if !limiter.warned_modified_quota => {
                        limiter.warned_modified_quota = true;
                        warn!(
                            ?link,
                            quota = caps.per_client,
                            "a client used up its quota of modified chunks: its edits of \
                             unmodified chunks are refused"
                        );
                    }
                    _ => {}
                }
                debug!(?link, seq, ?edit, %rejection, "edit rejected");
                Some(edit.cell())
            }
        };
        self.acks.push((link, seq, rejected));
    }

    /// The changes of the frame for a client with `stream`: those in chunks it holds (has
    /// or is receiving). A queued chunk goes out later at its latest revision; a client
    /// without a stream holds nothing.
    fn changes_for<'a>(
        &'a self,
        stream: Option<&'a ChunkStream>,
    ) -> impl Iterator<Item = &'a WorldToClient> + 'a {
        self.changes.iter().filter(move |change| match change {
            WorldToClient::BlockChanged { pos, .. } => stream.is_some_and(|s| s.holds(pos.chunk())),
            _ => false,
        })
    }

    /// The acks, sent after every change of the frame. A refusal's `actual` is read from
    /// `world` after the whole frame: an edit accepted later in the frame on the same cell
    /// reaches the client before this ack, so the ack must carry that edit's block. It is air
    /// unless the editor holds the chunk (`holds(link, chunk)`): a client is never told about
    /// a chunk it was not sent.
    fn acks<'a>(
        &'a self,
        world: &'a VoxelWorld,
        holds: impl Fn(Entity, ChunkPos) -> bool + 'a,
    ) -> impl Iterator<Item = (Entity, WorldToClient)> + 'a {
        self.acks.iter().map(move |&(link, seq, rejected)| {
            let result = match rejected {
                None => EditResult::Accepted,
                Some(pos) => EditResult::Rejected {
                    pos,
                    actual: if holds(link, pos.chunk()) {
                        world.block(pos).unwrap_or(BlockId::AIR)
                    } else {
                        BlockId::AIR
                    },
                },
            };
            (link, WorldToClient::EditAck { seq, result })
        })
    }
}

/// The `BlockChanged` of an applied edit, with its chunk's new revision.
fn block_changed(
    messages: &mut ChunkMessages,
    world: &VoxelWorld,
    applied: Applied,
) -> Option<WorldToClient> {
    let Some(revision) = bump_cached_chunk(messages, world, applied.pos.chunk()) else {
        error!(pos = ?applied.pos, "edited chunk has no cached message: change not broadcast");
        return None;
    };
    Some(WorldToClient::BlockChanged {
        pos: applied.pos,
        block: applied.new,
        revision,
    })
}

#[cfg(test)]
mod tests;
