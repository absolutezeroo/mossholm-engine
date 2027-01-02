//! Where a fluid is said to go: what keeps it, what stops it, a round, and what is not known.

use crate::realm::MainState as _;
use game_voxel::{ChunkPos, ChunkStorage};

use super::super::tests::{app, lines};
use super::*;
use crate::edit::test_game::{FLOW, Game, at};
use crate::protected::{Area, AreaRules};
use game_persistence::RealmId;

const FLUID: &str = "mossholm:flow";
const REACHES_NOTHING: &str = "from here a fluid reaches nothing that takes it";
const NOT_TAKEN: &str = "nothing beside it takes a fluid from it";

const BLOCKS: [(&str, &str); 13] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    ("bare.ron", "(color: (1, 1, 1))"),
    // As the pack's: it keeps a fluid, and gives it to one under it.
    (
        "basin.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays), reservoir(holds: 8000),
            drains(to: [down])])",
    ),
    ("flow.ron", FLOW),
    // As the pipe, and above it first.
    (
        "fork.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays), orientable(family: horizontal),
            reservoir(holds: 1000), draws(from: [front]), drains(to: [up, back])])",
    ),
    (
        "gate.ron",
        "(color: (1, 1, 1), properties: { \"open\": bool }, components: [
            push(reaction: stays), orientable(family: horizontal), reservoir(holds: 1000)],
            permutations: [(when: { \"open\": true }, components: [drains(to: [back])])])",
    ),
    // Pushes above it, and lets nothing in.
    (
        "lift.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays),
            reservoir(holds: 2000, sides: [(from: [up], may: [take])]), drains(to: [up])])",
    ),
    ("other.ron", FLOW),
    // Takes from before it, gives behind it.
    (
        "pipe.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays), orientable(family: horizontal),
            reservoir(holds: 1000), draws(from: [front]), drains(to: [back])])",
    ),
    (
        "shut.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays),
            reservoir(holds: 4000, sides: [(from: [up], may: [put])])])",
    ),
    (
        "spread.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays), reservoir(holds: 1000),
            drains(to: [up, down, front, back, left, right])])",
    ),
    (
        "tank.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays), reservoir(holds: 4000)])",
    ),
    (
        "tap.ron",
        "(color: (1, 1, 1), components: [push(reaction: stays), reservoir(holds: 1000),
            drains(to: [down], sources: true)])",
    ),
];

const START: BlockPos = BlockPos::new(8, 8, 8);
/// Above the second block of the ring.
const ABOVE: BlockPos = BlockPos::new(9, 9, 8);

fn game() -> Game {
    let mut game = Game::of(&BLOCKS);
    game.load(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    game
}

fn put(game: &mut Game, blocks: &[(BlockPos, &str)]) {
    game.tick(blocks);
    game.settle();
}

/// The block of `pos` holds `amount` of `fluid`.
fn hold(game: &mut Game, pos: BlockPos, fluid: &str, amount: u32) {
    let kind = game.registry.block_type(game.world.block(pos).unwrap());
    game.fluids.set(
        (pos, kind.unwrap()),
        fluid,
        amount,
        &mut game.saves.of_mut(RealmId::MAIN),
    );
}

/// What is said of the fluid of [`START`], without when it next moves some.
fn said(game: Game) -> Vec<String> {
    let mut app = app(game);
    let mut said = lines(&mut app, START);
    let others = ["fills itself", "empties itself", "nothing happened"];
    said.retain(|line| !others.iter().any(|other| line.starts_with(other)));
    said
}

/// Eight blocks in a ring from [`START`], each giving to the next, `second` in the second's place.
fn ring(second: &str) -> Vec<(BlockPos, String)> {
    let ways = [
        (0, 0, "west"),
        (1, 0, "west"),
        (2, 0, "north"),
        (2, 1, "north"),
        (2, 2, "east"),
        (1, 2, "east"),
        (0, 2, "south"),
        (0, 1, "south"),
    ];
    (ways.into_iter().enumerate())
        .map(|(rank, (x, z, facing))| {
            let block = if rank == 1 { second } else { "pipe" };
            (at(8 + x, 8, 8 + z), format!("{block}[facing={facing}]"))
        })
        .collect()
}

fn with_ring(second: &str, above: &str) -> Game {
    let mut game = game();
    let ring = ring(second);
    let mut blocks: Vec<(BlockPos, &str)> = (ring.iter())
        .map(|(pos, block)| (*pos, block.as_str()))
        .collect();
    blocks.push((ABOVE, above));
    put(&mut game, &blocks);
    game
}

/// The three that look the same from outside: nothing arrives, and not for the same reason.
#[test]
fn a_ring_a_way_out_and_one_that_is_closed_are_told_apart() {
    let round = "it goes round through 8 blocks and finds no way out, 8 8 8 is one";
    assert_eq!(
        said(with_ring("pipe", "tank")),
        ["holds no fluid, 1000 at most", REACHES_NOTHING, round]
    );
    assert_eq!(
        said(with_ring("fork", "tank")),
        [
            "holds no fluid, 1000 at most",
            "from here a fluid can reach mossholm:tank at 9 9 8, which has room for 4000",
        ]
    );
    assert_eq!(
        said(with_ring("fork", "shut")),
        [
            "holds no fluid, 1000 at most",
            REACHES_NOTHING,
            round,
            "stopped at mossholm:shut at 9 9 8: it is closed on that side",
        ]
    );
}

/// What is said is what happens: the fluid is found where it can go, and stays in the ring otherwise.
#[test]
fn what_is_told_is_what_the_blocks_do() {
    for (above, arrives) in [("tank", 900), ("shut", 0)] {
        let mut game = with_ring("fork", above);
        hold(&mut game, START, FLUID, 900);
        game.updates.reservoirs.changed(START);
        game.ticks(600);
        let there = game.fluids.get(ABOVE).map_or(0, |held| held.amount.get());
        assert_eq!(there, arrives, "{above}");
    }
}

#[test]
fn asking_wakes_nothing() {
    let mut game = with_ring("fork", "shut");
    hold(&mut game, START, FLUID, 900);
    let before = format!("{:?}", game.updates.reservoirs);
    let mut app = app(game);
    let said = lines(&mut app, START);
    assert!(
        said.contains(&"empties itself: asleep until something changes beside it".to_owned()),
        "{said:?}"
    );
    let updates = app
        .world()
        .main_state::<crate::mechanisms::BlockUpdates>()
        .unwrap();
    assert_eq!(format!("{:?}", updates.reservoirs), before);
}

#[test]
fn what_stops_it_is_said() {
    let row = |last: &'static str| [(START, "pipe[facing=west]"), (at(9, 8, 8), last)];
    let stopped = |why: &str| format!("stopped at mossholm:tank at 9 8 8: {why}");

    let mut full = game();
    put(&mut full, &row("tank"));
    hold(&mut full, START, FLUID, 10);
    hold(&mut full, at(9, 8, 8), FLUID, 4_000);
    assert_eq!(
        said(full),
        [
            "holds 10 of 1000, mossholm:flow".to_owned(),
            REACHES_NOTHING.to_owned(),
            stopped("it is full"),
        ]
    );

    let mut other = game();
    put(&mut other, &row("tank"));
    hold(&mut other, START, FLUID, 10);
    hold(&mut other, at(9, 8, 8), "mossholm:other", 1);
    assert_eq!(said(other)[2], stopped("it holds another fluid"));

    let mut closed = game();
    put(&mut closed, &row("tank"));
    let rules = AreaRules {
        usable: false,
        harmless: false,
    };
    let area = Area::new(at(9, 8, 8), at(9, 8, 8), &[], rules);
    assert!(closed.areas.protect(10, "mossholm", "area", area));
    assert_eq!(said(closed)[2], stopped("a protected area"));

    let mut shut = game();
    put(&mut shut, &row("gate[facing=west,open=false]"));
    assert_eq!(
        said(shut)[1..],
        [
            "from here a fluid can reach mossholm:gate[facing=west,open=false] at 9 8 8, which has room for 1000, and goes no further",
            "stopped at mossholm:gate[facing=west,open=false] at 9 8 8: in this state it gives nothing further",
        ]
    );
    let mut open = game();
    put(&mut open, &row("gate[facing=west,open=true]"));
    assert_eq!(
        said(open)[1..],
        [
            "from here a fluid can reach mossholm:gate[facing=west,open=true] at 9 8 8, which has room for 1000, and goes no further"
        ]
    );

    let mut alone = game();
    put(&mut alone, &row("bare"));
    assert_eq!(said(alone)[1..], [NOT_TAKEN]);
}

#[test]
fn a_block_nothing_takes_from_says_so() {
    let mut game = game();
    put(&mut game, &[(START, "tank")]);
    hold(&mut game, START, FLUID, 5_000);
    assert_eq!(
        said(game),
        [
            "holds 5000 of mossholm:flow, more than its 4000: it takes none until there is room",
            NOT_TAKEN,
        ]
    );
}

/// One that keeps a fluid and is given back what was taken from it is no ring without a way out.
#[test]
fn what_comes_back_to_a_block_that_keeps_it_is_kept() {
    let mut game = game();
    let mut ring = ring("pipe");
    ring[0].1 = "tank".to_owned();
    let blocks: Vec<(BlockPos, &str)> = (ring.iter())
        .map(|(pos, block)| (*pos, block.as_str()))
        .collect();
    put(&mut game, &blocks);
    assert_eq!(
        said(game)[1..],
        ["from here a fluid comes back to this block, which keeps it"]
    );
}

/// Most blocks that keep a fluid also give it to one under them: they keep it all the same.
#[test]
fn a_block_that_keeps_a_fluid_and_gives_it_under_it_is_a_way_out() {
    let mut lifted = game();
    put(&mut lifted, &[(START, "lift"), (at(8, 9, 8), "basin")]);
    assert_eq!(
        said(lifted)[1..],
        [
            "from here a fluid can reach mossholm:basin at 8 9 8, which has room for 8000, and goes no further"
        ]
    );

    let mut piled = game();
    let under = at(9, 7, 8);
    put(
        &mut piled,
        &[
            (START, "pipe[facing=west]"),
            (at(9, 8, 8), "basin"),
            (under, "basin"),
        ],
    );
    hold(&mut piled, under, FLUID, 8_000);
    assert_eq!(
        said(piled)[1..],
        [
            "from here a fluid can reach mossholm:basin at 9 8 8, which has room for 8000, and goes no further",
            "stopped at mossholm:basin at 9 7 8: it is full",
        ]
    );

    // In the ring's third place, taken from by the fourth.
    let mut in_ring = game();
    let mut ring = ring("pipe");
    ring[2].1 = "basin".to_owned();
    let blocks: Vec<(BlockPos, &str)> = (ring.iter())
        .map(|(pos, block)| (*pos, block.as_str()))
        .collect();
    put(&mut in_ring, &blocks);
    assert_eq!(
        said(in_ring)[1..],
        ["from here a fluid can reach mossholm:basin at 10 8 8, which has room for 8000"]
    );
}

#[test]
fn a_full_way_out_leaves_a_ring() {
    let mut game = with_ring("fork", "tank");
    hold(&mut game, START, FLUID, 10);
    hold(&mut game, ABOVE, FLUID, 4_000);
    assert_eq!(
        said(game)[1..],
        [
            REACHES_NOTHING,
            "it goes round through 8 blocks and finds no way out, 8 8 8 is one",
            "stopped at mossholm:tank at 9 9 8: it is full",
        ]
    );
}

/// A row still filling before what stops it: the last with room is told, whatever is full on the way.
#[test]
fn a_full_block_on_the_way_does_not_end_it() {
    let mut game = game();
    let row = |x| (at(x, 8, 8), "pipe[facing=west]");
    let last = at(12, 8, 8);
    put(
        &mut game,
        &[row(8), row(9), row(10), row(11), (last, "tank")],
    );
    hold(&mut game, at(10, 8, 8), FLUID, 1_000);
    hold(&mut game, last, FLUID, 4_000);
    assert_eq!(
        said(game)[1..],
        [
            "from here a fluid can reach mossholm:pipe[facing=west] at 11 8 8, which has room for 1000, and goes no further",
            "stopped at mossholm:tank at 12 8 8: it is full",
        ]
    );
}

#[test]
fn a_full_block_in_a_ring_is_named() {
    let mut game = game();
    let mut ring = ring("pipe");
    ring[2].1 = "basin".to_owned();
    let blocks: Vec<(BlockPos, &str)> = (ring.iter())
        .map(|(pos, block)| (*pos, block.as_str()))
        .collect();
    put(&mut game, &blocks);
    hold(&mut game, at(10, 8, 8), FLUID, 8_000);
    assert_eq!(
        said(game)[1..],
        [
            REACHES_NOTHING,
            "it goes round through 8 blocks and finds no way out, 8 8 8 is one",
            "stopped at mossholm:basin at 10 8 8: it is full",
        ]
    );
}

#[test]
fn a_fluid_of_no_pack_stays() {
    let mut game = game();
    put(&mut game, &[(START, "tank")]);
    hold(&mut game, START, "gone:fluid", 5);
    assert_eq!(
        said(game),
        [
            "holds 5 of 4000, gone:fluid",
            "no pack has this fluid any more: it stays here",
        ]
    );
}

/// Into the world it goes by whole sources, where none lies yet.
#[test]
fn the_world_is_a_way_out() {
    let mut free = game();
    put(&mut free, &[(START, "tap")]);
    assert_eq!(
        said(free)[1],
        "from here a fluid can reach the world at 8 7 8, a source for each 1000"
    );
    let mut barred = game();
    put(&mut barred, &[(START, "tap"), (at(8, 7, 8), "bare")]);
    assert_eq!(said(barred)[1..], [NOT_TAKEN]);
}

/// Past the edge of what is loaded nothing is claimed: neither a way out, nor that there is none.
#[test]
fn what_is_not_loaded_is_not_known() {
    let mut game = game();
    let row: Vec<(BlockPos, &str)> = (8..32)
        .map(|x| (at(x, 8, 8), "pipe[facing=west]"))
        .collect();
    put(&mut game, &row);
    assert_eq!(
        said(game)[1..],
        [
            "no way out from here in what was followed, the rest is not known",
            "32 8 8 is not loaded: what is past it is not known",
        ]
    );
}

#[test]
fn a_long_way_is_followed_so_far_and_no_further() {
    let mut game = game();
    // A floor of blocks that each give to all those around them.
    let floor: Vec<(BlockPos, &str)> = (0..32)
        .flat_map(|x| (0..32).map(move |z| (at(x, 8, z), "spread")))
        .collect();
    put(&mut game, &floor);
    let said = said(game);
    let last = said.last().map(String::as_str);
    assert_eq!(last, Some("not followed past 512 blocks"), "{said:?}");
}
