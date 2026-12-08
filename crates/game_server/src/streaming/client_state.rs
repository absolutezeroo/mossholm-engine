//! What one client has, is receiving and still needs, and the in-flight window.

use std::collections::{BTreeMap, VecDeque, btree_map::Entry};

use game_voxel::{ChunkPos, ChunkRevision};

use super::interest::Interest;

/// Chunks sent but not yet acknowledged, at most (ADR 0014 starting value, to measure).
pub const DEFAULT_WINDOW: usize = 32;

/// Code ceiling of the window (server setting `streaming_window`): at most 64 KiB per chunk
/// message, so at most 16 MiB in flight per honest client. A client acking what it never
/// received opens the window early: the server's memory is then bounded by the interest
/// cylinder, not by the window.
// ponytail: the window trusts the client's acks; bound the bytes lightyear still holds
// unacknowledged on `WorldChannel` before exposure (X1).
pub const MAX_WINDOW: usize = 256;

/// Where a chunk stands for one client.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ChunkState {
    /// Wanted, not sent yet.
    Queued,
    /// Sent at this revision, not acknowledged yet.
    InFlight(ChunkRevision),
    /// Sent at this revision and acknowledged.
    Sent(ChunkRevision),
}

/// Streaming state of one client: the chunks it should have around its chunk ([`Interest`]),
/// the send queue (nearest first) and the in-flight window.
///
/// Memory is bounded by the interest: the queue never exceeds [`Interest::wanted`], the
/// known chunks never exceed the retained cylinder plus the window.
#[derive(Clone, Debug)]
pub struct ClientChunks {
    interest: Interest,
    window: usize,
    centre: Option<ChunkPos>,
    /// Every chunk queued, in flight or sent (a chunk unloaded while in flight is not).
    chunks: BTreeMap<ChunkPos, ChunkState>,
    /// Queued chunks, nearest first. Rebuilt, never appended, when the centre changes.
    queue: VecDeque<ChunkPos>,
    /// Sent and not acknowledged, in send order: the channel is ordered, so a cumulative
    /// `ChunkAck { count }` acknowledges the `count` oldest.
    in_flight: VecDeque<ChunkPos>,
}

impl ClientChunks {
    /// `window`: chunks in flight at most (clamped to `1..=MAX_WINDOW`).
    pub fn new(interest: Interest, window: usize) -> Self {
        Self {
            interest,
            window: window.clamp(1, MAX_WINDOW),
            centre: None,
            chunks: BTreeMap::new(),
            queue: VecDeque::new(),
            in_flight: VecDeque::new(),
        }
    }

    pub fn interest(&self) -> Interest {
        self.interest
    }

    pub fn centre(&self) -> Option<ChunkPos> {
        self.centre
    }

    pub fn state(&self, pos: ChunkPos) -> Option<ChunkState> {
        self.chunks.get(&pos).copied()
    }

    pub fn queued_len(&self) -> usize {
        self.queue.len()
    }

    pub fn in_flight_len(&self) -> usize {
        self.in_flight.len()
    }

    /// Chunks in flight at most.
    pub fn window(&self) -> usize {
        self.window
    }

    /// Whether the client has `pos` or is receiving it (in flight or sent): what it must be
    /// told about changes of `pos` (a queued chunk goes out at its latest revision anyway).
    pub fn holds(&self, pos: ChunkPos) -> bool {
        matches!(
            self.chunks.get(&pos),
            Some(ChunkState::InFlight(_) | ChunkState::Sent(_))
        )
    }

    /// Moves the player to `centre` (its chunk). Call it on every chunk change; same centre
    /// is a no-op.
    ///
    /// Returns the chunks to unload (`ChunkUnload`), sorted: those the client has or is
    /// receiving, outside [`Interest::retained`]. Queued chunks outside the new cylinder are
    /// dropped silently, then the queue is rebuilt from [`Interest::wanted`] (a teleport
    /// replaces it instead of growing it).
    pub fn set_centre(&mut self, centre: ChunkPos) -> Vec<ChunkPos> {
        if self.centre == Some(centre) {
            return Vec::new();
        }
        self.centre = Some(centre);
        let retained = self.interest.retained();
        let mut unload = Vec::new();
        self.chunks.retain(|&pos, state| match state {
            ChunkState::Queued => false,
            ChunkState::InFlight(_) | ChunkState::Sent(_) => {
                let keep = retained.contains(centre, pos);
                if !keep {
                    unload.push(pos);
                }
                keep
            }
        });
        self.queue.clear();
        for pos in self.interest.wanted(centre) {
            if let Entry::Vacant(entry) = self.chunks.entry(pos) {
                entry.insert(ChunkState::Queued);
                self.queue.push_back(pos);
            }
        }
        unload
    }

    /// Takes up to `max` queued chunks, nearest first, without exceeding the window, and marks
    /// them in flight at `revision(pos)`. The caller sends one `ChunkData` per entry, in order.
    ///
    /// `revision(pos)` is `None` when the server has no such chunk (outside the generated
    /// world): it is dropped from the queue and forgotten, so the next centre change queues it
    /// again. Each queued chunk is looked at once per centre: bounded work.
    // ponytail: S3 (generation on demand) needs a third answer, "generating": keep the chunk
    // queued (and skip it) instead of forgetting it.
    pub fn take_next(
        &mut self,
        max: usize,
        mut revision: impl FnMut(ChunkPos) -> Option<ChunkRevision>,
    ) -> Vec<(ChunkPos, ChunkRevision)> {
        let free = self.window.saturating_sub(self.in_flight.len());
        let count = max.min(free);
        let mut sent = Vec::new();
        while sent.len() < count {
            let Some(pos) = self.queue.pop_front() else {
                break;
            };
            match revision(pos) {
                Some(rev) => {
                    self.chunks.insert(pos, ChunkState::InFlight(rev));
                    self.in_flight.push_back(pos);
                    sent.push((pos, rev));
                }
                None => {
                    self.chunks.remove(&pos);
                }
            }
        }
        sent
    }

    /// Frees window slots for `count` acknowledged chunks (oldest first). Returns the excess:
    /// how much of `count` exceeded the chunks in flight (ignored; the caller counts it).
    pub fn ack(&mut self, count: u16) -> u16 {
        let acked = usize::from(count).min(self.in_flight.len());
        for _ in 0..acked {
            let Some(pos) = self.in_flight.pop_front() else {
                break;
            };
            // Unloaded then sent again: the later send is still in flight.
            if self.in_flight.contains(&pos) {
                continue;
            }
            if let Some(state) = self.chunks.get_mut(&pos)
                && let ChunkState::InFlight(rev) = *state
            {
                *state = ChunkState::Sent(rev);
            }
        }
        // `acked <= count`, so the difference fits.
        count.saturating_sub(u16::try_from(acked).unwrap_or(u16::MAX))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::collections::BTreeSet;

    const REV: ChunkRevision = ChunkRevision(7);

    fn small() -> Interest {
        Interest::new(3, 2).unwrap()
    }

    /// Sends and acknowledges everything queued. Returns how many chunks were sent.
    fn drain(client: &mut ClientChunks) -> usize {
        let mut total = 0;
        loop {
            let sent = client.take_next(usize::MAX, |_| Some(REV)).len();
            if sent == 0 {
                return total;
            }
            total += sent;
            assert_eq!(client.ack(u16::try_from(sent).unwrap()), 0);
        }
    }

    #[test]
    fn states_follow_send_and_ack() {
        let mut client = ClientChunks::new(small(), 2);
        let origin = ChunkPos::new(0, 0, 0);
        assert!(client.set_centre(origin).is_empty());
        assert_eq!(client.state(origin), Some(ChunkState::Queued));

        let sent = client.take_next(10, |_| Some(REV));
        assert_eq!(sent.len(), 2, "window of 2");
        assert_eq!(sent.first(), Some(&(origin, REV)), "nearest first");
        assert_eq!(client.state(origin), Some(ChunkState::InFlight(REV)));
        assert!(
            client.take_next(10, |_| Some(REV)).is_empty(),
            "window full"
        );

        assert_eq!(client.ack(5), 3, "excess");
        assert_eq!(client.state(origin), Some(ChunkState::Sent(REV)));
        assert_eq!(client.in_flight_len(), 0);
    }

    #[test]
    fn missing_chunks_are_skipped_without_using_the_window() {
        let mut client = ClientChunks::new(small(), 3);
        let origin = ChunkPos::new(0, 0, 0);
        client.set_centre(origin);
        let queued = client.queued_len();
        // Only chunks with x >= 0 exist.
        let exists = |pos: ChunkPos| (pos.x >= 0).then_some(REV);
        let sent = client.take_next(10, exists);
        assert_eq!(sent.len(), 3, "the window is filled with existing chunks");
        assert!(sent.iter().all(|(pos, _)| pos.x >= 0));
        let missing = ChunkPos::new(-1, 0, 0);
        assert_eq!(client.state(missing), None, "forgotten");
        assert!(!client.holds(missing));
        assert!(client.holds(origin));
        client.ack(3);
        let mut total = 3;
        loop {
            let sent = client.take_next(usize::MAX, exists).len();
            if sent == 0 {
                break;
            }
            total += sent;
            client.ack(u16::try_from(sent).unwrap());
        }
        assert_eq!(client.queued_len(), 0);
        assert!(total < queued, "missing chunks were not sent");
        // A centre change queues the missing chunk again (S3 will generate it).
        client.set_centre(ChunkPos::new(1, 0, 0));
        client.set_centre(origin);
        assert_eq!(client.state(missing), Some(ChunkState::Queued));
    }

    #[test]
    fn same_centre_is_a_no_op() {
        let mut client = ClientChunks::new(small(), 4);
        client.set_centre(ChunkPos::new(0, 0, 0));
        client.take_next(4, |_| Some(REV));
        let queued = client.queued_len();
        assert!(client.set_centre(ChunkPos::new(0, 0, 0)).is_empty());
        assert_eq!(client.queued_len(), queued);
    }

    #[test]
    fn teleport_replaces_the_queue() {
        let interest = small();
        let mut client = ClientChunks::new(interest, 4);
        let (a, b) = (ChunkPos::new(0, 0, 0), ChunkPos::new(500, 0, -500));
        client.set_centre(a);
        let sent: Vec<_> = client
            .take_next(4, |_| Some(REV))
            .into_iter()
            .map(|(p, _)| p)
            .collect();
        client.ack(2);

        let unload = client.set_centre(b);
        // Every chunk the client has or is receiving is unloaded; queued ones just vanish.
        assert_eq!(unload, {
            let mut s = sent.clone();
            s.sort();
            s
        });
        let wanted = interest.wanted(b);
        assert_eq!(client.queued_len(), wanted.len());
        assert_eq!(
            client.take_next(usize::MAX, |_| Some(REV)).len(),
            2,
            "2 slots still taken"
        );
        for pos in &sent {
            assert_eq!(client.state(*pos), None);
        }
    }

    #[test]
    fn resent_after_unload_stays_in_flight_until_its_own_ack() {
        let mut client = ClientChunks::new(small(), 8);
        let (a, far) = (ChunkPos::new(0, 0, 0), ChunkPos::new(100, 0, 0));
        client.set_centre(a);
        client.take_next(1, |_| Some(REV)); // `a` in flight
        client.set_centre(far); // unloaded while in flight
        client.set_centre(a); // queued again
        client.take_next(1, |_| Some(ChunkRevision(8)));
        assert_eq!(client.in_flight_len(), 2);
        client.ack(1);
        assert_eq!(
            client.state(a),
            Some(ChunkState::InFlight(ChunkRevision(8)))
        );
        client.ack(1);
        assert_eq!(client.state(a), Some(ChunkState::Sent(ChunkRevision(8))));
    }

    fn any_centre() -> impl Strategy<Value = ChunkPos> {
        let axis = prop_oneof![-40..40, 1015..1030, -1030..-1015];
        (axis.clone(), -18..18, axis).prop_map(|(x, y, z)| ChunkPos::new(x, y, z))
    }

    #[derive(Clone, Debug)]
    enum Op {
        Move(ChunkPos),
        Take(usize),
        Ack(u16),
    }

    fn any_op() -> impl Strategy<Value = Op> {
        prop_oneof![
            any_centre().prop_map(Op::Move),
            (0usize..50).prop_map(Op::Take),
            (0u16..60).prop_map(Op::Ack),
        ]
    }

    proptest! {
        #[test]
        fn window_and_bounds_hold(window in 1usize..40, ops in proptest::collection::vec(any_op(), 1..40)) {
            let interest = small();
            let mut client = ClientChunks::new(interest, window);
            for op in ops {
                match op {
                    Op::Move(centre) => {
                        for pos in client.set_centre(centre) {
                            prop_assert!(!interest.retained().contains(centre, pos));
                        }
                        prop_assert!(client.queued_len() <= interest.wanted(centre).len());
                    }
                    Op::Take(max) => {
                        let before = client.in_flight_len();
                        let sent = client.take_next(max, |_| Some(REV));
                        prop_assert!(sent.len() <= max);
                        for (pos, _) in &sent {
                            prop_assert!(pos.is_in_world());
                        }
                        prop_assert_eq!(client.in_flight_len(), before + sent.len());
                    }
                    Op::Ack(count) => {
                        let before = client.in_flight_len();
                        let excess = client.ack(count);
                        let acked = usize::from(count - excess);
                        prop_assert_eq!(acked, before.min(usize::from(count)));
                        prop_assert_eq!(client.in_flight_len(), before - acked);
                    }
                }
                prop_assert!(client.in_flight_len() <= window);
            }
        }

        #[test]
        fn walking_along_a_border_does_not_thrash(
            centre in any_centre(),
            step in (-1..=1, -1..=1, -1..=1),
            trips in 2usize..6,
        ) {
            let next = ChunkPos::new(centre.x + step.0, centre.y + step.1, centre.z + step.2);
            let mut client = ClientChunks::new(small(), 16);
            client.set_centre(centre);
            drain(&mut client);
            client.set_centre(next);
            drain(&mut client);
            // Both cylinders are now loaded: going back and forth unloads and resends nothing.
            for _ in 0..trips {
                for pos in [centre, next] {
                    prop_assert!(client.set_centre(pos).is_empty());
                    prop_assert_eq!(drain(&mut client), 0);
                }
            }
        }

        #[test]
        fn queue_is_the_missing_part_of_the_cylinder(
            first in any_centre(),
            second in any_centre(),
            take in 0usize..100,
        ) {
            let interest = small();
            let mut client = ClientChunks::new(interest, 64);
            client.set_centre(first);
            client.take_next(take, |_| Some(REV));
            client.set_centre(second);
            let queued: BTreeSet<_> = interest
                .wanted(second)
                .into_iter()
                .filter(|&p| client.state(p) == Some(ChunkState::Queued))
                .collect();
            prop_assert_eq!(queued.len(), client.queued_len());
            // Same nearest-first order as `wanted`, deterministic.
            let order: Vec<_> = client.take_next(usize::MAX, |_| Some(REV)).into_iter().map(|(p, _)| p).collect();
            let expected: Vec<_> = interest.wanted(second).into_iter().filter(|p| queued.contains(p)).take(order.len()).collect();
            prop_assert_eq!(order, expected);
        }
    }
}
