//! Each way a block goes is said once, with what is to come out of it.

use game_voxel::ChunkStorage;

use super::*;
use crate::edit::test_game::{Game, START, at};
use crate::mechanisms::TimedWorld;

const BLOCKS: [(&str, &str); 14] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        "door.ron",
        "(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)])])",
    ),
    (
        "flower.ron",
        "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
    ),
    (
        "frail.ron",
        "(color: (1, 1, 1), components: [push(reaction: breaks)])",
    ),
    ("heap.ron", "(color: (1, 1, 1), components: [falls()])"),
    (
        "mist.ron",
        "(solid: false, opaque: false, color: (1, 1, 1))",
    ),
    (
        "one.ron",
        "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ),
    (
        "pod.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            interact(property: \"on\", action: toggle), responds(rules: [
            (on: [pressed], do: [drops(), drops(table: \"ns:pods\")])])])",
    ),
    // Offers the middle of its top alone: nothing can land on it.
    (
        "post.ron",
        "(color: (1, 1, 1), opaque: false, components: [shape(collision: boxes([(6, 0, 6, 10, 16, 10)]))])",
    ),
    (
        "press.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: facing), pushes(when: { \"on\": true })])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        "shed.ron",
        "(color: (1, 1, 1), components: [
            timed(stages: [s(1)], on_complete: becomes(block: \"mossholm:mist\", gives: true))])",
    ),
    (
        "tuft.ron",
        "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable])",
    ),
    (
        "two.ron",
        "(color: (2, 2, 2), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ),
];

fn game() -> Game {
    let mut game = Game::of(&BLOCKS);
    game.time(TimedWorld {
        seed: 42,
        opened: 1_000,
        max_unloaded_ticks: 1_000_000,
        max_per_chunk: 64,
    });
    game.load(START.chunk(), ChunkStorage::default());
    game
}

/// What went, as `(where, block, way, what it gives)`.
fn went(game: &Game, frame: &mut FrameEdits) -> Vec<(BlockPos, String, Way, Gives)> {
    let gone = frame.take_gone();
    assert!(frame.take_gone().is_empty(), "taken once");
    gone.into_iter()
        .map(|gone| {
            assert_eq!(gone.by, None);
            let block = game.registry.block_type(gone.block).unwrap();
            let name = game.registry.type_name(block).unwrap();
            let name = name.trim_start_matches("mossholm:").to_owned();
            (gone.pos, name, gone.way, gone.gives)
        })
        .collect()
}

#[test]
fn what_nothing_holds_any_more_gives_what_its_file_says() {
    let mut game = game();
    let over = at(START.x, START.y + 1, START.z);
    game.set(START, "rock");
    game.set(over, "flower");
    let mut frame = game.tick(&[(START, "air")]);
    let expected = [(over, "flower".to_owned(), Way::Unsupported, Gives::Own)];
    assert_eq!(went(&game, &mut frame), expected);
}

/// Where it broke, not where it hung.
#[test]
fn what_cannot_land_gives_where_it_broke() {
    let mut game = game();
    let up = |y| at(START.x, y, START.z);
    game.set(up(3), "post");
    for (y, name) in [(9, "rock"), (10, "heap"), (11, "heap")] {
        game.set(up(y), name);
    }
    let mut frame = game.tick(&[(up(9), "air")]);
    let one = (up(4), "heap".to_owned(), Way::Landed, Gives::Own);
    assert_eq!(went(&game, &mut frame), [one.clone(), one]);
}

/// What a block that falls lands on, and takes the place of, is crushed.
#[test]
fn what_a_fall_lands_on_gives() {
    let mut game = game();
    let up = |y| at(START.x, y, START.z);
    for (y, name) in [(3, "rock"), (4, "tuft"), (9, "rock"), (10, "heap")] {
        game.set(up(y), name);
    }
    let mut frame = game.tick(&[(up(9), "air")]);
    assert_eq!(game.name(up(4)), "heap");
    let expected = [(up(4), "tuft".to_owned(), Way::Crushed, Gives::Own)];
    assert_eq!(went(&game, &mut frame), expected);
}

#[test]
fn what_a_push_crushes_gives_and_what_it_moves_does_not() {
    let mut game = game();
    game.row(&["press[facing=east]", "rock", "frail"]);
    let mut frame = game.tick(&[(START, "press[facing=east,on=true]")]);
    let crushed = at(START.x + 2, START.y, START.z);
    let expected = [(crushed, "frail".to_owned(), Way::Crushed, Gives::Own)];
    assert_eq!(went(&game, &mut frame), expected);
}

/// The change itself gives nothing, so that a container which time turns into another is still seen to go.
#[test]
fn what_time_turns_gives_when_it_says_so() {
    let mut game = game();
    game.tick(&[(START, "shed")]);
    let mut found = Vec::new();
    for _ in 0..40 {
        let mut frame = game.tick(&[]);
        found.extend(went(&game, &mut frame));
    }
    assert_eq!(game.name(START), "mist");
    let shed = |gives| (START, "shed".to_owned(), Way::Changed, gives);
    assert_eq!(found, [shed(Gives::Nothing), shed(Gives::Own)]);
}

/// A rule gives without the block going, as often as it runs.
#[test]
fn a_rule_gives_each_time_it_runs() {
    let mut game = game();
    game.set(START, "pod");
    for _ in 0..2 {
        game.presses.push(START);
        let mut found = Vec::new();
        for _ in 0..3 {
            let mut frame = game.tick(&[]);
            found.extend(went(&game, &mut frame));
        }
        let pod = |gives| (START, "pod".to_owned(), Way::Changed, gives);
        let table = Gives::Table(Arc::from("ns:pods"));
        assert_eq!(found, [pod(Gives::Own), pod(table)]);
    }
    assert_eq!(game.name(START), "pod");
}

#[test]
fn a_block_of_several_cells_gives_once() {
    let game = game();
    let door = game.id("door");
    let mut frame = FrameEdits::default();
    for part in 0..2 {
        let old = Cell::single(game.registry.as_part(door, part).unwrap());
        let new = Cell::single(BlockId::AIR);
        let pos = at(START.x, START.y + i32::from(part), START.z);
        frame.went(&game.registry, pos, [old, new], Way::Broken, None);
    }
    let gives: Vec<Gives> = (frame.take_gone().into_iter())
        .map(|gone| gone.gives)
        .collect();
    assert_eq!(gives, [Gives::Own, Gives::Nothing]);
}

/// Of a cell with two parts, each gives when it goes; what stays, and air, give nothing.
#[test]
fn each_part_of_a_cell_gives_its_own() {
    let game = game();
    let [one, two] = ["one", "two"].map(|name| game.id(name));
    let both = Cell {
        first: one,
        second: two,
    };
    let left = |left: Cell| {
        let mut frame = FrameEdits::default();
        frame.went(&game.registry, START, [both, left], Way::Broken, None);
        let gone = frame.take_gone().into_iter();
        gone.map(|gone| gone.block).collect::<Vec<_>>()
    };
    assert_eq!(left(Cell::single(two)), [one]);
    assert_eq!(left(Cell::single(BlockId::AIR)), [one, two]);
    assert_eq!(left(both), []);
}
