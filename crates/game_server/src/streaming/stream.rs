//! The Bevy side of chunk streaming (step S2): each connected client's [`ChunkStream`] follows
//! its player's chunk, sends the queued chunks from the cache, unloads what leaves the retained
//! cylinder, and frees window slots on `ChunkAck`.
//!
//! Three bounds gate every `ChunkData`:
//! - the in-flight window, freed by the client's `ChunkAck`: a flow-control **hint**, since a
//!   modified client can acknowledge what it never received;
//! - a per-link byte budget (token bucket refilled every server tick, capped by a burst), which
//!   depends on nothing the client says: the bound on the rate;
//! - the bytes the client's packets have not acknowledged (`game_net::UnconfirmedBytes`: what
//!   lightyear holds, and sends again, for the link): the bound on the server's memory. Past
//!   [`ChunkStream::max_unconfirmed`] the stream waits; past twice that and a little, or once
//!   the numbers of its messages have run on too far (`game_net::MAX_UNCONFIRMED_SPAN`: small
//!   messages get there long before the bytes), the link is cut off ([`ChunkStream::cut_off`]).
//!   What the server itself sends by the thousand, the unloads of a view turned down or a
//!   teleport, is spread so as never to get an honest link there ([`ChunkStream::next_unloads`]).
//!
//! A link whose excess or dropped acks pass a threshold is throttled (its budget divided).
//!
//! View distance (ADR 0014, amendment of 2026-12-10): a link's cylinder radius is the
//! server's `streaming_radius` until its client sends `SetViewDistance`; each request is
//! clamped to the protocol's range, capped by [`StreamingLimits::max_view_radius`] and
//! applied at most once per [`StreamingLimits::view_cooldown_ticks`] (a later request replaces
//! the pending one), then answered with `WorldToClient::ViewDistance`. Only that link's
//! cylinder changes; the window, the byte budget and the generation caps stay as they are.

use std::collections::VecDeque;
use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_net::{MAX_UNCONFIRMED_SPAN, UnconfirmedBytes, WorldChannel};
use game_protocol::{ChunkPayload, VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN, WorldToClient};
use game_sim::{PlayerInput, SimPos, VoxelWorld};
use game_voxel::ChunkPos;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::interest::MAX_BELOW;
use super::order::{Order, ViewTables};
use super::{
    Availability, ClientChunks, DEFAULT_WINDOW, Interest, MAX_STREAMING_RADIUS, MAX_WINDOW,
};
use crate::world::{
    ChunkBytes, ChunkGeneration, ChunkMessages, CurrentBytes, ServerSky, StaleChunks,
};

/// Default bytes of chunk data a link may be sent per server tick (7.5 MiB/s at 30 Hz).
/// Server setting `streaming_bytes_per_tick`.
pub const DEFAULT_BYTES_PER_TICK: usize = 256 * 1024;
/// Code ceiling of `streaming_bytes_per_tick` (60 MiB/s at 30 Hz).
pub const MAX_BYTES_PER_TICK: usize = 2 * 1024 * 1024;
/// Default unused budget a link may save up, in bytes: the most sent in one tick after a
/// quiet spell. Server setting `streaming_burst_bytes`.
pub const DEFAULT_BURST_BYTES: usize = 2 * 1024 * 1024;
/// Code ceiling of `streaming_burst_bytes`: the 16 MiB a full window of the largest chunks
/// takes.
pub const MAX_BURST_BYTES: usize = 16 * 1024 * 1024;
/// Default excess plus dropped acks after which a link is throttled. An honest client has
/// none. Server setting `streaming_ack_abuse_threshold`.
pub const DEFAULT_ACK_ABUSE_THRESHOLD: u32 = 64;
/// Range of `streaming_ack_abuse_threshold`: an honest client has no excess ack, so any
/// threshold works, and a huge one disables throttling.
pub const ACK_ABUSE_THRESHOLD_RANGE: RangeInclusive<u32> = 1..=65_536;
/// A throttled link gets this fraction of the byte budget, and no burst.
pub(crate) const THROTTLE_DIVISOR: i64 = 8;
/// Server ticks a link's confirmations may take before its stream waits for them (0.5 s at
/// 30 Hz): it may have a full burst and this many ticks of budget unconfirmed. An honest client
/// with a shorter round trip is never held back.
const CONFIRM_TICKS: i64 = 15;
/// Added to twice [`ChunkStream::max_unconfirmed`] before a link is cut off: more than the
/// largest message a stream may overdraw by, so that a server with a tiny budget never cuts an
/// honest link.
const CUT_OFF_SLACK: i64 = 1024 * 1024;
/// Default server ticks between two view distance changes applied to one link: 0.5 s at
/// 30 Hz, so a player stepping through the setting sees it follow, while a client flooding
/// `SetViewDistance` makes the server rebuild its cylinder at most twice a second. Server
/// setting `view_distance_cooldown_ticks`.
pub const DEFAULT_VIEW_COOLDOWN_TICKS: u32 = 15;
/// Code ceiling of `view_distance_cooldown_ticks` (10 s at 30 Hz).
pub const MAX_VIEW_COOLDOWN_TICKS: u32 = 300;
/// Default view bonus of the send order, in percent (server setting `streaming_view_bonus`):
/// a chunk straight ahead ranks as if half as far, like the client's meshing order
/// (`MeshingSettings::view_bonus`), so the visible part of the cylinder fills about twice as
/// fast as the whole.
pub const DEFAULT_VIEW_BONUS: u8 = 50;
/// Default most layers a player's cylinder reaches down toward the ground below it (the
/// owner's choice of 2026-12-20): flying up to `streaming_half_height - 1 + 8` layers above the
/// terrain still shows it. Server setting `streaming_ground_layers`, 0 to [`MAX_BELOW`].
pub const DEFAULT_GROUND_LAYERS: i32 = 8;
/// The layers below a cylinder change by steps of this many: fewer shapes (send orders),
/// at most this many layers sent beyond the ground.
pub const BELOW_STEP: i32 = 4;
/// Bytes counted for a message on top of its chunk bytes (variant, position, revision,
/// lengths, lightyear's headers): a uniform chunk is not free.
const MESSAGE_OVERHEAD: usize = 32;

/// The streaming settings, from the server configuration (`ServerConfig::streaming_limits`).
/// Each connection's [`ChunkStream`] copies them when the client connects.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct StreamingLimits {
    pub interest: Interest,
    /// Chunks in flight per client, clamped to `1..=MAX_WINDOW`.
    pub window: usize,
    /// Byte budget added per server tick, clamped to `1..=MAX_BYTES_PER_TICK`.
    pub bytes_per_tick: usize,
    /// Most budget saved up, clamped to `1..=MAX_BURST_BYTES`.
    pub burst_bytes: usize,
    /// Excess plus dropped acks after which the link is throttled (at least 1).
    pub ack_abuse_threshold: u32,
    /// Largest radius a client's `SetViewDistance` is granted, clamped to
    /// `2..=MAX_STREAMING_RADIUS`; `None`: `interest`'s radius, the dedicated server's rule
    /// (`streaming_radius` is both the default and the cap). `interest` is always the radius
    /// of a client that never asked. The integrated server sets the code ceiling unless
    /// `streaming_radius` was set explicitly (`ServerConfig::integrated_streaming_limits`).
    pub max_view_radius: Option<i32>,
    /// Server ticks between two view distance changes applied to one link, clamped to
    /// `1..=MAX_VIEW_COOLDOWN_TICKS`. Also the ticks between two heading sector changes of
    /// the send order ([`ChunkStream::follow_heading`]).
    pub view_cooldown_ticks: u32,
    /// How strongly the send order (and generation) favours the chunks ahead of the player,
    /// in percent, clamped to `0..=MAX_VIEW_BONUS`: a chunk straight ahead ranks as if
    /// `1 - bonus` times as far. 0: nearest first whatever the heading.
    pub view_bonus: u8,
    /// Most layers a player's cylinder reaches down toward the ground below it, clamped to
    /// `0..=MAX_BELOW` ([`below_for`]; 0: never).
    pub ground_layers: i32,
}

impl Default for StreamingLimits {
    fn default() -> Self {
        Self {
            interest: Interest::DEFAULT,
            window: DEFAULT_WINDOW,
            bytes_per_tick: DEFAULT_BYTES_PER_TICK,
            burst_bytes: DEFAULT_BURST_BYTES,
            ack_abuse_threshold: DEFAULT_ACK_ABUSE_THRESHOLD,
            max_view_radius: None,
            view_cooldown_ticks: DEFAULT_VIEW_COOLDOWN_TICKS,
            view_bonus: DEFAULT_VIEW_BONUS,
            ground_layers: DEFAULT_GROUND_LAYERS,
        }
    }
}

/// The layers a cylinder of half-height `half_height` around layer `centre` reaches below
/// itself, from the `ground` layer the server knows under it (`ServerSky::ground_near`) and
/// the layers it reaches now (`current`), at most `max` (ADR 0014 amendment of 2026-12-20).
///
/// The client draws a chunk down to `half_height - 1` layers under the centre, plus those
/// below: the ground is drawn when `below >= centre - half_height + 1 - ground` (`needed`).
/// It grows at once to `needed` rounded up to [`BELOW_STEP`], and shrinks only once the need
/// is two steps under what it reaches (review: a band of one step and the hysteresis let a
/// player over a cliff edge flip it), so a player flying along a threshold never has its
/// chunks unloaded and sent again. No known ground (none of the nine chunk columns loaded
/// yet: a teleport, a flight outrunning generation) keeps it as it is: an unknown ground is
/// no reason to unload.
#[must_use]
pub fn below_for(
    centre: i32,
    half_height: i32,
    ground: Option<i32>,
    current: i32,
    max: i32,
) -> i32 {
    let max = max.clamp(0, MAX_BELOW);
    let Some(ground) = ground else {
        return current.clamp(0, max);
    };
    let needed = i64::from(centre) - i64::from(half_height) + 1 - i64::from(ground);
    let step = i64::from(BELOW_STEP);
    // Rounded up to a step, within 0..=max.
    let target = i32::try_from(((needed.max(0) + step - 1) / step * step).min(i64::from(max)))
        .unwrap_or(max);
    if target > current {
        return target;
    }
    let shrink = needed + 2 * step <= i64::from(current);
    if shrink { target } else { current.min(max) }
}

/// A view distance change [`ChunkStream::apply_view_request`] just applied: what to send.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct ViewChange {
    /// The radius now streamed, for `WorldToClient::ViewDistance`.
    pub chunks: u8,
    /// The chunks to unload first (`ChunkUnload`), sorted.
    pub unload: Vec<ChunkPos>,
}

/// Bytes a `WorldToClient` message counts against the budget: a chunk's encoded blocks and
/// its encoded second and fluid layers (step M4, review: a layer the budget did not count would
/// let mixed cells send a chunk's worth of bytes past it).
pub fn message_cost(message: &WorldToClient) -> usize {
    let encoded = |payload: &ChunkPayload| match payload {
        ChunkPayload::Encoded(bytes) => bytes.as_bytes().len(),
        ChunkPayload::Uniform(_) => 0,
    };
    match message {
        WorldToClient::ChunkData {
            payload,
            parts,
            fluids,
            ..
        } => {
            let layers = [parts, fluids].into_iter().flatten();
            MESSAGE_OVERHEAD + encoded(payload) + layers.map(encoded).sum::<usize>()
        }
        _ => MESSAGE_OVERHEAD,
    }
}

/// Server, on each connected client's link entity: what it has, receives and still needs
/// ([`ClientChunks`]), its byte budget and its ack counters. Inserted when the client connects.
#[derive(Component, Clone, Debug)]
#[require(UnconfirmedBytes)]
pub struct ChunkStream {
    chunks: ClientChunks,
    bytes_per_tick: i64,
    burst_bytes: i64,
    ack_abuse_threshold: u32,
    /// Bytes the link may still be sent; may go below zero by at most one message (a chunk
    /// is never split), which the next refills pay back.
    budget: i64,
    /// Bytes the client's packets have not acknowledged: this tick's count
    /// ([`Self::follow_unconfirmed`]), then what was sent since.
    unconfirmed: i64,
    cut_off: bool,
    throttled: bool,
    /// The last [`Self::follow_unconfirmed`]'s span.
    unconfirmed_span: usize,
    /// Chunks the client still has and the stream no longer counts as its own: their
    /// `ChunkUnload`s to send, in order. At most what the client holds: no chunk is sent before
    /// all of them.
    leaving: VecDeque<ChunkPos>,
    /// The view distance to answer, after this tick's unloads.
    view_answer: Option<u8>,
    /// `ChunkData` sent so far.
    pub sent: u32,
    /// Bytes of `ChunkData` sent so far, as counted by [`message_cost`].
    pub sent_bytes: u64,
    /// Chunks acknowledged so far (never more than `sent`).
    pub acked: u32,
    /// Acknowledged chunks beyond those in flight, plus empty acks: ignored (Luanti's
    /// `m_excess_gotblocks`). An honest client never has any.
    pub excess_acks: u32,
    /// `ChunkAck` messages over the per-frame cap, dropped unread.
    pub dropped_acks: u32,
    /// See [`StreamingLimits::max_view_radius`].
    max_view_radius: i32,
    /// At least 1.
    view_cooldown_ticks: u32,
    /// Ticks left before the next view distance change may be applied (0: at once).
    view_cooldown_left: u32,
    /// The latest `SetViewDistance` not applied yet, clamped to the protocol's range.
    pending_view: Option<u8>,
    /// `SetViewDistance` messages received.
    pub view_requests: u32,
    /// Requests replaced by a later one before the cooldown let them apply: the rate limit
    /// at work (an honest client stepping through the setting has a few).
    pub superseded_view_requests: u32,
    /// Requests outside `VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX`, clamped. An honest client
    /// sends none.
    pub clamped_view_requests: u32,
    /// Ticks left before the send order may follow the next heading sector (0: at once).
    heading_cooldown_left: u32,
    /// See [`StreamingLimits::ground_layers`].
    ground_layers: i32,
    /// Ticks left before the layers below may change again (0: at once).
    ground_cooldown_left: u32,
    /// Changes of the layers below applied.
    pub ground_changes: u32,
    /// Heading sector changes applied to the send order.
    pub heading_changes: u32,
}

impl ChunkStream {
    pub fn new(limits: &StreamingLimits) -> Self {
        let clamp = |v: usize, max: usize| i64::try_from(v.clamp(1, max)).unwrap_or(1);
        let burst_bytes = clamp(limits.burst_bytes, MAX_BURST_BYTES);
        // The lower bound is `Interest::new`'s: a granted radius always makes a valid cylinder.
        let min_radius = i32::from(VIEW_DISTANCE_MIN);
        Self {
            chunks: ClientChunks::new(limits.interest, limits.window.min(MAX_WINDOW))
                .with_view_bonus(limits.view_bonus),
            bytes_per_tick: clamp(limits.bytes_per_tick, MAX_BYTES_PER_TICK),
            burst_bytes,
            ack_abuse_threshold: limits.ack_abuse_threshold.max(1),
            budget: burst_bytes,
            unconfirmed: 0,
            cut_off: false,
            throttled: false,
            unconfirmed_span: 0,
            leaving: VecDeque::new(),
            view_answer: None,
            sent: 0,
            sent_bytes: 0,
            acked: 0,
            excess_acks: 0,
            dropped_acks: 0,
            max_view_radius: limits
                .max_view_radius
                .unwrap_or(limits.interest.radius())
                .clamp(min_radius, MAX_STREAMING_RADIUS),
            view_cooldown_ticks: limits.view_cooldown_ticks.clamp(1, MAX_VIEW_COOLDOWN_TICKS),
            view_cooldown_left: 0,
            pending_view: None,
            view_requests: 0,
            superseded_view_requests: 0,
            clamped_view_requests: 0,
            heading_cooldown_left: 0,
            heading_changes: 0,
            ground_layers: limits.ground_layers.clamp(0, MAX_BELOW),
            ground_cooldown_left: 0,
            ground_changes: 0,
        }
    }

    /// One server tick of following the player at `centre` (its chunk) with `ground` under
    /// it: the layers below first ([`Self::follow_ground`], from the new centre: a cylinder
    /// growing as the player climbs keeps the layer it would otherwise unload and send again,
    /// review), then the centre. Returns every chunk to unload, in order.
    pub(crate) fn follow_player(&mut self, centre: ChunkPos, ground: Option<i32>) -> Vec<ChunkPos> {
        let mut unload = self.follow_ground(centre, ground).unwrap_or_default();
        if self.chunks.centre() != Some(centre) {
            unload.extend(self.chunks.set_centre(centre));
        }
        unload
    }

    /// One server tick of the reach toward the ground (ADR 0014 amendment of 2026-12-20): the
    /// layers the cylinder reaches below itself follow [`below_for`] from `ground`, the layer
    /// the server knows under the player at `centre`, at most one change per
    /// `view_cooldown_ticks`. Returns the chunks to unload when the cylinder changed (as a view
    /// distance change does: the queue restarts, nearest first). Constant work but for that
    /// change, whose rebuild costs what a centre change does; nothing the client sends decides
    /// it.
    fn follow_ground(&mut self, centre: ChunkPos, ground: Option<i32>) -> Option<Vec<ChunkPos>> {
        self.ground_cooldown_left = self.ground_cooldown_left.saturating_sub(1);
        let current = self.chunks.interest();
        let below = below_for(
            centre.y,
            current.half_height(),
            ground,
            current.below(),
            self.ground_layers,
        );
        if below == current.below() || self.ground_cooldown_left > 0 {
            return None;
        }
        let interest = current.with_below(below)?;
        self.ground_cooldown_left = self.view_cooldown_ticks;
        self.ground_changes = self.ground_changes.saturating_add(1);
        // The new cylinder starts nearest first: let the heading come back at once.
        self.heading_cooldown_left = 0;
        Some(self.chunks.set_interest(interest))
    }

    /// The share of the view not sent yet, in per mille of the send order (nearest first), from
    /// the first chunk still to send: 0 once the client has everything. In constant time, for
    /// the metrics.
    pub fn view_missing_per_mille(&self) -> u64 {
        let (cursor, entries) = self.chunks.queue_cursor();
        let missing = entries.saturating_sub(cursor) as u64;
        (missing * 1000).div_ceil((entries as u64).max(1))
    }

    pub fn chunks(&self) -> &ClientChunks {
        &self.chunks
    }

    /// One server tick of the view-aware send order (stage 6 of
    /// `research_notes/Rendering performance/view_distance_scaling.md`): the order follows
    /// the sector of the player's heading `yaw` (`MoveInput::yaw`, applied by the simulation),
    /// at most one sector change per `view_cooldown_ticks` (with the sector hysteresis, a
    /// player turning sees the order follow within half a second; a client sending a new yaw
    /// every tick costs at most one restart of the walk per cooldown). Returns whether the
    /// order changed. The yaw is the client's, harmless here: it only reorders the client's
    /// own cylinder (same chunks, same bounds and budgets), and the sector's table comes from
    /// `tables`, whose builds per tick and memory are capped for all clients together: when
    /// it may not build the table now, the order stays and a later tick retries.
    pub fn follow_heading(&mut self, yaw: u16, tables: &mut ViewTables) -> bool {
        self.heading_cooldown_left = self.heading_cooldown_left.saturating_sub(1);
        if self.heading_cooldown_left > 0 || !self.chunks.set_heading(yaw, tables) {
            return false;
        }
        self.heading_cooldown_left = self.view_cooldown_ticks;
        self.heading_changes = self.heading_changes.saturating_add(1);
        true
    }

    pub(crate) fn chunks_mut(&mut self) -> &mut ClientChunks {
        &mut self.chunks
    }

    /// Whether the client has chunk `pos` or is receiving it: changes of `pos` go to it. None
    /// of them once the link is cut off.
    pub fn holds(&self, pos: ChunkPos) -> bool {
        !self.cut_off && self.chunks.holds(pos)
    }

    /// Most bytes the stream leaves unconfirmed: a burst, plus [`CONFIRM_TICKS`] of budget.
    fn max_unconfirmed(&self) -> i64 {
        self.burst_bytes
            .saturating_add(self.bytes_per_tick.saturating_mul(CONFIRM_TICKS))
    }

    /// Bytes unconfirmed past which the link is cut off.
    fn cut_off_at(&self) -> i64 {
        self.max_unconfirmed()
            .saturating_mul(2)
            .saturating_add(CUT_OFF_SLACK)
    }

    /// One server tick: `bytes` are what the link's client has not confirmed
    /// ([`UnconfirmedBytes::total`]), `span` how many messages were sent since the oldest of them
    /// ([`UnconfirmedBytes::span`]). Past [`Self::max_unconfirmed`] no chunk nor tile is sent
    /// until some are; past [`Self::cut_off_at`], or from [`MAX_UNCONFIRMED_SPAN`] messages, the
    /// link is cut off. Returns whether it just was (the caller logs it once).
    pub(crate) fn follow_unconfirmed(&mut self, bytes: u64, span: usize) -> bool {
        self.unconfirmed = i64::try_from(bytes).unwrap_or(i64::MAX);
        self.unconfirmed_span = span;
        let bearable = self.unconfirmed < self.cut_off_at() && span < MAX_UNCONFIRMED_SPAN;
        if self.cut_off || bearable {
            return false;
        }
        self.cut_off = true;
        self.leaving = VecDeque::new();
        self.view_answer = None;
        true
    }

    /// `chunks` left the stream: the client is to be told ([`Self::next_unloads`]).
    fn leave(&mut self, chunks: Vec<ChunkPos>) {
        if !self.cut_off {
            self.leaving.extend(chunks);
        }
    }

    /// The unloads to send this tick, in order: what keeps the messages not confirmed within half
    /// of [`MAX_UNCONFIRMED_SPAN`]. A client may hold more chunks than that whole span, and one
    /// teleport unloads them all: sent at once, they cut an honest link off. The other half is
    /// left to what cannot wait (changes, answers).
    fn next_unloads(&mut self) -> std::collections::vec_deque::Drain<'_, ChunkPos> {
        let room = (MAX_UNCONFIRMED_SPAN / 2).saturating_sub(self.unconfirmed_span);
        self.leaving.drain(..room.min(self.leaving.len()))
    }

    /// Whether the link was cut off for what it never confirmed (for good: a reconnection
    /// resets it): it is sent nothing more on the world and far channels, and what it asks for is
    /// dropped by the intent reader, so nothing is owed an answer. Every sender on these channels
    /// asks here (or [`Self::holds`]). The chunks stop long before, so only the changes around a
    /// client that confirms nothing and the answers to what it asks lead here, and dropping some
    /// of them would leave it with a wrong world.
    pub fn cut_off(&self) -> bool {
        self.cut_off
    }

    /// The horizontal radius, in chunks, streamed to this link now.
    pub fn view_radius(&self) -> i32 {
        self.chunks.interest().radius()
    }

    /// Records a `SetViewDistance { chunks }`. Constant work whatever the client sends: the
    /// value is clamped to `VIEW_DISTANCE_MIN..=VIEW_DISTANCE_MAX` (counted when it was out
    /// of range: never an error, a larger request means "as far as allowed") and replaces
    /// any request not applied yet (counted). Nothing is recomputed before
    /// [`Self::apply_view_request`].
    pub fn request_view(&mut self, chunks: u8) {
        self.view_requests = self.view_requests.saturating_add(1);
        let clamped = chunks.clamp(VIEW_DISTANCE_MIN, VIEW_DISTANCE_MAX);
        if clamped != chunks {
            self.clamped_view_requests = self.clamped_view_requests.saturating_add(1);
            debug!(
                chunks,
                clamped, "view distance request out of range: clamped"
            );
        }
        if self.pending_view.replace(clamped).is_some() {
            self.superseded_view_requests = self.superseded_view_requests.saturating_add(1);
        }
    }

    /// One server tick of the view distance rate limit: once the cooldown has run out, takes
    /// the pending request, caps it at the server's maximum and sets the link's cylinder to
    /// it (half-height unchanged). Returns what to send (`ChunkUnload`s, then the answer),
    /// even when the radius did not change: every applied request is answered. At most one
    /// change per `view_cooldown_ticks` ticks; the rebuild costs what a centre change does.
    pub(crate) fn apply_view_request(&mut self) -> Option<ViewChange> {
        self.view_cooldown_left = self.view_cooldown_left.saturating_sub(1);
        if self.view_cooldown_left > 0 {
            return None;
        }
        let requested = self.pending_view.take()?;
        self.view_cooldown_left = self.view_cooldown_ticks;
        let current = self.chunks.interest();
        let radius = i32::from(requested).min(self.max_view_radius);
        // Valid by construction (both bounds are checked in `new`); never panic on it anyway.
        // The layers below stay as they are.
        let interest = current.with_radius(radius).unwrap_or(current);
        if interest != current {
            // The new cylinder starts nearest first: let the heading come back at once (at
            // most one more order switch per view cooldown).
            self.heading_cooldown_left = 0;
        }
        let unload = self.chunks.set_interest(interest);
        Some(ViewChange {
            chunks: u8::try_from(interest.radius()).unwrap_or(VIEW_DISTANCE_MAX),
            unload,
        })
    }

    /// Whether the link was throttled for abusive acks (for good: a reconnection resets it).
    pub fn throttled(&self) -> bool {
        self.throttled
    }

    /// Handles a `ChunkAck { count }`, the `nth` (from 0) read from this client this frame.
    /// Returns `true` when this ack just got the link throttled (the caller logs it).
    ///
    /// Bounded work whatever the client sends: at most [`ClientChunks::window`] acks are read
    /// per frame (each honest ack covers at least one chunk sent in an earlier frame, so an
    /// honest client never sends more), and an ack never frees more than the chunks in
    /// flight; the rest is counted and ignored. Past the abuse threshold, the link is
    /// throttled.
    pub fn ack(&mut self, count: u16, nth: usize) -> bool {
        if nth >= self.chunks.window() {
            self.dropped_acks = self.dropped_acks.saturating_add(1);
        } else {
            let excess = self.chunks.ack(count);
            self.acked = self
                .acked
                .saturating_add(u32::from(count.saturating_sub(excess)));
            let invalid = if count == 0 { 1 } else { u32::from(excess) };
            if invalid > 0 {
                self.excess_acks = self.excess_acks.saturating_add(invalid);
                debug!(count, excess, "excess chunk ack ignored");
            }
        }
        let abuse = self.excess_acks.saturating_add(self.dropped_acks);
        abuse >= self.ack_abuse_threshold && self.throttle()
    }

    /// Throttles the link for good (abusive chunk acks, or abusive tile acks of its far view,
    /// ADR 0046): `1/THROTTLE_DIVISOR` of the budget, no burst. Returns whether it just became
    /// throttled (the caller logs it once).
    pub(crate) fn throttle(&mut self) -> bool {
        if self.throttled {
            return false;
        }
        self.throttled = true;
        self.budget = self.budget.min(self.refill());
        true
    }

    /// Bytes the link may still be sent this tick (its budget, or less when too much is
    /// unconfirmed; none once cut off): after [`Self::next_messages`], what the full chunks
    /// left, which the far view's tiles may use (ADR 0046).
    pub(crate) fn budget_left(&self) -> i64 {
        if self.cut_off {
            return 0;
        }
        self.budget
            .min(self.max_unconfirmed().saturating_sub(self.unconfirmed))
    }

    /// Takes `cost` bytes from the link's budget (a chunk, or a far view tile): one budget per
    /// link, so the bounds of ADR 0014's amendments stay one number each. May go below zero by
    /// one message.
    pub(crate) fn spend(&mut self, cost: usize) {
        let cost = i64::try_from(cost).unwrap_or(i64::MAX);
        self.budget = self.budget.saturating_sub(cost);
        self.unconfirmed = self.unconfirmed.saturating_add(cost);
    }

    /// Budget added per tick: the configured one, divided while throttled.
    fn refill(&self) -> i64 {
        if self.throttled {
            (self.bytes_per_tick / THROTTLE_DIVISOR).max(1)
        } else {
            self.bytes_per_tick
        }
    }

    /// One server tick of sending: refills the byte budget, then takes queued chunks, nearest
    /// first, while [`Self::budget_left`] is positive and the window has room. A queued chunk not
    /// in the cache is waited for (not generated yet), unless `missing` says not to (the server
    /// will never have it, or its loads keep failing); so is one changed since it was encoded,
    /// once the tick has no room to encode it again. Returns the messages to send, in order: none
    /// while unloads wait ([`Self::next_unloads`]), or a chunk that left and came back would be
    /// unloaded after it was sent again.
    pub(crate) fn next_messages(
        &mut self,
        mut bytes: impl ChunkBytes,
        missing: impl Fn(ChunkPos) -> bool,
    ) -> Vec<WorldToClient> {
        let refill = self.refill();
        let cap = if self.throttled {
            refill
        } else {
            self.burst_bytes
        };
        self.budget = self.budget.saturating_add(refill).min(cap);
        let mut out = Vec::new();
        while self.leaving.is_empty() && self.budget_left() > 0 {
            let next = self.chunks.take_one(|pos| {
                if !bytes.is_loaded(pos) {
                    return if missing(pos) {
                        Availability::Missing
                    } else {
                        Availability::Pending
                    };
                }
                if !bytes.has_room(pos) {
                    return Availability::Pending;
                }
                match bytes.current(pos) {
                    Some(WorldToClient::ChunkData { revision, .. }) => {
                        Availability::Ready(*revision)
                    }
                    _ => Availability::Pending,
                }
            });
            let Some((pos, _)) = next else {
                break;
            };
            // Present: `take_one` only returns chunks just found in the same cache.
            // If not, the slot stays taken until an ack that will never come: say so loudly.
            let Some(message) = bytes.current(pos) else {
                error!(?pos, "chunk in flight missing from the cache");
                continue;
            };
            let cost = message_cost(message);
            self.spend(cost);
            self.sent = self.sent.saturating_add(1);
            self.sent_bytes = self
                .sent_bytes
                .saturating_add(u64::try_from(cost).unwrap_or(u64::MAX));
            out.push(message.clone());
        }
        out
    }
}

/// The view-aware send orders shared by every link ([`ViewTables`]: builds per tick and
/// memory capped whatever the clients send).
#[derive(Resource, Default, Debug, Deref, DerefMut)]
pub struct SendOrders(pub ViewTables);

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<StreamingLimits>()
        .init_resource::<SendOrders>()
        .add_systems(Startup, warm_send_orders)
        .add_systems(
            Update,
            stream_chunks
                .in_set(crate::schedule::ServerSet::Send)
                .run_if(crate::shutdown::running),
        );
}

/// Builds, before the first tick, the nearest-first order of every cylinder a client can
/// reach (`2..=` the view distance cap, at the server's half-height, with each number of
/// layers below [`below_for`] gives), so neither a view distance request nor flying up or
/// down ever sorts on the tick. About 90 sorts with the defaults (at most 155), tens to a few
/// hundred milliseconds once.
fn warm_send_orders(limits: Res<'_, StreamingLimits>) {
    let tables = warm_orders(&limits);
    debug!(
        tables,
        half_height = limits.interest.half_height(),
        "nearest-first send orders built"
    );
}

/// [`warm_send_orders`]'s work: returns the shapes built.
fn warm_orders(limits: &StreamingLimits) -> usize {
    let stream = ChunkStream::new(limits);
    let half_height = limits.interest.half_height();
    let mut tables = 0;
    for radius in i32::from(VIEW_DISTANCE_MIN)..=stream.max_view_radius {
        for below in reachable_below(stream.ground_layers) {
            if let Some(interest) =
                Interest::new(radius, half_height).and_then(|i| i.with_below(below))
            {
                let _ = Order::plain(interest);
                tables += 1;
            }
        }
    }
    tables
}

/// Every value [`below_for`] can give with at most `max` layers: the steps, then `max`.
fn reachable_below(max: i32) -> impl Iterator<Item = i32> {
    let max = max.clamp(0, MAX_BELOW);
    (0..)
        .map(|k| k * BELOW_STEP)
        .take_while(move |&below| below < max)
        .chain(std::iter::once(max))
}

/// For every connected client: applies its pending view distance request when its cooldown
/// allows (`ChunkUnload` for what leaves the new retained cylinder, then the `ViewDistance`
/// answer), turns its send order to its player's heading sector (rate limited,
/// [`ChunkStream::follow_heading`]), recentres its stream on its player's chunk (a no-op
/// unless the player changed chunk), sends `ChunkUnload` for what left the retained
/// cylinder, then sends the `ChunkData` its byte budget, its window and what it has not
/// confirmed allow, first in its order (nearest, favouring the heading), up to the first chunk
/// not generated yet. A link cut off ([`ChunkStream::cut_off`]) still follows its player, and
/// is sent nothing. After the intent reader (stage `Intents`), so this frame's acks are counted first, and after
/// `collect_generated`, so chunks generated this frame go out at once. A link without a player yet streams nothing. One
/// server frame is one tick (`add_server_plugins`).
pub(crate) fn stream_chunks(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut ChunkStream,
            &mut MessageSender<WorldToClient>,
            &UnconfirmedBytes,
        ),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<'_, '_, (&SimPos, &ControlledBy, Option<&PlayerInput>)>,
    mut messages: ResMut<'_, ChunkMessages>,
    mut stale: ResMut<'_, StaleChunks>,
    world: Res<'_, VoxelWorld>,
    generation: Res<'_, ChunkGeneration>,
    mut orders: ResMut<'_, SendOrders>,
    sky: Option<Res<'_, ServerSky>>,
) {
    orders.begin_tick();
    for (link, mut stream, _, unconfirmed) in &mut links {
        if stream.follow_unconfirmed(unconfirmed.total(), unconfirmed.span()) {
            // Once per link. Not a disconnection: lightyear 0.31.0 does not reliably
            // disconnect a single client (#1812, barrier X1).
            warn!(
                ?link,
                unconfirmed = unconfirmed.total(),
                messages = unconfirmed.span(),
                "a client confirms nothing it is sent: its world is no longer sent"
            );
        }
        let Some(change) = stream.apply_view_request() else {
            continue;
        };
        if stream.cut_off() {
            continue;
        }
        stream.view_answer = Some(change.chunks);
        debug!(
            ?link,
            view_distance = change.chunks,
            unloaded = change.unload.len(),
            queue = ?stream.chunks.queue_cursor(),
            superseded = stream.superseded_view_requests,
            "view distance applied"
        );
        stream.leave(change.unload);
    }
    for (pos, owner, input) in &players {
        let Ok((link, mut stream, _, _)) = links.get_mut(owner.owner) else {
            continue;
        };
        if let Some(input) = input
            && stream.follow_heading(input.0.yaw, &mut orders)
        {
            debug!(
                ?link,
                sector = stream.chunks.heading_sector(),
                "send order follows the heading"
            );
        }
        let centre = pos.0.block().chunk();
        let ground = sky
            .as_ref()
            .and_then(|sky| sky.ground_near(centre.x, centre.z));
        let (moved, below) = (
            stream.chunks.centre() != Some(centre),
            stream.chunks.interest().below(),
        );
        let unload = stream.follow_player(centre, ground);
        if stream.cut_off() {
            continue;
        }
        if moved || below != stream.chunks.interest().below() {
            debug!(
                ?link,
                ?centre,
                ?ground,
                below = stream.chunks.interest().below(),
                unloaded = unload.len(),
                queue = ?stream.chunks.queue_cursor(),
                "player changed chunk or the cylinder followed the ground"
            );
        }
        stream.leave(unload);
    }
    // The changed chunks the links need are encoded here, once for all of them.
    let mut bytes = CurrentBytes::new(&mut messages, &mut stale, &world);
    for (link, mut stream, mut sender, _) in &mut links {
        for pos in stream.next_unloads() {
            sender.send::<WorldChannel>(WorldToClient::ChunkUnload { pos });
        }
        if let Some(chunks) = stream.view_answer.take() {
            sender.send::<WorldChannel>(WorldToClient::ViewDistance { chunks });
        }
        let next = stream.next_messages(&mut bytes, |pos| generation.not_waited_for(pos));
        if next.is_empty() {
            continue;
        }
        let sent = next.len();
        for message in next {
            sender.send::<WorldChannel>(message);
        }
        debug!(
            ?link,
            sent,
            total_sent = stream.sent,
            total_acked = stream.acked,
            in_flight = stream.chunks.in_flight_len(),
            queue = ?stream.chunks.queue_cursor(),
            budget = stream.budget,
            unconfirmed = stream.unconfirmed,
            "chunks streamed"
        );
    }
}

#[cfg(test)]
mod tests;
