use std::collections::{BTreeMap, BTreeSet};

use super::*;
use game_protocol::EncodedChunk;
use game_voxel::{BlockId, ChunkRevision, ChunkStorage, LocalPos};

use crate::streaming::order::MAX_VIEW_TABLE_BUILDS_PER_TICK;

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

/// Step M4 (review): a chunk's second layer counts against the byte budget like its blocks.
#[test]
fn a_second_layer_counts_against_the_byte_budget() {
    let bytes =
        |len| ChunkPayload::Encoded(game_protocol::EncodedChunk::try_from(vec![0; len]).unwrap());
    let chunk = |payload, parts| WorldToClient::ChunkData {
        pos: ChunkPos::new(0, 0, 0),
        revision: ChunkRevision(0),
        payload,
        parts,
        sky: game_protocol::SkyMask::Open,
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
}
