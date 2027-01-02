//! The blocks that keep a fluid, over whole ticks: what goes from one to another is what the other gets, a
//! source is taken or made once, and nothing goes where it may not.

use game_persistence::{FluidRecord, RealmId};
use game_protocol::WorldToClient;
use game_voxel::{ChunkPos, ChunkStorage};

use super::*;
use crate::edit::test_game::{FLOW, Game, START, at, body};
use crate::mechanisms::FlowBudget;
use crate::protected::{Area, AreaRules};
use crate::world::ModifiedCaps;

const FLUID: &str = "mossholm:flow";
const OTHER: &str = "mossholm:other";
const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
/// More ticks than a move takes.
const ONE_MOVE: u32 = 15;

const BLOCKS: [(&str, &str); 11] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    ("bare.ron", "(color: (1, 1, 1))"),
    ("flow.ron", FLOW),
    ("other.ron", FLOW),
    // Takes from below, gives above.
    (
        "pipe.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays), reservoir(holds: 500),
            draws(from: [down]), drains(to: [up])])",
    ),
    (
        "pump.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays), reservoir(holds: 1000),
            draws(from: [down], sources: true)])",
    ),
    (
        "shut.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays),
            reservoir(holds: 4000, sides: [(from: [up], may: [put]), (from: [down], may: [take])])])",
    ),
    (
        "swell.ron",
        "(color: (1, 1, 1), opaque: false, properties: { \"full\": bool }, components: [
            push(reaction: stays), reservoir(holds: 1000, shows: \"full\"),
            shape(collision: empty, selection: boxes([(1, 0, 1, 15, 1, 15)]))],
            permutations: [(when: { \"full\": true }, components: [
                shape(collision: boxes([(0, 0, 0, 16, 16, 16)]))])])",
    ),
    (
        "tank.ron",
        "(color: (1, 1, 1), properties: { \"level\": int(0, 3) }, components: [
            push(reaction: stays), reservoir(holds: 4000, shows: \"level\")])",
    ),
    (
        "tap.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            push(reaction: stays), reservoir(holds: 2000)],
            permutations: [(when: { \"on\": true }, components: [
                drains(to: [down], sources: true)])])",
    ),
    (
        "vat.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays),
            reservoir(holds: 4000, accepts: [\"mossholm:other\"])])",
    ),
];

fn game() -> Game {
    let mut game = Game::of(&BLOCKS);
    game.load(HERE, ChunkStorage::default());
    game
}

fn up(cells: i32) -> BlockPos {
    at(START.x, START.y + cells, START.z)
}

/// `names` from [`START`] up, put there in one tick.
fn pile(game: &mut Game, names: &[&str]) {
    let writes: Vec<(BlockPos, &str)> = (0..).map(up).zip(names.iter().copied()).collect();
    game.tick(&writes);
}

/// The block of `pos` holds `amount` of `fluid`, as if it had just been put in.
fn hold(game: &mut Game, pos: BlockPos, fluid: &str, amount: u32) {
    let kind = game.registry.block_type(game.world.block(pos).unwrap());
    game.fluids.set(
        (pos, kind.unwrap()),
        fluid,
        amount,
        &mut game.saves.of_mut(RealmId::MAIN),
    );
    game.updates.reservoirs.changed(pos);
}

fn held(game: &Game, pos: BlockPos) -> u32 {
    game.fluids.get(pos).map_or(0, |held| held.amount.get())
}

fn source(game: &Game, fluid: &str) -> BlockId {
    let mut ids = game.registry.ids();
    ids.find(|&id| {
        let kind = game.registry.block_type(id).unwrap();
        game.registry.fluid(id) == Some(SOURCE) && game.registry.type_name(kind) == Some(fluid)
    })
    .unwrap()
}

fn lay(game: &mut Game, pos: BlockPos, fluid: &str) {
    let source = source(game, fluid);
    game.world.set_fluid(pos, source).unwrap();
}

/// An area from one cell to another where nobody may touch anything.
fn protect(game: &mut Game, first: BlockPos, second: BlockPos) {
    let rules = AreaRules {
        usable: false,
        harmless: false,
    };
    let area = Area::new(first, second, &[], rules);
    assert!(game.areas.protect(10, "mossholm", "area", area));
}

#[test]
fn a_row_of_blocks_carries_a_fluid_and_loses_none() {
    let mut game = game();
    pile(&mut game, &["tank", "pipe", "pipe", "tank"]);
    game.settle();
    hold(&mut game, START, FLUID, 1_100);
    for _ in 0..300 {
        game.tick(&[]);
        let all: u32 = (0..4).map(|cells| held(&game, up(cells))).sum();
        assert_eq!(all, 1_100);
    }
    assert_eq!(held(&game, up(3)), 1_100, "the last 100 too");
    assert_eq!(game.value(START, "level"), 0);
    assert_eq!(game.value(up(3), "level"), 1);
    assert!(game.is_calm(), "nothing left to do");
    let looks = game.updates.reservoirs.idle;
    game.ticks(200);
    assert_eq!(game.updates.reservoirs.idle, looks, "it costs nothing");
}

/// What is saved is what is there, the block that is empty again included.
#[test]
fn what_moved_is_in_the_batch() {
    let mut game = game();
    pile(&mut game, &["tank", "pump"]);
    hold(&mut game, START, FLUID, 200);
    game.ticks(ONE_MOVE);
    let row = |amount: u32| {
        Some(FluidRecord {
            fluid: FLUID.to_owned(),
            amount: amount.try_into().unwrap(),
        })
    };
    let rows = game.saves.of(RealmId::MAIN).pending_fluids();
    assert_eq!(rows.get(&START.split()), Some(&None));
    assert_eq!(rows.get(&up(1).split()), Some(&row(200)));
}

#[test]
fn a_block_that_is_full_or_holds_another_fluid_takes_nothing() {
    let mut game = game();
    pile(&mut game, &["tank", "pump"]);
    hold(&mut game, START, FLUID, 4_000);
    hold(&mut game, up(1), OTHER, 10);
    game.ticks(100);
    assert_eq!((held(&game, START), held(&game, up(1))), (4_000, 10));
    hold(&mut game, up(1), FLUID, 990);
    game.ticks(100);
    assert_eq!((held(&game, START), held(&game, up(1))), (3_990, 1_000));
    assert!(game.is_calm());

    // One that takes a fluid alone.
    let mut game = self::game();
    pile(&mut game, &["pipe", "vat"]);
    hold(&mut game, START, FLUID, 100);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, START), 100);
    hold(&mut game, START, OTHER, 100);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, up(1)), 100);
}

#[test]
fn a_side_lets_what_it_says() {
    let mut game = game();
    // By its top, where something may only be put in.
    pile(&mut game, &["shut", "pump"]);
    hold(&mut game, START, FLUID, 1_000);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, START), 1_000);
    // By its bottom, from where something may only be taken.
    let mut game = self::game();
    pile(&mut game, &["pipe", "shut"]);
    hold(&mut game, START, FLUID, 100);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, START), 100);
}

/// A content update took the fluid away: what is held stays there, for the day it comes back.
#[test]
fn a_fluid_that_is_no_more_stays_where_it_is() {
    let mut game = game();
    pile(&mut game, &["tank", "pump"]);
    hold(&mut game, START, "gone:fluid", 1_000);
    game.settle();
    assert_eq!(held(&game, START), 1_000);
}

#[test]
fn a_source_is_taken_once_there_is_room_for_all_of_it() {
    let mut game = game();
    game.flow = Some(FlowBudget::default());
    // Held in on every side, so that it does not flow.
    game.fill(4..7, 4..7, 4..7, "bare");
    game.set(START, "air");
    lay(&mut game, START, FLUID);
    game.tick(&[(up(1), "pump")]);
    hold(&mut game, up(1), FLUID, 1);
    game.ticks(50);
    assert_eq!(game.world.fluid(START), Some(source(&game, FLUID)));
    assert_eq!(held(&game, up(1)), 1);

    hold(&mut game, up(1), FLUID, 0);
    let mut told = Vec::new();
    for _ in 0..50 {
        let frame = game.tick(&[]);
        told.extend(frame.flowed.iter().map(|(chunk, message)| {
            assert_eq!(*chunk, HERE);
            message.clone()
        }));
    }
    assert_eq!(game.world.fluid(START), Some(BlockId::AIR));
    assert_eq!(held(&game, up(1)), 1_000);
    let [WorldToClient::FluidsChanged { cells, .. }] = &told[..] else {
        panic!("clients are told of it, once: {told:?}");
    };
    assert_eq!(cells.as_slice()[0].block, BlockId::AIR);
    assert!(game.residency.is_modified(HERE), "saved before it unloads");
}

#[test]
fn a_source_is_made_where_there_is_none_once_a_whole_one_is_held() {
    let mut game = game();
    let tap = up(1);
    game.tick(&[(tap, "tap[on=true]")]);
    hold(&mut game, tap, FLUID, 999);
    game.ticks(ONE_MOVE);
    assert_eq!(game.world.fluid(START), Some(BlockId::AIR));
    hold(&mut game, tap, FLUID, 2_000);
    game.ticks(100);
    assert_eq!(game.world.fluid(START), Some(source(&game, FLUID)));
    assert_eq!(held(&game, tap), 1_000, "one is there already");
    // Another fluid is there, or a block that lets none in.
    lay(&mut game, START, OTHER);
    game.updates.reservoirs.changed(START);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, tap), 1_000);
    game.world.set_fluid(START, BlockId::AIR).unwrap();
    game.tick(&[(START, "bare")]);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, tap), 1_000);
    // Gone: it goes on by itself.
    game.tick(&[(START, "air")]);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, tap), 0);
}

/// Where the modified chunks have no room, a source is neither taken nor counted; and it is later.
#[test]
fn a_source_that_cannot_be_written_is_not_counted() {
    let mut game = game();
    lay(&mut game, START, FLUID);
    game.set(up(1), "pump");
    let pump = game.id("pump");
    game.updates.reservoirs.settled(up(1), Some(pump));
    game.caps = ModifiedCaps {
        global: 0,
        per_client: 0,
    };
    game.ticks(ONE_MOVE);
    assert_eq!(game.world.fluid(START), Some(source(&game, FLUID)));
    assert_eq!(held(&game, up(1)), 0);
    game.caps = ModifiedCaps {
        global: 100,
        per_client: 100,
    };
    game.ticks(50);
    assert_eq!(game.world.fluid(START), Some(BlockId::AIR));
    assert_eq!(held(&game, up(1)), 1_000);
}

#[test]
fn nothing_outside_a_protected_area_reaches_into_it() {
    // From a block inside to one outside.
    let mut game = game();
    pile(&mut game, &["tank", "pump"]);
    protect(&mut game, START, START);
    hold(&mut game, START, FLUID, 1_000);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, START), 1_000);
    // A source inside, and one made inside.
    let mut game = self::game();
    lay(&mut game, START, FLUID);
    protect(&mut game, START, START);
    game.tick(&[(up(1), "pump")]);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, up(1)), 0);
    let mut game = self::game();
    protect(&mut game, START, START);
    game.tick(&[(up(1), "tap[on=true]")]);
    hold(&mut game, up(1), FLUID, 1_000);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, up(1)), 1_000);
    // The block inside, and what it goes to outside: whoever built there chose so.
    let mut game = self::game();
    protect(&mut game, up(1), up(1));
    game.tick(&[(up(1), "tap[on=true]")]);
    hold(&mut game, up(1), FLUID, 1_000);
    game.ticks(ONE_MOVE);
    assert_eq!(game.world.fluid(START), Some(source(&game, FLUID)));
    // Both inside: as anywhere.
    let mut game = self::game();
    game.tick(&[(up(1), "tap[on=true]")]);
    hold(&mut game, up(1), FLUID, 1_000);
    protect(&mut game, START, up(1));
    game.updates.reservoirs.changed(up(1));
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, up(1)), 0);
}

#[test]
fn what_a_block_holds_goes_with_it_and_stays_through_its_states() {
    let mut game = game();
    game.tick(&[(START, "tap")]);
    hold(&mut game, START, FLUID, 600);
    game.tick(&[(START, "tap[on=true]")]);
    game.tick(&[(START, "tap")]);
    assert_eq!(held(&game, START), 600);
    // Broken and put back in one tick: another block, empty.
    game.tick(&[(START, "air"), (START, "tap")]);
    assert_eq!(held(&game, START), 0);
    let rows = game.saves.of(RealmId::MAIN).pending_fluids();
    assert_eq!(rows.get(&START.split()), Some(&None));
}

/// A state that does nothing keeps what it holds, and goes on when it is another.
#[test]
fn a_state_starts_and_stops_it() {
    let mut game = game();
    pile(&mut game, &["tank", "tap"]);
    hold(&mut game, up(1), FLUID, 600);
    game.ticks(100);
    assert_eq!(held(&game, up(1)), 600);
    game.tick(&[(up(1), "tap[on=true]")]);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, START), 250, "one move, 250 at once");
    game.tick(&[(up(1), "tap")]);
    game.ticks(100);
    assert_eq!(held(&game, START), 250);
}

#[test]
fn a_neighbour_in_a_chunk_that_comes_wakes_it() {
    let mut game = Game::of(&BLOCKS);
    let above = ChunkPos::new(0, 1, 0);
    game.load(above, ChunkStorage::default());
    let (tank, pump) = (at(5, 31, 5), at(5, 32, 5));
    game.tick(&[(pump, "pump")]);
    game.settle();
    let mut blocks = ChunkStorage::default();
    blocks.set(tank.split().1, game.id("tank"));
    game.load(HERE, blocks);
    // As its rows bring it: nothing else tells the one above.
    let kind = game.registry.block_type(game.id("tank")).unwrap();
    game.fluids.set(
        (tank, kind),
        FLUID,
        100,
        &mut game.saves.of_mut(RealmId::MAIN),
    );
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, pump), 100);
}

#[test]
fn a_level_waits_for_a_player_in_its_way() {
    let mut game = game();
    game.tick(&[(START, "swell")]);
    game.bodies = vec![body(START)];
    hold(&mut game, START, FLUID, 1);
    game.ticks(50);
    assert_eq!(game.value(START, "full"), 0);
    assert!(game.updates.reservoirs.put_off > 0);
    game.bodies.clear();
    game.settle();
    assert_eq!(game.value(START, "full"), 1);
}

/// The others wait for the next ticks, and none is left out.
#[test]
fn a_tick_moves_so_many_and_no_more() {
    let mut game = game();
    game.reservoirs.moves = 1;
    let east = |cells: i32, up: i32| at(START.x + 2 * cells, START.y + up, START.z);
    for one in 0..4 {
        game.tick(&[(east(one, 0), "tank"), (east(one, 1), "pump")]);
    }
    game.settle();
    for one in 0..4 {
        hold(&mut game, east(one, 0), FLUID, 200);
    }
    let mut made = game.updates.reservoirs.made;
    for _ in 0..60 {
        game.tick(&[]);
        let now = game.updates.reservoirs.made;
        assert!(now - made <= 1);
        made = now;
    }
    let all: Vec<u32> = (0..4).map(|one| held(&game, east(one, 1))).collect();
    assert_eq!(all, [200; 4]);
}

/// Nothing moves while it could not be saved, and it does once it can be.
#[test]
fn nothing_moves_while_the_world_cannot_be_saved() {
    let mut game = game();
    pile(&mut game, &["tank", "pump"]);
    hold(&mut game, START, FLUID, 200);
    let clock = game.clock + 1_000;
    let mut frame = FrameEdits {
        not_saving: true,
        ..FrameEdits::default()
    };
    let mut ctx = FlowContext {
        world: &mut game.world,
        registry: &game.registry,
        residency: &mut game.residency,
        caps: game.caps,
        messages: &mut game.messages,
        now: game.now,
    };
    let mut kept = Held {
        fluids: &mut game.fluids,
        saves: game.saves.of_mut(RealmId::MAIN),
    };
    let limits = ReservoirLimits::default();
    let updates = &mut game.updates.reservoirs;
    frame.pour(&mut ctx, updates, &mut kept, None, &mut { limits }, clock);
    frame.show_fluids(&mut ctx, updates, &mut kept, &mut { limits }, clock, &[]);
    assert_eq!(held(&game, START), 200);
    assert_eq!(game.value(START, "level"), 0);
    game.ticks(ONE_MOVE);
    assert_eq!(held(&game, up(1)), 200);
}

/// The shipped pump fills the shipped tank from the world by a pipe, a signal stops it, and the shipped tap
/// gives the source back.
#[test]
fn the_shipped_blocks_pump_carry_keep_and_pour() {
    let mut game = Game::with(game_content::test_support::shipped());
    game.load(HERE, ChunkStorage::default());
    let block = |name: &str| format!("mossholm_survival:{name}");
    let water = block("water");
    let east = |cells: i32| at(START.x + cells, START.y + 1, START.z);
    let (pump, pipe, tank) = (east(0), east(1), east(2));
    let tap = east(3);
    lay(&mut game, START, &water);
    // The pipe's back is to the tank, and so is the tap's.
    let names = [
        (pump, block("fluid_pump")),
        (pipe, block("fluid_pipe[facing=west]")),
        (tank, block("water_tank")),
        (tap, block("fluid_tap[facing=east]")),
    ];
    for (pos, name) in &names {
        game.tick(&[(*pos, name.as_str())]);
    }
    game.ticks(400);
    assert_eq!(game.world.fluid(START), Some(BlockId::AIR));
    let all = [pump, pipe, tank].map(|pos| held(&game, pos));
    assert_eq!(all, [0, 0, 1_000]);
    assert_eq!(game.value(tank, "level"), 2, "an eighth of it");

    // Stopped, it leaves the next one where it lies.
    let signal = block("signal_block");
    game.tick(&[(east(-1), signal.as_str())]);
    game.ticks(5);
    assert_eq!(game.value(pump, "powered"), 1);
    lay(&mut game, START, &water);
    game.updates.reservoirs.changed(START);
    let open = block("fluid_tap[facing=east,open=true]");
    game.tick(&[(tap, open.as_str())]);
    game.ticks(200);
    assert_eq!(game.world.fluid(START), Some(source(&game, &water)));
    let under = at(tap.x, tap.y - 1, tap.z);
    assert_eq!(game.world.fluid(under), Some(source(&game, &water)));
    assert_eq!([tank, tap].map(|pos| held(&game, pos)), [0, 0]);
    assert_eq!(game.value(tank, "level"), 0);

    // Lava does not go where water does.
    let lava = block("lava_tank");
    game.tick(&[(tank, lava.as_str())]);
    hold(&mut game, pipe, &water, 500);
    game.ticks(50);
    assert_eq!(held(&game, tank), 0);
}
