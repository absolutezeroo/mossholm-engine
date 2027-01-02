//! The Bevy side of chunk streaming: each connected client's [`ChunkStream`] follows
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

mod limits;
mod systems;

use std::collections::VecDeque;

use bevy::prelude::*;
use game_net::{MAX_UNCONFIRMED_SPAN, MAX_UNCONFIRMED_UPDATES, UnconfirmedBytes};
use game_protocol::{ChunkPayload, VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN, WorldToClient};
use game_voxel::ChunkPos;

use super::interest::MAX_BELOW;
use super::order::ViewTables;
use super::{Availability, ChunkBytes, ClientChunks, MAX_STREAMING_RADIUS, MAX_WINDOW};
use crate::realm::{InRealm, LandShown};

pub use limits::{
    ACK_ABUSE_THRESHOLD_RANGE, DEFAULT_ACK_ABUSE_THRESHOLD, DEFAULT_BURST_BYTES,
    DEFAULT_BYTES_PER_TICK, DEFAULT_GROUND_LAYERS, DEFAULT_VIEW_BONUS, DEFAULT_VIEW_COOLDOWN_TICKS,
    MAX_BURST_BYTES, MAX_BYTES_PER_TICK, MAX_VIEW_COOLDOWN_TICKS, StreamingLimits,
};
pub(crate) use systems::{SendOrders, plugin};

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
/// What the rows of a screen may leave unconfirmed past [`ChunkStream::max_unconfirmed`], where the chunks stop: well
/// under [`CUT_OFF_SLACK`], so that they never have a link cut off.
const ROWS_SLACK: i64 = CUT_OFF_SLACK / 4;
/// Bytes of rows a link may be sent in a tick however small its budget: some for each list of a screen.
const LEAST_ROWS: i64 = 1_200;

/// The layers below a cylinder change by steps of this many: fewer shapes (send orders),
/// at most this many layers sent beyond the ground.
pub const BELOW_STEP: i32 = 4;
/// Bytes counted for a message on top of its chunk bytes (variant, position, revision,
/// lengths, lightyear's headers): a uniform chunk is not free.
const MESSAGE_OVERHEAD: usize = 32;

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
/// its encoded second and fluid layers, with the runs of its biomes (a layer the budget did not count would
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
            biomes,
            ..
        } => {
            let layers = [parts, fluids].into_iter().flatten();
            let layers = layers.map(encoded).sum::<usize>();
            MESSAGE_OVERHEAD + encoded(payload) + layers + biomes.heap_bytes()
        }
        _ => MESSAGE_OVERHEAD,
    }
}

/// Server, on each connected client's link entity: what it has, receives and still needs
/// ([`ClientChunks`]), its byte budget and its ack counters. Inserted when the client connects. Its chunks
/// are those of one realm, the one the client is shown ([`InRealm`]): it goes to another as a new stream, put in
/// together with its realm, so that what it held is given back to the one it leaves ([`super::ChunkHolders`]).
#[derive(Component, Clone, Debug)]
#[require(UnconfirmedBytes, InRealm, LandShown)]
pub struct ChunkStream {
    chunks: ClientChunks,
    bytes_per_tick: i64,
    burst_bytes: i64,
    ack_abuse_threshold: u32,
    /// Bytes the link may still be sent; may go below zero by at most one message (a chunk
    /// is never split), which the next refills pay back.
    pub(crate) budget: i64,
    /// Bytes the client's packets have not acknowledged: this tick's count
    /// ([`Self::follow_unconfirmed`]), then what was sent since.
    pub(crate) unconfirmed: i64,
    cut_off: bool,
    throttled: bool,
    /// The last [`Self::follow_unconfirmed`]'s span.
    unconfirmed_span: usize,
    /// Chunks the client still has and the stream no longer counts as its own: their
    /// `ChunkUnload`s to send, in order. At most what the client holds: no chunk is sent before
    /// all of them.
    leaving: VecDeque<ChunkPos>,
    /// The view distance to answer, after this tick's unloads.
    pub(crate) view_answer: Option<u8>,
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
    /// Its client is shown a land its player just came to, and not all of it is asked of the generation yet.
    arriving: bool,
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
            arriving: false,
        }
    }

    /// The stream of the land the client is shown next, which holds nothing of it: the view it asked for, its bounds and
    /// what it owes of them stay, being those of the link.
    pub(crate) fn of_next_land(&self) -> Self {
        let (interest, window) = (self.chunks.interest(), self.chunks.window());
        Self {
            chunks: ClientChunks::new(interest, window).with_view_bonus(self.chunks.view_bonus()),
            leaving: VecDeque::new(),
            heading_cooldown_left: 0,
            ground_cooldown_left: 0,
            arriving: true,
            ..self.clone()
        }
    }

    /// Whether its player came to this land and is still to be given all it sees of it for the first time: that waits behind
    /// what the others walk to (`world::spawn_generation`).
    pub(crate) const fn is_arriving(&self) -> bool {
        self.arriving
    }

    /// All that its player sees from where it came was asked for.
    pub(crate) fn has_arrived(&mut self) {
        self.arriving = false;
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
        !bearable && self.cut()
    }

    /// The same tick: `updates` of the replication's messages are not confirmed
    /// ([`UnconfirmedBytes::updates`]). From [`MAX_UNCONFIRMED_UPDATES`], the link is cut off.
    /// Returns whether it just was.
    pub(crate) fn follow_updates(&mut self, updates: usize) -> bool {
        updates >= MAX_UNCONFIRMED_UPDATES && self.cut()
    }

    /// Cuts the link off. Returns whether it was not.
    fn cut(&mut self) -> bool {
        if self.cut_off {
            return false;
        }
        self.cut_off = true;
        self.leaving = VecDeque::new();
        self.view_answer = None;
        true
    }

    /// `chunks` left the stream: the client is to be told ([`Self::next_unloads`]).
    pub(crate) fn leave(&mut self, chunks: Vec<ChunkPos>) {
        if !self.cut_off {
            self.leaving.extend(chunks);
        }
    }

    /// The unloads to send this tick, in order: what keeps the messages not confirmed within half
    /// of [`MAX_UNCONFIRMED_SPAN`]. A client may hold more chunks than that whole span, and one
    /// teleport unloads them all: sent at once, they cut an honest link off. The other half is
    /// left to what cannot wait (changes, answers).
    pub(crate) fn next_unloads(&mut self) -> std::collections::vec_deque::Drain<'_, ChunkPos> {
        let room = (MAX_UNCONFIRMED_SPAN / 2).saturating_sub(self.unconfirmed_span);
        self.leaving.drain(..room.min(self.leaving.len()))
    }

    /// Whether the link was cut off for what it never confirmed: it is sent nothing more on the
    /// world and far channels, and the next tick refuses it (`joining::pre_game::run_pre_game`),
    /// which takes this stream with it. Every sender on these channels asks here (or
    /// [`Self::holds`]): it may run in between. The chunks stop long before, so only the changes around a
    /// client that confirms nothing and the answers to what it asks lead here, and dropping some
    /// of them would leave it with a wrong world.
    pub fn cut_off(&self) -> bool {
        self.cut_off
    }

    /// The horizontal radius, in chunks, streamed to this link now.
    pub fn view_radius(&self) -> i32 {
        self.chunks.interest().radius()
    }

    /// How far, in chunks, this link's client can draw the chunks it is sent.
    pub fn drawn_radius(&self) -> i32 {
        self.chunks.interest().drawn().radius()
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

    /// Bytes of the rows of a screen that the link may be sent this tick, which are then spent as any other. They do not
    /// wait for the chunks: those use the whole budget, or all that may be unconfirmed, for as long as some are left to
    /// send. Half of what a tick adds at most, so that the chunks go on too.
    pub(crate) fn rows_left(&self) -> i64 {
        if self.cut_off {
            return 0;
        }
        let unconfirmed = self.max_unconfirmed().saturating_add(ROWS_SLACK);
        (self.refill() / 2)
            .max(LEAST_ROWS)
            .min(unconfirmed.saturating_sub(self.unconfirmed))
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

#[cfg(test)]
mod tests;
