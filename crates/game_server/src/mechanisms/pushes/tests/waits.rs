//! A push put off or given up: chunks not loaded, players in the way, no room, a spent budget.

use std::sync::Arc;

use super::{EAST, HERE, MOVER, on};
use crate::edit::test_game::{Game, at, body};
use crate::mechanisms::Mechanism;
use crate::mechanisms::pushes::*;
use crate::world::ModifiedCaps;

/// A cell that is not loaded is never taken for free: the push waits for its chunk.
#[test]
fn a_push_waits_for_the_chunk_it_would_enter() {
    let mut game = Game::pushing();
    let mover = on(30);
    game.set(mover, "press[facing=east]");
    game.set(on(31), "rock");
    game.switch(mover, true);
    game.settle();
    assert_eq!(game.name(on(31)), "rock");
    assert_eq!(game.updates.pushes.blocked(), 1);
    game.load(EAST, ChunkStorage::default());
    game.settle();
    assert_eq!(game.name(on(31)), "air");
    assert_eq!(game.name(on(32)), "rock");
    assert_eq!(game.updates.pushes.blocked(), 0);
}

/// Nor is what a mover holds out ever left behind: it comes back once the chunk of its head is
/// there.
#[test]
fn a_mover_waits_for_the_chunk_of_its_head() {
    let mut game = Game::pushing();
    let mover = on(31);
    game.set(mover, "pin[extended=1,facing=east]");
    game.updates.push(mover);
    game.settle();
    let out = game.id("pin[extended=1,facing=east]");
    assert_eq!(game.world.block(mover), Some(out));
    assert_eq!(game.updates.pushes.blocked(), 1);
    let mut east = ChunkStorage::default();
    east.set(on(32).split().1, game.id("plate[facing=east]"));
    game.load(EAST, east);
    game.settle();
    assert_eq!(game.world.block(mover), Some(game.id("pin[facing=east]")));
    assert_eq!(game.name(on(32)), "air");
}

/// What took the place of what a mover holds out stays there: nothing is written over it.
#[test]
fn a_block_where_a_mover_reaches_stays() {
    let mut game = Game::pushing();
    game.row(&["long[extended=1,facing=east,on=true]", "rock", "glue"]);
    game.updates.push(MOVER);
    game.settle();
    game.line(&["long", "rock", "air", "glue"]);
    assert_eq!(game.pushed(), (1, 1, 0));
}

/// A player is not moved, nor closed in: the push is made once they left.
#[test]
fn a_player_in_the_way_puts_a_push_off() {
    for (row, stands) in [
        (["press[facing=east]", "rock"], on(7)),
        (["ram[facing=east]", "air"], on(6)),
    ] {
        let mut game = Game::pushing();
        game.row(&row);
        game.bodies = vec![body(stands)];
        game.switch(MOVER, true);
        game.ticks(20);
        assert_eq!(game.pushed(), (0, 0, 0));
        assert_eq!(game.updates.pushes.put_off, 21, "once a tick");
        game.bodies.clear();
        game.tick(&[]);
        assert_eq!(game.updates.pushes.made, 1);
        assert_ne!(game.name(stands), "air");
    }
}

/// A push takes its room among the modified chunks whole or not at all.
#[test]
fn a_push_without_room_moves_nothing() {
    let mut game = Game::pushing();
    game.load(EAST, ChunkStorage::default());
    game.set(on(30), "press[facing=east,on=true]");
    game.set(on(31), "rock");
    game.caps = ModifiedCaps {
        global: 1,
        per_client: 1,
    };
    // From one chunk to the other: two places.
    game.updates.push(on(30));
    for _ in 0..50 {
        assert!(!game.tick(&[]).has_changes());
    }
    assert_eq!(game.residency.modified_len(), 0);
    assert_eq!(game.updates.pushes.refused, 1, "asked once, not each tick");
    assert_eq!(game.updates.catch_up.held(), 1);
    game.caps = ModifiedCaps {
        global: 2,
        per_client: 2,
    };
    game.updates.catch_up.release_held(1);
    game.settle();
    assert_eq!(game.name(on(32)), "rock");
}

/// Unloaded between two steps, a mover is found again on its way when its chunk loads.
#[test]
fn a_mover_goes_on_after_an_unload() {
    let mut game = Game::pushing();
    game.row(&["ram[facing=east]", "rock"]);
    game.switch(MOVER, true);
    game.line(&["ram", "plate", "rock"]);
    let blocks = game.world.chunk(HERE).unwrap().clone();
    game.world.remove_chunk(HERE);
    game.updates.pushes.unloaded(HERE);
    game.updates.falls.unloaded(HERE);
    game.updates.catch_up.unloaded(HERE);
    game.settle();
    game.load(HERE, blocks);
    game.settle();
    game.line(&["ram", "rod", "rod", "plate", "rock"]);
    assert_eq!(game.count("rock"), 1);

    // One where it wants to be owes nothing.
    let rules = Arc::clone(&game.updates.pushes.rules);
    let mut scan = SupportScan::default();
    rules.scan(game.world.chunk(HERE).unwrap(), None, &mut scan);
    assert!(scan.unsupported.is_empty());
}

/// A delay runs before each way, and a mover switched back meanwhile stays.
#[test]
fn a_delay_comes_before_the_first_step() {
    let mut game = Game::pushing();
    game.row(&["slow[facing=east]", "rock"]);
    game.switch(MOVER, true);
    game.ticks(2);
    game.line(&["slow", "rock", "air"]);
    game.tick(&[]);
    game.line(&["slow", "air", "rock"]);
    game.settle();

    game.switch(MOVER, false);
    game.tick(&[]);
    game.switch(MOVER, true);
    game.settle();
    assert_eq!(game.pushed(), (1, 1, 0), "it never went back");
    game.switch(MOVER, false);
    game.settle();
    game.line(&["slow", "air", "rock"]);
    assert_eq!(game.pushed(), (2, 1, 0));
}

/// However many movers go at once, a tick makes no more than its budget and one push, and the
/// queue goes on beside them.
#[test]
fn a_tick_pushes_within_its_budget() {
    let mut game = Game::pushing();
    game.budget.updates = 8;
    let movers: Vec<BlockPos> = (0..20).map(|z| at(5, 5, z)).collect();
    for &pos in &movers {
        game.set(pos, "ram[facing=east,on=true]");
        game.set(at(6, 5, pos.z), "rock");
        game.updates.push(pos);
    }
    let mut most = 0;
    for _ in 0..200 {
        let before = game.updates.pushes.made;
        game.tick(&[]);
        most = most.max(game.updates.pushes.made - before);
    }
    // Three cells or more each.
    assert!((1..=4).contains(&most), "{most} pushes in one tick");
    game.settle();
    assert_eq!(game.updates.pushes.made, 60);
    for &pos in &movers {
        assert_eq!(game.name(at(9, 5, pos.z)), "rock");
    }
}
