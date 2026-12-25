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

/// A chunk dropped from the queue (its loads kept failing) that the server has at last goes
/// out next, and what the client holds is not sent again.
#[test]
fn a_chunk_that_was_missing_is_queued_again() {
    let mut client = ClientChunks::new(small(), 200);
    let origin = ChunkPos::new(0, 0, 0);
    client.set_centre(origin);
    let order = small().wanted(origin);
    let late = order[1];
    let sent = client.take_next(3, |pos| {
        if pos == late {
            Availability::Missing
        } else {
            Availability::Ready(REV)
        }
    });
    assert_eq!(sent, [(origin, REV), (order[2], REV), (order[3], REV)]);
    assert_eq!(client.state(late), None, "forgotten");

    client.queue_again(late);
    assert_eq!(client.state(late), Some(ChunkState::Queued));
    let sent = client.take_next(2, |_| Availability::Ready(REV));
    assert_eq!(sent, [(late, REV), (order[4], REV)]);
    // Never dropped: nothing changes.
    client.queue_again(origin);
    assert_eq!(client.next_queued(), Some(order[5]));
}

/// The first `max` chunks to generate that one scan of `scan` entries gives.
fn to_generate(
    client: &mut ClientChunks,
    max: usize,
    scan: usize,
    mut handled: impl FnMut(ChunkPos) -> bool,
) -> Vec<ChunkPos> {
    let mut scan = client.generation_scan(scan);
    let next = || client.next_to_generate(&mut scan, &mut handled);
    std::iter::from_fn(next).take(max).collect()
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
    let first = to_generate(&mut client, 3, 100, |p| {
        looked += 1;
        generated.contains(&p)
    });
    assert_eq!(first, order[..3]);
    assert_eq!(looked, 3, "stops once `max` are found");
    // The first five are generated: the scan skips them once, then resumes after them.
    generated.extend(order[..5].iter().copied());
    assert_eq!(
        to_generate(&mut client, 2, 100, |p| generated.contains(&p)),
        order[5..7]
    );
    let mut looked = 0;
    let next = to_generate(&mut client, 1, 100, |p| {
        looked += 1;
        generated.contains(&p)
    });
    assert_eq!(next, order[5..6]);
    assert_eq!(looked, 1, "the handled prefix is not scanned again");
    // `scan` bounds the entries looked at, whatever is found.
    generated.extend(order[5..20].iter().copied());
    let mut looked = 0;
    assert!(
        to_generate(&mut client, 5, 4, |p| {
            looked += 1;
            generated.contains(&p)
        })
        .is_empty()
    );
    assert_eq!(looked, 4);
    // Sending from the head keeps the cursor on the same chunks.
    let sent = client.take_next(2, |_| Availability::Ready(REV)).len();
    assert_eq!(sent, 2);
    let found = to_generate(&mut client, 1, usize::MAX, |p| generated.contains(&p));
    assert_eq!(found, order[20..21]);
    // A chunk before it can be loaded at last: asked for again, unless the client has it.
    client.ask_again(order[0]);
    generated.remove(&order[4]);
    let found = to_generate(&mut client, 1, usize::MAX, |p| generated.contains(&p));
    assert_eq!(found, order[20..21], "held: nothing to look for");
    client.ask_again(order[4]);
    let found = to_generate(&mut client, 1, usize::MAX, |p| generated.contains(&p));
    assert_eq!(found, order[4..5]);
    // A new centre rebuilds the queue: the scan starts over.
    client.set_centre(ChunkPos::new(50, 0, 0));
    let far = small().wanted(ChunkPos::new(50, 0, 0));
    assert_eq!(to_generate(&mut client, 1, 1, |_| false), far[..1]);
}

#[test]
fn a_column_to_generate_is_what_is_left_of_it_nearest_first() {
    let mut client = ClientChunks::new(Interest::new(3, 2).unwrap(), 4);
    let at = |x, y| ChunkPos::new(x, y, 0);
    assert!(client.column_to_generate(at(0, 0), |_| false).is_empty());
    client.set_centre(at(0, 0));
    let column = |client: &ClientChunks, x, y| client.column_to_generate(at(x, y), |_| false);
    // Its own chunk is the caller's; ties by position.
    let expected = [at(1, 0), at(1, -1), at(1, -2), at(1, 2)];
    assert_eq!(column(&client, 1, 1), expected);
    // Held, handled or outside the cylinder: not to generate.
    assert_eq!(client.take_next(1, |_| Availability::Ready(REV)).len(), 1);
    assert_eq!(column(&client, 0, 1), [at(0, -1), at(0, -2), at(0, 2)]);
    let below = client.column_to_generate(at(1, 0), |p| p.y > 0);
    assert_eq!(below, [at(1, -1), at(1, -2)]);
    assert!(column(&client, 4, 0).is_empty());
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
        // `holds` answers as the map does, beyond the retained cylinder too (where a bit of the box
        // stands for another chunk).
        let around = client
            .centre()
            .into_iter()
            .flat_map(|centre| Interest::new(8, 6).unwrap().wanted(centre));
        for pos in around.chain(client.held()) {
            prop_assert_eq!(client.holds(pos), client.chunks.contains_key(&pos), "{:?}", pos);
        }
    }

    #[test]
    fn walking_along_a_border_does_not_thrash(
        centre in any_centre(),
        step in (-1..=1, -1..=1, -1..=1),
        trips in 2usize..6,
    ) {
        let next = centre.offset(step.0, step.1, step.2);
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

    /// A walk of one-chunk moves (faces, edges, corners, vertical too) with some teleports, on
    /// a symmetric cylinder and on one reaching down:
    /// the ring-only unload of an adjacent move returns exactly what a sweep of every held
    /// chunk would, and the bits always mirror the map.
    #[test]
    fn adjacent_moves_unload_what_a_full_sweep_would(
        start in any_centre(),
        moves in proptest::collection::vec(
            prop_oneof![
                4 => (-1..=1, -1..=1, -1..=1).prop_map(|(x, y, z)| (x, y, z, false)),
                1 => (-30..30, -3..3, -30..30).prop_map(|(x, y, z)| (x, y, z, true)),
            ],
            1..12,
        ),
        sent_per_stop in 0usize..400,
        below in prop_oneof![Just(0), 1..=6],
    ) {
        // Also a cylinder reaching down toward the ground (ADR 0014 amendment of 2026-12-20).
        let interest = Interest::new(4, 2).unwrap().with_below(below).unwrap();
        let mut client = ClientChunks::new(interest, 512);
        client.set_centre(start);
        let mut centre = start;
        for (x, y, z, _) in moves {
            // Hold part of the cylinder, some of it in flight.
            let sent = client.take_next(sent_per_stop, |_| Availability::Ready(REV)).len();
            client.ack(u16::try_from(sent / 2).unwrap());
            let next = centre.offset(x, y, z);
            let expected = client.clone().unload_outside(next);
            prop_assert_eq!(client.set_centre(next), expected);
            centre = next;
            let mut bits = 0;
            for &pos in client.chunks.keys() {
                prop_assert!(client.held.contains(pos), "{pos:?}");
                bits += 1;
            }
            let set: u32 = client.held.words.iter().map(|w| w.count_ones()).sum();
            prop_assert_eq!(usize::try_from(set).unwrap(), bits);
        }
    }
}

/// A chunk crossing restarts the queue without sorting anything, and the walk to the new
/// chunks skips the held ones: after a full fill at radius 12, one step sends exactly the
/// new ring, nearest first, as a full rebuild would order it.
#[test]
fn a_crossing_sends_the_new_ring_in_the_full_order() {
    let interest = Interest::new(12, 2).unwrap();
    let mut client = ClientChunks::new(interest, MAX_WINDOW);
    let origin = ChunkPos::new(0, 0, 0);
    client.set_centre(origin);
    drain(&mut client);
    let next = ChunkPos::new(1, 0, 0);
    let unload = client.set_centre(next);
    assert!(
        unload.is_empty(),
        "the retained cylinder keeps one more ring"
    );
    let old: BTreeSet<_> = interest.wanted(origin).into_iter().collect();
    let ring: Vec<_> = interest
        .wanted(next)
        .into_iter()
        .filter(|p| !old.contains(p))
        .collect();
    assert!(!ring.is_empty());
    assert_eq!(client.next_queued(), ring.first().copied());
    let mut sent = Vec::new();
    loop {
        let batch = client.take_next(usize::MAX, |_| Availability::Ready(REV));
        if batch.is_empty() {
            break;
        }
        client.ack(u16::try_from(batch.len()).unwrap());
        sent.extend(batch.into_iter().map(|(p, _)| p));
    }
    assert_eq!(sent, ring);
    let (cursor, entries) = client.queue_cursor();
    assert_eq!(cursor, entries, "the whole order walked once");
}

/// Yaw of the centre of heading sector `sector` (16 sectors per turn).
fn yaw(sector: u16) -> u16 {
    sector * 4096
}

/// Sends everything queued, acknowledging as it goes; returns the positions in send order.
fn drain_order(client: &mut ClientChunks) -> Vec<ChunkPos> {
    let mut sent = Vec::new();
    loop {
        let batch = client.take_next(usize::MAX, |_| Availability::Ready(REV));
        if batch.is_empty() {
            return sent;
        }
        client.ack(u16::try_from(batch.len()).unwrap());
        sent.extend(batch.into_iter().map(|(p, _)| p));
    }
}

/// Stage 6: the queue follows the heading's sector order, a turn reorders what is left
/// without unloading or dropping anything (what is behind is still sent, later), and a
/// heading wavering within the hysteresis changes nothing.
#[test]
fn turning_reorders_the_queue_and_drops_nothing() {
    let interest = Interest::new(6, 2).unwrap();
    let origin = ChunkPos::new(0, 0, 0);
    let mut tables = ViewTables::default();
    let mut client = ClientChunks::new(interest, 40).with_view_bonus(50);
    client.set_centre(origin);
    assert!(client.set_heading(yaw(0), &mut tables));
    assert_eq!(client.heading_sector(), Some(0));
    let north: Vec<_> = tables
        .get(interest, View::new(Some(0), 50))
        .unwrap()
        .around(origin)
        .collect();
    let first: Vec<_> = client
        .take_next(usize::MAX, |_| Availability::Ready(REV))
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(first, north[..40], "the sector's order");
    assert_ne!(first, interest.wanted(origin)[..40], "not nearest first");
    client.ack(40);
    let queued = client.queued_len();

    // Facing south: same queue, other order (a new tick: one build allowed).
    tables.begin_tick();
    assert!(client.set_heading(yaw(8), &mut tables));
    let wiggle = [yaw(8) + 3000, yaw(8) - 3000];
    for yaw in wiggle {
        assert!(
            !client.set_heading(yaw, &mut tables),
            "within the hysteresis"
        );
    }
    assert_eq!(client.queued_len(), queued, "nothing dropped");
    assert!(first.iter().all(|&p| client.holds(p)), "nothing unloaded");
    let south: Vec<_> = tables
        .get(interest, View::new(Some(8), 50))
        .unwrap()
        .around(origin)
        .filter(|p| !first.contains(p))
        .collect();
    assert_eq!(drain_order(&mut client), south, "behind chunks still sent");
    assert_eq!(client.queued_len(), 0);
}

/// Turning around twice sorts nothing the second time: every sector's table is shared,
/// so a sector change only swaps a pointer and restarts the walk. A sector whose table
/// may not be built this tick (budget spent) leaves the order as it is.
#[test]
fn turning_reuses_the_sector_tables() {
    let interest = Interest::new(5, 1).unwrap();
    let mut tables = ViewTables::default();
    let mut client = ClientChunks::new(interest, 8).with_view_bonus(30);
    client.set_centre(ChunkPos::new(0, 0, 0));
    let mut orders = Vec::new();
    for sector in 0..16 {
        tables.begin_tick();
        assert!(client.set_heading(yaw(sector), &mut tables));
        orders.push(client.order.clone());
        // The tick's build is spent: a sector not built yet waits for the next tick.
        if sector < 15 {
            assert!(!client.set_heading(yaw(sector + 1), &mut tables));
        }
        assert_eq!(client.heading_sector(), Some(u8::try_from(sector).unwrap()));
    }
    assert_eq!(tables.builds, 16);
    for sector in 0..16 {
        assert!(
            client.set_heading(yaw(sector), &mut tables),
            "no budget needed"
        );
        assert!(client.order.same_table(&orders[usize::from(sector)]));
    }
    assert_eq!(tables.builds, 16, "nothing built again");
}

/// Without a view bonus (the default of a bare `ClientChunks`), the heading is ignored:
/// nearest first.
#[test]
fn no_bonus_no_heading() {
    let mut client = ClientChunks::new(small(), 8);
    client.set_centre(ChunkPos::new(0, 0, 0));
    assert!(!client.set_heading(yaw(8), &mut ViewTables::default()));
    assert_eq!(client.heading_sector(), None);
    assert_eq!(
        drain_order(&mut client),
        small().wanted(ChunkPos::new(0, 0, 0))
    );
}

/// A view distance change goes back to the nearest-first order (always available), and
/// the heading's sector comes back with the next heading.
#[test]
fn a_new_cylinder_starts_nearest_first() {
    let mut tables = ViewTables::default();
    let mut client = ClientChunks::new(small(), 8).with_view_bonus(50);
    client.set_centre(ChunkPos::new(0, 0, 0));
    assert!(client.set_heading(yaw(4), &mut tables));
    let large = Interest::new(5, 2).unwrap();
    client.set_interest(large);
    assert_eq!(client.heading_sector(), None);
    assert!(client.order.same_table(&Order::plain(large)));
    tables.begin_tick();
    assert!(client.set_heading(yaw(4), &mut tables));
    assert_eq!(client.heading_sector(), Some(4));
}
