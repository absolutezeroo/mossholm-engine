//! Blocks of several cells, and cells of two blocks.

use super::{ABOVE, AT, HERE, east};
use crate::edit::test_game::{Game, at, body};
use crate::mechanisms::responses::*;

/// Two blocks in one cell answer nothing, whichever of them would.
#[test]
fn two_blocks_in_one_cell_answer_nothing() {
    let mut game = Game::answering();
    let halves = Cell {
        first: game.id("half[half_cell=bottom]"),
        second: game.id("other[half_cell=top]"),
    };
    game.set(AT, "switch");
    game.world
        .write_cell(&game.registry, east(1), halves)
        .unwrap();
    game.press(AT);
    game.settle();
    assert_eq!(game.ran(), (1, 0));
    let local = east(1).split().1;
    let mut blocks = ChunkStorage::default();
    let mut parts = ChunkStorage::default();
    blocks.set(local, halves.first);
    let rules = &game.updates.responses.rules;
    assert_eq!(rules.scan(&blocks, Some(&parts)), [local]);
    parts.set(local, halves.second);
    assert!(rules.scan(&blocks, Some(&parts)).is_empty());

    game.set(east(1), "half[half_cell=bottom]");
    game.press(AT);
    game.settle();
    assert_eq!(game.name(east(1)), "rock");
}

/// A block of several cells changes whole, whichever part was told; one with a part in a chunk not
/// loaded waits for it.
#[test]
fn a_block_of_several_cells_answers_whole() {
    let mut game = Game::answering();
    let above = at(AT.x + 1, AT.y + 1, AT.z);
    game.row(&["switch", "door"]);
    game.set(above, "door[part=1]");
    game.press(AT);
    game.ticks(1);
    assert_eq!(game.tick(&[]).records().count(), 2);
    assert!(game.is_on(east(1)) && game.is_on(above));
    assert_eq!(game.value(above, "part"), 1);

    let mut game = Game::answering();
    game.load(ABOVE, ChunkStorage::default());
    let (low, high, switch) = (at(5, 31, 5), at(5, 32, 5), at(4, 31, 5));
    game.set(low, "door");
    game.set(high, "door[part=1]");
    game.set(switch, "switch");
    let blocks = game.unload(ABOVE);
    game.press(switch);
    game.ticks(5);
    assert!(!game.is_on(low));
    assert_eq!(game.updates.responses.len(), 1, "parked");
    game.load(ABOVE, blocks);
    game.settle();
    assert!(game.is_on(low) && game.is_on(high));
}

/// What touches one cell of a block touches the block: the half that nothing touches does not say
/// the contrary, and what one half becomes tells the other nothing.
#[test]
fn a_block_of_several_cells_is_one_block() {
    let mut game = Game::answering();
    let above = at(AT.x, AT.y + 1, AT.z);
    let beside = at(AT.x + 1, AT.y + 1, AT.z);
    game.row(&["hatch", "lamp"]);
    game.set(above, "hatch[part=1]");
    game.tick(&[(beside, "rock")]);
    game.settle();
    assert!(game.is_on(AT) && game.is_on(above));
    assert!(game.is_on(east(1)), "beside the other cell");
    // Itself and the lamp, once.
    assert_eq!(game.ran(), (2, 1));

    // One goes, another comes elsewhere: still beside it.
    game.tick(&[(beside, "air"), (at(AT.x, AT.y - 1, AT.z), "rock")]);
    game.settle();
    assert!(game.is_on(AT));
    assert_eq!(game.ran(), (2, 1));
    game.tick(&[(at(AT.x, AT.y - 1, AT.z), "air")]);
    game.settle();
    assert!(!game.is_on(AT) && !game.is_on(above));

    // Found once when it comes, in whichever chunk.
    game.set(beside, "rock");
    game.reload(HERE);
    assert_eq!(game.updates.responses.len(), 1);
    game.settle();
    assert!(game.is_on(AT));
    assert_eq!(game.ran(), (5, 2));
}

/// From one cell of a block to the other is no step.
#[test]
fn a_block_of_several_cells_feels_one_step() {
    let mut game = Game::answering();
    game.row(&["mat", "mat[part=1]"]);
    let over = |x: i32| body(at(AT.x + x, AT.y + 1, AT.z));
    let mut between = over(0);
    between.min.x += game_voxel::SUB_BLOCK_UNITS / 2;
    between.max.x += game_voxel::SUB_BLOCK_UNITS / 2;
    for body in [over(0), between, over(1), over(0)] {
        game.bodies = vec![body];
        game.tick(&[]);
        assert!(game.is_on(AT) && game.is_on(east(1)));
    }
    assert_eq!(game.ran(), (1, 0));
    game.bodies.clear();
    game.tick(&[]);
    game.bodies = vec![over(1)];
    game.tick(&[]);
    assert!(!game.is_on(AT));
}

/// Of a block of two cells the first alone waits, and what it makes changes both.
#[test]
fn two_cells_that_wait_answer_once() {
    let mut game = Game::answering();
    let above = at(AT.x, AT.y + 1, AT.z);
    game.tick(&[(AT, "tall[on=true]"), (above, "tall[on=true,part=1]")]);
    assert_eq!(game.updates.scheduled.len(), 1);
    assert_eq!(game.changes(AT, 40), [14]);
    assert!(!game.is_on(AT) && !game.is_on(above));
    assert_eq!(game.ran(), (1, 0));
}

/// A half whose chunk comes later does not beat beside the first.
#[test]
fn a_block_of_two_chunks_tells_one_time() {
    let mut game = Game::answering();
    let over = ChunkPos::new(0, 1, 0);
    game.load(over, ChunkStorage::default());
    let [low, high, lamp] = [at(5, 31, 5), at(5, 32, 5), at(6, 31, 5)];
    assert_eq!((low.chunk(), high.chunk()), (HERE, over));
    game.set(lamp, "lamp");
    game.tick(&[(low, "beat[on=true]"), (high, "beat[on=true,part=1]")]);
    game.ticks(10);
    game.reload(over);
    assert_eq!(game.changes(lamp, 100), [20, 50, 80]);
}
