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
// ponytail: the budget is a rate, not the bytes lightyear still holds unacknowledged for the
// link (crate-private in lightyear 0.31.0: `Transport::senders`); gate on those once exposed.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{ChunkPayload, WorldToClient};
use game_sim::SimPos;
use game_voxel::ChunkPos;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::{Availability, ClientChunks, DEFAULT_WINDOW, Interest, MAX_WINDOW};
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
/// A throttled link gets this fraction of the byte budget, and no burst.
pub const THROTTLE_DIVISOR: i64 = 8;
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
}

impl Default for StreamingLimits {
    fn default() -> Self {
        Self {
            interest: Interest::DEFAULT,
            window: DEFAULT_WINDOW,
            bytes_per_tick: DEFAULT_BYTES_PER_TICK,
            burst_bytes: DEFAULT_BURST_BYTES,
            ack_abuse_threshold: DEFAULT_ACK_ABUSE_THRESHOLD,
        }
    }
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
}

impl ChunkStream {
    pub fn new(limits: &StreamingLimits) -> Self {
        let clamp = |v: usize, max: usize| i64::try_from(v.clamp(1, max)).unwrap_or(1);
        let burst_bytes = clamp(limits.burst_bytes, MAX_BURST_BYTES);
        Self {
            chunks: ClientChunks::new(limits.interest, limits.window.min(MAX_WINDOW)),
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
        }
    }

    pub fn chunks(&self) -> &ClientChunks {
        &self.chunks
    }

    pub(crate) fn chunks_mut(&mut self) -> &mut ClientChunks {
        &mut self.chunks
    }

    /// Whether the client has chunk `pos` or is receiving it: changes of `pos` go to it.
    pub fn holds(&self, pos: ChunkPos) -> bool {
        self.chunks.holds(pos)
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

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<StreamingLimits>()
        .add_systems(Update, stream_chunks.after(crate::edit::handle_intents));
}

/// For every connected client: recentres its stream on its player's chunk (a no-op unless the
/// player changed chunk), sends `ChunkUnload` for what left the retained cylinder, then sends
/// the `ChunkData` its byte budget and window allow, nearest first, up to the first chunk not
/// generated yet. After `handle_intents`, so this frame's acks are counted first, and after
/// `collect_generated`, so chunks generated this frame go out at once. A link without a player yet streams nothing. One
/// server frame is one tick (`add_server_plugins`).
pub(crate) fn stream_chunks(
    mut links: Query<
        '_,
        '_,
        (Entity, &mut ChunkStream, &mut MessageSender<WorldToClient>),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<'_, '_, (&SimPos, &ControlledBy)>,
    messages: Res<'_, ChunkMessages>,
    generation: Res<'_, ChunkGeneration>,
) {
    for (pos, owner) in &players {
        let Ok((link, mut stream, mut sender)) = links.get_mut(owner.owner) else {
            continue;
        };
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
            queued = stream.chunks.queued_len(),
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
            queued = stream.chunks.queued_len(),
            budget = stream.budget,
            "chunks streamed"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use game_protocol::EncodedChunk;
    use game_voxel::{BlockId, ChunkRevision, ChunkStorage, LocalPos};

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
        });
        assert_eq!(stream.chunks().window(), MAX_WINDOW);
        assert_eq!(stream.bytes_per_tick, MAX_BYTES_PER_TICK as i64);
        assert_eq!((stream.burst_bytes, stream.ack_abuse_threshold), (1, 1));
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
}
