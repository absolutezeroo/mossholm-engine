//! What a signal does over whole ticks: it is as strong everywhere as its sources make it, whatever
//! changed in which order, whatever the budget and whatever loads when; nothing keeps itself lit; and
//! blocks at rest cost nothing.

use std::collections::BTreeMap;
use std::sync::Arc;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::WorldToClient;
use proptest::prelude::*;

use game_voxel::registry::BlockNameRow;

use super::*;
use crate::edit::Reached;
use crate::edit::test_game::{FLOW, Game, SPREAD, Wave, apply, at, share, told};
use crate::mechanisms::{BlockCounters, FlowUpdates};
use crate::world::{ChunkCells, ModifiedCaps, SavedBlocks};

/// A block that carries, with this and that more in its `carries`.
macro_rules! carrier {
    ($more:literal, $components:literal) => {
        concat!(
            "(color: (1, 1, 1), opaque: false, properties: { \"power\": int(0, 15) }, components: [
                signal(carries: (shows: \"power\"",
            $more,
            ")), shape(collision: empty)",
            $components,
            "])"
        )
    };
}

/// A block that weighs a signal against another, with this and that more in its `compares`.
macro_rules! weigher {
    ($more:literal) => {
        concat!(
            "(color: (1, 1, 1), properties: { \"power\": int(0, 15) }, components: [
                orientable(family: horizontal), signal(
                    gives: [(shows: \"power\", sides: [back], through: [back])],
                    compares: (shows: \"power\", sides: [front], against: [left, right], after_ms: 100",
            $more,
            "))])"
        )
    };
}

const BLOCKS: [(&str, &str); 26] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        // Its own signal comes back to it a while later, the other way round.
        "beat.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: horizontal),
            signal(gives: [(when: { \"on\": false }, level: 15, sides: [back])],
                reads: [(remembers: \"on\", sides: [front], after_ms: 500)])])",
    ),
    (
        // Whole, and a signal goes through it all the same.
        "bulb.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(conducts: true, reads: [(remembers: \"on\")])])",
    ),
    ("climb.ron", carrier!(", climbs: true", "")),
    ("compare.ron", weigher!("")),
    (
        // As long to answer as it is set to, and held by what gives through into its sides.
        "delay.ron",
        "(color: (1, 1, 1), opaque: false,
        properties: { \"held\": bool, \"on\": bool, \"wait\": int(1, 2) }, components: [
            orientable(family: horizontal),
            signal(gives: [(when: { \"on\": true }, level: 15, sides: [back], through: [back])],
                reads: [
                    (when: { \"held\": false }, remembers: \"on\", sides: [front], after_ms: 100,
                        delays: [(when: { \"wait\": 2 }, after_ms: 500)], stretches: true),
                    (remembers: \"held\", sides: [left, right], hears: through),
                ])])",
    ),
    ("dust.ron", carrier!(", climbs: true, points: true", "")),
    ("flow.ron", FLOW),
    (
        "gate.ron",
        "(color: (1, 1, 1), properties: { \"open\": bool, \"powered\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), interact(property: \"open\", action: toggle),
            signal(reads: [(remembers: \"powered\",
                rises: [change(property: \"open\", action: set(value: \"true\"))],
                falls: [change(property: \"open\", action: set(value: \"false\"))])])])",
    ),
    (
        "lamp.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: [(remembers: \"on\")])])",
    ),
    (
        "invert.ron",
        "(color: (1, 1, 1), opaque: false, properties: { \"dark\": bool }, components: [
            signal(gives: [(when: { \"dark\": false }, level: 15,
                    sides: [up, front, back, left, right], through: [up])],
                reads: [(remembers: \"dark\", sides: [down], after_ms: 100)])])",
    ),
    (
        "late.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: [(remembers: \"on\", after_ms: 1000)])])",
    ),
    ("lossy.ron", carrier!(", loss: 4", "")),
    (
        // Goes along its own left and right only.
        "narrow.ron",
        carrier!(", sides: [left, right]", ", orientable(family: horizontal)"),
    ),
    (
        "not.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: horizontal),
            signal(gives: [(when: { \"on\": false }, level: 15, sides: [back])],
                reads: [(remembers: \"on\", sides: [front])])])",
    ),
    (
        "press.ron",
        "(color: (1, 1, 1), opaque: false, properties: { \"on\": bool, \"powered\": bool }, components: [
            orientable(family: facing), pushes(when: { \"on\": true }, pulls: true),
            signal(reads: [(remembers: \"powered\", sides: [back, left, right, up, down],
                rises: [change(property: \"on\", action: set(value: \"true\"))],
                falls: [change(property: \"on\", action: set(value: \"false\"))])])])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        // On whatever is behind it: `facing=up`, on the ground.
        "sheet.ron",
        carrier!(
            ", lies: back, climbs: true, points: true",
            ", orientable(family: facing)"
        ),
    ),
    (
        "strict.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: [(remembers: \"on\", at_least: 10)])])",
    ),
    (
        // Through the blocks around it, too.
        "strong.ron",
        "(color: (1, 1, 1), components: [
            signal(gives: [(level: 9, through: [up, down, front, back, left, right])])])",
    ),
    ("subtract.ron", weigher!(", subtracts: { \"facing\": \"north\" }")),
    (
        "switch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            interact(property: \"on\", action: toggle),
            signal(gives: [(when: { \"on\": true }, level: 15)])])",
    ),
    (
        "up.ron",
        "(color: (1, 1, 1), components: [signal(gives: [(level: 15, sides: [up])])])",
    ),
    (
        // Answers how strong a signal is to its west, and that alone.
        "watch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            responds(rules: [(on: [signal_beside(sides: [left])],
                do: [change(property: \"on\", action: toggle)])])])",
    ),
    ("weak.ron", "(color: (1, 1, 1), components: [signal(gives: [(level: 5)])])"),
    ("wire.ron", carrier!("", "")),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const EAST: ChunkPos = ChunkPos::new(1, 0, 0);
const ON: &str = "switch[on=true]";
const OFF: &str = "switch[on=false]";

/// One chunk and those its edges touch, all of air.
fn game() -> Game {
    game_of(&BLOCKS)
}

fn game_of(files: &[(&str, &str)]) -> Game {
    with_chunks(Game::of(files))
}

fn with_chunks(mut game: Game) -> Game {
    for x in -1..=2 {
        for (y, z) in [
            (-1, -1),
            (-1, 0),
            (0, -1),
            (0, 0),
            (-1, 1),
            (1, -1),
            (0, 1),
            (1, 0),
            (1, 1),
        ] {
            game.load(ChunkPos::new(x, y, z), ChunkStorage::default());
        }
    }
    game
}

fn power(game: &Game, pos: BlockPos) -> u16 {
    game.value(pos, "power")
}

fn on(game: &Game, pos: BlockPos) -> bool {
    game.value(pos, "on") == 1
}

/// A line of `name` along X, from `from` on.
fn line(game: &mut Game, from: BlockPos, length: i32, name: &str) {
    for x in 0..length {
        game.set(at(from.x + x, from.y, from.z), name);
    }
}

/// How strong each block of such a line shows it.
fn powers(game: &Game, from: BlockPos, length: i32) -> Vec<u16> {
    (0..length)
        .map(|x| power(game, at(from.x + x, from.y, from.z)))
        .collect()
}

#[test]
fn a_signal_goes_fifteen_blocks_in_one_tick_and_goes_away_in_one() {
    let mut game = game();
    let first = at(6, 5, 5);
    line(&mut game, first, 18, "wire");
    game.set(at(20, 5, 6), "lamp");
    game.set(at(21, 5, 6), "lamp");

    let frame = game.tick(&[(at(5, 5, 5), ON)]);
    let expected: Vec<u16> = (0..18).map(|x: u16| 15_u16.saturating_sub(x)).collect();
    assert_eq!(powers(&game, first, 18), expected);
    // One message for the block set, one for all the others.
    assert_eq!(told(&frame).len(), 2);
    assert!(!on(&game, at(20, 5, 6)), "it answers at the next tick");
    game.tick(&[]);
    assert!(on(&game, at(20, 5, 6)), "beside the last");
    assert!(!on(&game, at(21, 5, 6)), "beside the one after it");

    let frame = game.tick(&[(at(5, 5, 5), OFF)]);
    assert_eq!(powers(&game, first, 18), [0; 18]);
    assert_eq!(told(&frame).len(), 2);
    assert_eq!(game.updates.signals.made, 2);
    game.tick(&[]);
    assert!(!on(&game, at(20, 5, 6)));
    game.settle();
}

/// The strongest wins, whatever each comes through, and no ring of carriers keeps itself lit.
#[test]
fn a_ring_goes_dark_with_its_last_source() {
    let mut game = game();
    let ring: Vec<BlockPos> = (0..6)
        .flat_map(|step| {
            [
                at(5 + step, 5, 5),
                at(11, 5, 5 + step),
                at(11 - step, 5, 11),
                at(5, 5, 11 - step),
            ]
        })
        .collect();
    for &pos in &ring {
        game.set(pos, "wire");
    }
    let (strong, weak) = (at(4, 5, 5), at(12, 5, 11));
    game.tick(&[(strong, ON), (weak, "weak")]);
    assert_eq!(
        (power(&game, ring[0]), power(&game, at(11, 5, 11))),
        (15, 5)
    );
    let frame = game.tick(&[(strong, "air")]);
    let left: Vec<u16> = ring.iter().map(|&pos| power(&game, pos)).collect();
    assert_eq!(left.iter().max(), Some(&5));
    // Those the weak one feeds never went dark on the way.
    let written = frame.records().filter(|one| one.pos == at(11, 5, 11));
    assert_eq!(written.count(), 0);
    game.tick(&[(weak, "air")]);
    assert!(ring.iter().all(|&pos| power(&game, pos) == 0));
    game.settle();
}

/// What is on and off again before the tick ends was nothing.
#[test]
fn what_is_undone_in_its_tick_changes_nothing() {
    let mut game = game();
    line(&mut game, at(6, 5, 5), 5, "wire");
    game.set(at(5, 5, 5), OFF);
    let frame = game.tick(&[(at(5, 5, 5), ON), (at(5, 5, 5), OFF)]);
    assert_eq!(frame.records().count(), 2);
    assert_eq!(game.updates.signals.made, 0);
    assert!(game.updates.signals.is_empty());
}

#[test]
fn a_carrier_takes_what_it_says_and_goes_by_its_sides() {
    let mut game = game();
    line(&mut game, at(6, 5, 5), 5, "lossy");
    // Facing north, its left and right are along X: it neither goes on nor comes in across Z.
    line(&mut game, at(6, 5, 10), 3, "narrow");
    game.set(at(7, 5, 11), "wire");
    // What gives upwards only.
    game.set(at(6, 9, 5), "wire");
    game.set(at(6, 9, 6), "wire");
    game.tick(&[
        (at(5, 5, 5), ON),
        (at(5, 5, 10), ON),
        (at(6, 8, 5), "up"),
        (at(6, 9, 7), "up"),
    ]);
    assert_eq!(powers(&game, at(6, 5, 5), 5), [15, 11, 7, 3, 0]);
    assert_eq!(powers(&game, at(6, 5, 10), 3), [15, 14, 13]);
    assert_eq!(power(&game, at(7, 5, 11)), 0);
    assert_eq!([5, 6].map(|z| power(&game, at(6, 9, z))), [15, 14]);
}

/// Over the edge of a block, up and down, both ways; not through what fills the cell above, nor to one
/// that does not climb.
#[test]
fn a_carrier_climbs_a_step() {
    let mut game = game();
    game.fill(4..12, 4..5, 4..6, "rock");
    game.set(at(7, 5, 5), "rock");
    let path = [at(6, 5, 5), at(7, 6, 5), at(8, 5, 5)];
    for pos in path {
        game.set(pos, "climb");
    }
    let shown = |game: &Game| path.map(|pos| power(game, pos));
    game.tick(&[(at(5, 5, 5), ON)]);
    assert_eq!(shown(&game), [15, 14, 13]);
    // A block over the lower one cuts it there, and one that fills nothing does not.
    game.tick(&[(at(6, 6, 5), "rock")]);
    assert_eq!(shown(&game), [15, 0, 0]);
    game.tick(&[(at(6, 6, 5), "wire")]);
    assert_eq!(shown(&game), [15, 14, 13]);
    assert_eq!(power(&game, at(6, 6, 5)), 14);
    game.tick(&[(at(8, 6, 5), "rock")]);
    assert_eq!(shown(&game), [15, 14, 0]);
    game.tick(&[(at(8, 6, 5), "air"), (at(8, 5, 5), "wire")]);
    assert_eq!(shown(&game), [15, 14, 0]);
    game.settle();
}

/// A wire gives to the block it points to and to the one under it, and through each to what is around it;
/// not to what it goes past, nor above.
#[test]
fn a_wire_gives_where_it_points() {
    let mut game = game();
    let first = at(6, 5, 5);
    line(&mut game, first, 3, "dust");
    game.set(at(9, 5, 5), "rock");
    game.fill(5..9, 4..5, 5..6, "rock");
    let lit = [
        at(10, 5, 5), // behind the block at its end
        at(9, 6, 5),  // over that block
        at(8, 3, 5),  // under the one it lies on
    ];
    let dark = [
        at(7, 5, 6),  // it goes past
        at(8, 6, 5),  // over it
        at(11, 5, 5), // past one that is lit
    ];
    for pos in lit.into_iter().chain(dark) {
        game.set(pos, "lamp");
    }
    // Another wire hears none of it through the block.
    let beyond = at(9, 5, 4);
    game.set(beyond, "dust");
    let shown = |game: &Game| (lit.map(|pos| on(game, pos)), dark.map(|pos| on(game, pos)));
    game.tick(&[(at(5, 5, 5), ON)]);
    game.settle();
    assert_eq!(powers(&game, first, 3), [15, 14, 13]);
    assert_eq!(shown(&game), ([true; 3], [false; 3]));
    assert_eq!(power(&game, beyond), 0);

    // Drawn round a corner, it points at the block no more, with no change of strength.
    game.tick(&[(at(8, 5, 6), "dust")]);
    game.settle();
    assert_eq!(power(&game, at(8, 5, 5)), 13);
    assert_eq!(lit.map(|pos| on(&game, pos)), [false, false, true]);
    game.tick(&[(at(8, 5, 6), "air")]);
    game.settle();
    assert_eq!(shown(&game), ([true; 3], [false; 3]));
    // Nor when the block goes, and all is dark with the source.
    game.tick(&[(at(9, 5, 5), "air")]);
    game.settle();
    assert_eq!(lit.map(|pos| on(&game, pos)), [false, false, true]);
    game.tick(&[(at(5, 5, 5), OFF)]);
    game.settle();
    assert_eq!(shown(&game), ([false; 3], [false; 3]));
}

/// From the ground up a wall, over its top, down the other side, and under a ceiling: 1 less at each step,
/// and dark again in one tick.
#[test]
fn a_wire_goes_up_a_wall_and_under_a_ceiling() {
    let mut game = game();
    // A wall two wide from the ground to a ceiling that stops over the wires.
    game.fill(4..9, 4..5, 5..6, "rock");
    game.fill(9..10, 4..8, 5..6, "rock");
    let up = |x, y| (at(x, y, 5), "sheet[facing=up]");
    let path = [
        up(7, 5),
        up(8, 5),
        (at(8, 6, 5), "sheet[facing=west]"),
        (at(8, 7, 5), "sheet[facing=west]"),
        up(9, 8),
        (at(10, 7, 5), "sheet[facing=east]"),
        (at(10, 6, 5), "sheet[facing=east]"),
    ];
    for (pos, name) in path {
        game.set(pos, name);
    }
    // Beside the last, and past one it does not point to.
    let lamps = [at(10, 5, 5), at(10, 7, 6)];
    for pos in lamps {
        game.set(pos, "lamp");
    }
    let shown = |game: &Game| path.map(|(pos, _)| power(game, pos));
    game.tick(&[(at(6, 5, 5), ON)]);
    assert_eq!(shown(&game), [15, 14, 13, 12, 11, 10, 9]);
    game.settle();
    assert_eq!(lamps.map(|pos| on(&game, pos)), [true, false]);
    // What fills the corner of the top cuts it there.
    game.tick(&[(at(10, 8, 5), "rock")]);
    assert_eq!(shown(&game), [15, 14, 13, 12, 11, 0, 0]);
    game.tick(&[(at(10, 8, 5), "air")]);
    assert_eq!(shown(&game), [15, 14, 13, 12, 11, 10, 9]);
    game.tick(&[(at(6, 5, 5), OFF)]);
    assert_eq!(shown(&game), [0; 7]);
    game.settle();

    // From a wall to the ceiling over it.
    let mut game = self::game();
    game.fill(9..10, 4..8, 5..6, "rock");
    game.fill(6..9, 8..9, 5..6, "rock");
    let path = [
        (at(8, 6, 5), "sheet[facing=west]"),
        (at(7, 7, 5), "sheet[facing=down]"),
        (at(6, 7, 5), "sheet[facing=down]"),
    ];
    for (pos, name) in path {
        game.set(pos, name);
    }
    game.set(at(8, 7, 5), "sheet[facing=west]");
    game.tick(&[(at(8, 5, 5), ON)]);
    assert_eq!(power(&game, at(8, 7, 5)), 14);
    // The one in the corner lies on the wall, or on the ceiling.
    assert_eq!(path.map(|(pos, _)| power(&game, pos)), [15, 13, 12]);
    game.tick(&[(at(8, 7, 5), "sheet[facing=down]")]);
    assert_eq!(path.map(|(pos, _)| power(&game, pos)), [15, 13, 12]);
}

/// How strong a signal is changes no block for the others: only what asks for it is told, once a change.
#[test]
fn a_strength_is_told_to_what_asks_for_it() {
    let mut game = game();
    line(&mut game, at(6, 5, 5), 4, "wire");
    let (watch, away) = (at(10, 5, 5), at(8, 6, 5));
    game.set(watch, "watch");
    game.set(away, "watch");
    let shown = |game: &Game| [watch, away].map(|pos| on(game, pos));
    for (source, expected) in [
        (ON, true),
        ("weak", false),
        ("weak", false),
        ("air", true),
        ("rock", true),
    ] {
        game.tick(&[(at(5, 5, 5), source)]);
        game.settle();
        assert_eq!(shown(&game), [expected, false], "{source}");
    }
    // One that loses its line to another block of the same strength is told nothing.
    game.tick(&[(at(6, 6, 5), "rock")]);
    game.settle();
    assert_eq!(shown(&game), [true, false]);
}

/// The blocks the shipped game makes of signals, facing north: in by the north, out by the south.
mod shipped {
    use super::*;

    const AT: BlockPos = BlockPos::new(8, 5, 8);
    const IN: BlockPos = BlockPos::new(8, 5, 7);
    const OUT: BlockPos = BlockPos::new(8, 5, 9);
    /// Of the player who stands to the north and looks at it.
    const LEFT: BlockPos = BlockPos::new(9, 5, 8);
    const RIGHT: BlockPos = BlockPos::new(7, 5, 8);

    fn full(name: &str) -> String {
        format!("mossholm_survival:{name}")
    }

    /// `name` on a floor, with a wire where it gives.
    fn game(name: &str) -> Game {
        let mut game = with_chunks(Game::with(game_content::test_support::shipped()));
        game.fill(2..15, 4..5, 2..15, &full("stone"));
        game.set(AT, &full(&format!("{name}[facing=north]")));
        game.set(OUT, &full("copper_wire"));
        // As the chunk comes: a gate that gives at rest does.
        let blocks = game.unload(HERE);
        game.load(HERE, blocks);
        game.settle();
        game
    }

    /// Signals come to these cells, or go.
    fn put(game: &mut Game, cells: &[(BlockPos, bool)]) {
        let lit = full("signal_block");
        let writes: Vec<(BlockPos, &str)> = cells
            .iter()
            .map(|&(pos, on)| (pos, if on { lit.as_str() } else { "air" }))
            .collect();
        game.tick(&writes);
    }

    #[test]
    fn a_gate_gives_by_its_table() {
        // Of none, the left, the right and both.
        for (name, table) in [
            ("signal_and", [false, false, false, true]),
            ("signal_or", [false, true, true, true]),
            ("signal_xor", [false, true, true, false]),
            ("signal_nand", [true, true, true, false]),
            ("signal_nor", [true, false, false, false]),
            ("signal_xnor", [true, false, false, true]),
        ] {
            let mut game = game(name);
            for (left, right) in [
                (false, false),
                (true, false),
                (true, true),
                (false, true),
                (false, false),
            ] {
                put(&mut game, &[(LEFT, left), (RIGHT, right)]);
                game.settle();
                let given = table[usize::from(left) + 2 * usize::from(right)];
                let expected = if given { 15 } else { 0 };
                assert_eq!(power(&game, OUT), expected, "{name} {left} {right}");
            }
        }
        let mut game = game("signal_not");
        assert_eq!(power(&game, OUT), 15);
        put(&mut game, &[(IN, true)]);
        game.settle();
        assert_eq!(power(&game, OUT), 0);
    }

    #[test]
    fn a_latch_keeps_the_last_side() {
        let mut game = game("signal_latch");
        let mut shown = Vec::new();
        for cells in [
            [(LEFT, true), (RIGHT, false)],
            [(LEFT, false), (RIGHT, false)],
            [(LEFT, false), (RIGHT, true)],
            [(LEFT, false), (RIGHT, false)],
        ] {
            put(&mut game, &cells);
            game.settle();
            shown.push(power(&game, OUT));
        }
        assert_eq!(shown, [15, 15, 0, 0]);
    }

    #[test]
    fn a_toggle_a_pulse_and_a_counter_answer_each_signal_once() {
        let mut toggle = game("signal_toggle");
        let mut pulse = game("signal_pulse");
        let mut counter = game("signal_counter");
        for turn in 1..=17_u16 {
            for game in [&mut toggle, &mut pulse, &mut counter] {
                put(game, &[(IN, true)]);
            }
            let mut lit = 0;
            for _ in 0..30 {
                pulse.tick(&[]);
                lit += u32::from(power(&pulse, OUT) > 0);
            }
            assert!((1..=4).contains(&lit), "a tenth of a second: {lit} ticks");
            for game in [&mut toggle, &mut counter] {
                game.settle();
            }
            assert_eq!(power(&toggle, OUT) > 0, turn % 2 == 1, "{turn}");
            assert_eq!(power(&counter, OUT), turn % 16, "{turn}");
            for game in [&mut toggle, &mut pulse, &mut counter] {
                put(game, &[(IN, false)]);
                game.settle();
            }
        }
        put(&mut counter, &[(LEFT, true)]);
        counter.settle();
        assert_eq!(power(&counter, OUT), 0);
    }

    #[test]
    fn a_clock_beats_while_it_is_told_to() {
        let mut game = game("signal_clock");
        let beats = |game: &mut Game, ticks: u32| {
            let mut last = power(game, OUT);
            let mut beats = 0;
            for _ in 0..ticks {
                game.tick(&[]);
                let now = power(game, OUT);
                beats += u32::from(now > 0 && last == 0);
                last = now;
            }
            beats
        };
        assert_eq!(beats(&mut game, 100), 0);
        put(&mut game, &[(IN, true)]);
        // Half a second each, 30 ticks a second.
        let ten_seconds = beats(&mut game, 300);
        assert!((18..=21).contains(&ten_seconds), "{ten_seconds}");
        put(&mut game, &[(IN, false)]);
        // The beat it was at ends: what waits its time is no work to settle.
        game.ticks(10);
        game.settle();
        assert_eq!(power(&game, OUT), 0);
    }

    #[test]
    fn chance_gives_about_one_time_in_two() {
        let mut game = game("signal_random");
        let mut given = 0;
        for _ in 0..200 {
            put(&mut game, &[(IN, true)]);
            game.settle();
            given += u32::from(power(&game, OUT) > 0);
            put(&mut game, &[(IN, false)]);
            game.settle();
            assert_eq!(power(&game, OUT), 0);
        }
        assert!((60..=140).contains(&given), "{given}");
    }

    #[test]
    fn two_lines_cross_without_a_word() {
        for (along, across) in [(true, false), (false, true), (true, true), (false, false)] {
            let mut game = game("signal_crossing");
            game.set(RIGHT, &full("copper_wire"));
            put(&mut game, &[(IN, along), (LEFT, across)]);
            game.settle();
            let shown = [OUT, RIGHT].map(|pos| power(&game, pos) > 0);
            assert_eq!(shown, [along, across]);
        }
    }

    /// An observer tells of a block that changed and of a strength alone, once each, and is still again.
    #[test]
    fn an_observer_tells_what_changed_behind_it() {
        let mut game = game("signal_observer");
        // Its back is to the south: what it watches; it gives to the north.
        game.set(IN, &full("copper_wire"));
        let source = BlockPos::new(8, 5, 10);
        let mut lit = |writes: &[(BlockPos, &str)]| {
            game.tick(writes);
            let mut lit = 0;
            for _ in 0..30 {
                game.tick(&[]);
                lit += u32::from(power(&game, IN) > 0);
            }
            game.settle();
            lit
        };
        assert_eq!(lit(&[]), 0);
        let (block, stone) = (full("signal_block"), full("stone"));
        for writes in [
            [(source, block.as_str())],
            [(source, "air")],
            [(OUT, stone.as_str())],
        ] {
            let lit = lit(&writes);
            assert!((1..=6).contains(&lit), "{writes:?}: {lit} ticks");
        }
    }

    /// Weighed or taken away by the same block, as a press has it.
    #[test]
    fn a_comparator_is_set_by_a_press() {
        let mut game = game("signal_comparator");
        // 15 comes to the front, 13 along a line to a side.
        for x in 9..=11 {
            game.set(at(x, 5, 8), &full("copper_wire"));
        }
        put(&mut game, &[(IN, true), (BlockPos::new(12, 5, 8), true)]);
        game.settle();
        assert_eq!(power(&game, LEFT), 13);
        assert_eq!(power(&game, OUT), 15);
        game.presses.push(AT);
        game.tick(&[]);
        game.settle();
        assert_eq!(power(&game, OUT), 2);
    }
}

/// What is given through a block reaches all that is around it, wires too, and goes into no second one.
#[test]
fn a_signal_goes_through_one_block() {
    for (through, name) in [
        (true, "rock"),
        (true, "bulb"),
        (false, "lamp"),
        (false, "delay[facing=north]"),
    ] {
        let mut game = game();
        let block = at(6, 5, 5);
        game.set(block, name);
        game.set(at(7, 5, 5), "rock");
        let (wire, lamp, past) = (at(6, 5, 6), at(6, 6, 5), at(8, 5, 5));
        game.set(wire, "dust");
        game.set(lamp, "lamp");
        game.set(past, "lamp");
        game.tick(&[(at(5, 5, 5), "strong")]);
        game.settle();
        let expected = (if through { 9 } else { 0 }, through, false);
        let shown = |game: &Game| (power(game, wire), on(game, lamp), on(game, past));
        assert_eq!(shown(&game), expected, "{name}");
        game.tick(&[(at(5, 5, 5), "air")]);
        game.settle();
        assert_eq!(shown(&game), (0, false, false), "{name}");
    }
}

/// Each turns the signal of the one under it the other way round, through the block between them.
#[test]
fn a_tower_of_inverters_alternates() {
    let mut game = game();
    let floors = [4, 6, 8].map(|y| (at(5, y, 5), at(5, y + 1, 5)));
    for (block, invert) in floors {
        game.set(block, "rock");
        game.set(invert, "invert");
    }
    let dark = |game: &Game| floors.map(|(_, pos)| game.value(pos, "dark") == 1);
    // Set all lit at once, behind its back: found as the chunk comes.
    let blocks = game.unload(HERE);
    game.load(HERE, blocks);
    game.settle();
    assert_eq!(dark(&game), [false, true, false]);
    game.tick(&[(at(4, 4, 5), "strong")]);
    game.settle();
    assert_eq!(dark(&game), [true, false, true]);
    game.tick(&[(at(4, 4, 5), "air")]);
    game.settle();
    assert_eq!(dark(&game), [false, true, false]);
}

/// It waits as long as it is set to, makes a short signal last as long, and stays as it is while held.
#[test]
fn a_delay_is_set_stretches_and_is_held() {
    let mut game = game();
    // Facing north: what comes from the north goes out to the south.
    let (delay, source, lamp) = (at(8, 5, 8), at(8, 5, 7), at(8, 5, 9));
    game.set(lamp, "lamp");
    game.set(delay, "delay[facing=north,wait=2]");
    let ticks_until = |game: &mut Game, lit: bool| {
        (0..200)
            .find(|_| {
                let is = game.value(delay, "on") == 1;
                if is != lit {
                    game.tick(&[]);
                }
                is == lit
            })
            .expect("it answers")
    };
    // Half a second: 15 ticks, of which the first made the change.
    game.tick(&[(source, ON)]);
    assert_eq!(ticks_until(&mut game, true), 15);
    game.tick(&[]);
    assert!(on(&game, lamp));
    game.tick(&[(source, OFF)]);
    assert_eq!(ticks_until(&mut game, false), 15);
    // A signal of one tick.
    game.tick(&[(source, ON)]);
    game.tick(&[(source, OFF)]);
    assert_eq!(ticks_until(&mut game, true), 14);
    assert_eq!(ticks_until(&mut game, false), 15);
    game.settle();

    // Another gives into its side. A block that gives none through does not hold it.
    let side = at(9, 5, 8);
    game.tick(&[(side, ON)]);
    game.settle();
    assert_eq!(game.value(delay, "held"), 0);
    game.tick(&[(at(10, 5, 8), ON), (side, "delay[facing=east,on=true]")]);
    game.ticks(3);
    assert_eq!(game.value(delay, "held"), 1);
    game.tick(&[(source, ON)]);
    game.ticks(60);
    assert_eq!((on(&game, delay), on(&game, lamp)), (false, false));
    // Let go, it does what it had to.
    game.tick(&[(side, "air")]);
    game.settle();
    assert!(on(&game, delay) && on(&game, lamp));
}

/// One put out on the way does not fire for a wire that goes dark in the same tick, nor one that took the
/// place of another for what came to that one.
#[test]
fn a_delay_answers_only_what_came_to_it() {
    let (delay, wire, source) = (at(8, 5, 8), at(8, 5, 7), at(8, 5, 6));
    let mut game = game();
    game.set(source, ON);
    game.set(wire, "dust[power=15]");
    let side = at(9, 5, 8);
    game.set(delay, "delay[facing=north,held=true]");
    game.tick(&[(source, OFF), (delay, "delay[facing=north]")]);
    for _ in 0..30 {
        game.tick(&[]);
        assert!(!on(&game, delay));
    }
    for (replaced, fires) in [(true, false), (false, true)] {
        let mut fired = false;
        game.tick(&[(source, ON)]);
        game.tick(&[(source, OFF)]);
        if replaced {
            game.tick(&[(delay, "air")]);
            game.tick(&[(delay, "delay[facing=north]")]);
        } else {
            game.tick(&[(side, "rock")]);
        }
        for _ in 0..30 {
            game.tick(&[]);
            fired |= on(&game, delay);
        }
        assert_eq!(fired, fires);
        game.settle();
    }
}

/// What gives, the block between and what hears it are in three chunks, and only the middle one is away
/// when the first changes: what hears it waits, and is right once it comes.
#[test]
fn a_change_behind_a_chunk_that_is_away_is_not_lost() {
    // Across the corner of four chunks, at x = 32 and z = 32.
    let (source, between) = (at(31, 5, 31), at(32, 5, 31));
    for heard in ["lamp", "dust", "late"] {
        let mut game = game();
        let hears = at(32, 5, 32);
        game.set(between, "rock");
        game.set(hears, heard);
        game.tick(&[(source, "strong")]);
        game.ticks(60);
        game.settle();
        let lit = |game: &Game| match heard {
            "dust" => power(game, hears) > 0,
            _ => on(game, hears),
        };
        assert!(lit(&game), "{heard}");
        let east = game.unload(EAST);
        game.tick(&[(source, "air")]);
        game.ticks(60);
        assert!(lit(&game), "{heard} waits");
        game.load(EAST, east);
        game.ticks(60);
        game.settle();
        assert!(!lit(&game), "{heard}");
    }

    // A wire that is away goes elsewhere for what changed in the first, and no more to the lamp.
    let mut game = game();
    let (wire, lamp) = (at(32, 5, 31), at(32, 5, 32));
    game.set(at(32, 5, 30), "dust");
    game.set(wire, "dust");
    game.set(lamp, "lamp");
    game.tick(&[(at(32, 5, 29), ON)]);
    game.settle();
    assert!(on(&game, lamp));
    let east = game.unload(EAST);
    game.tick(&[(source, "wire")]);
    game.ticks(5);
    game.load(EAST, east);
    game.settle();
    assert!(!on(&game, lamp));
}

/// What comes to the front goes on when nothing stronger comes to a side, or what is left of it.
#[test]
fn signals_are_weighed() {
    // Facing north: 9 or 5 comes to the front, 15 to 0 along a line to a side.
    for (name, front, side, expected) in [
        ("compare", "strong", "air", 9),
        ("compare", "strong", "weak", 9),
        ("compare", "strong", "strong", 9),
        ("compare", "weak", "strong", 0),
        ("subtract", "strong", "air", 9),
        ("subtract", "strong", "strong", 0),
        ("subtract", "weak", "strong", 0),
    ] {
        let mut game = game();
        let block = at(8, 5, 8);
        game.set(block, &format!("{name}[facing=north]"));
        let out = at(8, 5, 9);
        for z in 9..12 {
            game.set(at(8, 5, z), "dust");
        }
        game.tick(&[(at(8, 5, 7), front), (at(9, 5, 8), side)]);
        game.settle();
        let case = format!("{name} {front} {side}");
        // Only what gives through, or a wire, is heard at a side: `weak` is neither.
        assert_eq!(power(&game, block), expected, "{case}");
        assert_eq!(power(&game, out), expected, "{case}");
        assert_eq!(
            power(&game, at(8, 5, 11)),
            expected.saturating_sub(2),
            "{case}"
        );
        game.tick(&[(at(8, 5, 7), "air")]);
        game.settle();
        assert_eq!(power(&game, out), 0, "{case}");
    }
    // A wire at a side.
    let mut game = game();
    let block = at(8, 5, 8);
    game.set(block, "subtract[facing=north]");
    line(&mut game, at(9, 5, 8), 12, "dust");
    game.tick(&[(at(8, 5, 7), "strong"), (at(21, 5, 8), ON)]);
    game.settle();
    assert_eq!(power(&game, at(9, 5, 8)), 4);
    assert_eq!(power(&game, block), 5);
}

#[test]
fn a_reader_answers_what_is_strong_enough_and_lasts() {
    let mut game = game();
    line(&mut game, at(6, 5, 5), 8, "wire");
    // Beside strengths 10 and 9.
    let strict = [at(11, 5, 6), at(12, 5, 6)];
    let late = at(6, 5, 4);
    game.set(strict[0], "strict");
    game.set(strict[1], "strict");
    game.set(late, "late");
    let source = at(5, 5, 5);
    game.tick(&[(source, ON)]);
    game.ticks(2);
    assert_eq!(strict.map(|pos| on(&game, pos)), [true, false]);
    assert!(!on(&game, late));
    // Gone before its time, a second: not answered, nor does the next one count from there.
    game.ticks(20);
    game.tick(&[(source, OFF)]);
    game.ticks(5);
    game.tick(&[(source, ON)]);
    game.ticks(29);
    assert!(!on(&game, late));
    game.ticks(2);
    assert!(on(&game, late));
    game.settle();
}

/// A block of two cells reads what touches either as one, is not told twice, and what a player does of
/// it holds until the signal changes: its chunk coming back is no change.
#[test]
fn a_block_of_two_cells_reads_as_one_and_keeps_what_a_player_did() {
    let mut game = game();
    let (gate, upper) = (at(8, 5, 5), at(8, 6, 5));
    game.set(gate, "gate[part=0]");
    game.set(upper, "gate[part=1]");
    let open = |game: &Game| [gate, upper].map(|pos| game.value(pos, "open"));
    let (low, high) = (at(7, 5, 5), at(9, 6, 5));
    game.tick(&[(high, ON)]);
    game.tick(&[(low, ON)]);
    game.settle();
    assert_eq!(open(&game), [1; 2]);
    game.tick(&[(high, OFF)]);
    game.settle();
    assert_eq!(open(&game), [1; 2]);

    game.presses.push(gate);
    game.tick(&[]);
    game.settle();
    assert_eq!(open(&game), [0; 2]);
    let blocks = game.unload(HERE);
    game.load(HERE, blocks);
    game.settle();
    assert_eq!(open(&game), [0; 2]);
    game.tick(&[(low, OFF)]);
    game.settle();
    assert_eq!((open(&game), game.value(gate, "powered")), ([0; 2], 0));
}

/// A block that answers its own signal at once stops, and is counted; one that waits first is a clock,
/// at the pace it says.
#[test]
fn a_block_that_answers_itself_is_bounded() {
    for (name, beats) in [("not", false), ("beat", true)] {
        let mut game = game();
        // Facing north: it gives to the south, and the line comes back to its north.
        let block = at(8, 5, 8);
        game.set(at(8, 5, 7), "wire");
        for z in 7..=9 {
            game.set(at(9, 5, z), "wire");
        }
        game.tick(&[
            (at(8, 5, 9), "wire"),
            (block, &format!("{name}[facing=north]")),
        ]);
        game.ticks(1_000);
        let ended = game.updates.responses.ended;
        assert_eq!(ended > 0, !beats, "{name}");
        let made = game.updates.signals.made;
        game.ticks(300);
        let since = game.updates.signals.made - made;
        // Half a second each way: 15 ticks.
        assert_eq!(since, if beats { 20 } else { 0 }, "{name}");
    }
}

/// A press that pulls away what feeds it: every change is at its own pace, and nothing is left wrong.
#[test]
fn a_press_moves_what_feeds_it() {
    let mut game = game();
    game.fill(4..12, 4..5, 4..8, "rock");
    let press = at(6, 5, 5);
    game.set(press, "press[facing=east]");
    game.set(at(7, 5, 5), "wire");
    line(&mut game, at(6, 5, 6), 3, "wire");
    game.tick(&[(at(5, 5, 6), ON)]);
    game.ticks(200);
    // The one before it was pushed one block on.
    assert_eq!(game.value(press, "powered"), 1);
    assert_eq!(game.name(at(8, 5, 5)), "wire");
    assert_eq!(power(&game, at(8, 5, 5)), 12);
    game.tick(&[(at(5, 5, 6), "air")]);
    game.ticks(200);
    assert_eq!(game.name(at(7, 5, 5)), "wire");
    assert_eq!(power(&game, at(7, 5, 5)), 0);
    game.settle();
}

/// Past the most carriers one change may have looked at, nothing is written, the operator is told once,
/// and what waits beside it goes on.
#[test]
fn a_network_too_large_stays_as_it_was() {
    let mut game = game();
    game.signals.network = 20;
    line(&mut game, at(6, 5, 5), 40, "wire");
    line(&mut game, at(6, 5, 15), 10, "wire");
    game.tick(&[(at(5, 5, 5), ON), (at(5, 5, 15), ON)]);
    game.settle();
    assert_eq!(powers(&game, at(6, 5, 5), 40), [0; 40]);
    assert_eq!(power(&game, at(6, 5, 15)), 15);
    assert_eq!(game.updates.signals.refused, 1);
    // With room for it, the next change beside it does it all.
    game.signals.network = 100;
    game.tick(&[(at(6, 6, 5), "rock")]);
    assert_eq!(power(&game, at(20, 5, 5)), 1);
}

/// One cut out of a network too large, or off one that waits for a chunk, is right again though nothing
/// changed beside it.
#[test]
fn a_cut_elsewhere_frees_what_waited() {
    for too_large in [true, false] {
        let mut game = game();
        let (first, source, cut) = (at(15, 5, 5), at(14, 5, 5), at(25, 5, 5));
        line(&mut game, first, 30, "wire");
        if too_large {
            game.signals.network = 20;
        } else {
            game.unload(EAST);
        }
        game.tick(&[(source, ON)]);
        game.ticks(5);
        assert_eq!(power(&game, first), 0);
        assert_eq!(game.updates.signals.parked(), 1);
        game.tick(&[(cut, "air")]);
        game.ticks(5);
        assert_eq!(powers(&game, first, 10), (6..=15).rev().collect::<Vec<_>>());
        assert_eq!(game.updates.signals.parked(), 0);
    }
}

/// Blocks that answer each other end as they do alone, beside a clock that never does.
#[test]
fn a_clock_keeps_no_other_chain_going() {
    let mut game = game();
    game.responses.max_chain = 40;
    for (name, x) in [("not", 4), ("beat", 20)] {
        let block = format!("{name}[facing=north]");
        game.set(at(x, 5, 7), "wire");
        for z in 7..=9 {
            game.set(at(x + 1, 5, z), "wire");
        }
        game.tick(&[(at(x, 5, 9), "wire"), (at(x, 5, 8), &block)]);
    }
    game.ticks(300);
    assert!(game.updates.responses.ended > 0);
    let before = game.value(at(4, 5, 8), "on");
    for _ in 0..100 {
        game.tick(&[]);
        assert_eq!(game.value(at(4, 5, 8), "on"), before);
    }
}

/// A world made with an older content may hold two ids of one state: the first is the one written.
#[test]
fn the_state_written_is_the_one_blocks_are_placed_as() {
    let loaded = game_content::blocks::load_packs(&[game_content::blocks::PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &BLOCKS,
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    }])
    .unwrap();
    // Each with a property its block has no more.
    let old = [
        "wire[gone=1,power=3]",
        "wire[gone=1,power=0]",
        "lamp[gone=1,on=true]",
    ];
    let names = loaded
        .registry
        .ids()
        .map(|id| loaded.registry.name(id).unwrap().to_owned());
    let names = names.chain(old.map(|name| format!("mossholm:{name}")));
    let table: Vec<BlockNameRow> = (0..)
        .map(BlockId)
        .zip(names)
        .map(|(id, name)| BlockNameRow { id, name })
        .collect();
    let world = game_content::blocks::assign_block_ids(&loaded.registry, &table).unwrap();
    let twice = world.registry;
    assert_eq!(twice.len(), loaded.registry.len() + old.len());
    let rules = SignalRules::new(&loaded.rules.signals, &twice);
    let parts = rules.parts.iter();
    let written = parts.flat_map(|part| {
        let shows = part.carries.iter().flat_map(|one| one.shows);
        shows.chain(part.reads.iter().map(|one| one.turns_to))
    });
    for id in written {
        assert!(usize::from(id.0) < loaded.registry.len(), "{id:?}");
    }
}

/// A line that switches beside a fluid tells the fluid nothing: it is the same block, of the same shape.
#[test]
fn a_signal_wakes_no_fluid() {
    let mut game = game();
    // Far from the switch, one above the line.
    line(&mut game, at(6, 5, 5), 14, "wire");
    let mut fluids = ChunkStorage::default();
    fluids.set(LocalPos::new(18, 6, 5).unwrap(), game.id("flow"));
    let mut cells = ChunkCells::from(game.unload(HERE));
    cells.fluids = Some(fluids);
    game.load(HERE, cells);
    let rules = Arc::clone(&game.updates.flow.rules);
    game.updates.flow = FlowUpdates::default();
    game.updates.flow.rules = rules;
    let woken = |game: &mut Game, writes: &[(BlockPos, &str)]| {
        let frame = game.tick(writes);
        frame.wake(
            &game.world,
            &game.registry,
            &mut game.updates.flow,
            game.now,
        );
        BlockCounters::of(&game.updates).fluid_waiting
    };
    assert_eq!(woken(&mut game, &[(at(5, 5, 5), ON)]), 0);
    assert_eq!(power(&game, at(18, 5, 5)), 3);
    assert_eq!(woken(&mut game, &[(at(18, 5, 5), "air")]), 1);
}

/// With the least budget, everything is done in the end, one network a tick at least.
#[test]
fn a_spent_budget_leaves_the_rest_to_the_next_ticks() {
    let mut game = game();
    game.signals.per_tick = 1;
    let mut writes = Vec::new();
    for x in [2, 34] {
        for z in [2, 6, 10] {
            line(&mut game, at(x + 1, 5, z), 8, "wire");
            writes.push((at(x, 5, z), ON));
        }
    }
    game.tick(&writes);
    assert_eq!(game.updates.signals.made, 1);
    assert!(!game.updates.signals.is_empty());
    game.settle();
    for (switch, _) in &writes {
        assert_eq!(power(&game, at(switch.x + 8, 5, switch.z)), 8, "{switch:?}");
    }
}

/// Without room among the modified chunks nothing of it is written, and it is tried again later.
#[test]
fn a_network_waits_for_room() {
    let mut game = game();
    game.signals.retry_ticks = 5;
    let first = at(6, 5, 5);
    line(&mut game, first, 5, "wire");
    game.caps = ModifiedCaps {
        global: 0,
        per_client: 0,
    };
    game.tick(&[(at(5, 5, 5), ON)]);
    assert_eq!(powers(&game, first, 5), [0; 5]);
    game.ticks(4);
    assert_eq!(game.updates.signals.put_off, 1);
    game.ticks(1);
    assert_eq!(game.updates.signals.put_off, 2);
    game.caps = ModifiedCaps {
        global: 100,
        per_client: 100,
    };
    game.ticks(5);
    assert_eq!(powers(&game, first, 5), [15, 14, 13, 12, 11]);
}

/// One that would change a chunk there is no room for holds nothing else of its own.
#[test]
fn a_network_without_room_holds_no_other() {
    let mut game = game();
    line(&mut game, at(28, 5, 5), 10, "wire");
    line(&mut game, at(20, 5, 9), 5, "wire");
    game.caps = ModifiedCaps {
        global: 1,
        per_client: 1,
    };
    game.tick(&[(at(27, 5, 5), ON), (at(19, 5, 9), ON)]);
    game.ticks(3);
    assert_eq!(power(&game, at(20, 5, 9)), 15);
    assert_eq!(power(&game, at(28, 5, 5)), 0);
    game.caps.global = 100;
    game.caps.per_client = 100;
    game.ticks(40);
    assert_eq!(power(&game, at(28, 5, 5)), 15);
}

/// Where no client looks, nothing is worked out; it is when one comes.
#[test]
fn nothing_is_done_where_no_one_looks() {
    let mut game = game();
    game.observed = false;
    line(&mut game, at(6, 5, 5), 5, "wire");
    game.tick(&[(at(5, 5, 5), ON)]);
    game.ticks(50);
    assert_eq!(
        (power(&game, at(6, 5, 5)), game.updates.signals.looked),
        (0, 0)
    );
    game.observed = true;
    game.settle();
    assert_eq!(power(&game, at(6, 5, 5)), 15);
}

/// Blocks at rest cost nothing, and a change far from any costs nothing of a signal.
#[test]
fn a_world_at_rest_costs_nothing() {
    let mut game = game();
    game.fill(0..32, 5..6, 0..32, "wire");
    game.tick(&[(at(5, 6, 5), ON)]);
    game.settle();
    let looked = game.updates.signals.looked;
    game.ticks(100);
    game.tick(&[(at(20, 20, 20), "rock")]);
    game.settle();
    assert_eq!(game.updates.signals.looked, looked);
}

/// A network that reaches a chunk not loaded waits for it, however long, and is right once it comes;
/// what its chunk and the other bring back is no change when it is right already.
#[test]
fn a_network_waits_for_a_chunk() {
    let mut game = game();
    // Across the border, at x = 32.
    let (first, source) = (at(28, 5, 5), at(27, 5, 5));
    line(&mut game, first, 10, "wire");
    game.tick(&[(source, ON)]);
    let lit = powers(&game, first, 10);
    assert_eq!(lit, (6..=15).rev().collect::<Vec<_>>());

    let east = game.unload(EAST);
    game.tick(&[(source, OFF)]);
    game.ticks(100);
    assert_eq!(powers(&game, first, 4), lit[..4], "it waits");
    assert_eq!(game.updates.signals.parked(), 1);
    game.load(EAST, east);
    game.settle();
    assert_eq!(powers(&game, first, 10), [0; 10]);
    assert_eq!(game.updates.signals.parked(), 0);

    game.tick(&[(source, ON)]);
    game.settle();
    let written = game.updates.signals.written;
    let [here, east] = [HERE, EAST].map(|chunk| game.unload(chunk));
    assert_eq!(game.updates.signals.parked(), 0);
    game.load(EAST, east);
    game.ticks(5);
    game.load(HERE, here);
    game.settle();
    assert_eq!(game.updates.signals.written, written, "all was right");
    assert_eq!(powers(&game, first, 10), lit);
}

/// The server stops between a source's change and what follows: the chunk that comes back is made
/// right, its readers with it.
#[test]
fn what_a_stop_left_undone_is_done_as_the_chunk_comes() {
    let mut game = game();
    game.unload(HERE);
    let mut blocks = ChunkStorage::default();
    let mut set = |x, name: &str| {
        blocks.set(LocalPos::new(x, 5, 5).unwrap(), game.id(name));
    };
    set(5, ON);
    for x in 6..10 {
        set(x, "wire");
    }
    set(10, "lamp");
    // One left lit by a source that is gone.
    set(15, "wire[power=9]");
    set(16, "wire[power=8]");
    game.load(HERE, blocks);
    game.settle();
    assert_eq!(powers(&game, at(6, 5, 5), 4), [15, 14, 13, 12]);
    assert!(on(&game, at(10, 5, 5)));
    assert_eq!(powers(&game, at(15, 5, 5), 2), [0, 0]);
}

/// Only the carriers that may be wrong and the readers of a chunk are found as it comes.
#[test]
fn a_chunk_owes_what_may_be_wrong() {
    let game = Game::of(&BLOCKS);
    let SavedBlocks::Of { rules, .. } = &game.saved else {
        panic!("made with its registry");
    };
    let mut blocks = ChunkStorage::default();
    let local = |x, y, z| LocalPos::new(x, y, z).unwrap();
    let mut set = |pos, name: &str| blocks.set(pos, game.id(name));
    set(local(5, 5, 5), "wire");
    set(local(9, 5, 5), "wire[power=3]");
    set(local(0, 5, 5), "wire");
    set(local(12, 5, 5), "gate[part=0]");
    set(local(12, 6, 5), "gate[part=1]");
    set(local(15, 5, 5), ON);
    let mut owed = rules.signals.scan(HERE, &blocks, None);
    owed.sort_unstable();
    let mut expected = vec![local(9, 5, 5), local(0, 5, 5), local(12, 5, 5)];
    expected.sort_unstable();
    assert_eq!(owed, expected);
    assert!(
        rules
            .signals
            .scan(HERE, &ChunkStorage::default(), None)
            .is_empty()
    );
}

/// What a tick costs at worst: a floor of carriers under one switch, and lines as long as a signal goes,
/// all switched at every tick.
#[test]
#[ignore = "measurement: run alone, by name"]
fn switching_measured() {
    for (name, floor) in [("floor", true), ("lines", false), ("machines", false)] {
        let mut game = game();
        let mut switches = Vec::new();
        if name == "machines" {
            // Wires on the ground, each beside blocks that wait and at the end of a line, one that weighs.
            game.fill(0..64, 4..5, 0..32, "rock");
            for z in (1..31).step_by(4) {
                for from in [1, 33] {
                    line(&mut game, at(from, 5, z), 12, "dust");
                    line(&mut game, at(from, 5, z + 1), 12, "delay[facing=north]");
                    game.set(at(from + 12, 5, z), "compare[facing=west]");
                    game.set(at(from + 13, 5, z), "rock");
                    game.set(at(from + 14, 5, z), "lamp");
                    switches.push(at(from - 1, 5, z));
                }
            }
        } else if floor {
            game.fill(0..64, 5..6, 0..32, "wire");
            switches.extend([8, 24, 40, 56].map(|x| at(x, 6, 16)));
        } else {
            for z in (0..32).step_by(2) {
                line(&mut game, at(1, 5, z), 15, "climb");
                line(&mut game, at(33, 5, z), 15, "climb");
                switches.extend([at(0, 5, z), at(32, 5, z)]);
            }
        }
        let mut worst = std::time::Duration::ZERO;
        let mut all = std::time::Duration::ZERO;
        let ticks = 200;
        for tick in 0..ticks {
            let to = if tick % 2 == 0 { ON } else { OFF };
            let writes: Vec<(BlockPos, &str)> = switches.iter().map(|&pos| (pos, to)).collect();
            let start = std::time::Instant::now();
            game.tick(&writes);
            let took = start.elapsed();
            worst = worst.max(took);
            all += took;
        }
        let signals = &game.updates.signals;
        println!(
            "{name}: {:?} a tick, {worst:?} at worst; a tick: {} looked at, {} written, {} networks",
            all / ticks,
            signals.looked / u64::from(ticks),
            signals.written / u64::from(ticks),
            signals.made / u64::from(ticks),
        );
    }
}

/// What a thousand and ten thousand blocks cost that a signal comes to, then leaves, all at once or over
/// ten seconds: lines of carriers with a reader on either side of each. An optimised build tells.
#[test]
#[ignore = "measurement: run alone, by name"]
fn waves_measured() {
    /// The carriers of a line, and what changes of one with its readers.
    const LONG: i32 = 14;
    const CELLS: usize = 42;
    /// Lines in a row.
    const ROW: i32 = 8;
    for cells in [1_000_usize, 10_000] {
        for (how, ticks) in [("at once", 1), ("over ten seconds", SPREAD)] {
            let mut game = Game::of(&BLOCKS);
            game.caps = ModifiedCaps {
                global: usize::MAX,
                per_client: usize::MAX,
            };
            for (x, y, z) in (0..108).map(|i| (i % 6 - 1, i / 36 - 1, i / 6 % 6 - 1)) {
                game.load(ChunkPos::new(x, y, z), ChunkStorage::default());
            }
            let switches: Vec<BlockPos> = (0..)
                .take(cells.div_ceil(CELLS))
                .map(|i| at(i % ROW * 16, 5, i / ROW * 4 + 1))
                .collect();
            for &from in &switches {
                line(&mut game, at(from.x + 1, 5, from.z), LONG, "wire");
                line(&mut game, at(from.x + 1, 5, from.z - 1), LONG, "lamp");
                line(&mut game, at(from.x + 1, 5, from.z + 1), LONG, "lamp");
            }
            game.settle();
            for (what, to) in [("comes", ON), ("goes", OFF)] {
                let mut changes = 0;
                let mut wave = Wave::default();
                while wave.ticks() < ticks || !game.is_calm() {
                    let switched: Vec<(BlockPos, &str)> = share(&switches, ticks, wave.ticks())
                        .iter()
                        .map(|&pos| (pos, to))
                        .collect();
                    let started = std::time::Instant::now();
                    let frame = game.tick(&switched);
                    let took = started.elapsed();
                    changes += frame.records().count();
                    let (responses, signals) = (&game.updates.responses, &game.updates.signals);
                    let waiting = responses.len() + signals.len();
                    wave.tick(took, waiting, responses.overdue(game.now));
                }
                let dropped = game.updates.responses.dropped + game.updates.signals.dropped;
                wave.print(&format!("readers, {cells} {how}, {what}"), ticks, changes);
                assert_eq!(dropped, 0, "what is lost is not measured");
                // Or it measured something else.
                for &from in &switches {
                    let last = at(from.x + LONG, 5, from.z + 1);
                    assert_eq!(on(&game, last), what == "comes", "{last:?}");
                }
            }
        }
    }
}

/// The blocks a drawn world is made of, by their weight in it.
const DRAWN: [&str; 22] = [
    "air",
    "air",
    "air",
    "rock",
    "rock",
    "rock",
    "wire",
    "climb",
    "lossy",
    "dust",
    "dust",
    ON,
    OFF,
    "weak",
    "strong",
    "lamp",
    "bulb",
    SHEETS[0].0,
    SHEETS[1].0,
    SHEETS[2].0,
    SHEETS[3].0,
    SHEETS[4].0,
];
/// Wires on walls and ceilings, and the side each lies on.
const SHEETS: [(&str, Way); 5] = [
    ("sheet[facing=east]", [-1, 0, 0]),
    ("sheet[facing=west]", [1, 0, 0]),
    ("sheet[facing=north]", [0, 0, 1]),
    ("sheet[facing=south]", [0, 0, -1]),
    ("sheet[facing=down]", [0, 1, 0]),
];
const CARRIERS: [&str; 5] = ["wire", "climb", "lossy", "dust", "sheet"];
/// How far a drawn world goes, over the border of two chunks along X.
const WIDE: i32 = 7;
const HIGH: i32 = 3;
const DEEP: i32 = 5;

fn drawn(index: usize) -> BlockPos {
    let index = i32::try_from(index).unwrap();
    at(
        29 + index % WIDE,
        5 + index / WIDE % HIGH,
        5 + index / WIDE / HIGH,
    )
}

/// A step, or a side: which way, and how far.
type Way = [i32; 3];

fn step(pos: BlockPos, by: Way) -> BlockPos {
    at(pos.x + by[0], pos.y + by[1], pos.z + by[2])
}

fn back(way: Way) -> Way {
    way.map(|along| -along)
}

const SIX: [Way; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

/// The drawn world by the names of its blocks, for what is worked out apart from what it judges.
struct Named {
    names: BTreeMap<BlockPos, String>,
    /// The side each carrier lies on.
    lies: BTreeMap<BlockPos, Way>,
    lit: BTreeMap<BlockPos, bool>,
}

impl Named {
    fn of(game: &Game) -> Self {
        let cells = usize::try_from(WIDE * HIGH * DEEP).unwrap();
        let names: BTreeMap<BlockPos, String> = (0..cells)
            .map(|index| (drawn(index), game.name(drawn(index))))
            .collect();
        let facing = |id: BlockId| {
            let block = game.registry.block_type(id).unwrap();
            let property = game.registry.property_id(block, "facing").unwrap();
            game.registry.value(id, property)
        };
        let lies = names.iter().map(|(&pos, name)| {
            let lies = SHEETS.into_iter().find(|&(state, _)| {
                name == "sheet" && game.world.block(pos).map(facing) == Some(facing(game.id(state)))
            });
            (pos, lies.map_or([0, -1, 0], |(_, lies)| lies))
        });
        let lit = names.iter().filter(|(_, name)| *name == "switch");
        let lit = lit.map(|(&pos, _)| (pos, game.value(pos, "on") == 1));
        Self {
            lies: lies.collect(),
            lit: lit.collect(),
            names,
        }
    }

    fn is(&self, pos: BlockPos, among: &[&str]) -> bool {
        let name = self.names.get(&pos).map_or("air", String::as_str);
        among.contains(&name)
    }

    fn carries(&self, pos: BlockPos) -> bool {
        self.is(pos, &CARRIERS)
    }

    fn points(&self, pos: BlockPos) -> bool {
        self.is(pos, &["dust", "sheet"])
    }

    fn climbs(&self, pos: BlockPos) -> bool {
        self.is(pos, &["climb", "dust", "sheet"])
    }

    fn conducts(&self, pos: BlockPos) -> bool {
        self.is(pos, &["rock", "bulb"])
    }

    fn gives(&self, pos: BlockPos) -> i32 {
        match self.names.get(&pos).map_or("air", String::as_str) {
            "switch" if self.lit[&pos] => 15,
            "weak" => 5,
            "strong" => 9,
            _ => 0,
        }
    }

    /// What a block that conducts has of those that give through it.
    fn led(&self, pos: BlockPos) -> i32 {
        let given = SIX
            .into_iter()
            .any(|by| self.is(step(pos, by), &["strong"]));
        if given && self.conducts(pos) { 9 } else { 0 }
    }

    /// The ways by which `one` and `other` join, `one` seen as the lower or the first of the two.
    fn half(&self, one: BlockPos, other: BlockPos) -> Vec<(Way, Way)> {
        let mut found = Vec::new();
        if !self.carries(one) || !self.carries(other) {
            return found;
        }
        let (lies, there) = (self.lies[&one], self.lies[&other]);
        for by in SIX {
            let beside = step(one, by);
            let flat = by != lies && by != back(lies);
            let over_a_side = !self.points(one) || !self.points(other);
            if other == beside && (over_a_side || flat && there == lies) {
                found.push((by, back(by)));
            }
            if !flat || !self.climbs(one) || !self.climbs(other) {
                continue;
            }
            let above = step(one, back(lies));
            // Up the block beside, onto it.
            if other == step(beside, back(lies)) && there == lies && !self.conducts(above) {
                found.push((by, back(by)));
            }
            // Both on one block, on two of its sides.
            if other == step(beside, lies) && there == back(by) && !self.conducts(beside) {
                found.push((by, back(lies)));
            }
            // In a corner, onto the wall over it.
            let wall = !self.carries(beside) && !self.is(beside, &["air"]);
            if other == above && there == by && wall {
                found.push((by, lies));
            }
        }
        found
    }

    /// The carriers `pos` joins, and by which of its sides.
    fn joined(&self, pos: BlockPos) -> Vec<(Way, BlockPos)> {
        let near = |of: i32| of - 1..=of + 1;
        let cells = near(pos.x).flat_map(|x| near(pos.y).map(move |y| (x, y)));
        let cells = cells.flat_map(|(x, y)| near(pos.z).map(move |z| at(x, y, z)));
        cells
            .filter(|&other| other != pos)
            .flat_map(|other| {
                let from = self.half(pos, other).into_iter().map(|(by, _)| by);
                let to = self.half(other, pos).into_iter().map(|(_, by)| by);
                from.chain(to).map(move |by| (by, other))
            })
            .collect()
    }

    /// Whether the wire at `wire` is drawn to its side `by`: to what it meets or gives to it, straight on,
    /// or everywhere.
    fn goes(&self, wire: BlockPos, by: Way) -> bool {
        let lies = self.lies[&wire];
        if by == lies || by == back(lies) {
            return by == lies;
        }
        let joined = self.joined(wire);
        let met = |way: Way| {
            joined.iter().any(|&(one, _)| one == way)
                || self.is(step(wire, way), &["switch", "weak", "strong"])
        };
        let mut across = SIX
            .into_iter()
            .filter(|&way| ![by, back(by), lies, back(lies)].contains(&way));
        met(by) || !across.any(met)
    }
}

/// How strong each carrier of the drawn world is to be: each takes the strongest of what is beside it
/// until none takes more; and whether each reader is lit. Written apart from what it judges, from the
/// names of the blocks.
fn oracle(game: &Game) -> (BTreeMap<BlockPos, i32>, BTreeMap<BlockPos, bool>) {
    let named = Named::of(game);
    let mut levels: BTreeMap<BlockPos, i32> = named
        .names
        .keys()
        .filter(|&&pos| named.carries(pos))
        .map(|&pos| (pos, 0))
        .collect();
    let joined: BTreeMap<BlockPos, Vec<(Way, BlockPos)>> =
        levels.keys().map(|&pos| (pos, named.joined(pos))).collect();
    loop {
        let mut next = levels.clone();
        for (&pos, level) in &mut next {
            let loss = if named.is(pos, &["lossy"]) { 4 } else { 1 };
            for by in SIX {
                let beside = step(pos, by);
                *level = (*level).max(named.gives(beside)).max(named.led(beside));
            }
            for (_, other) in &joined[&pos] {
                *level = (*level).max(levels[other] - loss);
            }
        }
        if next == levels {
            break;
        }
        levels = next;
    }
    let carried = |from: BlockPos, by: Way, into: bool| {
        let there = if named.points(from) {
            named.goes(from, by)
        } else {
            !into && named.carries(from)
        };
        let level = levels.get(&from).copied();
        level.filter(|_| there).unwrap_or(0)
    };
    let lamps = named.names.keys().copied();
    let lamps = lamps.filter(|&pos| named.is(pos, &["lamp", "bulb"]));
    let lit = lamps.map(|pos| {
        let comes = SIX.into_iter().any(|by| {
            let beside = step(pos, by);
            let mut into = SIX.into_iter();
            let through = named.conducts(beside)
                && into.any(|from| carried(step(beside, from), back(from), true) > 0);
            let given = named.gives(beside) > 0 || named.led(beside) > 0;
            given || carried(beside, back(by), false) > 0 || through
        });
        (pos, comes)
    });
    let lit = lit.collect();
    (levels, lit)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(160))]

    /// Whatever is set, removed and switched, together or one tick after the other, with little budget
    /// or much, and a chunk away for a while: once calm every carrier is as strong as its sources make
    /// it, and a client that applies what it is told has the same world.
    #[test]
    fn every_carrier_is_as_its_sources_make_it(
        world in prop::collection::vec(0..DRAWN.len(), 105),
        edits in prop::collection::vec(
            (prop::collection::vec((0..105_usize, 0..DRAWN.len()), 1..5), 0..3_u32),
            1..12,
        ),
        per_tick in prop::sample::select(vec![1_usize, 20, 8192]),
        away in prop::option::of((0..6_usize, 6..12_usize)),
        leans in any::<bool>(),
    ) {
        // Without one on a wall, less is looked at around each change.
        let files: Vec<(&str, &str)> = BLOCKS
            .into_iter()
            .filter(|(name, _)| leans || *name != "sheet.ron")
            .collect();
        let drawn_as = |block: usize| match DRAWN[block] {
            name if !leans && name.starts_with("sheet") => "dust",
            name => name,
        };
        let mut game = game_of(&files);
        game.signals.per_tick = per_tick;
        for (index, &block) in world.iter().enumerate() {
            game.set(drawn(index), drawn_as(block));
        }
        // What was set behind its back is found as the chunks come.
        for chunk in [HERE, EAST] {
            let blocks = game.unload(chunk);
            game.load(chunk, blocks);
        }
        game.settle();
        let mut client = VoxelWorld::default();
        let mut revisions = BTreeMap::new();
        for chunk in [HERE, EAST] {
            client.insert_chunk(chunk, game.world.chunk(chunk).unwrap().clone());
            let WorldToClient::ChunkData { revision, .. } = &game.messages.0[&chunk] else {
                panic!("a chunk's message");
            };
            revisions.insert(chunk, revision.0);
        }
        let follows = away.is_none();
        let mut kept = None;
        for (turn, (writes, then)) in edits.iter().enumerate() {
            if away.is_some_and(|(from, _)| from == turn) {
                kept = Some(game.unload(EAST));
            }
            if away.is_some_and(|(_, to)| to == turn)
                && let Some(blocks) = kept.take()
            {
                game.load(EAST, blocks);
            }
            let writes: Vec<(BlockPos, &str)> = writes
                .iter()
                .map(|&(index, block)| (drawn(index), drawn_as(block)))
                .filter(|(pos, _)| kept.is_none() || pos.chunk() == HERE)
                .collect();
            let frame = game.tick(&writes);
            if follows {
                apply(&mut client, &game.registry, &mut revisions, &told(&frame));
            }
            for _ in 0..*then {
                let frame = game.tick(&[]);
                if follows {
                    apply(&mut client, &game.registry, &mut revisions, &told(&frame));
                }
            }
        }
        if let Some(blocks) = kept.take() {
            game.load(EAST, blocks);
        }
        for _ in 0..10_000 {
            if game.is_calm() {
                break;
            }
            let frame = game.tick(&[]);
            if follows {
                apply(&mut client, &game.registry, &mut revisions, &told(&frame));
            }
        }
        game.settle();
        let (levels, lit) = oracle(&game);
        for (pos, lit) in lit {
            prop_assert_eq!(on(&game, pos), lit, "{:?} {}", pos, game.name(pos));
        }
        for (pos, level) in levels {
            prop_assert_eq!(i32::from(power(&game, pos)), level, "{:?} {}", pos, game.name(pos));
        }
        if follows {
            for chunk in [HERE, EAST] {
                prop_assert_eq!(client.chunk(chunk), game.world.chunk(chunk));
            }
        }
    }
}

/// Blocks whose signals are told, each with a script; and one that has none.
const TOLD: [(&str, &str); 7] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        "brief.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [script(id: \"mossholm:test\", params: {}),
            signal(reads: [(remembers: \"on\", after_ms: 100, stretches: true)])])",
    ),
    (
        "level.ron",
        "(color: (1, 1, 1), properties: { \"power\": int(0, 15) }, components: [
            script(id: \"mossholm:test\", params: {}), orientable(family: horizontal), signal(
                gives: [(shows: \"power\", sides: [back])],
                compares: (shows: \"power\", sides: [front], against: [left, right]))])",
    ),
    (
        "mute.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: [(remembers: \"on\")])])",
    ),
    (
        "switch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(gives: [(when: { \"on\": true }, level: 15)])])",
    ),
    (
        "tall.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), script(id: \"mossholm:test\", params: {}),
            signal(reads: [(remembers: \"on\")])])",
    ),
    (
        "weak.ron",
        "(color: (1, 1, 1), components: [signal(gives: [(level: 5)])])",
    ),
];

/// A chunk and those around it, all of air.
fn told_game() -> Game {
    let mut game = Game::of(&TOLD);
    for (x, y, z) in (0..27).map(|i| (i % 3 - 1, i / 3 % 3 - 1, i / 9 - 1)) {
        game.load(ChunkPos::new(x, y, z), ChunkStorage::default());
    }
    game
}

/// What scripts are to hear of `writes`, over that tick and so many more.
fn reached(game: &mut Game, writes: &[(BlockPos, &str)], ticks: usize) -> Vec<Reached> {
    let mut all = game.tick(writes).take_reached();
    for _ in 0..ticks {
        all.extend(game.tick(&[]).take_reached());
    }
    all
}

#[test]
fn a_script_is_told_what_its_block_was_became_and_heard() {
    let mut game = told_game();
    let (below, above) = (at(5, 5, 5), at(5, 6, 5));
    let first = game.id("tall[on=false]");
    for (part, pos) in (0..).zip([below, above]) {
        let block = game.registry.as_part(first, part).unwrap();
        game.world.set_block(pos, block).unwrap();
    }
    // In another chunk, whose changes are not numbered with the first's.
    let mute = at(40, 5, 5);
    game.set(mute, "mute");
    // One comes to the upper cell of the block, one to the other block: only the block with a script is
    // told, once.
    let on = [(at(6, 6, 5), "switch[on=true]"), (at(40, 6, 5), "weak")];
    let heard = reached(&mut game, &on, 4);
    assert_eq!(game.value(mute, "on"), 1, "it answers all the same");
    let [came] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert_eq!(came.pos, below, "the first cell, whichever hears it");
    assert_eq!((came.was, came.block), (first, game.id("tall[on=true]")));
    let signal = HeardSignal {
        strength: 15,
        came: true,
    };
    assert_eq!(came.signal, signal);
    // Nothing changed the chunk since.
    assert_eq!(Some(came.revision), game.messages.revision(below.chunk()));
    let off = [(at(6, 6, 5), "air")];
    let heard = reached(&mut game, &off, 4);
    let [went] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert_eq!((went.was, went.block), (came.block, came.was));
    let signal = HeardSignal {
        strength: 0,
        came: false,
    };
    assert_eq!(went.signal, signal);
    assert_ne!(went.revision, came.revision);
}

/// It came, though nothing of it is left by the time it is answered.
#[test]
fn a_signal_gone_before_its_answer_is_told_as_one_that_came() {
    let mut game = told_game();
    game.set(at(5, 5, 5), "brief");
    let mut heard = reached(&mut game, &[(at(6, 5, 5), "switch[on=true]")], 0);
    heard.extend(reached(&mut game, &[(at(6, 5, 5), "air")], 20));
    let heard: Vec<(u8, bool)> = heard
        .iter()
        .map(|one| (one.signal.strength, one.signal.came))
        .collect();
    assert_eq!(heard, [(0, true), (0, false)]);
}

#[test]
fn a_block_that_compares_is_told_how_strong_what_comes_is() {
    let mut game = told_game();
    // Its front is to the north.
    game.set(at(5, 5, 5), "level[facing=north]");
    let heard = reached(&mut game, &[(at(5, 5, 4), "weak")], 10);
    let [came] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert_eq!((came.signal.strength, came.signal.came), (5, true));
    assert_eq!(came.block, game.id("level[facing=north,power=5]"));
    let heard = reached(&mut game, &[(at(5, 5, 4), "air")], 10);
    let [went] = heard.as_slice() else {
        panic!("{heard:?}");
    };
    assert_eq!((went.signal.strength, went.signal.came), (0, false));
}
