//! The Bevy side of chunk streaming (step S2): each connected client's [`ChunkStream`] follows
//! its player's chunk, sends the queued chunks from the cache, unloads what leaves the retained
//! cylinder, and frees window slots on `ChunkAck`.
//!
//! Two bounds gate every `ChunkData`:
//! - the in-flight window, freed by the client's `ChunkAck`: a flow-control **hint**, since a
//!   modified client can acknowledge what it never received;
//! - a per-link byte budget (token bucket refilled every server tick, capped by a burst), which
//!   depends on nothing the client says: the real bound on what the server queues for a link.
//!
//! A link whose excess or dropped acks pass a threshold is throttled (its budget divided).
//!
//! View distance (ADR 0014, amendment of 2026-12-10): a link's cylinder radius is the
//! server's `streaming_radius` until its client sends `SetViewDistance`; each request is
//! clamped to the protocol's range, capped by [`StreamingLimits::max_view_radius`] and
//! applied at most once per [`StreamingLimits::view_cooldown_ticks`] (a later request replaces
//! the pending one), then answered with `WorldToClient::ViewDistance`. Only that link's
//! cylinder changes; the window, the byte budget and the generation caps stay as they are.
// ponytail: the budget is a rate, not the bytes lightyear still holds unacknowledged for the
// link (crate-private in lightyear 0.31.0: `Transport::senders`); gate on those once exposed.

use std::ops::RangeInclusive;

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{ChunkPayload, VIEW_DISTANCE_MAX, VIEW_DISTANCE_MIN, WorldToClient};
use game_sim::{PlayerInput, SimPos};
use game_voxel::ChunkPos;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::order::{Order, ViewTables};
use super::{
    Availability, ClientChunks, DEFAULT_WINDOW, Interest, MAX_STREAMING_RADIUS, MAX_WINDOW,
};
use crate::world::{ChunkGeneration, ChunkMessages};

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
pub const THROTTLE_DIVISOR: i64 = 8;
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
        }
    }
}

/// A view distance change [`ChunkStream::apply_view_request`] just applied: what to send.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ViewChange {
    /// The radius now streamed, for `WorldToClient::ViewDistance`.
    pub chunks: u8,
    /// The chunks to unload first (`ChunkUnload`), sorted.
    pub unload: Vec<ChunkPos>,
}

/// Bytes a `WorldToClient` message counts against the budget.
pub fn message_cost(message: &WorldToClient) -> usize {
    match message {
        WorldToClient::ChunkData {
            payload: ChunkPayload::Encoded(bytes),
            ..
        } => MESSAGE_OVERHEAD + bytes.as_bytes().len(),
        _ => MESSAGE_OVERHEAD,
    }
}

/// Server, on each connected client's link entity: what it has, receives and still needs
/// ([`ClientChunks`]), its byte budget and its ack counters. Inserted when the client connects.
#[derive(Component, Clone, Debug)]
pub struct ChunkStream {
    chunks: ClientChunks,
    bytes_per_tick: i64,
    burst_bytes: i64,
    ack_abuse_threshold: u32,
    /// Bytes the link may still be sent; may go below zero by at most one message (a chunk
    /// is never split), which the next refills pay back.
    budget: i64,
    throttled: bool,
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
            throttled: false,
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
        }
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

    /// Whether the client has chunk `pos` or is receiving it: changes of `pos` go to it.
    pub fn holds(&self, pos: ChunkPos) -> bool {
        self.chunks.holds(pos)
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
    pub fn apply_view_request(&mut self) -> Option<ViewChange> {
        self.view_cooldown_left = self.view_cooldown_left.saturating_sub(1);
        if self.view_cooldown_left > 0 {
            return None;
        }
        let requested = self.pending_view.take()?;
        self.view_cooldown_left = self.view_cooldown_ticks;
        let current = self.chunks.interest();
        let radius = i32::from(requested).min(self.max_view_radius);
        // Valid by construction (both bounds are checked in `new`); never panic on it anyway.
        let interest = Interest::new(radius, current.half_height()).unwrap_or(current);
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
        if !self.throttled && abuse >= self.ack_abuse_threshold {
            self.throttled = true;
            self.budget = self.budget.min(self.refill());
            return true;
        }
        false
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
    /// first, while the budget is positive and the window has room. A queued chunk not in the
    /// cache is waited for (not generated yet), unless `missing` says the server will never
    /// have it. Returns the messages to send, in order.
    pub fn next_messages(
        &mut self,
        messages: &ChunkMessages,
        missing: impl Fn(ChunkPos) -> bool,
    ) -> Vec<WorldToClient> {
        let availability = |pos| match messages.revision(pos) {
            Some(revision) => Availability::Ready(revision),
            None if missing(pos) => Availability::Missing,
            None => Availability::Pending,
        };
        let refill = self.refill();
        let cap = if self.throttled {
            refill
        } else {
            self.burst_bytes
        };
        self.budget = self.budget.saturating_add(refill).min(cap);
        let mut out = Vec::new();
        while self.budget > 0 {
            let Some((pos, _)) = self.chunks.take_next(1, &availability).pop() else {
                break;
            };
            // Present: `take_next` only returns chunks `availability` found in the same cache.
            // If not, the slot stays taken until an ack that will never come: say so loudly.
            let Some(message) = messages.0.get(&pos) else {
                error!(?pos, "chunk in flight missing from the cache");
                continue;
            };
            let cost = message_cost(message);
            self.budget = self
                .budget
                .saturating_sub(i64::try_from(cost).unwrap_or(i64::MAX));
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
                .after(crate::intents::handle_intents)
                .run_if(crate::shutdown::running),
        );
}

/// Builds, before the first tick, the nearest-first order of every cylinder a client can
/// reach (`2..=` the view distance cap, at the server's half-height), so no view distance
/// request ever sorts on the tick. About 30 sorts at most, tens of milliseconds once.
fn warm_send_orders(limits: Res<'_, StreamingLimits>) {
    let stream = ChunkStream::new(&limits);
    let half_height = limits.interest.half_height();
    let mut tables = 0;
    for radius in i32::from(VIEW_DISTANCE_MIN)..=stream.max_view_radius {
        if let Some(interest) = Interest::new(radius, half_height) {
            let _ = Order::plain(interest);
            tables += 1;
        }
    }
    debug!(tables, half_height, "nearest-first send orders built");
}

/// For every connected client: applies its pending view distance request when its cooldown
/// allows (`ChunkUnload` for what leaves the new retained cylinder, then the `ViewDistance`
/// answer), turns its send order to its player's heading sector (rate limited,
/// [`ChunkStream::follow_heading`]), recentres its stream on its player's chunk (a no-op
/// unless the player changed chunk), sends `ChunkUnload` for what left the retained
/// cylinder, then sends the `ChunkData` its byte budget and window allow, first in its order
/// (nearest, favouring the heading), up to the first chunk not generated yet. After `handle_intents`, so this frame's acks are counted first, and after
/// `collect_generated`, so chunks generated this frame go out at once. A link without a player yet streams nothing. One
/// server frame is one tick (`add_server_plugins`).
pub(crate) fn stream_chunks(
    mut links: Query<
        '_,
        '_,
        (Entity, &mut ChunkStream, &mut MessageSender<WorldToClient>),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<'_, '_, (&SimPos, &ControlledBy, Option<&PlayerInput>)>,
    messages: Res<'_, ChunkMessages>,
    generation: Res<'_, ChunkGeneration>,
    mut orders: ResMut<'_, SendOrders>,
) {
    orders.begin_tick();
    for (link, mut stream, mut sender) in &mut links {
        let Some(change) = stream.apply_view_request() else {
            continue;
        };
        for &pos in &change.unload {
            sender.send::<WorldChannel>(WorldToClient::ChunkUnload { pos });
        }
        sender.send::<WorldChannel>(WorldToClient::ViewDistance {
            chunks: change.chunks,
        });
        debug!(
            ?link,
            view_distance = change.chunks,
            unloaded = change.unload.len(),
            queue = ?stream.chunks.queue_cursor(),
            superseded = stream.superseded_view_requests,
            "view distance applied"
        );
    }
    for (pos, owner, input) in &players {
        let Ok((link, mut stream, mut sender)) = links.get_mut(owner.owner) else {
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
        if stream.chunks.centre() == Some(centre) {
            continue;
        }
        let unload = stream.chunks.set_centre(centre);
        for &pos in &unload {
            sender.send::<WorldChannel>(WorldToClient::ChunkUnload { pos });
        }
        debug!(
            ?link,
            ?centre,
            unloaded = unload.len(),
            queue = ?stream.chunks.queue_cursor(),
            "player changed chunk"
        );
    }
    for (link, mut stream, mut sender) in &mut links {
        let next = stream.next_messages(&messages, |pos| generation.missing(pos));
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
            "chunks streamed"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use game_protocol::EncodedChunk;
    use game_voxel::{BlockId, ChunkRevision, ChunkStorage, LocalPos};

    use crate::streaming::MAX_VIEW_TABLE_BUILDS_PER_TICK;

    fn limits(window: usize) -> StreamingLimits {
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            window,
            ..StreamingLimits::default()
        }
    }

    fn stream(window: usize) -> ChunkStream {
        let mut stream = ChunkStream::new(&limits(window));
        stream.chunks.set_centre(ChunkPos::new(0, 0, 0));
        stream
    }

    /// Every chunk of the cylinder around the origin as an encoded (paletted) chunk.
    fn encoded_cache() -> ChunkMessages {
        let mut chunk = ChunkStorage::default();
        chunk.set(LocalPos::new(1, 2, 3).unwrap(), BlockId(1));
        let bytes = EncodedChunk::try_from(chunk.encode()).unwrap();
        let cache = Interest::new(2, 1)
            .unwrap()
            .wanted(ChunkPos::new(0, 0, 0))
            .into_iter()
            .map(|pos| {
                let message = WorldToClient::ChunkData {
                    pos,
                    revision: ChunkRevision(0),
                    payload: ChunkPayload::Encoded(bytes.clone()),
                };
                (pos, message)
            })
            .collect::<BTreeMap<_, _>>();
        ChunkMessages(cache)
    }

    #[test]
    fn an_ack_frees_at_most_the_chunks_in_flight() {
        let mut stream = stream(4);
        assert_eq!(
            stream
                .chunks
                .take_next(usize::MAX, |_| Availability::Ready(ChunkRevision(0)))
                .len(),
            4
        );
        stream.ack(3, 0);
        assert_eq!((stream.acked, stream.excess_acks), (3, 0));
        assert_eq!(stream.chunks().in_flight_len(), 1);
        // 1 in flight: 999 of this ack are excess, ignored.
        stream.ack(1000, 1);
        assert_eq!((stream.acked, stream.excess_acks), (4, 999));
        assert_eq!(stream.chunks().in_flight_len(), 0);
        // An empty ack is invalid too.
        stream.ack(0, 2);
        assert_eq!(stream.excess_acks, 1000);
    }

    #[test]
    fn acks_past_the_window_in_one_frame_are_dropped() {
        let mut stream = stream(2);
        stream
            .chunks
            .take_next(usize::MAX, |_| Availability::Ready(ChunkRevision(0)));
        for nth in 0..5 {
            stream.ack(1, nth);
        }
        assert_eq!(stream.dropped_acks, 3, "window of 2: 2 acks read per frame");
        assert_eq!(stream.acked, 2);
        assert_eq!(stream.excess_acks, 0);
    }

    #[test]
    fn settings_are_clamped_to_the_code_ceilings() {
        let stream = ChunkStream::new(&StreamingLimits {
            interest: Interest::DEFAULT,
            window: usize::MAX,
            bytes_per_tick: usize::MAX,
            burst_bytes: 0,
            ack_abuse_threshold: 0,
            max_view_radius: Some(i32::MAX),
            view_cooldown_ticks: u32::MAX,
            view_bonus: u8::MAX,
        });
        assert_eq!(stream.chunks().window(), MAX_WINDOW);
        assert_eq!(stream.bytes_per_tick, MAX_BYTES_PER_TICK as i64);
        assert_eq!((stream.burst_bytes, stream.ack_abuse_threshold), (1, 1));
        assert_eq!(
            (stream.max_view_radius, stream.view_cooldown_ticks),
            (MAX_STREAMING_RADIUS, MAX_VIEW_COOLDOWN_TICKS)
        );
        let low = ChunkStream::new(&StreamingLimits {
            max_view_radius: Some(i32::MIN),
            view_cooldown_ticks: 0,
            ..StreamingLimits::default()
        });
        assert_eq!((low.max_view_radius, low.view_cooldown_ticks), (2, 1));
        // No explicit cap: the cylinder's own radius (the dedicated server's rule).
        let dedicated = ChunkStream::new(&StreamingLimits {
            interest: Interest::new(5, 2).unwrap(),
            ..StreamingLimits::default()
        });
        assert_eq!(dedicated.max_view_radius, 5);
    }

    /// A stream with the view radius capped at `max` and a cooldown of `cooldown` ticks,
    /// centred on the origin with the default cylinder (radius 8).
    fn view_stream(max: i32, cooldown: u32) -> ChunkStream {
        let mut stream = ChunkStream::new(&StreamingLimits {
            max_view_radius: Some(max),
            view_cooldown_ticks: cooldown,
            ..StreamingLimits::default()
        });
        stream.chunks.set_centre(ChunkPos::new(0, 0, 0));
        stream
    }

    #[test]
    fn a_client_that_never_asks_keeps_the_server_radius() {
        let mut stream = view_stream(16, 5);
        assert_eq!(stream.view_radius(), Interest::DEFAULT.radius());
        for _ in 0..10 {
            assert_eq!(stream.apply_view_request(), None);
        }
        assert_eq!(stream.view_radius(), Interest::DEFAULT.radius());
    }

    #[test]
    fn a_request_is_capped_by_the_server_maximum() {
        let mut stream = view_stream(12, 5);
        stream.request_view(24);
        let change = stream.apply_view_request().unwrap();
        assert_eq!(change.chunks, 12, "the server's cap wins");
        assert!(change.unload.is_empty(), "growing unloads nothing");
        assert_eq!(stream.view_radius(), 12);
        assert_eq!(stream.chunks().interest().half_height(), 4, "unchanged");
        assert_eq!(stream.clamped_view_requests, 0, "24 is in range");
    }

    #[test]
    fn out_of_range_requests_are_clamped_and_counted() {
        let mut stream = view_stream(MAX_STREAMING_RADIUS, 1);
        for (asked, granted) in [(0, 2), (1, 2), (255, 32), (33, 32), (2, 2), (32, 32)] {
            stream.request_view(asked);
            let change = stream.apply_view_request().unwrap();
            assert_eq!(change.chunks, granted, "asked {asked}");
            assert_eq!(stream.view_radius(), i32::from(granted));
        }
        assert_eq!(stream.clamped_view_requests, 4);
        assert_eq!(stream.view_requests, 6);
    }

    /// At most one change per cooldown; requests in between replace the pending one (the
    /// latest wins, each replaced one is counted), and the pending one is applied as soon
    /// as the cooldown runs out.
    #[test]
    fn view_requests_are_rate_limited_and_the_latest_wins() {
        let mut stream = view_stream(MAX_STREAMING_RADIUS, 4);
        stream.request_view(10);
        assert_eq!(stream.apply_view_request().unwrap().chunks, 10, "at once");
        for chunks in [11, 12, 13] {
            stream.request_view(chunks);
        }
        let mut applied = Vec::new();
        for tick in 1..=8 {
            if let Some(change) = stream.apply_view_request() {
                applied.push((tick, change.chunks));
            }
        }
        assert_eq!(
            applied,
            [(4, 13)],
            "one change, 4 ticks after the previous one"
        );
        assert_eq!(stream.superseded_view_requests, 2);
        assert_eq!(stream.view_requests, 4);
        // A flood: one rebuild per cooldown, whatever the count.
        let mut changes = 0;
        for _ in 0..40 {
            for chunks in [3, 30] {
                stream.request_view(chunks);
            }
            changes += usize::from(stream.apply_view_request().is_some());
        }
        assert_eq!(changes, 10);
    }

    /// Same radius: still answered (the client waits for it), nothing unloaded or queued.
    #[test]
    fn the_same_radius_is_answered_without_work() {
        let mut stream = view_stream(16, 1);
        let queued = stream.chunks().queued_len();
        stream.request_view(8);
        assert_eq!(
            stream.apply_view_request(),
            Some(ViewChange {
                chunks: 8,
                unload: Vec::new()
            })
        );
        assert_eq!(stream.chunks().queued_len(), queued);
    }

    /// Shrinking a link that holds its whole cylinder unloads exactly the chunks outside the
    /// new retained cylinder.
    #[test]
    fn shrinking_unloads_outside_the_new_retained_cylinder() {
        let mut stream = view_stream(16, 1);
        let origin = ChunkPos::new(0, 0, 0);
        while !stream
            .chunks
            .take_next(usize::MAX, |_| Availability::Ready(ChunkRevision(0)))
            .is_empty()
        {
            let in_flight = u16::try_from(stream.chunks().in_flight_len()).unwrap();
            stream.chunks.ack(in_flight);
        }
        stream.request_view(3);
        let change = stream.apply_view_request().unwrap();
        assert_eq!(change.chunks, 3);
        let small = Interest::new(3, 4).unwrap();
        let expected: BTreeSet<_> = Interest::DEFAULT
            .wanted(origin)
            .into_iter()
            .filter(|&p| !small.retained().contains(origin, p))
            .collect();
        assert_eq!(change.unload, expected.into_iter().collect::<Vec<_>>());
        assert!(change.unload.iter().all(|&p| !stream.holds(p)));
    }

    /// A client that acknowledges everything at once (whether it received it or not) frees
    /// the window every tick: the byte budget still bounds what each tick sends.
    #[test]
    fn instant_acks_never_get_more_than_the_byte_budget() {
        let cache = encoded_cache();
        let cost = message_cost(cache.0.values().next().unwrap()) as i64;
        let rate = 3 * cost;
        let mut stream = ChunkStream::new(&StreamingLimits {
            bytes_per_tick: usize::try_from(rate).unwrap(),
            burst_bytes: usize::try_from(5 * cost).unwrap(),
            ..limits(MAX_WINDOW)
        });
        stream.chunks.set_centre(ChunkPos::new(0, 0, 0));
        let mut sent_per_tick = Vec::new();
        loop {
            let sent = stream.next_messages(&cache, |_| false);
            if sent.is_empty() {
                break;
            }
            sent_per_tick.push(sent.len() as i64 * cost);
            let in_flight = u16::try_from(stream.chunks().in_flight_len()).unwrap();
            assert!(!stream.ack(in_flight, 0), "exact acks are not abuse");
        }
        assert!(sent_per_tick.len() > 3, "{sent_per_tick:?}");
        // First tick: the saved burst; then never more than the refill plus one message of
        // overdraft, and on average the refill.
        assert!(sent_per_tick[0] <= 5 * cost + cost);
        for &bytes in &sent_per_tick[1..] {
            assert!(bytes <= rate + cost, "{bytes} > {rate} + {cost}");
        }
        let total: i64 = sent_per_tick.iter().sum();
        assert!(total <= 5 * cost + rate * sent_per_tick.len() as i64 + cost);
        assert_eq!(stream.sent_bytes, total as u64);
    }

    #[test]
    fn abusive_acks_throttle_the_link() {
        let cache = encoded_cache();
        let cost = message_cost(cache.0.values().next().unwrap()) as i64;
        let rate = 16 * cost;
        let mut stream = ChunkStream::new(&StreamingLimits {
            bytes_per_tick: usize::try_from(rate).unwrap(),
            burst_bytes: usize::try_from(rate).unwrap(),
            ack_abuse_threshold: 10,
            ..limits(MAX_WINDOW)
        });
        stream.chunks.set_centre(ChunkPos::new(0, 0, 0));
        assert_eq!(stream.next_messages(&cache, |_| false).len(), 16);
        // 16 in flight: 9 excess, under the threshold.
        assert!(!stream.ack(25, 0));
        assert!(!stream.throttled());
        // One more excess ack: throttled, once.
        assert!(stream.ack(1, 1));
        assert!(stream.throttled());
        assert!(!stream.ack(0, 2), "already throttled");
        // From now on, a tick sends at most an eighth of the budget (plus one message).
        for _ in 0..3 {
            let sent = stream.next_messages(&cache, |_| false).len() as i64;
            assert!(sent * cost <= rate / THROTTLE_DIVISOR + cost, "{sent}");
        }
    }

    /// The send order follows the heading at once, then at most once per cooldown however
    /// fast the yaw swings (a client spinning it every tick restarts the walk 1 tick in 4
    /// here), and a link without a view bonus ignores it.
    #[test]
    fn the_heading_is_followed_at_a_bounded_rate() {
        let mut tables = ViewTables::default();
        let mut stream = view_stream(16, 4);
        assert!(stream.follow_heading(0, &mut tables), "at once");
        assert_eq!(stream.chunks().heading_sector(), Some(0));
        let mut changes = 0;
        for tick in 0..40_u16 {
            tables.begin_tick();
            // Spinning two sectors per tick: another sector every tick.
            changes += usize::from(stream.follow_heading(tick.wrapping_mul(8192), &mut tables));
        }
        assert_eq!(changes, 10, "one change per 4 ticks");
        assert_eq!(stream.heading_changes, 11);

        let mut plain = ChunkStream::new(&StreamingLimits {
            view_bonus: 0,
            ..limits(4)
        });
        plain.chunks.set_centre(ChunkPos::new(0, 0, 0));
        assert!(!plain.follow_heading(32_768, &mut tables));
        assert_eq!(plain.chunks().heading_sector(), None);
    }

    /// INV-02 against the client-chosen parts of a table's key (security review of stage 6):
    /// 40 links at the largest cylinder, each changing its view distance and spinning its yaw
    /// every tick, never make the server build more tables per tick, nor hold more table
    /// memory, than the caps (pinned tables included); and the same inputs give the same
    /// orders (deterministic).
    #[test]
    fn wiggling_links_never_exceed_the_table_caps() {
        fn run() -> Vec<(Option<u8>, i32, Option<ChunkPos>)> {
            // A small memory cap, so it is reached: 6 tables at radius 32, half-height 4.
            let cap = 6 * Order::plain(Interest::new(32, 4).unwrap()).entries() * 3;
            let mut tables = ViewTables::with_caps(MAX_VIEW_TABLE_BUILDS_PER_TICK, cap);
            let mut streams: Vec<ChunkStream> = (0..40)
                .map(|i| {
                    let mut stream = ChunkStream::new(&StreamingLimits {
                        max_view_radius: Some(MAX_STREAMING_RADIUS),
                        view_cooldown_ticks: 2,
                        ..StreamingLimits::default()
                    });
                    stream.chunks.set_centre(ChunkPos::new(i, 0, -i));
                    stream
                })
                .collect();
            for tick in 0..60_u16 {
                tables.begin_tick();
                for (i, stream) in (0_u16..).zip(&mut streams) {
                    let radius = 2 + u8::try_from((tick + i) % 31).unwrap();
                    stream.request_view(radius);
                    stream.apply_view_request();
                    let yaw = tick.wrapping_mul(7919).wrapping_add(i.wrapping_mul(4099));
                    stream.follow_heading(yaw, &mut tables);
                    assert!(tables.builds_this_tick() <= MAX_VIEW_TABLE_BUILDS_PER_TICK);
                    assert!(tables.bytes() <= cap, "{} > {cap}", tables.bytes());
                }
            }
            assert!(tables.refused > 0, "the caps were reached");
            assert!(tables.builds <= 60, "at most one build per tick");
            streams
                .iter()
                .map(|s| {
                    let chunks = s.chunks();
                    (
                        chunks.heading_sector(),
                        s.view_radius(),
                        chunks.next_queued(),
                    )
                })
                .collect()
        }
        assert_eq!(run(), run(), "deterministic");
    }
}
