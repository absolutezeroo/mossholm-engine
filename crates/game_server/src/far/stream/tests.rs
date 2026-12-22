use std::collections::BTreeMap;

use super::*;
use crate::far::rings::tile_columns;

const COOLDOWN: u32 = 3;
const THRESHOLD: u32 = 8;

fn stream(window: usize, max_radius: u8) -> TileStream {
    let limits = FarLimits {
        max_radius,
        window,
        ..FarLimits::default()
    };
    TileStream::new(&limits, COOLDOWN, THRESHOLD)
}

/// A stream around `centre` with far view `radius` applied.
fn asking(window: usize, radius: u8, centre: (i32, i32)) -> TileStream {
    let mut tiles = stream(window, FAR_VIEW_MAX);
    tiles.follow(centre);
    tiles.request(radius);
    let change = tiles.apply_request().unwrap();
    assert_eq!(change.chunks, radius);
    tiles
}

fn payload() -> Arc<TilePayload> {
    Arc::new(TilePayload::try_from(vec![7; 100]).unwrap())
}

/// The server's side for the tests: each tile's revision, and the tiles built.
#[derive(Default)]
struct Server {
    revisions: BTreeMap<TileKey, u32>,
    /// `None`: every tile built at its revision.
    built: Option<Vec<TileKey>>,
    missing: Vec<TileKey>,
}

impl Server {
    fn lookup(&self, key: TileKey, held: Option<u32>) -> TileReady {
        let revision = self.revisions.get(&key).copied().unwrap_or(0);
        if held == Some(revision) {
            TileReady::Held
        } else if self.missing.contains(&key) {
            TileReady::Missing
        } else if self.built.as_ref().is_none_or(|built| built.contains(&key)) {
            TileReady::Ready(revision, payload())
        } else {
            TileReady::Pending
        }
    }
}

/// Sends with an unlimited budget; returns the tiles and the unloads, in order.
fn send(tiles: &mut TileStream, server: &Server) -> (Vec<(TileKey, u32)>, Vec<TileKey>) {
    let mut budget = i64::MAX;
    split(tiles.next_tiles(&mut budget, |key, held| server.lookup(key, held)))
}

fn split(messages: Vec<FarToClient>) -> (Vec<(TileKey, u32)>, Vec<TileKey>) {
    let (mut sent, mut unloaded) = (Vec::new(), Vec::new());
    for message in messages {
        match message {
            FarToClient::Tile { key, revision, .. } => {
                assert!(unloaded.is_empty(), "a tile after an unload");
                sent.push((key.key(), revision));
            }
            FarToClient::TileUnload { key } => unloaded.push(key.key()),
            FarToClient::FarView { .. } => panic!("no answer from next_tiles"),
        }
    }
    (sent, unloaded)
}

fn overlaps(a: TileKey, b: TileKey) -> bool {
    let ((ax0, az0), (ax1, az1)) = tile_columns(a);
    let ((bx0, bz0), (bx1, bz1)) = tile_columns(b);
    ax0 <= bx1 && bx0 <= ax1 && az0 <= bz1 && bz0 <= az1
}

/// Every unloaded tile's overlapping desired tiles are held: no hole opens.
fn assert_replaced(tiles: &TileStream, unloaded: &[TileKey]) {
    for &gone in unloaded {
        for &key in tiles.desired() {
            assert!(
                !overlaps(gone, key) || tiles.held(key).is_some(),
                "{gone:?} unloaded before {key:?} was sent"
            );
        }
    }
}

#[test]
fn a_link_that_never_asked_gets_nothing() {
    let mut tiles = stream(64, 64);
    assert!(tiles.follow((3, 4)).is_empty());
    assert!(tiles.apply_request().is_none());
    assert!(tiles.desired().is_empty());
    assert!(tiles.to_build(8, |_, _| true).is_empty());
    let (sent, unloaded) = send(&mut tiles, &Server::default());
    assert!(sent.is_empty() && unloaded.is_empty());
}

#[test]
fn a_request_is_clamped_capped_and_rate_limited() {
    let mut tiles = stream(64, 64);
    tiles.follow((0, 0));
    tiles.request(255);
    assert_eq!(tiles.clamped_requests, 1);
    // Clamped to the protocol's 128, capped at the server's 64.
    assert_eq!(tiles.apply_request().unwrap().chunks, 64);
    assert_eq!(tiles.radius(), 64);
    // A flood of requests: the latest wins, at most one applied per cooldown.
    tiles.request(10);
    tiles.request(20);
    assert_eq!(tiles.superseded_requests, 1);
    for _ in 1..COOLDOWN {
        assert!(tiles.apply_request().is_none());
    }
    let change = tiles.apply_request().unwrap();
    assert_eq!(change.chunks, 20);
    assert_eq!(tiles.desired(), desired_tiles((0, 0), 20).as_slice());
    // Every applied request is answered, even one that changes nothing.
    for _ in 1..COOLDOWN {
        assert!(tiles.apply_request().is_none());
    }
    tiles.request(20);
    assert_eq!(tiles.apply_request().unwrap().chunks, 20);
    assert_eq!(tiles.requests, 4);
}

#[test]
fn the_desired_tiles_change_only_with_the_column() {
    let mut tiles = asking(64, 30, (0, 0));
    let first = tiles.desired().to_vec();
    // Same column: nothing computed again (the cursor stays).
    send(&mut tiles, &Server::default());
    assert!(tiles.follow((0, 0)).is_empty());
    assert_eq!(tiles.desired(), first.as_slice());
    tiles.follow((1, 0));
    assert_eq!(tiles.desired(), desired_tiles((1, 0), 30).as_slice());
}

#[test]
fn the_window_is_never_exceeded_and_acks_free_at_most_in_flight() {
    let mut tiles = asking(4, 30, (0, 0));
    let (sent, _) = send(&mut tiles, &Server::default());
    assert_eq!(sent.len(), 4);
    assert_eq!(tiles.in_flight(), 4);
    // Full window: nothing more until an ack.
    assert!(send(&mut tiles, &Server::default()).0.is_empty());
    assert!(!tiles.ack(3, 0));
    assert_eq!(
        (tiles.acked, tiles.excess_acks, tiles.in_flight()),
        (3, 0, 1)
    );
    assert_eq!(send(&mut tiles, &Server::default()).0.len(), 3);
    // An ack beyond what is in flight frees what is, and the rest is counted (past the
    // abuse threshold: reported).
    assert!(tiles.ack(100, 0));
    assert_eq!(
        (tiles.acked, tiles.excess_acks, tiles.in_flight()),
        (7, 96, 0)
    );
    // An empty ack is an excess too.
    tiles.ack(0, 1);
    assert_eq!(tiles.excess_acks, 97);
    assert_eq!(tiles.sent, 7);
}

#[test]
fn abusive_acks_are_reported_once() {
    let mut tiles = asking(2, 30, (0, 0));
    // Over the per-frame cap (the window): dropped unread.
    assert!(!tiles.ack(0, 2));
    assert_eq!(tiles.dropped_acks, 1);
    let mut reported = 0;
    for nth in 0..20 {
        if tiles.ack(5, nth % 2) {
            reported += 1;
        }
    }
    assert_eq!(reported, 1);
    assert!(tiles.abusive());
    assert!(tiles.excess_acks + tiles.dropped_acks >= THRESHOLD);
}

#[test]
fn the_budget_bounds_what_is_sent() {
    let mut tiles = asking(64, 30, (0, 0));
    let server = Server::default();
    let cost = i64::try_from(tile_cost(&payload())).unwrap();
    // A budget of two and a half tiles: three go (the last one overdraws, as a chunk does).
    let mut budget = 2 * cost + cost / 2;
    let (sent, _) = split(tiles.next_tiles(&mut budget, |key, held| server.lookup(key, held)));
    assert_eq!(sent.len(), 3);
    assert!(budget < 0);
    assert_eq!(tiles.sent_bytes, 3 * u64::try_from(cost).unwrap());
    // Nothing left: nothing sent.
    let (sent, _) = split(tiles.next_tiles(&mut budget, |key, held| server.lookup(key, held)));
    assert!(sent.is_empty());
}

#[test]
fn tiles_go_nearest_first_and_wait_for_the_first_not_built() {
    let mut tiles = asking(64, 40, (0, 0));
    let desired = tiles.desired().to_vec();
    let server = Server {
        built: Some(vec![desired[0], desired[1], desired[3]]),
        ..Server::default()
    };
    let (sent, _) = send(&mut tiles, &server);
    assert_eq!(sent, vec![(desired[0], 0), (desired[1], 0)]);
    // The builds the stream asks for are those after where it stopped, nearest first.
    let wanted = tiles.to_build(2, |key, held| {
        held.is_none() && !server.built.as_ref().unwrap().contains(&key)
    });
    let keys: Vec<TileKey> = wanted.iter().map(|&(_, key)| key).collect();
    assert_eq!(keys, vec![desired[2], desired[4]]);
    // A tile that will never be built is skipped.
    let server = Server {
        built: Some(vec![desired[3]]),
        missing: vec![desired[2]],
        ..Server::default()
    };
    let (sent, _) = send(&mut tiles, &server);
    assert_eq!(sent, vec![(desired[3], 0)]);
}

#[test]
fn a_newer_revision_is_sent_again() {
    let mut tiles = asking(1_024, 20, (0, 0));
    let mut server = Server::default();
    let (sent, _) = send(&mut tiles, &server);
    assert_eq!(sent.len(), tiles.desired().len());
    let far = tiles.desired()[tiles.desired().len() - 1];
    server.revisions.insert(far, 1);
    // Not told yet: the stream's cursor is past it.
    assert!(send(&mut tiles, &server).0.is_empty());
    tiles.revisions_bumped(&[far]);
    let (sent, unloaded) = send(&mut tiles, &server);
    assert_eq!(sent, vec![(far, 1)]);
    assert!(unloaded.is_empty());
    assert_eq!(tiles.held(far), Some(1));
}

/// Acknowledges every tile in flight, as an honest client does.
fn ack_all(tiles: &mut TileStream) {
    let count = u16::try_from(tiles.in_flight()).unwrap();
    if count > 0 {
        assert!(!tiles.ack(count, 0));
    }
}

#[test]
fn unloads_wait_for_their_replacements() {
    let mut tiles = asking(64, 60, (0, 0));
    loop {
        let (sent, _) = send(&mut tiles, &Server::default());
        ack_all(&mut tiles);
        if sent.is_empty() {
            break;
        }
    }
    assert_eq!(tiles.held_len(), tiles.desired().len());
    // A move: tiles change level ahead and behind, some leave the disc.
    let unloaded_at_once = tiles.follow((40, 0));
    assert_replaced(&tiles, &unloaded_at_once);
    assert!(!unloaded_at_once.is_empty(), "tiles left the disc");
    let held_before = tiles.held_len();
    // Nothing built yet: no stale tile overlapping a desired one goes.
    let nothing = Server {
        built: Some(Vec::new()),
        ..Server::default()
    };
    let (sent, unloaded) = send(&mut tiles, &nothing);
    assert!(sent.is_empty() && unloaded.is_empty());
    assert_eq!(tiles.held_len(), held_before);
    // Built one at a time: each unload comes once its replacements are all held.
    let desired = tiles.desired().to_vec();
    let mut built = Vec::new();
    let mut unloads = 0;
    for key in desired {
        built.push(key);
        let server = Server {
            built: Some(built.clone()),
            ..Server::default()
        };
        let (_, unloaded) = send(&mut tiles, &server);
        ack_all(&mut tiles);
        assert_replaced(&tiles, &unloaded);
        unloads += unloaded.len();
    }
    assert!(unloads > 0, "level changes unload tiles");
    // In the end the client holds exactly the desired tiles.
    assert_eq!(tiles.held_len(), tiles.desired().len());
    for &key in tiles.desired() {
        assert!(tiles.held(key).is_some());
    }
}

#[test]
fn turning_the_far_view_off_unloads_everything() {
    let mut tiles = asking(1_024, 30, (0, 0));
    let (sent, _) = send(&mut tiles, &Server::default());
    for _ in 1..COOLDOWN {
        tiles.apply_request();
    }
    tiles.request(0);
    let change = tiles.apply_request().unwrap();
    assert_eq!(change.chunks, 0);
    assert_eq!(change.unload.len(), sent.len());
    assert_eq!(tiles.held_len(), 0);
    assert!(tiles.desired().is_empty());
}

/// Review of L4/L5: a stream asks for no more builds than its window can take now, so a
/// client that never acks has at most its window built, never tiles ahead without end.
#[test]
fn builds_are_asked_only_for_the_windows_room() {
    let mut tiles = asking(4, 30, (0, 0));
    let needs_all = |_: TileKey, _: Option<u32>| true;
    assert_eq!(tiles.to_build(100, needs_all).len(), 4, "the whole window");
    let _ = send(&mut tiles, &Server::default());
    assert_eq!(tiles.in_flight(), 4);
    assert!(
        tiles.to_build(100, needs_all).is_empty(),
        "a full window asks for nothing"
    );
    tiles.ack(1, 0);
    assert_eq!(tiles.to_build(100, needs_all).len(), 1, "one slot freed");
}
