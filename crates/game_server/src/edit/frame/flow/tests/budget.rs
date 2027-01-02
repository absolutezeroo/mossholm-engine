//! The bounds of a flood: the work of a tick and the chunks it may modify.

use std::time::{Duration, Instant};

use game_protocol::PlayerId;
use game_voxel::ChunkStorage;

use super::{CAPS, Game, at};
use crate::edit::frame::flow::*;
use crate::edit::test_game::{SPREAD, Wave, share};

/// A command's write past the modified chunks' cap waits for its place.
#[test]
fn a_write_past_the_cap_is_asked_for_again() {
    let mut game = Game::new(&[(0, 0)]);
    game.caps.global = 0;
    game.pour(at(16, 1, 16), "water");
    game.tick();
    assert_eq!(game.level(at(16, 1, 16)), None);
    assert_eq!(game.flow.writes(), 1);
    game.caps = CAPS;
    game.tick();
    assert_eq!(game.level(at(16, 1, 16)), Some(0));
    // Into a block, or a chunk that left, it is dropped.
    game.put(at(5, 5, 5), "stone");
    game.pour(at(5, 5, 5), "water");
    game.pour(at(500, 5, 5), "water");
    game.tick();
    assert_eq!((game.flow.writes(), game.flow.refused), (0, 3));
}

/// The budgets hold whatever a flood asks for, and it ends the same, later.
#[test]
fn a_flood_keeps_to_its_budget() {
    let run = |budget: FlowBudget| {
        let mut game = Game::new(&[(0, 0), (1, 0)]);
        game.budget = budget;
        for x in [6, 14, 22, 38, 46, 54] {
            game.pour(at(x, 6, 16), "water");
        }
        for _ in 0..60 {
            let before = game.flow.steps;
            game.tick();
            assert!(game.flow.steps - before <= budget.updates as u64);
        }
        game.settle();
        game.fluids()
    };
    let small = FlowBudget {
        updates: 5,
        per_chunk: 3,
        borders: 1,
        ..FlowBudget::default()
    };
    assert_eq!(run(small), run(FlowBudget::default()));
}

/// Past the modified chunks' cap a flow does not enter a new chunk, and tries again later.
#[test]
fn the_modified_chunks_cap_holds_a_flow_back() {
    let mut game = Game::new(&[(0, 0), (1, 0)]);
    game.caps.global = 1;
    game.pour(at(31, 1, 16), "water");
    for _ in 0..200 {
        game.tick();
    }
    assert_eq!(game.level(at(32, 1, 16)), None);
    assert!(game.flow.refused > 0);
    assert_eq!(game.residency.modified_by(PlayerId::new(1).unwrap()), 0);
    game.caps = CAPS;
    game.settle();
    assert_eq!(game.level(at(32, 1, 16)), Some(1));
}

/// All the flows together hold one client's quota of new chunks, whatever room is left: they
/// never use up the others'. A chunk already modified is always open to them.
#[test]
fn flows_have_one_quota_of_new_chunks() {
    let mut game = Game::new(&[(0, 0), (1, 0)]);
    game.caps.per_client = 1;
    game.pour(at(31, 1, 16), "water");
    for _ in 0..200 {
        game.tick();
    }
    assert_eq!(game.level(at(32, 1, 16)), None);
    assert_eq!(game.residency.modified_len(), 1);
    // A player's edit there is still accepted, and lets the flow in.
    game.residency
        .mark_modified_by(ChunkPos::new(1, 0, 0), PlayerId::new(1));
    game.settle();
    assert_eq!(game.level(at(32, 1, 16)), Some(1));
}

/// How long the server's half of a tick takes, without the client's.
fn server_tick(game: &mut Game) -> Duration {
    let mut frame = FrameEdits::new(false);
    let mut ctx = FlowContext {
        world: &mut game.world,
        registry: &game.registry,
        residency: &mut game.residency,
        caps: game.caps,
        messages: &mut game.messages,
        now: game.now,
    };
    let started = Instant::now();
    frame.flow(
        &mut ctx,
        &mut game.flow,
        &mut { game.budget },
        |_| true,
        &[],
    );
    frame.wake(&game.world, &game.registry, &mut game.flow, game.now);
    let took = started.elapsed();
    game.now += 1;
    took
}

/// What a flood costs a tick, printed: a lake whose dam goes, and springs over a cave's floor.
/// By hand (`--run-ignored only --no-capture`): a time is a measure of one machine, no test.
#[test]
#[ignore = "measurement: run it by hand"]
fn measure_floods() {
    let report = |name: &str, mut game: Game| {
        let mut times = Vec::new();
        while !game.flow.is_quiet() {
            times.push(server_tick(&mut game));
            if times.len() > 20_000 {
                break;
            }
        }
        times.sort();
        let at = |per_mille: usize| times[(times.len() - 1) * per_mille / 1000];
        eprintln!(
            "{name}: {} ticks, {} turns, {} changes; a tick {:?} median, {:?} p99, {:?} max",
            times.len(),
            game.flow.steps,
            game.flow.changed,
            at(500),
            at(990),
            at(1000),
        );
    };
    let chunks: Vec<_> = (0..3).flat_map(|x| (0..3).map(move |z| (x, z))).collect();
    let mut dam = Game::new(&chunks);
    let water = dam.id("water");
    for z in 0..3 {
        let lake = ChunkStorage::from_fn(|at| match at.y() {
            1..=12 => water,
            _ => BlockId::AIR,
        });
        dam.world.insert_fluid_layer(ChunkPos::new(0, 0, z), lake);
    }
    // The dam: the lake meets the dry chunks beside it.
    dam.flow.distrusts_generated = true;
    for &(x, z) in &chunks {
        dam.arrives(ChunkPos::new(x, 0, z), &[]);
    }
    report("broken dam", dam);
    let mut springs = Game::new(&chunks);
    for x in 0..12 {
        for z in 0..12 {
            springs.pour(at(x * 8 + 4, 20, z * 8 + 4), "water");
        }
    }
    report("springs", springs);
}

/// What a thousand and ten thousand cells of water cost that come, then go, all at once or over ten
/// seconds: springs on a floor, each with some hundred cells around it that meet no other's.
/// By hand (`--run-ignored only --no-capture`), in an optimised build.
#[test]
#[ignore = "measurement: run it by hand"]
fn measure_waves() {
    /// From a spring to the next, and how many in a row.
    const STEP: i32 = 16;
    const ROW: i32 = 10;
    /// The cells of a spring on open ground: the level falls by one at each step.
    const CELLS: usize = 113;
    for cells in [1_000_usize, 10_000] {
        let chunks: Vec<_> = (0..5).flat_map(|x| (0..5).map(move |z| (x, z))).collect();
        for (how, ticks) in [("at once", 1), ("over ten seconds", SPREAD)] {
            let mut game = Game::new(&chunks);
            game.caps = ModifiedCaps {
                global: usize::MAX,
                per_client: usize::MAX,
            };
            // The borders of the chunks that came are met first.
            while !game.flow.is_quiet() {
                server_tick(&mut game);
            }
            let springs: Vec<BlockPos> = (0..)
                .take(cells.div_ceil(CELLS))
                .map(|i| at(i % ROW * STEP + 8, 1, i / ROW * STEP + 8))
                .collect();
            for (what, fluid) in [("comes", "water"), ("goes", "none")] {
                let before = game.flow.changed;
                let mut wave = Wave::default();
                while wave.ticks() < ticks || !game.flow.is_quiet() {
                    for &spring in share(&springs, ticks, wave.ticks()) {
                        game.pour(spring, fluid);
                    }
                    let took = server_tick(&mut game);
                    let schedule = &game.flow.schedule;
                    wave.tick(took, schedule.len(), schedule.overdue(game.now));
                }
                let changes = usize::try_from(game.flow.changed - before).unwrap();
                wave.print(&format!("water, {cells} {how}, {what}"), ticks, changes);
                // Or it measured something else.
                let level = game.world.fluid(at(8, 1, 14)).unwrap();
                assert_eq!(level != BlockId::AIR, what == "comes");
            }
        }
    }
}
