//! The Bevy side of chunk streaming (step S2): each connected client's [`ChunkStream`] follows
//! its player's chunk, sends the queued chunks from the cache within the in-flight window,
//! unloads what leaves the retained cylinder, and frees window slots on `ChunkAck`.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::WorldToClient;
use game_sim::SimPos;
use game_voxel::ChunkPos;
use lightyear::prelude::server::ClientOf;
use lightyear::prelude::{Connected, ControlledBy, MessageSender};

use super::{ClientChunks, DEFAULT_WINDOW, Interest, MAX_WINDOW};
use crate::world::ChunkMessages;

/// The streaming settings, from the server configuration (`ServerConfig::streaming_limits`).
/// Each connection's [`ChunkStream`] copies them when the client connects.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct StreamingLimits {
    pub interest: Interest,
    /// Chunks in flight per client, clamped to `1..=MAX_WINDOW`.
    pub window: usize,
}

impl Default for StreamingLimits {
    fn default() -> Self {
        Self {
            interest: Interest::DEFAULT,
            window: DEFAULT_WINDOW,
        }
    }
}

/// Server, on each connected client's link entity: what it has, receives and still needs
/// ([`ClientChunks`]), and its ack counters. Inserted when the client connects.
#[derive(Component, Clone, Debug)]
pub struct ChunkStream {
    chunks: ClientChunks,
    /// `ChunkData` sent so far.
    pub sent: u32,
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
        Self {
            chunks: ClientChunks::new(limits.interest, limits.window.min(MAX_WINDOW)),
            sent: 0,
            acked: 0,
            excess_acks: 0,
            dropped_acks: 0,
        }
    }

    pub fn chunks(&self) -> &ClientChunks {
        &self.chunks
    }

    #[cfg(test)]
    pub(crate) fn chunks_mut(&mut self) -> &mut ClientChunks {
        &mut self.chunks
    }

    /// Whether the client has chunk `pos` or is receiving it: changes of `pos` go to it.
    pub fn holds(&self, pos: ChunkPos) -> bool {
        self.chunks.holds(pos)
    }

    /// Handles a `ChunkAck { count }`, the `nth` (from 0) read from this client this frame.
    ///
    /// Bounded work whatever the client sends: at most [`ClientChunks::window`] acks are read
    /// per frame (each honest ack covers at least one chunk sent in an earlier frame, so an
    /// honest client never sends more), and an ack never frees more than the chunks in
    /// flight; the rest is counted and ignored.
    pub fn ack(&mut self, count: u16, nth: usize) {
        if nth >= self.chunks.window() {
            self.dropped_acks = self.dropped_acks.saturating_add(1);
            return;
        }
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
}

pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<StreamingLimits>()
        .add_systems(Update, stream_chunks.after(crate::edit::handle_intents));
}

/// For every connected client: recentres its stream on its player's chunk (a no-op unless the
/// player changed chunk), sends `ChunkUnload` for what left the retained cylinder, then fills
/// the window with `ChunkData` from the cache, nearest first. After `handle_intents`, so this
/// frame's acks are counted first. A link without a player yet streams nothing.
fn stream_chunks(
    mut links: Query<
        '_,
        '_,
        (Entity, &mut ChunkStream, &mut MessageSender<WorldToClient>),
        (With<ClientOf>, With<Connected>),
    >,
    players: Query<'_, '_, (&SimPos, &ControlledBy)>,
    messages: Res<'_, ChunkMessages>,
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
        let window = stream.chunks.window();
        let next = stream
            .chunks
            .take_next(window, |pos| messages.revision(pos));
        if next.is_empty() {
            continue;
        }
        for (pos, _) in &next {
            // Present: `take_next` only returns chunks `revision` found in the same cache. If
            // not, the slot stays taken until an ack that will never come: say so loudly.
            match messages.0.get(pos) {
                Some(message) => sender.send::<WorldChannel>(message.clone()),
                None => error!(?link, ?pos, "chunk in flight missing from the cache"),
            }
        }
        let count = u32::try_from(next.len()).unwrap_or(u32::MAX);
        stream.sent = stream.sent.saturating_add(count);
        debug!(
            ?link,
            sent = next.len(),
            total_sent = stream.sent,
            total_acked = stream.acked,
            in_flight = stream.chunks.in_flight_len(),
            queued = stream.chunks.queued_len(),
            "chunks streamed"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use game_voxel::ChunkRevision;

    fn stream(window: usize) -> ChunkStream {
        let mut stream = ChunkStream::new(&StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            window,
        });
        stream.chunks.set_centre(ChunkPos::new(0, 0, 0));
        stream
    }

    #[test]
    fn an_ack_frees_at_most_the_chunks_in_flight() {
        let mut stream = stream(4);
        assert_eq!(
            stream
                .chunks
                .take_next(usize::MAX, |_| Some(ChunkRevision(0)))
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
            .take_next(usize::MAX, |_| Some(ChunkRevision(0)));
        for nth in 0..5 {
            stream.ack(1, nth);
        }
        assert_eq!(stream.dropped_acks, 3, "window of 2: 2 acks read per frame");
        assert_eq!(stream.acked, 2);
        assert_eq!(stream.excess_acks, 0);
    }

    #[test]
    fn the_window_is_clamped_to_the_code_ceiling() {
        let stream = ChunkStream::new(&StreamingLimits {
            interest: Interest::DEFAULT,
            window: usize::MAX,
        });
        assert_eq!(stream.chunks().window(), MAX_WINDOW);
    }
}
