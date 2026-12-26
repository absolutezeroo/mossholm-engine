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
use crate::edit::test_game::{FLOW, Game, apply, at, told};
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

const BLOCKS: [(&str, &str); 17] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        // Its own signal comes back to it a while later, the other way round.
        "beat.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: horizontal),
            signal(gives: [(when: { \"on\": false }, level: 15, sides: [back])],
                reads: (remembers: \"on\", sides: [front], after_ms: 500))])",
    ),
    ("climb.ron", carrier!(", climbs: true", "")),
    ("flow.ron", FLOW),
    (
        "gate.ron",
        "(color: (1, 1, 1), properties: { \"open\": bool, \"powered\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), interact(property: \"open\", action: toggle),
            signal(reads: (remembers: \"powered\",
                rises: [change(property: \"open\", action: set(value: \"true\"))],
                falls: [change(property: \"open\", action: set(value: \"false\"))]))])",
    ),
    (
        "lamp.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: (remembers: \"on\"))])",
    ),
    (
        "late.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: (remembers: \"on\", after_ms: 1000))])",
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
                reads: (remembers: \"on\", sides: [front]))])",
    ),
    (
        "press.ron",
        "(color: (1, 1, 1), opaque: false, properties: { \"on\": bool, \"powered\": bool }, components: [
            orientable(family: facing), pushes(when: { \"on\": true }, pulls: true),
            signal(reads: (remembers: \"powered\", sides: [back, left, right, up, down],
                rises: [change(property: \"on\", action: set(value: \"true\"))],
                falls: [change(property: \"on\", action: set(value: \"false\"))]))])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        "strict.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            signal(reads: (remembers: \"on\", at_least: 10))])",
    ),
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
    ("weak.ron", "(color: (1, 1, 1), components: [signal(gives: [(level: 5)])])"),
    ("wire.ron", carrier!("", "")),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const EAST: ChunkPos = ChunkPos::new(1, 0, 0);
const ON: &str = "switch[on=true]";
const OFF: &str = "switch[on=false]";

/// One chunk and those its edges touch, all of air.
fn game() -> Game {
    let mut game = Game::of(&BLOCKS);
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
        body_files: &[],
        screen_files: &[],
        sky_files: &[],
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
    for (name, floor) in [("floor", true), ("lines", false)] {
        let mut game = game();
        let mut switches = Vec::new();
        if floor {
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

/// The blocks a drawn world is made of, by their weight in it.
const DRAWN: [&str; 10] = [
    "air", "rock", "wire", "wire", "climb", "climb", "lossy", ON, OFF, "weak",
];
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

/// How strong each carrier of the drawn world is to be: each takes the strongest of what is beside it
/// until none takes more. Written apart from what it judges, from the names of the blocks.
fn oracle(game: &Game) -> BTreeMap<BlockPos, i32> {
    let cells = usize::try_from(WIDE * HIGH * DEEP).unwrap();
    let names: BTreeMap<BlockPos, String> = (0..cells)
        .map(|index| (drawn(index), game.name(drawn(index))))
        .collect();
    let name = |pos: BlockPos| names.get(&pos).map_or("air", String::as_str);
    let carries = |pos: BlockPos| ["wire", "climb", "lossy"].contains(&name(pos));
    let gives = |pos: BlockPos| match name(pos) {
        "switch" if game.value(pos, "on") == 1 => 15,
        "weak" => 5,
        _ => 0,
    };
    let step = |pos: BlockPos, [x, y, z]: [i32; 3]| at(pos.x + x, pos.y + y, pos.z + z);
    let sides = [[1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]];
    let mut levels: BTreeMap<BlockPos, i32> = names
        .keys()
        .filter(|&&pos| carries(pos))
        .map(|&pos| (pos, 0))
        .collect();
    loop {
        let mut next = levels.clone();
        for (&pos, level) in &mut next {
            let loss = if name(pos) == "lossy" { 4 } else { 1 };
            let mut beside: Vec<BlockPos> = sides.map(|side| step(pos, side)).into();
            beside.extend([step(pos, [0, 1, 0]), step(pos, [0, -1, 0])]);
            for other in beside {
                let from = levels.get(&other).map_or(0, |level| level - loss);
                *level = (*level).max(gives(other)).max(from);
            }
            for [x, _, z] in sides {
                if name(pos) != "climb" {
                    break;
                }
                let over_edges = [
                    ([x, 1, z], [0, 1, 0]), // above the lower one, this one
                    ([x, -1, z], [x, 0, z]),
                ];
                for (to, open) in over_edges {
                    let other = step(pos, to);
                    // Only the rock and the blocks that give fill their cell.
                    let open = ["air", "wire", "climb", "lossy"].contains(&name(step(pos, open)));
                    if open && name(other) == "climb" {
                        *level = (*level).max(levels[&other] - 1);
                    }
                }
            }
        }
        if next == levels {
            return levels;
        }
        levels = next;
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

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
    ) {
        let mut game = game();
        game.signals.per_tick = per_tick;
        for (index, &block) in world.iter().enumerate() {
            game.set(drawn(index), DRAWN[block]);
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
                .map(|&(index, block)| (drawn(index), DRAWN[block]))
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
        for (pos, level) in oracle(&game) {
            prop_assert_eq!(i32::from(power(&game, pos)), level, "{:?} {}", pos, game.name(pos));
        }
        if follows {
            for chunk in [HERE, EAST] {
                prop_assert_eq!(client.chunk(chunk), game.world.chunk(chunk));
            }
        }
    }
}
