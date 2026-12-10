//! What one client has, is receiving and still needs, and the in-flight window.

use std::collections::{BTreeMap, VecDeque, btree_map::Entry};

use game_voxel::{ChunkPos, ChunkRevision};

use super::interest::Interest;

/// Chunks sent but not yet acknowledged, at most (ADR 0014 starting value, to measure).
pub const DEFAULT_WINDOW: usize = 32;

/// Code ceiling of the window (server setting `streaming_window`): at most 64 KiB per chunk
/// message, so at most 16 MiB in flight per honest client. The window is a flow-control hint
/// (a client can ack what it never received); the per-link byte budget of `ChunkStream` is
/// the bound that does not depend on the client.
pub const MAX_WINDOW: usize = 256;

/// Whether the server can send a chunk now, as [`ClientChunks::take_next`] asks it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Availability {
    /// Loaded, cached at this revision: send it.
    Ready(ChunkRevision),
    /// Not generated yet (queued for generation or being generated): keep it queued and wait.
    Pending,
    /// The server will never have it (generation failed): forget it until the next centre
    /// change.
    Missing,
}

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
    /// Every chunk of `queue` before this index is generated or being generated
    /// ([`Self::to_generate`]): its scan resumes here instead of rescanning the queue.
    generated_up_to: usize,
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
            generated_up_to: 0,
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

    /// The queued chunk sent next, if any.
    pub fn next_queued(&self) -> Option<ChunkPos> {
        self.queue.front().copied()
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
        self.recentre(centre)
    }

    /// Replaces the cylinder (a view distance change, ADR 0014 amendment of 2026-12-10) and
    /// recomputes around the current centre exactly as a centre change does: returns the
    /// chunks to unload (sorted: those the client has or is receiving, outside the **new**
    /// [`Interest::retained`]), drops the queued chunks outside it and rebuilds the queue, so
    /// a smaller cylinder sends nothing more and a larger one queues only what is missing.
    /// Same interest, or no centre yet (the first [`Self::set_centre`] uses it): nothing to
    /// unload. The window and what is in flight are untouched.
    pub fn set_interest(&mut self, interest: Interest) -> Vec<ChunkPos> {
        if interest == self.interest {
            return Vec::new();
        }
        self.interest = interest;
        match self.centre {
            Some(centre) => self.recentre(centre),
            None => Vec::new(),
        }
    }

    /// [`Self::set_centre`] without the "same centre" shortcut.
    fn recentre(&mut self, centre: ChunkPos) -> Vec<ChunkPos> {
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
        self.generated_up_to = 0;
        for pos in self.interest.wanted(centre) {
            if let Entry::Vacant(entry) = self.chunks.entry(pos) {
                entry.insert(ChunkState::Queued);
                self.queue.push_back(pos);
            }
        }
        unload
    }

    /// Takes up to `max` queued chunks, nearest first, without exceeding the window, and marks
    /// them in flight at their revision. The caller sends one `ChunkData` per entry, in order.
    ///
    /// Strictly nearest first: it stops at the first [`Availability::Pending`] chunk, which
    /// stays queued (generation is prioritised by distance, so the head of the queue is
    /// generated next). A [`Availability::Missing`] chunk is dropped from the queue and
    /// forgotten, so the next centre change queues it again. Each call looks at most at the
    /// chunks it sends, the missing ones and one pending: bounded work.
    pub fn take_next(
        &mut self,
        max: usize,
        mut availability: impl FnMut(ChunkPos) -> Availability,
    ) -> Vec<(ChunkPos, ChunkRevision)> {
        let free = self.window.saturating_sub(self.in_flight.len());
        let count = max.min(free);
        let mut sent = Vec::new();
        while sent.len() < count {
            let Some(&pos) = self.queue.front() else {
                break;
            };
            match availability(pos) {
                Availability::Pending => break,
                Availability::Ready(rev) => {
                    self.chunks.insert(pos, ChunkState::InFlight(rev));
                    self.in_flight.push_back(pos);
                    sent.push((pos, rev));
                }
                Availability::Missing => {
                    self.chunks.remove(&pos);
                }
            }
            self.queue.pop_front();
            self.generated_up_to = self.generated_up_to.saturating_sub(1);
        }
        sent
    }

    /// The queued chunks the server should generate next for this client: up to `max` of
    /// them, nearest first, among those `handled` says are neither generated nor being
    /// generated. Looks at `scan` queue entries at most, resuming after the queue's prefix
    /// already handled (a handled chunk stays so while it is queued: it is in the interest,
    /// so never unloaded, and a generation task always ends loaded or failed; it is cancelled
    /// only outside every stream's retained cylinder, so never while queued). Bounded work,
    /// and the whole queue is scanned once per centre at most.
    pub fn to_generate(
        &mut self,
        max: usize,
        scan: usize,
        mut handled: impl FnMut(ChunkPos) -> bool,
    ) -> Vec<ChunkPos> {
        let mut found = Vec::new();
        let start = self.generated_up_to;
        for (i, &pos) in self.queue.iter().enumerate().skip(start).take(scan) {
            if found.len() >= max {
                break;
            }
            if !handled(pos) {
                found.push(pos);
            } else if found.is_empty() {
                self.generated_up_to = i + 1;
            }
        }
        found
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
            let sent = client
                .take_next(usize::MAX, |_| Availability::Ready(REV))
                .len();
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

        let sent = client.take_next(10, |_| Availability::Ready(REV));
        assert_eq!(sent.len(), 2, "window of 2");
        assert_eq!(sent.first(), Some(&(origin, REV)), "nearest first");
        assert_eq!(client.state(origin), Some(ChunkState::InFlight(REV)));
        assert!(
            client
                .take_next(10, |_| Availability::Ready(REV))
                .is_empty(),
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
        // Chunks with x < 0 failed to generate.
        let exists = |pos: ChunkPos| {
            if pos.x >= 0 {
                Availability::Ready(REV)
            } else {
                Availability::Missing
            }
        };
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
        // A centre change queues the missing chunk again.
        client.set_centre(ChunkPos::new(1, 0, 0));
        client.set_centre(origin);
        assert_eq!(client.state(missing), Some(ChunkState::Queued));
    }

    /// A chunk not generated yet blocks the queue (nearest first, strictly) without being
    /// dropped, and goes out once ready.
    #[test]
    fn a_pending_chunk_stays_queued_and_goes_out_when_ready() {
        let mut client = ClientChunks::new(small(), 8);
        let origin = ChunkPos::new(0, 0, 0);
        client.set_centre(origin);
        let queued = client.queued_len();
        let order = small().wanted(origin);
        let third = order[2];
        let ready_but = |pending: Option<ChunkPos>| {
            move |pos: ChunkPos| {
                if Some(pos) == pending {
                    Availability::Pending
                } else {
                    Availability::Ready(REV)
                }
            }
        };
        let sent = client.take_next(usize::MAX, ready_but(Some(third)));
        assert_eq!(
            sent.iter().map(|&(p, _)| p).collect::<Vec<_>>(),
            order[..2],
            "stops before the pending chunk"
        );
        assert_eq!(client.state(third), Some(ChunkState::Queued));
        assert_eq!(client.queued_len(), queued - 2);
        assert!(
            client
                .take_next(usize::MAX, ready_but(Some(third)))
                .is_empty()
        );
        // Generated: it goes out first.
        let sent = client.take_next(usize::MAX, ready_but(None));
        assert_eq!(sent.first().map(|&(p, _)| p), Some(third));
    }

    #[test]
    fn to_generate_is_nearest_first_bounded_and_resumes_after_the_handled_prefix() {
        let mut client = ClientChunks::new(small(), 4);
        let origin = ChunkPos::new(0, 0, 0);
        client.set_centre(origin);
        let order = small().wanted(origin);
        let mut generated: BTreeSet<ChunkPos> = BTreeSet::new();
        let mut looked = 0;
        // Nothing generated: the nearest `max`.
        let first = client.to_generate(3, 100, |p| {
            looked += 1;
            generated.contains(&p)
        });
        assert_eq!(first, order[..3]);
        assert_eq!(looked, 3, "stops once `max` are found");
        // The first five are generated: the scan skips them once, then resumes after them.
        generated.extend(order[..5].iter().copied());
        assert_eq!(
            client.to_generate(2, 100, |p| generated.contains(&p)),
            order[5..7]
        );
        let mut looked = 0;
        let next = client.to_generate(1, 100, |p| {
            looked += 1;
            generated.contains(&p)
        });
        assert_eq!(next, order[5..6]);
        assert_eq!(looked, 1, "the handled prefix is not scanned again");
        // `scan` bounds the entries looked at, whatever is found.
        generated.extend(order[5..20].iter().copied());
        let mut looked = 0;
        assert!(
            client
                .to_generate(5, 4, |p| {
                    looked += 1;
                    generated.contains(&p)
                })
                .is_empty()
        );
        assert_eq!(looked, 4);
        // Sending from the head keeps the cursor on the same chunks.
        let sent = client.take_next(2, |_| Availability::Ready(REV)).len();
        assert_eq!(sent, 2);
        let found = client.to_generate(1, usize::MAX, |p| generated.contains(&p));
        assert_eq!(found, order[20..21]);
        // A new centre rebuilds the queue: the scan starts over.
        client.set_centre(ChunkPos::new(50, 0, 0));
        let far = small().wanted(ChunkPos::new(50, 0, 0));
        assert_eq!(client.to_generate(1, 1, |_| false), far[..1]);
    }

    /// Shrinking unloads what leaves the new retained cylinder and drops the queued chunks
    /// outside the new cylinder; growing queues only the missing chunks, nearest first.
    #[test]
    fn a_new_interest_unloads_or_queues_around_the_same_centre() {
        let (large, small) = (Interest::new(6, 2).unwrap(), Interest::new(2, 1).unwrap());
        let origin = ChunkPos::new(0, 0, 0);
        let mut client = ClientChunks::new(large, 8);
        // No centre yet: only remembered.
        assert!(client.set_interest(small).is_empty());
        assert_eq!(client.interest(), small);
        assert_eq!(client.queued_len(), 0);
        client.set_interest(large);
        client.set_centre(origin);
        drain(&mut client);
        let held: BTreeSet<_> = large.wanted(origin).into_iter().collect();
        assert!(held.iter().all(|&p| client.holds(p)));

        let unload = client.set_interest(small);
        let expected: Vec<_> = held
            .iter()
            .copied()
            .filter(|&p| !small.retained().contains(origin, p))
            .collect();
        assert!(!expected.is_empty());
        assert_eq!(
            unload, expected,
            "sorted, outside the new retained cylinder"
        );
        assert!(unload.iter().all(|&p| client.state(p).is_none()));
        assert_eq!(client.queued_len(), 0, "everything kept was already sent");
        assert!(
            client.set_interest(small).is_empty(),
            "same interest: no-op"
        );

        // Growing back: the unloaded chunks are queued again, nearest first, nothing else.
        assert!(client.set_interest(large).is_empty());
        let queued: Vec<_> = large
            .wanted(origin)
            .into_iter()
            .filter(|p| unload.contains(p))
            .collect();
        assert_eq!(client.queued_len(), queued.len());
        assert_eq!(client.next_queued(), queued.first().copied());
        assert_eq!(drain(&mut client), queued.len());
    }

    /// A queued chunk outside a smaller cylinder is dropped silently (never sent, nothing
    /// to unload), and chunks in flight stay in flight until acknowledged.
    #[test]
    fn shrinking_drops_the_queue_outside_and_keeps_the_window() {
        let (large, small) = (Interest::new(6, 2).unwrap(), Interest::new(2, 1).unwrap());
        let origin = ChunkPos::new(0, 0, 0);
        let mut client = ClientChunks::new(large, 4);
        client.set_centre(origin);
        let sent = client.take_next(usize::MAX, |_| Availability::Ready(REV));
        assert_eq!(sent.len(), 4);
        let unload = client.set_interest(small);
        assert!(
            unload.is_empty(),
            "the 4 nearest are inside the small cylinder"
        );
        assert_eq!(client.in_flight_len(), 4);
        let remaining = small.wanted(origin).len() - 4;
        assert_eq!(client.queued_len(), remaining);
        assert_eq!(client.ack(4), 0);
        assert_eq!(drain(&mut client), remaining);
    }

    #[test]
    fn same_centre_is_a_no_op() {
        let mut client = ClientChunks::new(small(), 4);
        client.set_centre(ChunkPos::new(0, 0, 0));
        client.take_next(4, |_| Availability::Ready(REV));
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
            .take_next(4, |_| Availability::Ready(REV))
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
            client
                .take_next(usize::MAX, |_| Availability::Ready(REV))
                .len(),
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
        client.take_next(1, |_| Availability::Ready(REV)); // `a` in flight
        client.set_centre(far); // unloaded while in flight
        client.set_centre(a); // queued again
        client.take_next(1, |_| Availability::Ready(ChunkRevision(8)));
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
                        let sent = client.take_next(max, |_| Availability::Ready(REV));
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
            client.take_next(take, |_| Availability::Ready(REV));
            client.set_centre(second);
            let queued: BTreeSet<_> = interest
                .wanted(second)
                .into_iter()
                .filter(|&p| client.state(p) == Some(ChunkState::Queued))
                .collect();
            prop_assert_eq!(queued.len(), client.queued_len());
            // Same nearest-first order as `wanted`, deterministic.
            let order: Vec<_> = client.take_next(usize::MAX, |_| Availability::Ready(REV)).into_iter().map(|(p, _)| p).collect();
            let expected: Vec<_> = interest.wanted(second).into_iter().filter(|p| queued.contains(p)).take(order.len()).collect();
            prop_assert_eq!(order, expected);
        }
    }
}
