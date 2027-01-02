use std::collections::{BTreeMap, BTreeSet};

use game_sim::VoxelWorld;

use super::systems::{reachable_below, warm_orders};
use super::*;
use crate::world::{ChunkMessages, CurrentBytes, Encodings, StaleChunks};
use game_protocol::EncodedChunk;
use game_voxel::{BlockId, ChunkRevision, ChunkStorage, LocalPos};

use crate::streaming::interest::MAX_HALF_HEIGHT;
use crate::streaming::order::{MAX_VIEW_TABLE_BUILDS_PER_TICK, Order};
use crate::streaming::{ChunkState, Interest};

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
                parts: None,
                sky: game_protocol::SkyMask::Open,
                fluids: None,
                biomes: game_protocol::ChunkBiomes::default(),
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

/// What the load test judges: from everything to nothing, and all of the new view's
/// far edge after a step, never below what is really missing.
#[test]
fn the_missing_share_of_the_view_falls_as_the_chunks_are_sent() {
    let mut stream = stream(MAX_WINDOW);
    assert_eq!(stream.view_missing_per_mille(), 1000);
    let send = |stream: &mut ChunkStream, max: usize| {
        let ready = |_| Availability::Ready(ChunkRevision(0));
        let sent = stream.chunks.take_next(max, ready).len();
        stream.chunks.ack(u16::try_from(sent).unwrap());
        sent
    };
    let first = send(&mut stream, 10);
    let some = stream.view_missing_per_mille();
    assert!(first == 10 && (1..1000).contains(&some), "{some}");
    while send(&mut stream, 10) > 0 {}
    assert_eq!(stream.view_missing_per_mille(), 0);

    // One chunk over: the chunks held are passed at the first send.
    stream.chunks.set_centre(ChunkPos::new(1, 0, 0));
    assert_eq!(send(&mut stream, 1), 1);
    let edge = stream.view_missing_per_mille();
    assert!((1..some).contains(&edge), "{edge}");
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
        ground_layers: i32::MAX,
    });
    assert_eq!(stream.ground_layers, MAX_BELOW);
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

/// Changed chunks are encoded for the clients that need them, a bounded number per tick, once
/// for all of them: a client waits a tick for the rest, and loses no place in its window.
#[test]
fn changed_chunks_are_encoded_within_the_ticks_room_and_shared() {
    use crate::world::{MAX_ENCODES_PER_TICK, chunk_data};

    let origin = ChunkPos::new(0, 0, 0);
    let wanted = Interest::new(2, 1).unwrap().wanted(origin);
    assert!(wanted.len() > 2 * MAX_ENCODES_PER_TICK);
    let mut world = VoxelWorld::default();
    let mut messages = ChunkMessages::default();
    let mut stale = StaleChunks::default();
    for &pos in &wanted {
        let old = ChunkStorage::Uniform(BlockId(1));
        messages.0.insert(pos, chunk_data(pos, &old).unwrap());
        messages.bump_revision(pos).unwrap();
        world.insert_chunk(pos, ChunkStorage::Uniform(BlockId(2)));
        stale.mark(pos);
    }
    let current = |message: &WorldToClient| {
        matches!(
            message,
            WorldToClient::ChunkData {
                revision: ChunkRevision(1),
                payload: ChunkPayload::Uniform(BlockId(2)),
                ..
            }
        )
    };

    let mut first = stream(MAX_WINDOW);
    let mut sent = 0;
    while sent < wanted.len() {
        let mut room = Encodings::default();
        let mut bytes = CurrentBytes::new(&mut messages, &mut stale, &world, &mut room);
        let tick = first.next_messages(&mut bytes, |_| false);
        assert_eq!(tick.len(), MAX_ENCODES_PER_TICK.min(wanted.len() - sent));
        assert!(tick.iter().all(current), "old bytes sent");
        sent += tick.len();
        assert_eq!(first.chunks().in_flight_len(), sent, "no place lost");
    }

    // Everything is current now: the next client gets it all at once.
    let mut second = stream(MAX_WINDOW);
    let mut room = Encodings::default();
    let mut bytes = CurrentBytes::new(&mut messages, &mut stale, &world, &mut room);
    let tick = second.next_messages(&mut bytes, |_| false);
    assert_eq!(tick.len(), wanted.len());
    assert!(tick.iter().all(current));
}

/// A client that acknowledges its chunks but not its packets: lightyear keeps every byte.
/// Failed before: each tick's budget went out whatever was still held, without an end when the
/// client also kept changing its view distance.
#[test]
fn what_a_client_never_confirms_stops_its_stream() {
    let cache = encoded_cache();
    let cost = message_cost(cache.0.values().next().unwrap()) as i64;
    let mut stream = ChunkStream::new(&StreamingLimits {
        bytes_per_tick: usize::try_from(cost).unwrap(),
        burst_bytes: usize::try_from(2 * cost).unwrap(),
        ..limits(MAX_WINDOW)
    });
    let most = stream.max_unconfirmed();
    assert_eq!(most, (2 + CONFIRM_TICKS) * cost);
    stream.chunks.set_centre(ChunkPos::new(0, 0, 0));
    let tick = |stream: &mut ChunkStream, held: i64| {
        assert!(!stream.follow_unconfirmed(u64::try_from(held).unwrap(), 0));
        let sent = stream.next_messages(&cache, |_| false).len();
        let in_flight = u16::try_from(stream.chunks().in_flight_len()).unwrap();
        stream.ack(in_flight, 0);
        held + i64::try_from(sent).unwrap() * cost
    };
    let mut held = 0;
    for _ in 0..200 {
        held = tick(&mut stream, held);
        assert!(held <= most + cost, "one message of overdraft: {held}");
    }
    assert!(held >= most, "and no less than it may hold: {held}");
    assert!(stream.chunks().queued_len() > 0, "stopped, not finished");
    assert_eq!(stream.budget_left(), most - held, "no tile either");
    // As soon as its packets confirm some, the rest follows.
    assert!(tick(&mut stream, held - 3 * cost) > held - 3 * cost);
    assert!(!stream.cut_off());
}

/// A screen that opens while the chunks come, on a link they use whole, budget or confirmations: its rows go out at each
/// tick, and so do chunks. Failed before: the rows waited for the last chunk.
#[test]
fn the_rows_of_a_screen_do_not_wait_for_the_chunks() {
    let cache = encoded_cache();
    let cost = message_cost(cache.0.values().next().unwrap()) as i64;
    let mut stream = ChunkStream::new(&StreamingLimits {
        bytes_per_tick: usize::try_from(cost).unwrap(),
        burst_bytes: usize::try_from(cost).unwrap(),
        ..limits(MAX_WINDOW)
    });
    stream.chunks.set_centre(ChunkPos::new(0, 0, 0));
    let most = stream.max_unconfirmed();
    let mut chunks = 0;
    for _ in 0..6 {
        chunks += stream.next_messages(&cache, |_| false).len();
        assert!(stream.budget_left() <= 0, "the chunks take it all");
        assert!(stream.rows_left() >= LEAST_ROWS);
        stream.spend(usize::try_from(cost / 4).unwrap());
    }
    assert!(chunks >= 3, "they go on beside the rows: {chunks}");
    // As much unconfirmed as the chunks may leave: rows still go, and stop before the link is cut off.
    for (unconfirmed, some) in [(most, true), (most + ROWS_SLACK, false)] {
        let held = u64::try_from(unconfirmed).unwrap();
        assert!(!stream.follow_unconfirmed(held, 0));
        assert!(stream.budget_left() <= 0);
        assert_eq!(stream.rows_left() > 0, some);
        assert!(!stream.cut_off());
    }
    let limit = u64::try_from(stream.cut_off_at()).unwrap();
    assert!(stream.follow_unconfirmed(limit, 0));
    assert_eq!(stream.rows_left(), 0);
}

/// Far past that, only the changes around the client can have piled up: it gets no more of them
/// either, for good, and it is said once.
#[test]
fn a_link_that_confirms_nothing_is_cut_off_from_the_world() {
    let cache = encoded_cache();
    let mut stream = stream(4);
    assert_eq!(stream.next_messages(&cache, |_| false).len(), 4);
    let held = ChunkPos::new(0, 0, 0);
    assert!(stream.holds(held));
    let limit = u64::try_from(stream.cut_off_at()).unwrap();
    assert!(limit > 2 * u64::try_from(stream.max_unconfirmed()).unwrap());
    assert!(!stream.follow_unconfirmed(limit - 1, MAX_UNCONFIRMED_SPAN - 1));
    assert!(
        stream.holds(held),
        "late, not lost: its changes still go to it"
    );
    assert!(stream.follow_unconfirmed(limit, 1), "said once");
    assert!(!stream.follow_unconfirmed(limit, 1));
    for confirmed in [limit, 0] {
        assert!(!stream.follow_unconfirmed(confirmed, 0));
        assert!(stream.cut_off() && !stream.holds(held));
        stream.ack(4, 0);
        assert!(stream.next_messages(&cache, |_| false).is_empty());
        assert_eq!(stream.budget_left(), 0);
    }
}

/// Small messages weigh nothing and use up a channel's 65,536 numbers all the same. Failed
/// before: only the bytes were looked at, and the numbers came round to messages still held.
#[test]
fn the_number_of_messages_never_confirmed_cuts_a_link_off_too() {
    let mut stream = stream(4);
    assert!(!stream.follow_unconfirmed(10, MAX_UNCONFIRMED_SPAN - 1));
    assert!(!stream.cut_off());
    assert!(stream.follow_unconfirmed(10, MAX_UNCONFIRMED_SPAN));
    assert!(stream.cut_off());
}

/// A client holds more chunks than a channel may have messages unconfirmed (view distance 32,
/// above the ground), and one teleport unloads them all: spread over the ticks its round trip
/// takes, in order, and no chunk before the last of them. Failed before: all in one tick, and an
/// honest client was cut off for good at the next.
#[test]
fn unloads_by_the_thousand_are_spread_and_cut_nobody_off() {
    const HELD: i32 = 54_500;
    const ROUND_TRIP: usize = 6;
    let cache = encoded_cache();
    let mut stream = stream(4);
    let left: Vec<ChunkPos> = (0..HELD).map(|x| ChunkPos::new(x, 40, 0)).collect();
    stream.leave(left.clone());
    // The messages sent at each tick, confirmed a round trip later.
    let mut sent: Vec<usize> = Vec::new();
    let mut unloaded = Vec::new();
    for tick in 0..60 {
        let held: usize = sent.iter().rev().take(ROUND_TRIP).sum();
        assert!(
            !stream.follow_unconfirmed(0, held),
            "cut off at tick {tick}"
        );
        let before = unloaded.len();
        unloaded.extend(stream.next_unloads());
        sent.push(unloaded.len() - before);
        let chunks = stream.next_messages(&cache, |_| false).len();
        assert_eq!(chunks > 0, unloaded.len() == left.len(), "tick {tick}");
        if chunks > 0 {
            break;
        }
    }
    assert_eq!(unloaded, left);
    // What fits goes at once.
    stream.leave(left[..5_000].to_vec());
    assert!(!stream.follow_unconfirmed(0, 0));
    assert_eq!(stream.next_unloads().len(), 5_000);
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

/// A chunk's second layer counts against the byte budget like its blocks.
#[test]
fn a_second_layer_counts_against_the_byte_budget() {
    let bytes =
        |len| ChunkPayload::Encoded(game_protocol::EncodedChunk::try_from(vec![0; len]).unwrap());
    let chunk = |payload, parts| WorldToClient::ChunkData {
        pos: ChunkPos::new(0, 0, 0),
        revision: ChunkRevision(0),
        payload,
        parts,
        fluids: None,
        sky: game_protocol::SkyMask::Open,
        biomes: game_protocol::ChunkBiomes::default(),
    };
    let uniform = ChunkPayload::Uniform(game_voxel::BlockId(1));
    let alone = message_cost(&chunk(bytes(100), None));
    assert_eq!(
        message_cost(&chunk(bytes(100), Some(bytes(40)))),
        alone + 40
    );
    assert_eq!(
        message_cost(&chunk(uniform.clone(), Some(bytes(40)))),
        message_cost(&chunk(uniform, None)) + 40
    );
    // And the fluid layer.
    let mut wet = chunk(bytes(100), Some(bytes(40)));
    if let WorldToClient::ChunkData { fluids, .. } = &mut wet {
        *fluids = Some(bytes(25));
    }
    assert_eq!(message_cost(&wet), alone + 65);
    // And the biomes, where they meet.
    if let WorldToClient::ChunkData { biomes, .. } = &mut wet {
        *biomes = game_protocol::ChunkBiomes::of(&std::array::from_fn(|at| (at % 2) as u8));
    }
    assert!(message_cost(&wet) >= alone + 65 + 2 * game_protocol::BIOME_COLUMNS);
}

/// The reach toward the ground (ADR 0014 amendment of 2026-12-20): what `below_for` gives a
/// cylinder of half-height 4 around layer 10.
#[test]
fn the_layers_below_reach_the_ground_by_steps_within_the_bound() {
    let below = |ground: Option<i32>, current: i32| below_for(10, 4, ground, current, 8);
    // The client draws down to layer 10 - 3 = 7: ground at 7 or above needs nothing.
    assert_eq!(below(Some(7), 0), 0);
    assert_eq!(below(Some(9), 0), 0);
    // Ground at layer 6: one layer more, rounded up to a step.
    assert_eq!(below(Some(6), 0), BELOW_STEP);
    assert_eq!(below(Some(3), 0), 4);
    assert_eq!(below(Some(2), 0), 8);
    // Past the bound: the bound (8), whatever the step.
    assert_eq!(below(Some(-20), 0), 8);
    assert_eq!(below_for(10, 4, Some(-20), 0, 6), 6);
    assert_eq!(below_for(10, 4, Some(-20), 0, 0), 0);
    // No ground known (nothing loaded around yet): as it is, never an unload.
    assert_eq!(below(None, 0), 0);
    assert_eq!(below(None, 8), 8);
    assert_eq!(below_for(10, 4, None, 12, 8), 8);
}

/// A player flying along a threshold never has its cylinder grow and shrink back: it shrinks
/// only a step and the hysteresis past it.
#[test]
fn the_layers_below_shrink_only_past_a_margin() {
    // Ground at layer 6 under a centre going 10, 9, 10, 9: needs 1, 0, 1, 0.
    let mut current = 0;
    let mut changes = 0;
    for centre in [10, 9, 10, 9, 10, 9] {
        let next = below_for(centre, 4, Some(6), current, 8);
        changes += usize::from(next != current);
        current = next;
    }
    assert_eq!((current, changes), (4, 1));
    // Coming down from 4 layers below: kept down to a need of -3, back to 0 at -4 (two
    // steps under what it reaches).
    assert_eq!(below_for(9, 4, Some(6), 4, 8), 4);
    assert_eq!(below_for(6, 4, Some(6), 4, 8), 4);
    assert_eq!(below_for(5, 4, Some(6), 4, 8), 0);
    // From 8: kept down to a need of 1, back to the need's step at 0.
    assert_eq!(below_for(12, 4, Some(6), 8, 8), 8);
    assert_eq!(below_for(10, 4, Some(6), 8, 8), 8);
    assert_eq!(below_for(9, 4, Some(6), 8, 8), 0);
    // A ground flipping by a step under a still player (a cliff edge between two chunk
    // columns): it grows to the lower ground, then never shrinks back and forth.
    let mut current = 0;
    let mut changes = 0;
    for ground in [6, 2, 6, 2, 6, 2] {
        let next = below_for(10, 4, Some(ground), current, 8);
        changes += usize::from(next != current);
        current = next;
    }
    assert_eq!((current, changes), (8, 2));
}

proptest::proptest! {
    /// Whatever the inputs: within the bound, a step or the bound, and the ground drawn
    /// whenever the bound allows.
    #[test]
    fn the_layers_below_stay_bounded_and_reach_the_ground(
        centre in -20..20,
        half_height in 1..=MAX_HALF_HEIGHT,
        ground in proptest::option::of(-20..20),
        current in 0..=MAX_BELOW,
        max in -3..=MAX_BELOW + 3,
    ) {
        let below = below_for(centre, half_height, ground, current, max);
        let max = max.clamp(0, MAX_BELOW);
        proptest::prop_assert!((0..=max).contains(&below));
        proptest::prop_assert!(below % BELOW_STEP == 0 || below == max || below == current.min(max));
        if let Some(ground) = ground {
            let needed = centre - half_height + 1 - ground;
            if needed <= max {
                proptest::prop_assert!(below >= needed, "{below} < {needed}");
            }
        }
    }
}

/// A player flying high over the sea gets the sea floor: the cylinder reaches down to it
/// at once, unloads nothing, queues the ground's chunks, and comes back up past the margin
/// only after its cooldown.
#[test]
fn a_stream_high_above_the_ground_reaches_down_to_it() {
    let mut stream = ChunkStream::new(&StreamingLimits {
        view_cooldown_ticks: 3,
        ..StreamingLimits::default()
    });
    // Layer 3 (y 96 to 127): drawn down to layer 0; the sea floor is at layer -3.
    let high = ChunkPos::new(0, 3, 0);
    let floor = ChunkPos::new(0, -3, 0);
    assert!(stream.follow_player(high, Some(-3)).is_empty());
    assert_eq!(stream.chunks.interest().below(), 4);
    assert_eq!(stream.chunks.state(floor), Some(ChunkState::Queued));
    assert!(stream.chunks.interest().drawn().contains(high, floor));
    // Nothing more while nothing changes.
    assert!(stream.follow_player(high, Some(-3)).is_empty());
    assert_eq!(stream.ground_changes, 1);
    // A radius change keeps the layers below (review).
    stream.request_view(5);
    assert!(stream.apply_view_request().is_some());
    assert_eq!(
        (stream.view_radius(), stream.chunks.interest().below()),
        (5, 4)
    );
    // Landed: back to 0 only once the cooldown ran out (3 ticks from the change, one spent
    // above), then the deep layers unload.
    let landed = ChunkPos::new(0, -4, 0);
    stream.follow_player(landed, Some(-3));
    assert_eq!(stream.chunks.interest().below(), 4);
    stream.follow_player(landed, Some(-3));
    assert_eq!(stream.chunks.interest().below(), 0);
    assert_eq!(stream.ground_changes, 2);

    // Climbing a layer at a time from the ground: a layer once held is never unloaded on the
    // way up (the layers below grow before the centre moves, review).
    let mut climber = ChunkStream::new(&StreamingLimits {
        view_cooldown_ticks: 1,
        ..StreamingLimits::default()
    });
    climber.follow_player(ChunkPos::new(0, 0, 0), Some(0));
    let mut held = BTreeSet::new();
    for y in 1..=10 {
        for (pos, _) in climber
            .chunks
            .take_next(usize::MAX, |_| Availability::Ready(ChunkRevision(0)))
        {
            held.insert(pos);
        }
        climber.chunks.ack(u16::MAX);
        let unload = climber.follow_player(ChunkPos::new(0, y, 0), Some(0));
        // The ground's layer and the three under it stay while the climber can draw them.
        let lost: Vec<_> = unload
            .iter()
            .filter(|pos| (-2..=0).contains(&pos.y))
            .collect();
        if climber.chunks.interest().below() < 8 {
            assert!(lost.is_empty(), "climbing to {y} unloads {lost:?}");
        }
    }
    assert_eq!(climber.chunks.interest().below(), 8);
    assert!(!held.is_empty());
}

/// Every cylinder `below_for` can give is warmed at start-up: none sorts on the tick.
#[test]
fn every_reachable_number_of_layers_below_is_warmed() {
    // At the ceilings: every radius times every value of the layers below, all kept by the
    // memo (`SPARE_TABLES`, checked at compile time).
    let built = warm_orders(&StreamingLimits {
        max_view_radius: Some(MAX_STREAMING_RADIUS),
        ground_layers: MAX_BELOW,
        ..StreamingLimits::default()
    });
    assert_eq!(built, 31 * 5);
    assert_eq!(reachable_below(8).collect::<Vec<_>>(), [0, 4, 8]);
    assert_eq!(reachable_below(6).collect::<Vec<_>>(), [0, 4, 6]);
    assert_eq!(reachable_below(0).collect::<Vec<_>>(), [0]);
    for max in 0..=MAX_BELOW {
        let reachable: Vec<i32> = reachable_below(max).collect();
        for centre in -40..40 {
            for current in reachable.clone() {
                for ground in [None, Some(-40), Some(0), Some(centre - 3)] {
                    let below = below_for(centre, 4, ground, current, max);
                    assert!(
                        reachable.contains(&below),
                        "{max} {centre} {ground:?}: {below}"
                    );
                }
            }
        }
    }
}
