//! What goes with a push: its way, its strength, what sticks, blocks of several cells.

use game_voxel::WORLD_MAX_Y;

use super::{BLOCKS, MOVER, on};
use crate::edit::test_game::{Game, apply, at, body, told};
use crate::mechanisms::pushes::*;

/// What a push does to a block is what its file says, or what it is.
#[test]
fn each_block_takes_a_push_its_way() {
    for (name, moves, broken) in [
        ("rock", true, 0),
        ("slick", true, 0),
        ("reed", false, 1),
        ("frail", false, 1),
    ] {
        let mut game = Game::pushing();
        game.row(&["press[facing=east]", name]);
        game.switch(MOVER, true);
        game.line(&["press", "air", if moves { name } else { "air" }]);
        assert_eq!(game.pushed(), (1, u64::from(moves), broken), "{name}");
        game.settle();
    }
    // One that stays, one nothing breaks, one that is out, what one holds out.
    for name in [
        "anchor",
        "bedrock",
        "press[extended=1,facing=up,on=true]",
        "plate[facing=up]",
    ] {
        let mut game = Game::pushing();
        game.row(&["press[facing=east]", "rock", name]);
        let before = game.world.block(on(7));
        game.switch(MOVER, true);
        game.line(&["press", "rock"]);
        assert_eq!(game.world.block(on(7)), before);
        assert_eq!(game.pushed(), (0, 0, 0), "{name}");
        assert_eq!(game.updates.pushes.blocked(), 1);
        assert!(game.updates.pushes.turns.is_empty(), "it only waits");
    }
}

/// Only a block that moves both ways is pulled; the mover comes back without the others.
#[test]
fn a_pull_takes_only_what_moves() {
    for (name, comes) in [
        ("rock", true),
        ("slick", false),
        ("frail", false),
        ("reed", false),
        ("anchor", false),
        ("bedrock", false),
    ] {
        let mut game = Game::pushing();
        game.row(&["ram[extended=1,facing=east]", "plate[facing=east]", name]);
        game.updates.push(MOVER);
        game.tick(&[]);
        let expected = if comes { [name, "air"] } else { ["air", name] };
        game.line(&["ram", expected[0], expected[1]]);
        game.settle();
        assert_eq!(game.pushed(), (1, u64::from(comes), 0), "{name}");
    }
}

/// Past its strength nothing goes; one block less, and all the others do in that tick.
#[test]
fn a_push_is_as_strong_as_its_weight() {
    let mut game = Game::pushing();
    game.row(&["ram[facing=east]", "heavy", "heavy", "rock", "rock", "rock"]);
    game.switch(MOVER, true);
    game.line(&["ram", "heavy", "heavy", "rock", "rock", "rock"]);
    assert!(game.is_calm() && game.updates.pushes.blocked() == 1);
    game.settle();
    // Far from what stops it: not even asked.
    game.tick(&[(at(5, 9, 9), "rock")]);
    assert!(game.is_calm());
    game.tick(&[(on(10), "air")]);
    game.line(&["ram", "plate", "heavy", "heavy", "rock", "rock"]);
    assert_eq!(game.updates.pushes.blocked(), 0);
}

/// A block that sticks takes along the neighbours it says, when they do not refuse it.
#[test]
fn what_sticks_comes_along() {
    let mut game = Game::pushing();
    game.row(&["press[facing=east]", "glue"]);
    game.set(at(6, 6, 5), "rock");
    game.set(at(6, 4, 5), "anchor");
    game.set(at(6, 5, 6), "resin");
    game.set(at(6, 5, 4), "gum");
    game.set(at(6, 7, 5), "rock");
    game.switch(MOVER, true);
    game.line(&["press", "air", "glue"]);
    assert_eq!(game.name(at(7, 6, 5)), "rock");
    for (pos, name) in [
        (at(6, 4, 5), "anchor"),
        (at(6, 5, 6), "resin"),
        (at(6, 5, 4), "gum"),
        (at(6, 7, 5), "rock"),
    ] {
        assert_eq!(game.name(pos), name, "left where it was");
    }

    let mut game = Game::pushing();
    game.row(&["press[facing=east]", "gum"]);
    game.set(at(6, 6, 5), "gum");
    game.set(at(6, 4, 5), "rock");
    game.switch(MOVER, true);
    game.line(&["press", "air", "gum"]);
    assert_eq!(game.name(at(7, 6, 5)), "gum");
    assert_eq!(game.name(at(6, 4, 5)), "rock");
}

/// Blocks stuck together round the mover would come onto it: none goes.
#[test]
fn a_mover_never_moves_itself() {
    let mut game = Game::pushing();
    let around = [on(6), at(6, 6, 5), at(5, 6, 5), at(4, 6, 5), on(4)];
    game.set(MOVER, "press[facing=east]");
    for pos in around {
        game.set(pos, "glue");
    }
    game.switch(MOVER, true);
    assert!(around.iter().all(|&pos| game.name(pos) == "glue"));
    assert_eq!(game.pushed(), (0, 0, 0));
    game.settle();
    // Without the one that would come onto it, the rest goes over it.
    game.tick(&[(on(4), "air")]);
    game.line(&["press", "air", "glue"]);
    assert_eq!(game.name(at(5, 6, 5)), "glue");
    assert_eq!(game.name(at(4, 6, 5)), "air");
}

/// One part pushed, the whole block goes, and what is before its other part too.
#[test]
fn a_block_of_several_cells_goes_whole() {
    let mut game = Game::pushing();
    game.row(&["press[facing=east]", "tall"]);
    game.set(at(6, 6, 5), "tall[part=1]");
    game.set(at(7, 6, 5), "rock");
    game.switch(MOVER, true);
    game.settle();
    game.line(&["press", "air", "tall", "air"]);
    let above: Vec<String> = (6..9).map(|x| game.name(at(x, 6, 5))).collect();
    assert_eq!(above, ["air", "tall", "rock"]);
    assert_eq!(game.updates.broken, 0);
}

/// Nothing leaves the world; the last cell in it is one like another.
#[test]
fn the_edge_of_the_world_stops_a_push() {
    let mut game = Game::of(&BLOCKS);
    let top = WORLD_MAX_Y - 1;
    game.load(at(5, top, 5).chunk(), ChunkStorage::default());
    let mover = at(5, top - 1, 5);
    game.set(mover, "press[facing=up]");
    game.set(at(5, top, 5), "rock");
    game.set(at(9, top, 9), "press[facing=up]");
    game.switch(mover, true);
    game.switch(at(9, top, 9), true);
    assert_eq!(game.pushed(), (0, 0, 0));
    assert_eq!(game.updates.pushes.blocked(), 2);
    game.settle();
    game.tick(&[(at(5, top, 5), "air")]);
    assert_eq!(game.pushed(), (1, 0, 0));
}

/// The two halves of a cell go as one, for a player in their way and for clients too.
#[test]
fn two_halves_go_together() {
    let mut game = Game::pushing();
    game.row(&["press[facing=east]"]);
    let halves = Cell {
        first: game.id("half[half_cell=bottom]"),
        second: game.id("other[half_cell=top]"),
    };
    game.world
        .write_cell(&game.registry, on(6), halves)
        .unwrap();
    let mut seen = game.world.clone();
    let mut revisions = BTreeMap::new();
    // Over the lower one, in the upper one's way.
    let mut over = body(on(7));
    over.min.y += game_voxel::SUB_BLOCK_UNITS / 2;
    over.max.y += game_voxel::SUB_BLOCK_UNITS / 2;
    game.bodies = vec![over];
    let frame = game.switch(MOVER, true);
    apply(&mut seen, &game.registry, &mut revisions, &told(&frame));
    assert_eq!(game.updates.pushes.put_off, 1);
    game.bodies.clear();
    let frame = game.tick(&[]);
    apply(&mut seen, &game.registry, &mut revisions, &told(&frame));
    for world in [&game.world, &seen] {
        assert_eq!(world.cell(on(6)), Some(Cell::single(BlockId::AIR)));
        assert_eq!(world.cell(on(7)), Some(halves));
    }
}
