//! Blocks that push others, over whole ticks: what goes with a step, what stops it, what a player,
//! an unloaded chunk or a full budget does to it, what a load finds, and that no block is ever lost
//! or doubled, on the server or on a client that applies what it is told.

use std::sync::Arc;

use game_protocol::{BlockPush, WorldToClient};
use game_voxel::WORLD_MAX_Y;
use proptest::prelude::*;

use super::*;
use crate::edit::FrameEdits;
use crate::edit::test_game::{FLOW, Game, apply, at, body, told};
use crate::edit::updates::Judges;
use crate::world::ModifiedCaps;

/// Each parameter of `pushes` and `push` on a block of its own, and what they meet.
const BLOCKS: [(&str, &str); 24] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        "anchor.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays)])",
    ),
    ("bedrock.ron", "(color: (1, 1, 1), breakable: false)"),
    ("flow.ron", FLOW),
    (
        "flower.ron",
        "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
    ),
    (
        "frail.ron",
        "(color: (1, 1, 1), components: [push(reaction: breaks)])",
    ),
    (
        "glue.ron",
        "(color: (1, 1, 1), components: [push(sticks: all)])",
    ),
    (
        "gum.ron",
        "(color: (1, 1, 1), components: [push(sticks: same)])",
    ),
    (
        "half.ron",
        "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ),
    ("heap.ron", "(color: (1, 1, 1), components: [falls()])"),
    (
        "heavy.ron",
        "(color: (1, 1, 1), components: [push(weight: 5)])",
    ),
    (
        "long.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: facing), pushes(when: { \"on\": true }, reach: 2)])",
    ),
    (
        "other.ron",
        "(color: (2, 2, 2), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ),
    (
        "pin.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: facing), pushes(when: { \"on\": true }, head: \"mossholm:plate\")])",
    ),
    // Held out: it goes with what holds it.
    (
        "plate.ron",
        "(color: (1, 1, 1), components: [orientable(family: facing), requires_support(side: behind, on: [\"mossholm:pin\", \"mossholm:ram\", \"mossholm:rod\"])])",
    ),
    (
        "press.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: facing), pushes(when: { \"on\": true })])",
    ),
    (
        "ram.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: facing), pushes(when: { \"on\": true }, reach: 3, pulls: true, head: \"mossholm:plate\", shaft: \"mossholm:rod\")])",
    ),
    (
        "reed.ron",
        "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable])",
    ),
    (
        "resin.ron",
        "(color: (1, 1, 1), components: [push(sticks: but([\"mossholm:glue\"]))])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        "rod.ron",
        "(color: (1, 1, 1), components: [orientable(family: facing), requires_support(side: behind, on: [\"mossholm:ram\", \"mossholm:rod\"])])",
    ),
    (
        "slick.ron",
        "(color: (1, 1, 1), components: [push(reaction: pushed)])",
    ),
    (
        "slow.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [orientable(family: facing), pushes(when: { \"on\": true }, delay_ms: 100)])",
    ),
    (
        "tall.ron",
        "(color: (1, 1, 1), components: [multi_cell(cells: [(0, 1, 0)])])",
    ),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const EAST: ChunkPos = ChunkPos::new(1, 0, 0);

/// A cell of the line the tests push along, `x` to the east.
fn on(x: i32) -> BlockPos {
    at(x, 5, 5)
}

/// The mover the tests set at [`on`]`(5)`.
const MOVER: BlockPos = BlockPos::new(5, 5, 5);

impl Game {
    /// One chunk of air.
    fn pushing() -> Self {
        let mut game = Self::of(&BLOCKS);
        game.load(HERE, ChunkStorage::default());
        game
    }

    /// `names` from [`MOVER`] on, to the east.
    fn row(&mut self, names: &[&str]) {
        for (x, name) in (MOVER.x..).zip(names) {
            self.set(on(x), name);
        }
    }

    /// Asserts what the line holds from [`MOVER`] on.
    #[track_caller]
    fn line(&self, names: &[&str]) {
        let xs = (MOVER.x..).take(names.len());
        let found: Vec<String> = xs.map(|x| self.name(on(x))).collect();
        assert_eq!(found, names);
    }

    /// The state at `pos` with its `on` so.
    fn switched(&self, pos: BlockPos, on: bool) -> BlockId {
        let id = self.world.block(pos).unwrap();
        let block = self.registry.block_type(id).unwrap();
        let property = self.registry.property_id(block, "on").unwrap();
        self.registry
            .with_property(id, property, u16::from(on))
            .unwrap()
    }

    /// One tick, the mover at `pos` being switched so.
    fn switch(&mut self, pos: BlockPos, on: bool) -> FrameEdits {
        let state = self.switched(pos, on);
        self.tick_with(&[(pos, state)])
    }

    fn ticks(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.tick(&[]);
        }
    }

    /// Steps made, blocks moved, blocks broken.
    fn pushed(&self) -> (u64, u64, u64) {
        let pushes = &self.updates.pushes;
        (pushes.made, pushes.moved, pushes.broken)
    }

    /// How many cells of the loaded chunk hold `name`.
    fn count(&self, name: &str) -> usize {
        let chunk = self.world.chunk(HERE).unwrap();
        let block = self.registry.type_of(&format!("mossholm:{name}"));
        LocalPos::all()
            .filter(|&local| self.registry.block_type(chunk.get(local)) == block)
            .count()
    }
}

/// A mover goes out one cell in the tick that asks it, then one more each time its step is over,
/// with what it holds out and all that is before it; back, with the one block it pulls.
#[test]
fn a_line_goes_one_cell_at_a_time() {
    let mut game = Game::pushing();
    game.row(&["ram[facing=east]", "rock", "rock"]);
    let frame = game.switch(MOVER, true);
    game.line(&["ram", "plate", "rock", "rock", "air"]);
    // The switch; the mover, its head and the last rock: the first one's cell holds a rock still.
    assert_eq!(frame.records().count(), 4);
    assert!(game.residency.is_modified(HERE), "to be saved");
    // 100 ms are three ticks.
    game.ticks(2);
    game.line(&["ram", "plate", "rock", "rock", "air"]);
    game.tick(&[]);
    game.line(&["ram", "rod", "plate", "rock", "rock", "air"]);
    game.settle();
    game.line(&["ram", "rod", "rod", "plate", "rock", "rock", "air"]);
    assert_eq!(game.pushed(), (3, 6, 0));
    let plate = game.id("plate[facing=east]");
    assert_eq!(game.world.block(on(8)), Some(plate), "turned as its mover");

    game.switch(MOVER, false);
    game.line(&["ram", "rod", "plate", "rock", "air", "rock"]);
    game.settle();
    game.line(&["ram", "rock", "air", "air", "air", "rock"]);
    assert_eq!(game.pushed(), (6, 9, 0));
    assert_eq!(game.world.block(MOVER), Some(game.id("ram[facing=east]")));
}

/// Clients are told, before a step's changes, which cells its blocks leave: the mover's own for what
/// comes out of it, the head's last for what goes back in; only those that hold a chunk of it, and
/// nothing when nothing goes.
#[test]
fn clients_are_told_what_goes() {
    fn push(frame: &FrameEdits) -> BlockPush {
        match told(frame).into_iter().next() {
            Some(WorldToClient::BlocksPushed { push }) => push,
            other => panic!("unexpected {other:?}"),
        }
    }
    let mut game = Game::pushing();
    game.row(&["ram[facing=east]", "rock"]);
    let plate = game.id("plate[facing=east]");
    let check = |push: BlockPush, toward: Face, out: BlockId, left: [BlockPos; 2]| {
        assert_eq!((push.mover, push.toward), (MOVER, toward));
        assert_eq!((push.ticks, push.out), (3, out));
        assert!(push.left().eq(left), "{push:?}");
    };
    check(
        push(&game.switch(MOVER, true)),
        Face::PosX,
        plate,
        [on(6), MOVER],
    );
    game.ticks(2);
    check(
        push(&game.tick(&[])),
        Face::PosX,
        BlockId::AIR,
        [on(7), on(6)],
    );
    game.settle();
    let mut back = game.switch(MOVER, false);
    for head in [8, 7, 6] {
        let left = [on(head + 1), on(head)];
        check(push(&back), Face::NegX, BlockId::AIR, left);
        game.ticks(2);
        back = game.tick(&[]);
    }
    assert!(!back.has_changes());

    let mut game = Game::pushing();
    game.load(EAST, ChunkStorage::default());
    game.set(on(30), "press[facing=east]");
    game.set(on(31), "rock");
    let frame = game.switch(on(30), true);
    for (held, changes) in [(HERE, 2), (EAST, 1)] {
        let mut out = Vec::new();
        frame.fallen.told(|chunk| chunk == held, &mut out);
        let [
            WorldToClient::BlocksPushed { push },
            WorldToClient::BlocksChanged { chunk, cells, .. },
        ] = &out[..]
        else {
            panic!("unexpected {out:?}");
        };
        assert!(push.left().eq([on(31)]));
        assert_eq!((*chunk, cells.as_slice().len()), (held, changes));
    }
    let mut out = Vec::new();
    frame
        .fallen
        .told(|chunk| chunk == ChunkPos::new(0, 1, 0), &mut out);
    assert!(out.is_empty());

    // One that pushes nothing and holds nothing out only changes itself.
    let mut game = Game::pushing();
    game.row(&["press[facing=east]"]);
    let messages = told(&game.switch(MOVER, true));
    assert!(matches!(
        messages[..],
        [WorldToClient::BlocksChanged { .. }]
    ));
}

/// Switched during a step, it ends that step first, and turns back from where it is.
#[test]
fn a_mover_turns_back_on_its_way() {
    let mut game = Game::pushing();
    game.row(&["ram[facing=east]"]);
    game.switch(MOVER, true);
    game.switch(MOVER, false);
    game.line(&["ram", "plate", "air"]);
    game.settle();
    game.line(&["ram", "air", "air"]);
    assert_eq!(game.pushed(), (2, 0, 0));
}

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

/// What falls where a push has just left the place is told after it, as it was made.
#[test]
fn clients_are_told_in_the_order_things_went() {
    let mut game = Game::pushing();
    game.row(&["ram[extended=1,facing=east]", "plate[facing=east]", "rock"]);
    game.set(at(7, 6, 5), "heap");
    game.set(at(7, 4, 5), "rock");
    game.updates.push(MOVER);
    let messages = told(&game.tick(&[]));
    assert!(matches!(messages[0], WorldToClient::BlocksPushed { .. }));
    assert!(matches!(messages[1], WorldToClient::ColumnsFell { .. }));
    game.line(&["ram", "rock", "heap"]);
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

/// Two movers on one block in one tick: it goes with the first, whole, and the second finds the
/// world as the first left it.
#[test]
fn two_movers_never_double_a_block() {
    let mut game = Game::pushing();
    game.row(&["press[facing=east]", "rock"]);
    let under = at(6, 4, 5);
    game.set(under, "press[facing=up]");
    let states = [MOVER, under].map(|pos| (pos, game.switched(pos, true)));
    game.tick_with(&states);
    game.settle();
    game.line(&["press", "air", "rock"]);
    assert_eq!((game.count("rock"), game.count("press")), (1, 2));
    assert_eq!(game.pushed(), (2, 1, 0));

    // Face to face, the first pushes the other one away, which then pushes back.
    let mut game = Game::pushing();
    game.row(&["press[facing=east]", "rock", "press[facing=west]"]);
    let states = [on(5), on(7)].map(|pos| (pos, game.switched(pos, true)));
    game.tick_with(&states);
    game.settle();
    game.line(&["press", "rock", "air", "press"]);
    assert_eq!((game.count("rock"), game.count("press")), (1, 2));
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

/// What a mover holds out goes with it when its blocks need it behind them; what is dug out of
/// it does not keep the mover from coming back.
#[test]
fn what_is_held_out_follows_its_mover() {
    let out = || {
        let mut game = Game::pushing();
        game.row(&["ram[facing=east]"]);
        game.switch(MOVER, true);
        game.settle();
        game.line(&["ram", "rod", "rod", "plate"]);
        game
    };
    let mut game = out();
    game.tick(&[(MOVER, "air")]);
    game.settle();
    game.line(&["air", "air", "air", "air"]);

    for dug in [6, 7, 8] {
        let mut game = out();
        game.tick(&[(on(dug), "air")]);
        game.settle();
        game.switch(MOVER, false);
        game.settle();
        game.line(&["ram", "air", "air", "air"]);
        assert_eq!(
            game.world.block(MOVER),
            Some(game.id("ram[facing=east]")),
            "dug at {dug}"
        );
    }
    // Something else in the place of its head is not its own: left there, then pulled as a block
    // before it is.
    let mut game = out();
    game.tick(&[(on(8), "rock")]);
    game.switch(MOVER, false);
    game.line(&["ram", "rod", "plate", "rock"]);
    game.settle();
    game.line(&["ram", "rock", "air", "air"]);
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

/// What arrives is judged where it is: a block that falls comes down, one that lost what it stood
/// on breaks, and a fluid gives way.
#[test]
fn what_arrives_is_judged_there() {
    let mut game = Game::pushing();
    game.row(&["press[facing=east]", "heap"]);
    game.set(at(6, 4, 5), "rock");
    game.set(at(7, 1, 5), "rock");
    game.switch(MOVER, true);
    game.settle();
    game.line(&["press", "air", "air"]);
    assert_eq!(game.name(at(7, 2, 5)), "heap");

    let mut game = Game::pushing();
    game.row(&["press[facing=east]", "flower"]);
    game.set(at(6, 4, 5), "rock");
    game.switch(MOVER, true);
    game.settle();
    game.line(&["press", "air", "air"]);
    assert_eq!(game.updates.broken, 1);

    let mut game = Game::pushing();
    game.row(&["press[facing=east]", "rock"]);
    game.world.set_fluid(on(7), game.id("flow")).unwrap();
    game.switch(MOVER, true);
    game.line(&["press", "air", "rock"]);
    assert_eq!(game.world.fluid(on(7)), Some(BlockId::AIR));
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

/// A name the registry lacks makes no rule, and nothing that pushes makes none at all.
#[test]
fn unknown_names_push_nothing() {
    let game = Game::pushing();
    let packs = |files: &[(&str, &str)]| Game::of(files).updates.pushes.rules.is_empty();
    assert!(packs(&[
        BLOCKS[0],
        (
            "glue.ron",
            "(color: (1, 1, 1), components: [push(sticks: all)])"
        )
    ]));
    let gone = Pushes {
        pushers: BTreeMap::from([(
            "mossholm:gone".to_owned(),
            PusherRule {
                states: Vec::new(),
                strength: 1,
                pulls: false,
                head: None,
                shaft: None,
                delay_ms: 0,
                step_ms: 0,
            },
        )]),
        pushed: BTreeMap::new(),
    };
    assert_eq!(PushRules::new(&gone, &game.registry), PushRules::default());
    assert!(!game.updates.pushes.rules.is_empty());
}

/// The blocks a closed world may hold, as [`no_block_is_lost_or_doubled`] counts them.
const KEPT: [&str; 7] = ["rock", "glue", "gum", "heavy", "resin", "press", "ram"];

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever the movers of a closed world do, and whatever a tick may do: its blocks are the
    /// same ones, each once, each mover holds out what it should, and a client that applies what
    /// it is told holds the same world.
    #[test]
    fn no_block_is_lost_or_doubled(
        cells in proptest::collection::vec(
            prop_oneof![
                10 => Just("air"),
                3 => Just("rock"),
                2 => Just("glue"),
                1 => Just("gum"),
                1 => Just("resin"),
                1 => Just("heavy"),
                2 => Just("press"),
                2 => Just("ram"),
            ],
            6 * 4 * 4,
        ),
        facings in proptest::collection::vec(0_usize..6, 6 * 4 * 4),
        switches in proptest::collection::vec((0_usize..64, any::<bool>(), 0_u32..5), 1..24),
        updates in 2_usize..40,
    ) {
        let mut game = Game::pushing();
        game.budget.updates = updates;
        game.fill(1..9, 1..7, 1..7, "bedrock");
        let inside = || (2..8).flat_map(|x| (2..6).flat_map(move |y| (2..6).map(move |z| at(x, y, z))));
        let facing = ["north", "east", "south", "west", "up", "down"];
        for ((pos, name), side) in inside().zip(&cells).zip(&facings) {
            let state = match *name {
                "press" | "ram" => format!("{name}[facing={}]", facing[*side]),
                name => name.to_owned(),
            };
            game.set(pos, &state);
        }
        let census = |game: &Game| KEPT.map(|name| game.count(name));
        let before = census(&game);
        let mut seen = game.world.clone();
        let mut revisions = BTreeMap::new();
        for (mover, out, ticks) in switches {
            let movers: Vec<BlockPos> = inside()
                .filter(|&pos| ["press", "ram"].contains(&game.name(pos).as_str()))
                .collect();
            if let Some(&pos) = movers.get(mover % movers.len().max(1)) {
                // Written behind the frame's back, as by an edit the client was told of.
                let state = game.switched(pos, out);
                for world in [&mut game.world, &mut seen] {
                    world.set_block(pos, state).unwrap();
                }
                let world = &game.world;
                game.updates.wake_pushes(world, &[pos], Judges::Queue);
            }
            for _ in 0..=ticks {
                let frame = game.tick(&[]);
                apply(&mut seen, &game.registry, &mut revisions, &told(&frame));
                prop_assert_eq!(census(&game), before);
            }
        }
        for _ in 0..5_000 {
            if game.is_calm() {
                break;
            }
            let frame = game.tick(&[]);
            apply(&mut seen, &game.registry, &mut revisions, &told(&frame));
        }
        prop_assert!(game.is_calm());
        prop_assert_eq!(census(&game), before);
        let mut held_out = 0;
        for pos in inside() {
            prop_assert_eq!(seen.cell(pos), game.world.cell(pos));
            let id = game.world.block(pos).unwrap();
            let block = game.registry.block_type(id).unwrap();
            if game.name(pos) == "ram" {
                let extended = game.registry.property_id(block, "extended").unwrap();
                held_out += usize::from(game.registry.value(id, extended).unwrap());
            }
        }
        prop_assert_eq!(game.count("plate") + game.count("rod"), held_out);
        prop_assert_eq!(game.count("bedrock"), 8 * 6 * 6 - 6 * 4 * 4);
    }
}
