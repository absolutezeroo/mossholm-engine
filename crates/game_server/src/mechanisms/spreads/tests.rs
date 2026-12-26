//! What covers take, over whole ticks: a cell is taken when its time is over and never without a cover;
//! a front goes on by itself and ends, whatever the budget and whatever loads when; a world where
//! nothing changes costs nothing.

use std::collections::BTreeSet;

use game_voxel::{Face, chunk::ColumnMask};
use proptest::prelude::*;

use super::*;
use crate::edit::test_game::{FLOW, Game, START, at, body};
use crate::world::SkyFacts;

/// A cover of `bare` in a second sharp, with these fields more.
macro_rules! covering {
    ($more:literal) => {
        concat!(
            "(color: (1, 1, 1), components: [
                spreads(onto: [\"mossholm:bare\"], after: s(1), jitter: 0",
            $more,
            ")])"
        )
    };
}

const BLOCKS: [(&str, &str); 18] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    ("bare.ron", "(color: (1, 1, 1))"),
    (
        "after.ron",
        "(color: (1, 1, 1), components: [
            spreads(onto: [\"mossholm:mid\"], after: s(2), jitter: 0)])",
    ),
    ("cover.ron", covering!("")),
    ("deep.ron", covering!(", down: 3, target_needs: [sky_open]")),
    (
        "drawn.ron",
        "(color: (1, 1, 1), components: [
            spreads(onto: [\"mossholm:bare\"], after: s(1), jitter: 50)])",
    ),
    (
        "fed.ron",
        covering!(", needs: [beside(blocks: [\"mossholm:rock\"], sides: [up])]"),
    ),
    ("flow.ron", FLOW),
    (
        "lit.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool }, components: [
            spreads(onto: [\"mossholm:unlit\"], after: s(1), jitter: 0)])",
    ),
    (
        "many.ron",
        covering!(", within: 2, up: 0, down: 0, at_least: 2"),
    ),
    // One that `after` takes in turn.
    ("mid.ron", covering!("")),
    (
        // One a player stands in.
        "mist.ron",
        "(solid: false, opaque: false, color: (1, 1, 1))",
    ),
    (
        "over_mist.ron",
        "(color: (1, 1, 1), components: [
            spreads(onto: [\"mossholm:mist\"], after: s(1), jitter: 0)])",
    ),
    (
        // Its cover closes the cell to a fluid.
        "reed.ron",
        "(opaque: false, color: (1, 1, 1), components: [
            holds_fluid, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ),
    (
        "reed_cover.ron",
        "(color: (1, 1, 1), components: [
            spreads(onto: [\"mossholm:reed\", \"mossholm:sprout\"], after: s(1), jitter: 0)])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        "sprout.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 1) }, components: [
            timed(property: \"stage\", stages: [min(1)])])",
    ),
    (
        "unlit.ron",
        "(color: (1, 1, 1), properties: { \"on\": bool })",
    ),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const EAST: ChunkPos = ChunkPos::new(1, 0, 0);

/// The cell `x` to the east of [`START`].
fn east(x: i32) -> BlockPos {
    at(START.x + x, START.y, START.z)
}

/// One chunk of air under the open sky.
fn meadow() -> Game {
    let mut game = Game::of(&BLOCKS);
    open(&mut game, HERE, ChunkStorage::default());
    game
}

/// Loads `chunk`, whose blocks leave the sky as open as it was.
fn open(game: &mut Game, chunk: ChunkPos, blocks: ChunkStorage) {
    game.load(chunk, blocks);
    let facts = SkyFacts::default();
    game.sky
        .integrate(chunk, ColumnMask::EMPTY, facts, &mut game.messages);
}

/// The ticks of the next `ticks`, counted from 1, in which the block at `pos` changes, and what to.
fn changes(game: &mut Game, pos: BlockPos, ticks: u32) -> Vec<(u32, String)> {
    let mut found = Vec::new();
    for tick in 1..=ticks {
        let before = game.world.block(pos);
        game.tick(&[]);
        if game.world.block(pos) != before {
            found.push((tick, game.name(pos)));
        }
    }
    found
}

fn change(tick: u32, name: &str) -> Vec<(u32, String)> {
    vec![(tick, name.to_owned())]
}

/// INV-30: covers with nothing to take are never looked at, however many and however long, nor does
/// one that changes something elsewhere make them be.
#[test]
fn covers_alone_cost_nothing() {
    let mut game = Game::of(&BLOCKS);
    let cover = game.id("cover");
    let ground = ChunkStorage::from_fn(|at| if at.y() < 8 { cover } else { BlockId::AIR });
    open(&mut game, HERE, ground);
    game.ticks(100);
    game.tick(&[(at(5, 7, 5), "rock")]);
    game.ticks(100);
    assert_eq!(
        (game.updates.spreads.checks, game.updates.spreads.made),
        (0, 0)
    );
    assert!(game.updates.spreads.is_empty());
}

/// A cell beside a cover is taken in its time, the next one that long after, and it ends there.
#[test]
fn a_front_goes_on_and_ends() {
    let mut game = meadow();
    game.tick(&[
        (east(0), "cover"),
        (east(1), "bare"),
        (east(2), "bare"),
        (east(4), "bare"),
    ]);
    assert_eq!(
        game.updates.spreads.len(),
        1,
        "only what a cover touches waits"
    );
    assert_eq!(changes(&mut game, east(1), 40), change(30, "cover"));
    assert_eq!(changes(&mut game, east(2), 40), change(20, "cover"));
    game.ticks(100);
    assert_eq!(game.name(east(4)), "bare");
    assert_eq!(game.updates.spreads.made, 2);
    assert!(game.updates.spreads.is_empty());
    assert!(!game.residency.is_modified(HERE), "no player's doing");
}

/// What takes a cover comes after it, as far.
#[test]
fn a_cover_may_be_taken_in_turn() {
    let mut game = meadow();
    game.tick(&[(east(0), "after"), (east(1), "mid"), (east(2), "bare")]);
    game.ticks(200);
    assert_eq!([0, 1, 2].map(|x| game.name(east(x))), ["after"; 3]);
    assert!(game.updates.spreads.is_empty());
}

/// The drawn time stays within its bounds, and is not the same everywhere.
#[test]
fn the_time_a_cell_takes_is_drawn() {
    let mut times = BTreeSet::new();
    for x in 0..12 {
        let mut game = meadow();
        game.tick(&[(east(x), "drawn"), (east(x + 1), "bare")]);
        let made = changes(&mut game, east(x + 1), 60);
        let [(tick, _)] = made[..] else {
            panic!("once: {made:?}");
        };
        assert!((15..=45).contains(&tick), "{tick}");
        times.insert(tick);
    }
    assert!(times.len() > 3, "{times:?}");
}

/// A cell is judged again when it is due, and as what is around it changes: without a cover it stays,
/// and nothing is kept of it. One that is another block begins again.
#[test]
fn a_cell_nothing_covers_any_more_stays() {
    let mut game = meadow();
    game.tick(&[(east(0), "cover"), (east(1), "bare")]);
    game.ticks(20);
    game.tick(&[(east(0), "rock")]);
    assert!(game.updates.spreads.is_empty());
    game.ticks(60);
    assert_eq!(game.name(east(1)), "bare");

    // One more cover beside it changes nothing of its time.
    game.tick(&[(east(0), "cover")]);
    game.ticks(9);
    game.tick(&[(east(2), "cover")]);
    assert_eq!(changes(&mut game, east(1), 40), change(20, "cover"));

    game.tick(&[(east(1), "bare")]);
    game.ticks(9);
    game.tick(&[(east(1), "rock")]);
    game.tick(&[(east(1), "bare")]);
    assert_eq!(changes(&mut game, east(1), 40), change(30, "cover"));
}

/// How far a cover reaches is its own: up is above the cover, down is under it.
#[test]
fn a_cover_reaches_as_far_as_it_says() {
    let taken = |cover: &str, bare: BlockPos| {
        let mut game = meadow();
        game.tick(&[(START, cover), (bare, "bare")]);
        game.ticks(40);
        game.name(bare) == cover
    };
    let from = |x, y, z| at(START.x + x, START.y + y, START.z + z);
    for (offset, reached) in [
        (from(1, 1, -1), true),
        (from(-1, -1, 1), true),
        (from(0, 1, 0), true),
        (from(2, 0, 0), false),
        (from(0, 2, 0), false),
    ] {
        assert_eq!(taken("cover", offset), reached, "{offset:?}");
    }
    for (offset, reached) in [
        (from(1, -3, 0), true),
        (from(1, 1, 0), true),
        (from(1, -4, 0), false),
        (from(1, 2, 0), false),
        // Under the cover itself, which stops the sky.
        (from(0, -1, 0), false),
    ] {
        assert_eq!(taken("deep", offset), reached, "{offset:?}");
    }
}

/// `at_least`: so many covers; `needs`: each with what it needs, and only those count.
#[test]
fn only_covers_with_what_they_need_count() {
    let mut game = meadow();
    game.tick(&[(east(0), "many"), (east(2), "bare")]);
    assert!(changes(&mut game, east(2), 60).is_empty());
    game.tick(&[(east(4), "many")]);
    assert_eq!(changes(&mut game, east(2), 60), change(30, "many"));

    let mut game = meadow();
    game.tick(&[(east(0), "fed"), (east(1), "bare")]);
    assert!(changes(&mut game, east(1), 60).is_empty());
    // On the cell to take, it feeds no cover.
    let over = |x| Face::PosY.neighbor(east(x));
    game.tick(&[(over(1), "rock")]);
    assert!(changes(&mut game, east(1), 60).is_empty());
    game.tick(&[(over(0), "rock")]);
    assert_eq!(changes(&mut game, east(1), 60), change(30, "fed"));
}

/// The sky over a cell is what it is, in its chunk and in those above.
#[test]
fn a_cell_waits_for_the_open_sky() {
    let mut game = meadow();
    open(&mut game, ChunkPos::new(0, 1, 0), ChunkStorage::default());
    for roof in [at(START.x + 1, 20, START.z), at(START.x + 1, 40, START.z)] {
        game.tick(&[(east(1), "air"), (roof, "rock")]);
        game.tick(&[(east(0), "deep"), (east(1), "bare")]);
        assert!(changes(&mut game, east(1), 60).is_empty());
        game.tick(&[(roof, "air")]);
        assert_eq!(
            changes(&mut game, east(1), 60),
            change(30, "deep"),
            "{roof:?}"
        );
    }
}

/// The nearest of two covers takes a cell, whichever was there first.
#[test]
fn the_nearest_cover_takes_the_cell() {
    let mut game = meadow();
    let corner = at(START.x, START.y, START.z + 1);
    game.tick(&[(corner, "cover"), (east(1), "bare")]);
    game.ticks(10);
    game.tick(&[(east(2), "drawn")]);
    let made = changes(&mut game, east(1), 60);
    assert_eq!(made, change(19, "drawn"), "in the time it had");
}

/// What the block had stays, for what both have.
#[test]
fn a_cell_taken_keeps_what_both_have() {
    let mut game = meadow();
    game.tick(&[
        (east(0), "lit[on=false]"),
        (east(1), "unlit[on=true]"),
        (east(-1), "unlit[on=false]"),
    ]);
    game.ticks(40);
    assert_eq!([1, -1].map(|x| game.name(east(x))), ["lit"; 2]);
    assert_eq!([1, -1].map(|x| game.value(east(x), "on")), [1, 0]);
}

/// A state that is to change by itself is left to it, and taken once it stays as it is; a fluid is not
/// pushed out of its cell.
#[test]
fn a_cell_that_is_to_be_something_else_is_left() {
    let mut game = meadow();
    game.tick(&[
        (east(0), "reed_cover"),
        (east(1), "sprout"),
        (east(-1), "reed"),
    ]);
    let water = game.id("flow");
    game.world.set_fluid(east(-1), water);
    game.ticks(60);
    assert_eq!([1, -1].map(|x| game.name(east(x))), ["sprout", "reed"]);

    game.tick(&[(east(1), "sprout[stage=1]")]);
    assert_eq!(changes(&mut game, east(1), 40), change(30, "reed_cover"));
}

/// No block closes on a player: the cell is taken once they leave.
#[test]
fn a_cell_a_player_stands_in_waits() {
    let mut game = meadow();
    game.tick(&[(east(0), "over_mist"), (east(1), "mist")]);
    game.bodies = vec![body(east(1))];
    game.ticks(60);
    assert_eq!(game.name(east(1)), "mist");
    assert!(game.updates.spreads.put_off > 0);
    game.bodies.clear();
    game.ticks(crate::mechanisms::DEFAULT_REVERT_RETRY_TICKS);
    assert_eq!(game.name(east(1)), "over_mist");
}

/// A cell nobody sees waits, and is taken at once when somebody does.
#[test]
fn a_cell_nobody_sees_waits() {
    let mut game = meadow();
    game.observed = false;
    game.tick(&[(east(0), "cover"), (east(1), "bare")]);
    game.ticks(60);
    assert_eq!(game.name(east(1)), "bare");
    game.observed = true;
    assert_eq!(changes(&mut game, east(1), 5), change(1, "cover"));
}

/// A chunk that was changed goes on where it was when it comes back, from the beginning of the cells
/// it had to take; the time it was away is not counted.
#[test]
fn a_front_goes_on_when_its_chunk_comes_back() {
    let mut game = meadow();
    game.tick(&[
        (east(0), "cover"),
        (east(1), "bare"),
        (at(20, 20, 20), "bare"),
    ]);
    game.ticks(20);
    let blocks = game.unload(HERE);
    assert_eq!(
        (game.updates.spreads.len(), game.updates.spreads.is_empty()),
        (0, true)
    );
    game.now += 1_000;
    open(&mut game, HERE, blocks);
    // Judged in the first tick.
    assert_eq!(changes(&mut game, east(1), 40), change(31, "cover"));
    assert_eq!(game.name(at(20, 20, 20)), "bare");
    game.ticks(5);
    assert!(game.updates.spreads.is_empty());
}

/// A cell beside a chunk that is not loaded waits for it, whichever comes first.
#[test]
fn a_cell_waits_for_the_chunk_that_would_tell() {
    let edge = at(31, 5, 5);
    let beside = at(32, 5, 5).split().1;
    let mut game = meadow();
    let cover = game.id("cover");
    let covered = || ChunkStorage::from_fn(|at| if at == beside { cover } else { BlockId::AIR });
    game.tick(&[(edge, "bare")]);
    assert!(changes(&mut game, edge, 40).is_empty());
    assert!(
        game.updates.spreads.is_empty(),
        "nothing looks at it meanwhile"
    );
    open(&mut game, EAST, covered());
    assert_eq!(changes(&mut game, edge, 40), change(31, "cover"));

    // The cover goes with its chunk before the cell is due: it is not taken on a guess, nor given up.
    game.tick(&[(edge, "bare")]);
    game.ticks(10);
    let blocks = game.unload(EAST);
    assert!(changes(&mut game, edge, 60).is_empty());
    open(&mut game, EAST, blocks);
    assert_eq!(changes(&mut game, edge, 40), change(31, "cover"));

    // One that waits goes with its chunk.
    game.unload(EAST);
    game.tick(&[(edge, "bare")]);
    game.unload(HERE);
    open(&mut game, EAST, covered());
    game.ticks(2);
    assert!(game.updates.spreads.is_empty());
}

/// Of two covers, the nearer may be in a chunk not loaded: the cell waits to know which takes it. One
/// more of the cover it has already changes nothing.
#[test]
fn a_cell_waits_to_know_its_nearest_cover() {
    let edge = at(31, 5, 5);
    let corner = at(30, 5, 6);
    let beside = at(32, 5, 5).split().1;
    let mut game = meadow();
    let drawn = game.id("drawn");
    let nearer = ChunkStorage::from_fn(|at| if at == beside { drawn } else { BlockId::AIR });
    game.tick(&[(edge, "bare"), (corner, "cover")]);
    assert!(changes(&mut game, edge, 60).is_empty());
    open(&mut game, EAST, nearer);
    game.ticks(50);
    assert_eq!(game.name(edge), "drawn");

    // `mist` has one cover only.
    let mut game = meadow();
    game.tick(&[(edge, "mist"), (corner, "over_mist")]);
    assert_eq!(changes(&mut game, edge, 40), change(30, "over_mist"));
}

/// What a chunk that loads finds: the cells near its covers, and those a neighbour may tell of; nothing
/// in one without a block to take.
#[test]
fn a_chunk_is_searched_for_what_waits() {
    let game = Game::of(&BLOCKS);
    let rules = &game.updates.spreads.rules;
    let (bare, cover) = (game.id("bare"), game.id("cover"));
    let local = |x, y, z| LocalPos::new(x, y, z).unwrap();
    assert!(rules.scan(&ChunkStorage::Uniform(cover)).is_empty());

    let mut blocks = ChunkStorage::default();
    for cell in [
        local(16, 16, 16),
        local(31, 16, 16),
        local(9, 17, 9),
        local(24, 24, 24),
    ] {
        blocks.set(cell, bare);
    }
    assert_eq!(rules.scan(&blocks), [local(31, 16, 16)]);
    blocks.set(local(17, 16, 16), cover);
    let found: BTreeSet<LocalPos> = rules.scan(&blocks).into_iter().collect();
    assert_eq!(
        found,
        BTreeSet::from([local(16, 16, 16), local(31, 16, 16)])
    );
}

/// Past what may wait in one chunk a cell is left, and counted; it comes when something changes near it.
#[test]
fn only_so_many_cells_of_a_chunk_wait() {
    let mut game = meadow();
    game.spreads.max_per_chunk = 1;
    game.tick(&[(east(0), "cover"), (east(1), "bare"), (east(-1), "bare")]);
    assert_eq!(
        (game.updates.spreads.len(), game.updates.spreads.dropped),
        (1, 1)
    );
    game.ticks(40);
    assert_eq!(game.updates.spreads.made, 1);
    game.tick(&[(Face::PosY.neighbor(east(0)), "rock")]);
    game.ticks(40);
    assert_eq!([1, -1].map(|x| game.name(east(x))), ["cover"; 2]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Whatever the budget and the order, what a cover can come to is a cover in the end, and nothing
    /// else is.
    #[test]
    fn a_front_takes_all_it_can_come_to(
        cells in proptest::collection::vec(0_u8..6, 6 * 6 * 3),
        per_tick in 1_usize..5,
        checks in 1_usize..5,
    ) {
        let mut game = meadow();
        (game.spreads.per_tick, game.spreads.checks) = (per_tick, checks);
        let place = |index: usize| {
            let index = i32::try_from(index).unwrap();
            at(3 + index % 6, 3 + index / 36, 3 + index / 6 % 6)
        };
        let names = ["air", "bare", "bare", "bare", "rock", "cover"];
        let written: Vec<(BlockPos, &str)> = cells
            .iter()
            .enumerate()
            .map(|(index, &cell)| (place(index), if index == 0 { "cover" } else { names[usize::from(cell)] }))
            .collect();

        let of = |name: &str| -> BTreeSet<BlockPos> {
            written.iter().filter(|(_, is)| *is == name).map(|&(pos, _)| pos).collect()
        };
        let (mut covered, mut bare) = (of("cover"), of("bare"));
        loop {
            let touches = |a: &BlockPos, b: &BlockPos| {
                a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)).max(a.z.abs_diff(b.z)) <= 1
            };
            let next: Vec<BlockPos> = bare
                .iter()
                .filter(|cell| covered.iter().any(|cover| touches(cell, cover)))
                .copied()
                .collect();
            if next.is_empty() {
                break;
            }
            for cell in next {
                bare.remove(&cell);
                covered.insert(cell);
            }
        }

        game.tick(&written);
        for _ in 0..5_000 {
            if game.updates.spreads.is_empty() {
                break;
            }
            game.tick(&[]);
        }
        prop_assert!(game.updates.spreads.is_empty(), "it ends");
        for (pos, name) in written {
            let expected = if covered.contains(&pos) { "cover" } else { name };
            prop_assert_eq!(game.name(pos), expected, "{:?}", pos);
        }
    }
}
