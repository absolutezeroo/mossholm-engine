//! What answers may cost: chains and storms that end, turns, full chunks, a world at rest.

use super::{AT, EAST, HERE, east};
use crate::edit::test_game::{Game, at};
use crate::mechanisms::responses::*;

/// Blocks that answer each other, or themselves, for ever stop at the longest chain; the next press
/// starts another.
#[test]
fn a_chain_ends() {
    let mut game = Game::answering();
    game.responses.max_chain = 10;
    game.row(&["switch", "relay", "relay"]);
    for presses in 1..3 {
        game.press(AT);
        game.settle();
        // The switch, then a relay for each word that comes from 1 to 10 rules.
        assert_eq!(game.updates.responses.made, presses * 11);
        assert_eq!(game.updates.responses.ended, presses);
    }

    let mut game = Game::answering();
    game.responses.max_chain = 10;
    game.tick(&[(AT, "flip")]);
    game.settle();
    // From the one that was placed, which comes from none, to the one that comes from 10.
    assert_eq!(game.updates.responses.made, 11);
    assert_eq!(game.updates.responses.ended, 1);
}

/// A block of relays, each of which tells its six neighbours: what waits never grows past what each
/// can be told, no tick does more than its share, and it ends.
#[test]
fn a_storm_is_bounded_and_ends() {
    let mut game = Game::answering();
    game.responses.max_chain = 20;
    game.responses.per_tick = 50;
    game.responses.per_chunk = 40;
    game.fill(5..11, 6..12, 5..11, "relay");
    game.set(AT, "switch");
    game.press(AT);
    let mut made = 0;
    for _ in 0..5_000 {
        if game.is_calm() {
            break;
        }
        let changes = game.tick(&[]).records().count();
        let now = game.updates.responses.made;
        assert!(now - made <= 40 && changes <= 40);
        made = now;
        assert!(game.updates.responses.len() <= 6 * 6 * 6 * 6);
    }
    assert!(game.is_calm());
    assert!(game.updates.responses.ended > 0);
    assert_eq!(game.updates.responses.dropped, 0);
}

/// A chunk never waits for another to be done.
#[test]
fn chunks_take_turns() {
    let mut game = Game::answering();
    game.load(EAST, ChunkStorage::default());
    game.responses.per_tick = 2;
    let lamps = |x: i32| (0..4).map(move |z| at(x, 6, z * 2));
    for pos in lamps(5).chain(lamps(40)) {
        game.set(pos, "lamp");
        let below = at(pos.x, 5, pos.z);
        game.set(below, "switch");
        game.presses.push(below);
    }
    game.responses.per_chunk = 1;
    let on = |game: &Game, x: i32| lamps(x).filter(|&pos| game.is_on(pos)).count();
    for _ in 0..12 {
        game.tick(&[]);
        assert!(on(&game, 5).abs_diff(on(&game, 40)) <= 1);
    }
    game.settle();
    assert_eq!((on(&game, 5), on(&game, 40)), (4, 4));
}

/// What nobody sees waits; what its chunk leaves with is lost, and its words are not kept for
/// another day.
#[test]
fn events_go_with_their_chunk() {
    let mut game = Game::answering();
    game.row(&["switch", "lamp"]);
    game.observed = false;
    game.press(AT);
    game.ticks(20);
    assert_eq!(game.ran(), (0, 0));
    assert_eq!(game.updates.responses.len(), 1);
    game.observed = true;
    game.settle();
    assert!(game.is_on(east(1)));

    game.press(AT);
    game.reload(HERE);
    assert!(game.updates.responses.is_empty());
    game.settle();
    assert!(game.is_on(east(1)));
}

/// A chunk full of blocks that answer its coming gives no more than may wait, and one: the operator
/// is told.
#[test]
fn a_full_chunk_is_cut_short() {
    let game = Game::answering();
    let probe = game.id("probe");
    let full = ChunkStorage::from_fn(|_| probe);
    let answering = game.updates.responses.rules.scan(&full, None);
    assert_eq!(answering.len(), MAX_QUEUED_RESPONSES_PER_CHUNK + 1);
}

/// Blocks that could answer everything, left alone, have nothing waiting; nor does a change far from
/// them.
#[test]
fn a_world_at_rest_costs_nothing() {
    let mut game = Game::answering();
    let names = [
        "probe", "relay", "tread", "clock", "timer", "flip", "sieve", "door",
    ];
    for (x, name) in (0..).zip(names) {
        game.fill(x..x + 1, 0..4, 0..16, name);
    }
    assert!(game.updates.responses.is_empty());
    game.tick(&[(at(20, 20, 20), "rock")]);
    assert!(game.updates.responses.is_empty());
    game.settle();
    assert_eq!(game.updates.scheduled.len(), 0);
    assert_eq!(game.ran(), (0, 0));
}
