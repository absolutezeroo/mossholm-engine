//! Players in a block, on it or in the way of its answer.

use super::{AT, east};
use crate::edit::FrameEdits;
use crate::edit::test_game::{Game, at, body, fluid_alone};

/// No block closes on a player: the rule waits, and what it tells with it, then runs once.
#[test]
fn a_player_in_the_way_puts_a_rule_off() {
    let mut game = Game::answering();
    game.responses.retry_ticks = 2;
    game.row(&["switch", "mist", "lamp"]);
    game.bodies = vec![body(east(1))];
    game.press(AT);
    game.ticks(6);
    assert_eq!(game.name(east(1)), "mist");
    assert!(!game.is_on(east(2)));
    assert_eq!(game.updates.responses.put_off, 3);
    assert_eq!(game.updates.responses.len(), 1);
    game.bodies.clear();
    game.settle();
    assert_eq!(game.name(east(1)), "rock");
    assert!(game.is_on(east(2)));
    // The switch, the mist and the lamp.
    assert_eq!(game.ran(), (3, 2));
}

/// Feet on a block are felt in the tick they come and in the one they go, once each, however long
/// they stay; one of two players leaving changes nothing.
#[test]
fn a_block_feels_who_stands_on_it() {
    let mut game = Game::answering();
    game.row(&["tread"]);
    let over = body(at(AT.x, AT.y + 1, AT.z));
    game.bodies = vec![over];
    game.tick(&[]);
    assert!(game.is_on(AT));
    game.ticks(20);
    assert_eq!(game.ran(), (1, 0));

    game.bodies = vec![over, over];
    game.ticks(2);
    assert_eq!(game.ran(), (2, 0), "it is on already: nothing changes");
    game.bodies = vec![over];
    game.ticks(2);
    assert!(game.is_on(AT));
    assert_eq!(game.ran(), (2, 0));

    // A jump: off the ground is off it.
    let mut jump = over;
    jump.min.y += game_voxel::SUB_BLOCK_UNITS / 2;
    jump.max.y += game_voxel::SUB_BLOCK_UNITS / 2;
    game.bodies = vec![jump];
    game.tick(&[]);
    assert!(!game.is_on(AT));
    game.bodies = vec![over];
    game.tick(&[]);
    assert!(game.is_on(AT));

    // Gone from the world, as one that leaves the server.
    game.bodies.clear();
    game.tick(&[]);
    assert!(!game.is_on(AT));
}

/// Whoever may not interact is not felt, but no block closes on them either.
#[test]
fn a_block_does_not_feel_a_visitor() {
    let mut game = Game::answering();
    game.row(&["tread"]);
    let over = body(at(AT.x, AT.y + 1, AT.z));
    game.visitors = vec![over];
    game.ticks(3);
    assert!(!game.is_on(AT));
    assert_eq!(game.ran(), (0, 0));
    game.bodies = vec![over];
    game.tick(&[]);
    assert!(game.is_on(AT));

    let mut game = Game::answering();
    game.row(&["switch", "mist"]);
    game.visitors = vec![body(east(1))];
    game.press(AT);
    game.ticks(6);
    assert_eq!(game.name(east(1)), "mist");
    game.visitors.clear();
    game.settle();
    assert_eq!(game.name(east(1)), "rock");
}

/// A block no one can stand on feels who is in the outline they aim at.
#[test]
fn a_block_feels_who_is_in_it() {
    let mut game = Game::answering();
    game.row(&["plate", "tread"]);
    game.bodies = vec![body(AT)];
    game.tick(&[]);
    assert!(game.is_on(AT));
    assert!(!game.is_on(east(1)), "beside it is not on it");
    // Over the plate, in its cell.
    let mut over = body(AT);
    over.min.y += game_voxel::SUB_BLOCK_UNITS / 4;
    over.max.y += game_voxel::SUB_BLOCK_UNITS / 4;
    game.bodies = vec![over];
    game.tick(&[]);
    assert!(!game.is_on(AT));
}

/// The fluid of its own cell is told to a block, and is no change of the block.
#[test]
fn a_block_feels_the_fluid_of_its_cell() {
    fn fill(game: &mut Game, fluid: &str) {
        let fluid = game.id(fluid);
        let cell = game.world.cell(AT).unwrap();
        game.world.set_fluid(AT, fluid).unwrap();
        let mut frame = FrameEdits::default();
        fluid_alone(&mut frame, 0);
        frame.record(&mut game.messages, AT, [cell, cell], fluid);
        frame.notice(
            &game.world,
            &game.registry,
            &mut game.updates.responses,
            game.responses,
            game.now,
        );
        game.now += 1;
    }
    let mut game = Game::answering();
    game.set(AT, "sieve");
    game.set(east(1), "flip");
    fill(&mut game, "flow");
    assert_eq!(game.updates.responses.len(), 1);
    game.settle();
    assert!(game.is_on(AT));
    fill(&mut game, "air");
    game.settle();
    assert!(!game.is_on(AT));
    assert_eq!(game.ran(), (2, 0));
}
