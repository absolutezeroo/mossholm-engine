//! What blocks answer, over whole ticks: which rule runs and when, what a chunk not loaded, a player
//! in the way or a full budget does to it, that a chain ends, that players' steps are felt once, and
//! that a world at rest costs nothing.

use std::sync::Arc;

use game_voxel::ColumnMask;
use proptest::prelude::*;

use super::*;
use crate::edit::FrameEdits;
use crate::edit::test_game::{FLOW, Game, START, apply, at, body, told};
use crate::world::SkyFacts;

/// Each event, test and action of a rule on a block of its own. They all tell one word.
const BLOCKS: [(&str, &str); 31] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        // Tells what is before it, once, when it comes.
        "arrow.ron",
        "(color: (1, 1, 1), components: [orientable(family: facing), responds(rules: [
            (on: [changed], do: [tell(word: \"mossholm:go\", sides: [front])])])])",
    ),
    (
        // The same as the clock, of two cells.
        "beat.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [after(ms: 1000)], when: { \"on\": true }, do: [tell(word: \"mossholm:go\")])])])",
    ),
    (
        // Tells every second while it is on.
        "clock.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [after(ms: 1000)], when: { \"on\": true }, do: [tell(word: \"mossholm:go\")])])])",
    ),
    (
        "dice.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], if: chance(percent: 50),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // On while it sees the sky, as of the last time it was told to look.
        "dish.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"on\": false }, if: sky_open,
             do: [change(property: \"on\", action: toggle)]),
            (on: [told(word: \"mossholm:go\")], when: { \"on\": true }, if: not(sky_open),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        "door.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [told(word: \"mossholm:go\")], do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Hears behind it only.
        "ear.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            orientable(family: facing), responds(rules: [
            (on: [told(word: \"mossholm:go\", from: [back])],
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Its first rule that answers is the one that runs.
        "first.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 3) }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"stage\": 0 },
             if: beside(blocks: [\"mossholm:rock\"]),
             do: [change(property: \"stage\", action: set(value: \"2\"))]),
            (on: [told(word: \"mossholm:go\")], when: { \"stage\": 0 },
             do: [change(property: \"stage\", action: set(value: \"1\"))]),
            (on: [told(word: \"mossholm:go\")],
             do: [change(property: \"stage\", action: set(value: \"3\"))])])])",
    ),
    (
        // Answers itself for ever.
        "flip.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [changed], do: [change(property: \"on\", action: toggle)])])])",
    ),
    ("flow.ron", FLOW),
    (
        "flower.ron",
        "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
    ),
    (
        "half.ron",
        "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)])),
            responds(rules: [(on: [told(word: \"mossholm:go\"), changed, loaded],
             do: [turn_into(block: \"mossholm:rock\")])])])",
    ),
    (
        // On while a rock is beside any of its cells.
        "hatch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [beside(), loaded], when: { \"on\": false },
             if: beside(blocks: [\"mossholm:rock\"]),
             do: [change(property: \"on\", action: toggle), tell(word: \"mossholm:go\")]),
            (on: [beside(), loaded], when: { \"on\": true },
             if: not(beside(blocks: [\"mossholm:rock\"])),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        "lamp.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Two cells side by side, turned over each time someone comes on them.
        "mat.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(1, 0, 0)]), responds(rules: [
            (on: [stepped_on], do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // The same as the dish, of two cells.
        "mast.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"on\": false }, if: sky_open,
             do: [change(property: \"on\", action: toggle)]),
            (on: [told(word: \"mossholm:go\")], when: { \"on\": true }, if: not(sky_open),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Closes on what is in it, then says so.
        "mist.ron",
        "(solid: false, opaque: false, color: (1, 1, 1), components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")],
             do: [turn_into(block: \"mossholm:rock\"), tell(word: \"mossholm:go\")])])])",
    ),
    (
        // Half the times 1, and an eighth 2.
        "odds.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 2) }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], if: chance(percent: 50),
             do: [change(property: \"stage\", action: set(value: \"1\"))]),
            (on: [told(word: \"mossholm:go\")],
             if: all([chance(percent: 50), chance(percent: 50)]),
             do: [change(property: \"stage\", action: set(value: \"2\"))])])])",
    ),
    (
        "other.ron",
        "(color: (2, 2, 2), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ),
    (
        // On while a player is in it.
        "plate.ron",
        "(solid: false, opaque: false, color: (1, 1, 1), properties: { \"on\": bool }, components: [
            shape(collision: empty, selection: boxes([(1, 0, 1, 15, 1, 15)])), responds(rules: [
            (on: [entered], do: [change(property: \"on\", action: set(value: \"true\"))]),
            (on: [left], if: not(occupied),
             do: [change(property: \"on\", action: set(value: \"false\"))])])])",
    ),
    (
        // On while a rock is on its right.
        "probe.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [beside(sides: [right]), loaded], when: { \"on\": false },
             if: beside(blocks: [\"mossholm:rock\"], sides: [right]),
             do: [change(property: \"on\", action: toggle)]),
            (on: [beside(sides: [right]), loaded], when: { \"on\": true },
             if: not(beside(blocks: [\"mossholm:rock\"], sides: [right])),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Hands on what it is told, to whoever told it too.
        "relay.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")],
             do: [change(property: \"on\", action: toggle), tell(word: \"mossholm:go\")])])])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        // On once two rocks are around it, those above it too.
        "scout.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"on\": false },
             if: near(blocks: [\"mossholm:rock\"], within: 2, up: 1, at_least: 2),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // Turns into what cannot stay where nothing holds it.
        "seed.ron",
        "(color: (1, 1, 1), components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], do: [turn_into(block: \"mossholm:flower\")])])])",
    ),
    (
        "sieve.ron",
        "(opaque: false, color: (1, 1, 1), properties: { \"on\": bool }, components: [
            holds_fluid, shape(collision: boxes([(0, 0, 0, 16, 8, 16)])), responds(rules: [
            (on: [fluid_changed], when: { \"on\": false }, if: filled(by: [\"mossholm:flow\"]),
             do: [change(property: \"on\", action: toggle)]),
            (on: [fluid_changed], when: { \"on\": true }, if: not(filled()),
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        "switch.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            interact(property: \"on\", action: toggle), responds(rules: [
            (on: [pressed], do: [tell(word: \"mossholm:go\")])])])",
    ),
    (
        // Two cells: the first waits for both.
        "tall.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            multi_cell(cells: [(0, 1, 0)]), responds(rules: [
            (on: [after(ms: 500)], when: { \"on\": true },
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // On for half a second.
        "timer.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [told(word: \"mossholm:go\")], when: { \"on\": false },
             do: [change(property: \"on\", action: toggle)]),
            (on: [after(ms: 500)], when: { \"on\": true },
             do: [change(property: \"on\", action: toggle)])])])",
    ),
    (
        // On while a player stands on it.
        "tread.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [responds(rules: [
            (on: [stepped_on], do: [change(property: \"on\", action: set(value: \"true\"))]),
            (on: [stepped_off], if: not(occupied),
             do: [change(property: \"on\", action: set(value: \"false\"))])])])",
    ),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const EAST: ChunkPos = ChunkPos::new(1, 0, 0);
const ABOVE: ChunkPos = ChunkPos::new(0, 1, 0);
/// Where the tests press.
const AT: BlockPos = START;

/// The cell `x` to the east of [`AT`].
fn east(x: i32) -> BlockPos {
    at(AT.x + x, AT.y, AT.z)
}

impl Game {
    /// One chunk of air.
    fn answering() -> Self {
        let mut game = Self::of(&BLOCKS);
        game.load(HERE, ChunkStorage::default());
        game
    }

    /// One tick, in which the block at `pos` is pressed.
    fn press(&mut self, pos: BlockPos) -> FrameEdits {
        self.presses.push(pos);
        self.tick(&[])
    }

    fn is_on(&self, pos: BlockPos) -> bool {
        self.value(pos, "on") == 1
    }

    /// Rules run, and words told.
    fn ran(&self) -> (u64, u64) {
        let responses = &self.updates.responses;
        (responses.made, responses.told)
    }

    /// The ticks, counted from the next one, of the next `ticks` in which `pos` changes.
    fn changes(&mut self, pos: BlockPos, ticks: u32) -> Vec<u32> {
        let mut found = Vec::new();
        for tick in 0..ticks {
            let before = self.world.block(pos);
            self.tick(&[]);
            if self.world.block(pos) != before {
                found.push(tick);
            }
        }
        found
    }

    /// Presses the switch at `from` and lets what follows be done: whether `pos` is on then.
    fn asked(&mut self, from: BlockPos, pos: BlockPos) -> bool {
        self.press(from);
        self.ticks(5);
        self.is_on(pos)
    }

    /// The chunk goes and comes back at once, as it was.
    fn reload(&mut self, chunk: ChunkPos) {
        let blocks = self.unload(chunk);
        self.load(chunk, blocks);
    }
}

/// A press is answered at the next tick, and what its rule tells at the one after: only the blocks
/// across its sides, and only those that listen.
#[test]
fn a_press_goes_from_block_to_block_a_tick_at_a_time() {
    let mut game = Game::answering();
    game.row(&["switch", "lamp", "lamp", "rock"]);
    let above = at(AT.x, AT.y + 1, AT.z);
    game.set(above, "lamp");
    let frame = game.press(AT);
    assert!(game.is_on(AT), "the press itself waits for nothing");
    assert_eq!(frame.records().count(), 1);
    assert_eq!(game.ran(), (0, 0));

    assert!(!game.tick(&[]).has_changes());
    assert_eq!(game.ran(), (1, 2));

    assert_eq!(game.tick(&[]).records().count(), 2);
    assert_eq!(game.ran(), (3, 2));
    assert!(game.is_on(east(1)) && game.is_on(above));
    assert!(!game.is_on(east(2)), "not beside it");
    assert!(game.residency.is_modified(HERE), "to be saved");
    game.settle();
    assert_eq!(game.ran(), (3, 2));
}

/// The rules are read in the file's order, and one only is run: the first for this event, this
/// state and what is around.
#[test]
fn the_first_rule_that_answers_runs() {
    let mut game = Game::answering();
    game.row(&["switch", "first"]);
    let mut stages = Vec::new();
    for _ in 0..2 {
        game.press(AT);
        game.settle();
        stages.push(game.value(east(1), "stage"));
    }
    assert_eq!(stages, [1, 3]);

    game.row(&["switch", "first", "rock"]);
    game.press(AT);
    game.settle();
    assert_eq!(game.value(east(1), "stage"), 2);
}

/// What is further than beside it is read when something has it look, up to where it says; what is
/// not loaded settles nothing before it is there.
#[test]
fn a_block_looks_around_it() {
    let mut game = Game::answering();
    game.row(&["switch", "scout"]);
    let scout = east(1);
    let around = |x: i32, y: i32, z: i32| at(scout.x + x, scout.y + y, scout.z + z);
    // The far corner of what it looks at.
    game.set(around(2, 1, -2), "rock");
    assert!(!game.asked(AT, scout), "one is not enough");
    for beyond in [
        around(3, 0, 0),
        around(0, 0, -3),
        around(0, 2, 0),
        around(0, -1, 0),
    ] {
        game.set(beyond, "rock");
    }
    assert!(!game.asked(AT, scout), "those are too far");
    game.set(around(0, 0, 1), "rock");
    assert!(game.asked(AT, scout));

    // One of the two is across the border.
    let (switch, scout) = (at(30, 5, 20), at(31, 5, 20));
    game.set(switch, "switch");
    game.set(scout, "scout");
    game.set(at(31, 5, 21), "rock");
    assert!(!game.asked(switch, scout));
    let rock = game.id("rock");
    let far = LocalPos::new(1, 5, 20).unwrap();
    let blocks = ChunkStorage::from_fn(|local| if local == far { rock } else { BlockId::AIR });
    game.load(EAST, blocks);
    game.ticks(5);
    assert!(game.is_on(scout), "it looks again once the chunk is there");
}

/// The tick's budget counts what a rule reads, not only that it was judged.
#[test]
fn a_rule_that_looks_far_takes_more_of_the_tick() {
    let looking = |within: u8| {
        format!(
            "(color: (1, 1, 1), components: [responds(rules: [(on: [loaded],
                if: near(blocks: [\"mossholm:close\"], within: {within}, up: 1),
                do: [tell(word: \"mossholm:go\")])])])"
        )
    };
    let (close, far) = (looking(1), looking(4));
    let game = Game::of(&[BLOCKS[0], ("close.ron", &close), ("far.ron", &far)]);
    let cost = |name: &str, event| game.updates.responses.rules.cost(game.id(name), event);
    // 17 cells, then 161.
    assert_eq!(cost("close", Event::Loaded), 1);
    assert_eq!(cost("far", Event::Loaded), 1 + 161 / CELLS_AN_EVENT);
    assert_eq!(cost("far", Event::Changed), 1, "no rule of its looks then");
}

/// The sky is open above a block when nothing stops its fall, in its chunk nor in those above; a
/// block of several cells is no roof of its own.
#[test]
fn a_block_looks_at_the_sky() {
    let mut game = Game::answering();
    game.row(&["switch", "dish"]);
    let dish = east(1);
    let top = at(dish.x, 31, dish.z);
    assert!(game.asked(AT, dish));
    game.set(top, "rock");
    assert!(!game.asked(AT, dish), "a roof at the top of its chunk");
    game.set(top, "mist");
    assert!(game.asked(AT, dish), "what is seen through is no roof");

    let mut roof = ColumnMask::EMPTY;
    roof.insert(6, 5);
    let facts = SkyFacts::default();
    game.sky.integrate(ABOVE, roof, facts, &mut game.messages);
    assert!(!game.asked(AT, dish), "a roof in the chunk above");

    let (switch, mast) = (at(20, 5, 5), at(21, 5, 5));
    game.set(switch, "switch");
    game.set(mast, "mast");
    game.set(at(21, 6, 5), "mast[part=1]");
    assert!(game.asked(switch, mast));
    game.set(at(21, 7, 5), "rock");
    assert!(!game.asked(switch, mast));
}

/// What is around a block is read when its rule runs, whoever changed it and whatever the event
/// said; a side its file does not name tells it nothing.
#[test]
fn a_block_follows_what_is_beside_it() {
    let mut game = Game::answering();
    game.set(AT, "probe");
    game.tick(&[(east(1), "rock")]);
    assert!(!game.is_on(AT));
    game.tick(&[]);
    assert!(game.is_on(AT));
    game.tick(&[(east(1), "air")]);
    game.settle();
    assert!(!game.is_on(AT));
    assert_eq!(game.ran(), (2, 0));

    // Come and gone before it looked: nothing to answer.
    game.tick(&[(east(1), "rock"), (east(1), "air")]);
    game.settle();
    assert_eq!(game.ran(), (2, 0));

    game.tick(&[(east(-1), "rock")]);
    assert!(game.updates.responses.is_empty());

    // Missed while it was away: found when it comes.
    game.set(east(1), "rock");
    game.settle();
    assert!(!game.is_on(AT));
    game.reload(HERE);
    game.settle();
    assert!(game.is_on(AT));
}

/// A test that needs a cell not loaded is not answered, one way or the other, before it is; one
/// whose other sides settle it is.
#[test]
fn a_test_waits_for_the_chunk_it_reads() {
    let mut game = Game::answering();
    let edge = at(31, 5, 5);
    game.tick(&[(edge, "probe")]);
    game.reload(HERE);
    game.ticks(3);
    assert!(!game.is_on(edge));
    assert_eq!(game.updates.responses.len(), 1, "parked");
    let mut blocks = ChunkStorage::default();
    blocks.set(LocalPos::new(0, 5, 5).unwrap(), game.id("rock"));
    game.load(EAST, blocks);
    game.tick(&[]);
    assert!(game.is_on(edge));

    // Going again, it takes nothing with it: what is on is not known to be wrong.
    game.unload(EAST);
    game.reload(HERE);
    game.ticks(3);
    assert!(game.is_on(edge));
    assert_eq!(game.updates.responses.len(), 1);
    game.unload(HERE);
    assert!(game.updates.responses.is_empty());

    // Any side will do for `first`: the rock on the other one settles it.
    let mut game = Game::answering();
    game.set(edge, "first");
    game.set(at(30, 5, 5), "rock");
    game.set(at(31, 6, 5), "switch");
    game.press(at(31, 6, 5));
    game.settle();
    assert_eq!(game.value(edge, "stage"), 2);
}

/// Its sides are its own: they turn with it, for what it tells as for what it hears.
#[test]
fn sides_turn_with_the_block() {
    let mut game = Game::answering();
    game.row(&["lamp", "air", "lamp"]);
    let above = at(AT.x + 1, AT.y + 1, AT.z);
    game.set(above, "lamp");
    game.tick(&[(east(1), "arrow[facing=east]")]);
    game.settle();
    assert!(game.is_on(east(2)));
    assert!(!game.is_on(AT) && !game.is_on(above));
    game.tick(&[(east(1), "arrow[facing=up]")]);
    game.settle();
    assert!(game.is_on(above) && game.is_on(east(2)) && !game.is_on(AT));

    let mut game = Game::answering();
    game.set(AT, "switch");
    game.set(east(1), "ear[facing=east]");
    game.set(east(-1), "ear[facing=east]");
    game.press(AT);
    game.settle();
    assert!(game.is_on(east(1)), "the switch is behind it");
    assert!(!game.is_on(east(-1)), "the switch is before it");
}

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

/// What a rule leaves is held as any block is, or goes.
#[test]
fn what_takes_the_place_needs_its_support() {
    let mut game = Game::answering();
    let below = at(AT.x + 1, AT.y - 1, AT.z);
    game.row(&["switch", "seed"]);
    game.set(below, "rock");
    game.press(AT);
    game.settle();
    assert_eq!(game.name(east(1)), "flower");

    game.row(&["switch", "seed"]);
    game.set(below, "air");
    game.press(AT);
    game.settle();
    assert_eq!(game.name(east(1)), "air");
}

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

/// Two draws of one tick are two: what follows one that failed may still succeed.
#[test]
fn draws_are_drawn_apart() {
    let mut game = Game::answering();
    game.set(AT, "odds");
    let rules = Arc::clone(&game.updates.responses.rules);
    let event = Event::Told {
        word: 0,
        from: Face::NegX,
    };
    let mut times = [0; 3];
    for now in 0..2000 {
        let around = Around {
            world: &game.world,
            registry: &game.registry,
            sky: &game.sky,
            bodies: &[],
            now,
        };
        let stage = match rules.judge(around, AT, event) {
            Judged::Runs(run) => {
                let stage = game.registry.state_index(run.to.unwrap()).unwrap();
                usize::from(stage)
            }
            _ => 0,
        };
        times[stage] += 1;
    }
    assert!((900..1100).contains(&times[1]), "{times:?}");
    assert!((200..300).contains(&times[2]), "{times:?}");
}

/// A word is judged in the state its block is in by then: one that comes to listen in the tick it is
/// told hears it, whichever of the two was judged first.
#[test]
fn a_word_waits_for_the_state_that_listens() {
    for timer in [east(1), east(-1)] {
        let mut game = Game::answering();
        game.set(AT, "switch");
        game.tick(&[(timer, "timer[on=true]")]);
        game.ticks(13);
        // Judged at the next tick, the one the timer goes off in.
        game.press(AT);
        game.tick(&[]);
        assert!(!game.is_on(timer));
        game.tick(&[]);
        assert!(game.is_on(timer), "{timer:?}");
    }
}

/// A block tells time as long as it stays in its state: a second is 30 ticks, and the word is heard
/// one later. Nobody there, it stops; a load starts its time again.
#[test]
fn a_clock_runs_where_someone_is() {
    let mut game = Game::answering();
    game.set(east(1), "lamp");
    game.tick(&[(AT, "clock[on=true]")]);
    assert_eq!(game.changes(east(1), 100), [30, 60, 90]);

    // It owes no more than one answer for the time nobody was there.
    game.observed = false;
    assert!(game.changes(east(1), 100).is_empty());
    game.observed = true;
    assert_eq!(game.changes(east(1), 60), [1, 31]);

    game.reload(HERE);
    assert_eq!(game.changes(east(1), 40), [31]);

    game.tick(&[(AT, "clock")]);
    assert!(game.changes(east(1), 100).is_empty());
    assert_eq!(game.updates.scheduled.len(), 0, "at rest it owes nothing");
}

/// A word starts the wait, and what the block is told while it waits does not lengthen it.
#[test]
fn a_timer_goes_back_by_itself() {
    let mut game = Game::answering();
    game.row(&["switch", "timer"]);
    game.press(AT);
    game.ticks(2);
    assert!(game.is_on(east(1)));
    game.press(AT);
    // 500 ms are 15 ticks, one of which has gone.
    assert_eq!(game.changes(east(1), 40), [13]);
    assert!(!game.is_on(east(1)));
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
        frame.answered.fluid_alone(0);
        frame.record(&mut game.messages, AT, cell, fluid);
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

/// So many times in a hundred, not in turn.
#[test]
fn chance_answers_some_of_the_time() {
    let mut game = Game::answering();
    game.row(&["switch", "dice"]);
    let mut changed = 0;
    for _ in 0..200 {
        game.press(AT);
        let before = game.is_on(east(1));
        game.settle();
        changed += u32::from(game.is_on(east(1)) != before);
    }
    assert!((60..=140).contains(&changed), "{changed}");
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

/// The shipped plate, door and piston: what a player walks on opens and pushes until they go, and
/// what was opened by hand stays so when something else changes beside it.
#[test]
fn the_shipped_signals_open_and_push() {
    let mut game = Game::with(game_content::test_support::shipped());
    game.load(HERE, ChunkStorage::default());
    let block = |name: &str| format!("mossholm_survival:{name}");
    let (plate, door, piston) = (AT, east(1), at(AT.x, AT.y, AT.z + 1));
    let upper = at(door.x, door.y + 1, door.z);
    game.fill(0..16, 4..5, 0..16, &block("stone"));
    game.set(plate, &block("stone_pressure_plate"));
    game.set(door, &block("oak_door"));
    game.set(upper, &block("oak_door[part=1]"));
    game.set(piston, &block("piston[facing=up]"));
    let seen = |game: &Game| {
        [
            game.value(plate, "pressed"),
            game.value(door, "open"),
            game.value(upper, "open"),
            game.value(piston, "extended"),
        ]
    };
    game.bodies = vec![body(plate)];
    game.ticks(30);
    assert_eq!(seen(&game), [1; 4]);
    game.bodies.clear();
    game.ticks(30);
    assert_eq!(seen(&game), [0; 4]);

    game.press(door);
    let stone = block("stone");
    game.tick(&[(east(2), stone.as_str())]);
    game.ticks(30);
    assert_eq!(seen(&game), [0, 1, 1, 0]);
}

/// The shipped lever is a signal until it is pressed again.
#[test]
fn a_shipped_lever_holds_a_door_open() {
    let mut game = Game::with(game_content::test_support::shipped());
    game.load(HERE, ChunkStorage::default());
    let block = |name: &str| format!("mossholm_survival:{name}");
    let (lever, door) = (AT, east(1));
    let upper = at(door.x, door.y + 1, door.z);
    game.fill(0..16, 4..5, 0..16, &block("stone"));
    // Its wall, behind it.
    game.set(at(AT.x, AT.y, AT.z + 1), &block("stone"));
    game.set(lever, &block("lever[facing=north]"));
    game.set(door, &block("oak_door"));
    game.set(upper, &block("oak_door[part=1]"));
    for held in [1, 0] {
        game.press(lever);
        game.ticks(100);
        let seen = [(lever, "pressed"), (door, "open"), (upper, "open")];
        assert_eq!(seen.map(|(pos, of)| game.value(pos, of)), [held; 3]);
    }
}

/// A block set beside a signal that is already there answers it, and a pressed plate that comes where
/// no one is, as when a push carries it off from under a player, comes up again.
#[test]
fn the_shipped_blocks_look_when_they_come() {
    let mut game = Game::with(game_content::test_support::shipped());
    game.load(HERE, ChunkStorage::default());
    let block = |name: &str| format!("mossholm_survival:{name}");
    game.fill(0..16, 4..5, 0..16, &block("stone"));
    game.set(AT, &block("stone_pressure_plate"));
    game.bodies = vec![body(AT)];
    game.ticks(3);
    assert_eq!(game.value(AT, "pressed"), 1);
    let piston = block("piston[facing=up]");
    game.tick(&[(east(1), piston.as_str())]);
    game.ticks(30);
    assert_eq!(game.value(east(1), "extended"), 1);

    let pressed = block("stone_pressure_plate[pressed=true]");
    game.tick(&[(east(3), pressed.as_str())]);
    game.ticks(3);
    assert_eq!(game.value(east(3), "pressed"), 0);
}

/// A button on the head's side of a piston does not move it: pushed away it would give up the piston,
/// and drawn back start it again, for ever. On another side it does.
#[test]
fn a_piston_does_not_answer_what_it_pushes() {
    for (piston, side, extends) in [
        ("piston", 1, 0),
        ("sticky_piston", 1, 0),
        ("sticky_piston", -1, 1),
    ] {
        let mut game = Game::with(game_content::test_support::shipped());
        game.load(HERE, ChunkStorage::default());
        let block = |name: &str| format!("mossholm_survival:{name}");
        game.fill(0..16, 4..5, 0..16, &block("stone"));
        game.set(AT, &block(&format!("{piston}[facing=east]")));
        // Its back is against the piston.
        let facing = if side > 0 { "east" } else { "west" };
        let button = east(side);
        game.set(button, &block(&format!("stone_button[facing={facing}]")));
        game.press(button);
        game.ticks(20);
        assert_eq!(game.value(AT, "extended"), extends, "{piston} {side}");
        game.ticks(100);
        assert_eq!(game.value(AT, "extended"), 0, "{piston} {side}");
        assert_eq!(game.value(button, "pressed"), 0, "{piston} {side}");
    }
}

/// A block of the content the world does not know answers nothing, and nothing turns into one.
#[test]
fn a_missing_block_leaves_no_rule() {
    let game = Game::answering();
    let mut content = Responds::default();
    let rule = |block: &str| game_content::ResponseRule {
        on: vec![ResponseEvent::Changed],
        states: vec![true],
        test: None,
        change: ResponseChange::Into {
            block: block.to_owned(),
            keeps: true,
        },
        tells: Vec::new(),
    };
    let answers = |block: &str| TypeResponses {
        turns: vec![CellTurn::IDENTITY],
        rules: vec![rule(block)],
    };
    content
        .types
        .insert("ns:gone".to_owned(), answers("mossholm:rock"));
    assert!(ResponseRules::new(&content, &game.registry).is_empty());
    content
        .types
        .insert("mossholm:rock".to_owned(), answers("ns:gone"));
    let rules = ResponseRules::new(&content, &game.registry);
    let around = Around {
        world: &game.world,
        registry: &game.registry,
        sky: &game.sky,
        bodies: &[],
        now: 0,
    };
    assert_eq!(rules.judge(around, AT, Event::Changed), Judged::Nothing);
    let mut game = game;
    game.set(AT, "rock");
    let around = Around {
        world: &game.world,
        registry: &game.registry,
        sky: &game.sky,
        bodies: &[],
        now: 0,
    };
    let rock = game.id("rock");
    assert_eq!(
        rules.judge(around, AT, Event::Changed),
        Judged::Runs(Run {
            at: AT,
            from: rock,
            to: None,
            tells: Vec::new(),
        })
    );
}

proptest! {
    /// Whatever stands beside whatever, and wherever players press and stand, it all comes to an
    /// end, and a client that applies what it is told has the server's world.
    #[test]
    fn every_board_comes_to_rest(
        board in prop::collection::vec(0..12_usize, 27),
        presses in prop::collection::vec(0..27_usize, 1..6),
        stands in prop::option::of(0..27_usize),
        per_tick in 1..40_usize,
    ) {
        let names = [
            "air", "rock", "switch", "switch", "lamp", "relay", "first", "mist", "seed", "probe",
            "tread", "arrow[facing=east]",
        ];
        let cell = |index: usize| {
            let index = i32::try_from(index).unwrap();
            at(5 + index % 3, 5 + index / 3 % 3, 5 + index / 9)
        };
        let mut game = Game::answering();
        game.responses.max_chain = 8;
        game.responses.per_tick = per_tick;
        for (index, &name) in board.iter().enumerate() {
            game.set(cell(index), names[name]);
        }
        let mut seen = game.world.clone();
        let mut revisions = BTreeMap::new();
        game.bodies = stands.into_iter().map(|index| body(cell(index))).collect();
        for &press in &presses {
            if game.name(cell(press)) == "switch" {
                game.presses.push(cell(press));
            }
            let frame = game.tick(&[]);
            apply(&mut seen, &game.registry, &mut revisions, &told(&frame));
        }
        // Nobody is in the way any more: nothing is left to wait for.
        game.bodies.clear();
        for _ in 0..5_000 {
            if game.is_calm() {
                break;
            }
            let frame = game.tick(&[]);
            apply(&mut seen, &game.registry, &mut revisions, &told(&frame));
        }
        prop_assert!(game.is_calm());
        prop_assert_eq!(game.updates.responses.dropped, 0);
        for index in 0..27 {
            prop_assert_eq!(seen.cell(cell(index)), game.world.cell(cell(index)));
        }
    }
}
