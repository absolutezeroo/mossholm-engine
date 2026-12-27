//! What time does of blocks, over whole ticks: one looked at every tick, late, or once its chunk
//! comes back is at the same stage at the same time; what is around it stops it or speeds it up, from
//! the tick it changes and no more; what is kept of the cells is of the blocks that stand there.

use std::collections::BTreeMap;

use game_persistence::TimedRecord;
use game_protocol::{Edit, PlaceAim};
use game_voxel::{Face, LocalPos, chunk::ColumnMask};
use proptest::prelude::*;

use super::*;
use crate::edit::test_game::{Game, START, at, body};
use crate::mechanisms::BlockCounters;
use crate::world::SkyFacts;

/// A `timed` over the stages of its block, of one, two and one seconds, with these fields more.
macro_rules! aging {
    ($more:literal) => {
        concat!(
            "(color: (1, 1, 1), properties: { \"stage\": int(0, 3), \"on\": bool }, components: [
                timed(property: \"stage\", stages: [s(1), s(2), s(1)]",
            $more,
            ")])"
        )
    };
}

const BLOCKS: [(&str, &str); 17] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    ("bud.ron", aging!("")),
    // Each becomes the other, the first only under the sky.
    (
        "day.ron",
        "(color: (1, 1, 1), components: [timed(stages: [s(1)], needs: [sky_open],
            on_complete: becomes(block: \"mossholm:night\"))])",
    ),
    ("drawn.ron", aging!(", jitter: 50")),
    (
        "egg.ron",
        "(color: (1, 1, 1), components: [
            timed(stages: [s(2)], on_complete: becomes(block: \"mossholm:bud\"))])",
    ),
    (
        "fed.ron",
        aging!(", speeds: [(if: near(blocks: [\"mossholm:pool\"], within: 2), percent: 200)]"),
    ),
    (
        "flower.ron",
        "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
    ),
    (
        "melting.ron",
        "(color: (1, 1, 1), components: [
            timed(stages: [s(1)], on_complete: becomes(block: \"mossholm:mist\"))])",
    ),
    (
        "mist.ron",
        "(solid: false, opaque: false, color: (1, 1, 1))",
    ),
    (
        "night.ron",
        "(color: (1, 1, 1), components: [
            timed(stages: [s(1)], on_complete: becomes(block: \"mossholm:day\"))])",
    ),
    ("pool.ron", "(color: (1, 1, 9))"),
    (
        // Closes on what is in it.
        "puff.ron",
        "(solid: false, opaque: false, color: (1, 1, 1), components: [
            timed(stages: [s(1)], on_complete: becomes(block: \"mossholm:rock\"))])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    ("shy.ron", aging!(", needs: [sky_open]")),
    ("still.ron", aging!(", while_unloaded: false")),
    (
        "tall.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 1) }, components: [
            multi_cell(cells: [(0, 1, 0)]), timed(property: \"stage\", stages: [s(1)])])",
    ),
    (
        "turning.ron",
        "(color: (1, 1, 1), properties: { \"stage\": int(0, 2) }, components: [
            timed(property: \"stage\", stages: [s(1)], jitter: 20, on_complete: restarts)])",
    ),
];

const HERE: ChunkPos = ChunkPos::new(0, 0, 0);
const EAST: ChunkPos = ChunkPos::new(1, 0, 0);
const ABOVE: ChunkPos = ChunkPos::new(0, 1, 0);
/// Where the tests set the block they are about.
const AT: BlockPos = START;

/// A world opened as the game starts, that forgets no time and holds as much as the tests ask.
const WORLD: TimedWorld = TimedWorld {
    seed: 42,
    opened: 1_000,
    max_unloaded_ticks: 1_000_000,
    max_per_chunk: 64,
};

/// The cell `x` to the east of [`AT`].
fn east(x: i32) -> BlockPos {
    at(AT.x + x, AT.y, AT.z)
}

impl Game {
    /// One chunk of air under the open sky, in this world.
    fn aging_in(world: TimedWorld) -> Self {
        let mut game = Self::of(&BLOCKS);
        game.time(world);
        game.open(HERE, ChunkStorage::default(), ColumnMask::EMPTY);
        game
    }

    fn aging() -> Self {
        Self::aging_in(WORLD)
    }

    /// Loads `chunk`, whose `roofs` stop the sky.
    fn open(&mut self, chunk: ChunkPos, blocks: ChunkStorage, roofs: ColumnMask) {
        self.load(chunk, blocks);
        let facts = SkyFacts::default();
        self.sky.integrate(chunk, roofs, facts, &mut self.messages);
    }

    fn stage(&self, pos: BlockPos) -> u16 {
        self.value(pos, "stage")
    }

    /// The ticks of the next `ticks`, counted from 1, in which the block at `pos` changes, and the
    /// stage it comes to.
    fn stages(&mut self, pos: BlockPos, ticks: u32) -> Vec<(u32, u16)> {
        let mut found = Vec::new();
        for tick in 1..=ticks {
            let before = self.world.block(pos);
            self.tick(&[]);
            if self.world.block(pos) != before {
                found.push((tick, self.stage(pos)));
            }
        }
        found
    }

    /// So many ticks go by with `chunk` not loaded.
    fn away(&mut self, chunk: ChunkPos, ticks: u32) {
        let blocks = self.unload(chunk);
        self.now += ticks;
        self.clock += u64::from(ticks);
        self.load(chunk, blocks);
    }

    /// The world stops with `chunk`, the only one, loaded, and opens again: its blocks.
    fn restart(&mut self, chunk: ChunkPos) -> ChunkStorage {
        let blocks = self.unload(chunk);
        // Nothing says that a chunk leaves when the server stops, but the opening.
        if let Some(stored) = self.stored.get_mut(&chunk) {
            stored.released = None;
        }
        self.reopen();
        blocks
    }

    /// The world opens again, no chunk being loaded.
    fn reopen(&mut self) {
        for stored in self.stored.values_mut() {
            if !stored.cells.is_empty() {
                stored.released.get_or_insert(self.clock);
            }
        }
        let world = TimedWorld {
            opened: self.clock,
            ..self.updates.timed.rules.world
        };
        self.time(world);
    }

    /// What the world database has of the cells of `chunk`.
    fn rows(&self, chunk: ChunkPos) -> BTreeMap<LocalPos, TimedRecord> {
        let stored = self.stored.get(&chunk);
        let cells = stored.map(|stored| stored.cells.iter().copied());
        cells.into_iter().flatten().collect()
    }
}

/// Each stage lasts what its file says, and nothing is kept of a block that stays as it is.
#[test]
fn a_block_goes_through_its_stages() {
    let mut game = Game::aging();
    game.tick(&[(AT, "bud")]);
    assert_eq!(game.rows(HERE).len(), 1);
    assert_eq!(game.stages(AT, 200), [(30, 1), (90, 2), (120, 3)]);
    assert_eq!(game.updates.timed.made, 3);
    assert!(game.updates.timed.is_empty());
    assert!(game.rows(HERE).is_empty());
    assert!(!game.residency.is_modified(HERE), "no player's doing");
}

/// One that becomes another goes on as that one from there.
#[test]
fn a_block_becomes_another_in_its_time() {
    let mut game = Game::aging();
    game.tick(&[(AT, "egg")]);
    assert_eq!(game.stages(AT, 200), [(60, 0), (90, 1), (150, 2), (180, 3)]);
    assert_eq!(game.name(AT), "bud");
}

/// A block nobody sees does not change; seen again, it is where it would be, in one change.
#[test]
fn a_block_nobody_sees_is_late_and_then_is_not() {
    let mut game = Game::aging();
    game.tick(&[(AT, "bud")]);
    game.observed = false;
    game.ticks(100);
    assert_eq!((game.stage(AT), game.updates.timed.made), (0, 0));
    game.observed = true;
    assert_eq!(game.stages(AT, 40), [(1, 2), (20, 3)]);
    assert_eq!(game.updates.timed.made, 2);
}

/// More of them than a tick may change come one after the other, and none is late the next time.
#[test]
fn a_tick_changes_so_many_blocks_only() {
    for (per_tick, per_chunk) in [(1, 32), (256, 1)] {
        let mut game = Game::aging();
        game.timed.per_tick = per_tick;
        game.timed.per_chunk = per_chunk;
        game.tick(&[(AT, "bud"), (east(1), "bud"), (east(2), "bud")]);
        game.ticks(30);
        let stages = |game: &Game| [0, 1, 2].map(|x| game.stage(east(x)));
        assert_eq!(stages(&game), [1, 0, 0]);
        game.ticks(2);
        assert_eq!(stages(&game), [1, 1, 1]);
        assert_eq!(game.stages(east(2), 60), [(60, 2)]);
    }
}

/// Time a block waits is not lost nor counted: it goes on from what it had made. What opens or closes
/// the sky may be in its chunk, or in one above it.
#[test]
fn a_block_waits_for_what_it_needs() {
    let mut game = Game::aging();
    game.open(ABOVE, ChunkStorage::default(), ColumnMask::EMPTY);
    for roof in [at(AT.x, AT.y + 10, AT.z), at(AT.x, 40, AT.z)] {
        game.tick(&[(AT, "air")]);
        game.tick(&[(AT, "shy")]);
        game.ticks(9);
        game.tick(&[(roof, "rock")]);
        assert!(game.stages(AT, 100).is_empty());
        game.tick(&[(roof, "air")]);
        assert_eq!(game.stages(AT, 40), [(20, 1)], "{roof:?}");
    }

    // One that comes with a chunk.
    let blocks = game.unload(ABOVE);
    let mut roofs = ColumnMask::EMPTY;
    roofs.insert(5, 5);
    game.sky.unloaded(ABOVE);
    game.open(ABOVE, blocks, roofs);
    game.tick(&[(AT, "shy[stage=1]")]);
    assert!(game.stages(AT, 100).is_empty());
}

/// What speeds it up counts from when it comes to when it goes, wherever it stands within what the
/// block looks at.
#[test]
fn a_block_goes_faster_for_what_is_near_it() {
    let mut game = Game::aging();
    game.tick(&[(AT, "fed")]);
    game.ticks(9);
    game.tick(&[(east(2), "pool")]);
    assert_eq!(game.stages(AT, 45), [(10, 1), (40, 2)]);
    game.tick(&[(east(2), "air")]);
    // Six ticks of this stage were worth two each.
    assert_eq!(game.stages(AT, 40), [(18, 3)]);
}

/// A block whose surroundings are not all loaded waits for them; none of that time is lost.
#[test]
fn a_block_waits_for_the_chunk_it_reads() {
    let mut game = Game::aging();
    let edge = at(31, 5, 5);
    game.tick(&[(edge, "fed")]);
    assert!(game.stages(edge, 20).is_empty());
    let pool = game.id("pool");
    let beside = LocalPos::new(0, 5, 5).unwrap();
    let blocks = ChunkStorage::from_fn(|at| if at == beside { pool } else { BlockId::AIR });
    game.load(EAST, blocks);
    // Judged in the first tick, at twice its speed since it began.
    assert_eq!(game.stages(edge, 30), [(2, 1), (25, 2)]);
}

/// A block found as it was, having been another meanwhile, begins again there: what it needs is looked
/// at, and it goes on.
#[test]
fn a_block_that_is_itself_again_goes_on() {
    let mut game = Game::aging();
    game.tick(&[(AT, "day")]);
    game.observed = false;
    game.ticks(70);
    assert_eq!(game.name(AT), "day");
    game.observed = true;
    game.ticks(1);
    assert_eq!(
        (game.name(AT), game.updates.timed.made),
        ("day".to_owned(), 0)
    );
    game.ticks(40);
    assert_eq!(game.name(AT), "night");
}

/// However few speeds a tick judges, what changes at every tick beside some blocks keeps none of the
/// others waiting.
#[test]
fn every_block_has_its_speed_judged_in_turn() {
    let mut game = Game::aging();
    let blocks: Vec<(BlockPos, &str)> = (0..5).map(|x| (east(x * 6), "fed")).collect();
    game.tick(&blocks);
    game.timed.checks = 1;
    let beside = |pos: BlockPos| at(pos.x, pos.y, pos.z + 1);
    let pools: Vec<(BlockPos, &str)> = blocks.iter().map(|&(at, _)| (beside(at), "pool")).collect();
    game.tick(&pools);
    for on in [false, true].into_iter().cycle().take(20) {
        // Beside the first of them, over and over.
        let low = if on { "pool" } else { "air" };
        game.tick(&[(at(AT.x - 1, AT.y, AT.z), low)]);
    }
    let speed = |pos| game.updates.timed.held(pos).unwrap().record.speed;
    let sped: Vec<u16> = blocks.iter().map(|&(at, _)| speed(at)).collect();
    assert_eq!(sped, [2 * game_sim::FULL_SPEED; 5]);
}

/// A change that no block's tests read has none of them judged again.
#[test]
fn what_nothing_reads_is_not_looked_at() {
    let mut game = Game::aging();
    game.tick(&[(AT, "shy"), (east(1), "bud")]);
    let checks = game.updates.timed.checks;
    assert_eq!(checks, 1);
    // Turned otherwise, its tests may be of other cells.
    game.tick(&[(AT, "shy[on=true]")]);
    assert_eq!(game.updates.timed.checks, checks + 1);
    game.tick(&[(AT, "rock"), (east(2), "shy")]);
    let checks = game.updates.timed.checks;
    assert_eq!(game.stages(east(1), 29), [(28, 1)]);
    assert_eq!(game.updates.timed.checks, checks);
    game.tick(&[(at(AT.x + 2, AT.y + 3, AT.z), "rock")]);
    assert!(game.updates.timed.checks > checks);
}

/// Whatever moves a block to another stage has it begin that one; what changes something else of it
/// takes none of its time.
#[test]
fn a_block_set_at_a_stage_goes_on_from_there() {
    let mut game = Game::aging();
    game.tick(&[(AT, "bud")]);
    game.ticks(9);
    game.tick(&[(AT, "bud[on=true]")]);
    assert_eq!(game.stages(AT, 29), [(20, 1)]);
    assert_eq!(game.value(AT, "on"), 1);
    game.tick(&[(AT, "bud[stage=0]")]);
    assert_eq!(game.stages(AT, 100), [(30, 1), (90, 2)]);
    // Set past its last: nothing more is to come.
    game.tick(&[(AT, "bud[stage=3]")]);
    assert!(game.updates.timed.is_empty() && game.rows(HERE).is_empty());
}

/// A block of several cells changes in all of them at once, or waits for the part that is not there.
#[test]
fn a_block_of_two_cells_changes_whole() {
    let mut game = Game::aging();
    game.tick(&[(AT, "tall"), (at(AT.x, AT.y + 1, AT.z), "tall[part=1]")]);
    assert_eq!(game.updates.timed.len(), 1, "one time for both");
    assert_eq!(game.stages(AT, 40), [(30, 1)]);
    assert_eq!(game.stage(at(AT.x, AT.y + 1, AT.z)), 1);

    game.open(ABOVE, ChunkStorage::default(), ColumnMask::EMPTY);
    let (low, high) = (at(9, 31, 9), at(9, 32, 9));
    game.tick(&[(low, "tall"), (high, "tall[part=1]")]);
    let above = game.unload(ABOVE);
    // What the chunk that comes back cannot write alone, the tick does.
    game.away(HERE, 100);
    assert!(game.stages(low, 40).is_empty());
    assert!(game.updates.timed.put_off > 0);
    game.load(ABOVE, above);
    game.ticks(20);
    assert_eq!((game.stage(low), game.stage(high)), (1, 1));
}

/// No block closes on a player: it does once they are gone, however long that takes.
#[test]
fn a_block_waits_for_a_player_in_its_way() {
    let mut game = Game::aging();
    game.tick(&[(AT, "puff")]);
    game.bodies.push(body(AT));
    game.ticks(100);
    assert_eq!(game.name(AT), "puff");
    assert!(game.updates.timed.put_off > 0);
    game.bodies.clear();
    game.ticks(20);
    assert_eq!(game.name(AT), "rock");
}

/// The time a chunk is away counts up to what the server allows, and not at all for a block whose
/// file says so.
#[test]
fn the_time_a_chunk_is_away_counts_up_to_a_bound() {
    let mut game = Game::aging_in(TimedWorld {
        max_unloaded_ticks: 20,
        ..WORLD
    });
    game.tick(&[(AT, "bud"), (east(1), "still")]);
    game.away(HERE, 1_000);
    assert_eq!((game.stage(AT), game.stage(east(1))), (0, 0));
    // One tick before it left, twenty that count, and the ninth after this one.
    assert_eq!(game.stages(AT, 20), [(10, 1)]);
    assert_eq!(game.stages(east(1), 20), [(10, 1)]);

    let mut game = Game::aging();
    game.tick(&[(AT, "bud"), (east(1), "still")]);
    game.away(HERE, 1_000);
    assert_eq!((game.stage(AT), game.stage(east(1))), (3, 0));
    let timed = &game.updates.timed;
    assert_eq!((timed.caught_up, timed.made, timed.len()), (1, 0, 1));
}

/// A run of the world in which nobody came near a chunk is time it was away, whatever stopped the one
/// before it.
#[test]
fn a_run_that_never_loads_a_chunk_counts_as_time_away() {
    let mut game = Game::aging_in(TimedWorld {
        max_unloaded_ticks: 20,
        ..WORLD
    });
    game.tick(&[(AT, "bud"), (east(1), "still")]);
    let blocks = game.restart(HERE);
    game.clock += 1_000;
    game.reopen();
    game.load(HERE, blocks);
    assert_eq!((game.stage(AT), game.stage(east(1))), (0, 0));
    assert_eq!(game.stages(AT, 20), [(10, 1)]);
    assert_eq!(game.stages(east(1), 20), [(10, 1)]);
}

/// A pack takes away what its block waited for: it goes on, and what it waited does not count.
#[test]
fn a_block_that_waits_for_nothing_any_more_goes_on() {
    let mut game = Game::aging();
    game.tick(&[(AT, "shy"), (at(AT.x, AT.y + 9, AT.z), "rock")]);
    game.ticks(500);
    let blocks = game.unload(HERE);
    let shy = game.aging.types.get_mut("mossholm:shy").unwrap();
    shy.needs.clear();
    game.reopen();
    game.load(HERE, blocks);
    assert_eq!(game.stage(AT), 0);
    assert_eq!(game.stages(AT, 40), [(31, 1)]);
}

/// What stood on a block that is another when its chunk comes back does not stay where it is.
#[test]
fn what_changed_while_away_is_told_around_it() {
    let mut game = Game::aging();
    let over = at(AT.x, AT.y + 1, AT.z);
    game.tick(&[(AT, "melting"), (over, "flower")]);
    game.away(HERE, 100);
    assert_eq!(
        (game.name(AT), game.name(over)),
        ("mist".into(), "flower".into())
    );
    game.ticks(5);
    assert_eq!(game.name(over), "air");
}

/// What the world database says that cannot be so does nothing worse than a stage begun again: a time
/// to come is now, and a row of a cell that holds no such block goes.
#[test]
fn a_damaged_row_does_no_harm() {
    let mut game = Game::aging();
    game.tick(&[(AT, "bud[stage=1]"), (east(1), "rock"), (east(2), "bud")]);
    let blocks = game.unload(HERE);
    let stored = game.stored.get_mut(&HERE).unwrap();
    stored.released = None;
    let local = |x| east(x).split().1;
    let row = TimedRecord {
        anchor: u64::MAX,
        progress: 0,
        speed: FULL_SPEED,
        seed: 1,
    };
    // Its time is of a stage before the one it is in; the rock has a time; the last one has none.
    stored.cells = vec![(local(0), row), (local(1), row)];
    let clock = game.clock;
    game.time(TimedWorld {
        opened: clock,
        ..WORLD
    });
    game.load(HERE, blocks);
    assert_eq!(game.updates.timed.ahead, 2, "the operator sees them");
    assert_eq!(
        game.rows(HERE).into_keys().collect::<Vec<_>>(),
        [local(0), local(2)]
    );
    assert_eq!(game.stages(AT, 70), [(61, 2)]);
    assert_eq!(game.stage(east(2)), 1);
}

/// A chunk that left after now, by the world database, left now: counted, where one that left before is
/// not.
#[test]
fn a_chunk_that_left_ahead_of_the_clock_is_counted() {
    let mut game = Game::aging();
    game.tick(&[(AT, "bud")]);
    let blocks = game.unload(HERE);
    game.load(HERE, blocks);
    assert_eq!(game.updates.timed.ahead, 0);
    let blocks = game.unload(HERE);
    game.stored.get_mut(&HERE).unwrap().released = Some(game.clock + 1_000);
    game.load(HERE, blocks);
    assert_eq!(game.updates.timed.ahead, 1);
    assert_eq!(BlockCounters::of(&game.updates).timed_ahead, 1);
    assert_eq!(game.stage(AT), 0, "no time went by");
}

/// A chunk keeps something of so many cells: a player is refused one more, one that comes otherwise
/// stays as it is until the chunk comes back with room for it.
#[test]
fn a_chunk_holds_so_many() {
    let mut game = Game::aging_in(TimedWorld {
        max_per_chunk: 2,
        ..WORLD
    });
    game.tick(&[(AT, "bud"), (east(1), "bud"), (east(2), "bud")]);
    let timed = &game.updates.timed;
    assert_eq!((timed.len(), timed.dormant), (2, 1));
    let place = |name: &str| Edit::Place {
        against: AT,
        face: Face::PosY,
        block: game.id(name),
        aim: PlaceAim::at_face_centre(Face::PosY),
    };
    let refused = |name: &str, pos| timed.refuses(&game.registry, (place(name), None), &[pos]);
    assert_eq!(refused("bud", east(3)), Some(HERE));
    assert_eq!(refused("bud", at(40, 5, 5)), None, "another chunk's");
    assert_eq!(refused("rock", east(3)), None);
    assert_eq!(refused("bud[stage=3]", east(3)), None, "it stays as it is");
    assert_eq!(refused("bud", AT), None, "in place of one");

    game.ticks(100);
    assert_eq!([0, 1, 2].map(|x| game.stage(east(x))), [2, 2, 0]);
    game.tick(&[(AT, "air")]);
    game.away(HERE, 1);
    assert_eq!(game.stages(east(2), 40), [(31, 1)]);
}

/// How long some ticks go by, and what of the chunk.
#[derive(Clone, Copy, Debug)]
enum Step {
    Watched(u32),
    Unseen(u32),
    Away(u32),
    Restarted,
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (1..80_u32).prop_map(Step::Watched),
        (1..150_u32).prop_map(Step::Unseen),
        (1..250_u32).prop_map(Step::Away),
        Just(Step::Restarted),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// The promise of the whole: a block looked at each tick and one left alone, unloaded, stopped with
    /// its world, or served late are the same at the same time, and so is what is kept of them.
    #[test]
    fn a_block_watched_and_one_left_alone_are_the_same(
        steps in prop::collection::vec(step(), 1..8),
        per_tick in 1..4_usize,
    ) {
        let blocks = ["bud", "egg", "turning", "drawn", "drawn", "turning", "egg"];
        let set: Vec<(BlockPos, &str)> = (0..).map(east).zip(blocks).collect();
        let (mut watched, mut left) = (Game::aging(), Game::aging());
        watched.tick(&set);
        left.tick(&set);
        left.timed.per_tick = per_tick;
        for step in steps {
            match step {
                Step::Watched(ticks) => left.ticks(ticks),
                Step::Unseen(ticks) => {
                    left.observed = false;
                    left.ticks(ticks);
                    left.observed = true;
                }
                Step::Away(ticks) => left.away(HERE, ticks),
                Step::Restarted => {
                    let blocks = left.restart(HERE);
                    left.load(HERE, blocks);
                }
            }
            while watched.clock < left.clock {
                watched.tick(&[]);
            }
        }
        left.timed = TimedLimits::default();
        left.tick(&[]);
        watched.tick(&[]);
        for (pos, _) in set {
            prop_assert_eq!(left.world.block(pos), watched.world.block(pos), "{:?}", pos);
        }
        prop_assert_eq!(left.rows(HERE), watched.rows(HERE));
    }

    /// Whatever is written where, something is kept of the cells that hold a block that changes, and
    /// of them alone, as the world database is told.
    #[test]
    fn what_is_kept_is_of_the_blocks_that_stand_there(
        ticks in prop::collection::vec(
            (prop::collection::vec((0..6_i32, 0..7_usize), 0..4), 0..40_u32),
            1..12,
        ),
    ) {
        let blocks = ["air", "rock", "bud", "bud[stage=2]", "shy", "fed", "turning"];
        let mut game = Game::aging();
        for (writes, after) in ticks {
            let writes: Vec<(BlockPos, &str)> =
                writes.iter().map(|&(x, block)| (east(x), blocks[block])).collect();
            game.tick(&writes);
            game.ticks(after);
            let timed = &game.updates.timed;
            let mut kept = Vec::new();
            for pos in (0..6).map(east) {
                let id = game.world.block(pos).unwrap();
                let held = timed.held(pos).map(|held| held.id);
                prop_assert_eq!(held, timed.rules.changes(id).then_some(id), "{:?}", pos);
                kept.extend(held.map(|_| pos.split().1));
            }
            prop_assert_eq!(timed.len(), kept.len());
            let rows: Vec<LocalPos> = game.rows(HERE).into_keys().collect();
            prop_assert_eq!(rows, kept);
        }
    }
}
