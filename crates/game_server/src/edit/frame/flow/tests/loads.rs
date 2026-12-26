//! Chunks unloaded, unwatched or just loaded: what waits there, and what a border read costs.

use crate::mechanisms::flow::Schedule;
use game_voxel::ChunkStorage;

use super::{Game, at};
use crate::edit::frame::flow::*;

/// Where no client looks nothing moves; it goes on when one comes.
#[test]
fn an_unobserved_chunk_waits() {
    let mut game = Game::new(&[(0, 0), (1, 0)]);
    game.pour(at(31, 1, 16), "water");
    for _ in 0..200 {
        game.tick_seen(|chunk| chunk.x == 0, &[]);
    }
    assert_eq!(
        game.level(at(32, 1, 16)),
        Some(1),
        "one cell over the border"
    );
    assert_eq!(game.level(at(33, 1, 16)), None);
    assert!(!game.flow.schedule.is_empty());
    game.settle();
    assert_eq!(game.level(at(38, 1, 16)), Some(7));
}

/// Nothing flows into a chunk that is not loaded, and it goes on once the chunk is there: the
/// end is the same as if it always was.
#[test]
fn a_flow_waits_at_an_unloaded_chunk() {
    let mut whole = Game::new(&[(0, 0), (1, 0)]);
    let mut parted = Game::new(&[(0, 0)]);
    for game in [&mut whole, &mut parted] {
        game.pour(at(30, 1, 16), "water");
        game.settle();
    }
    assert_ne!(parted.fluids(), whole.fluids());
    parted.load(ChunkPos::new(1, 0, 0));
    assert_eq!(parted.flow.schedule.borders(), 1);
    parted.settle();
    assert_eq!(parted.fluids(), whole.fluids());
    // Fed across the border, a cell never thins while the feeding chunk is away.
    let away = parted.world.remove_chunk(ChunkPos::new(0, 0, 0));
    assert!(away.is_some());
    parted.client.remove_chunk(ChunkPos::new(0, 0, 0));
    let before = parted.fluids();
    parted.flow.schedule = Schedule::default();
    parted.arrives(ChunkPos::new(1, 0, 0), &[]);
    parted.settle();
    assert_eq!(parted.fluids(), before);
}

/// A stop in the middle of a flood or of a drain loses nothing: the scan at load finds what was
/// left to do, whenever the stop comes.
#[test]
fn an_interrupted_flood_ends_as_another() {
    let play = |stop: Option<u32>| {
        let mut game = Game::new(&[(0, 0), (1, 0)]);
        game.put(at(33, 1, 16), "stone");
        game.pour(at(29, 4, 16), "water");
        game.pour(at(27, 1, 12), "water");
        for tick in 0..400 {
            if Some(tick) == stop {
                game.restart();
            }
            if tick == 200 {
                game.pour(at(27, 1, 12), "none");
            }
            game.tick();
        }
        game.settle();
        game.fluids()
    };
    let expected = play(None);
    assert!(expected.len() > 50);
    for stop in [1, 5, 16, 40, 90, 202, 210, 230] {
        assert_eq!(play(Some(stop)), expected, "stopped at tick {stop}");
    }
}

/// A settled fall crossing chunks' borders, and a stream drawn by a hole in the next chunk, are
/// the same once loaded back, whichever chunk comes first and however long the others take:
/// an unloaded chunk is unknown, never a wall.
#[test]
fn a_settled_fall_loads_back_in_any_order() {
    let chunks: Vec<_> = [0, 1]
        .into_iter()
        .flat_map(|x| [-1, 0, 1].map(|y| ChunkPos::new(x, y, 0)))
        .collect();
    let mut game = Game::new(&[]);
    for &chunk in &chunks {
        game.load_air(chunk);
    }
    for x in 20..44 {
        for z in 8..24 {
            game.put(at(x, -20, z), "stone");
            // The way down is three cells beyond the border.
            if (x, z) != (34, 16) {
                game.put(at(x, 36, z), "stone");
            }
        }
    }
    game.pour(at(30, 37, 16), "water");
    game.settle();
    let settled = game.fluids();
    assert_eq!(game.level(at(34, 0, 16)), Some(8), "through three chunks");
    assert_eq!(game.level(at(29, 37, 16)), None, "towards the hole only");
    let mut order = chunks.clone();
    for turn in 0..chunks.len() {
        order.rotate_left(1);
        for order in [order.clone(), order.iter().rev().copied().collect()] {
            game.restart_in(&order, 40);
            game.settle();
            assert!(game.fluids() == settled, "turn {turn}, {order:?}");
        }
    }
}

/// A sea, still, owes nothing at load, inside or at its borders.
#[test]
fn a_still_sea_owes_nothing() {
    let mut game = Game::new(&[(0, 0), (1, 0)]);
    let water = game.id("water");
    for x in 0..2 {
        let sea = ChunkStorage::from_fn(|at| match at.y() {
            1..=9 => water,
            _ => BlockId::AIR,
        });
        game.world
            .insert_fluid_layer(ChunkPos::new(x, 0, 0), sea.clone());
        game.client.insert_fluid_layer(ChunkPos::new(x, 0, 0), sea);
    }
    game.restart();
    // As generated, nothing is even looked at.
    assert!(game.flow.is_quiet());
    // The content changed since: every chunk is.
    game.flow.distrusts_generated = true;
    game.arrives(ChunkPos::new(0, 0, 0), &[]);
    assert_eq!(game.flow.schedule.borders(), 1);
    game.settle();
    assert_eq!(game.flow.steps, 0);
}

/// A border is read a budget's worth of cells at a time, over as many ticks as it takes, and the
/// flow that waited there is found all the same. Failed before: the budget counted borders, so
/// one tick read sixteen of them whole, up to 8,192 cells each with the shipped fluids.
#[test]
fn a_border_full_of_fluid_is_read_over_several_ticks() {
    let game = |chunks: &[(i32, i32)]| {
        let mut game = Game::new(chunks);
        game.pour(at(30, 1, 16), "water");
        game.settle();
        game
    };
    let whole = game(&[(0, 0), (1, 0)]);
    let mut parted = game(&[(0, 0)]);
    parted.budget.borders = 1;
    parted.load(ChunkPos::new(1, 0, 0));
    let mut ticks = 0;
    while parted.flow.schedule.borders() > 0 {
        let before = parted.flow.border_cells;
        parted.tick();
        ticks += 1;
        let read = parted.flow.border_cells - before;
        assert!((1..=BORDER_CELLS as u64).contains(&read), "{read}");
    }
    // One of the two chunks holds fluid: four cells thick along the border, by 32 by 32.
    assert!(ticks >= 4 * 32 * 32 / BORDER_CELLS, "{ticks}");
    parted.settle();
    assert_eq!(parted.fluids(), whole.fluids());
}

/// Between two chunks of nothing but one sea, there is nothing to read.
#[test]
fn the_depths_of_a_sea_meet_unread() {
    let mut game = Game::new(&[]);
    let water = game.id("water");
    let chunks = [0, 1].map(|x| ChunkPos::new(x, 0, 0));
    for chunk in chunks {
        game.load_air(chunk);
        for world in [&mut game.world, &mut game.client] {
            assert!(world.insert_fluid_layer(chunk, ChunkStorage::Uniform(water)));
        }
    }
    game.flow.distrusts_generated = true;
    game.arrives(ChunkPos::new(0, 0, 0), &[]);
    assert_eq!(game.flow.schedule.borders(), 1);
    game.tick();
    assert!(game.flow.is_quiet());
    assert_eq!(game.flow.border_cells, 0);
    // A block in one of them, and they are read.
    game.put(at(40, 5, 5), "stone");
    game.arrives(ChunkPos::new(0, 0, 0), &[]);
    game.tick();
    assert!(game.flow.border_cells > 0);
}

/// A generated border that found no room among those that wait is not lost for good: what is to
/// flow across it does once one of its chunks came back.
#[test]
fn a_border_left_out_is_read_when_its_chunk_comes_back() {
    let (here, beside) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
    let mut game = Game::new(&[(0, 0)]);
    let water = game.id("water");
    for world in [&mut game.world, &mut game.client] {
        let sheet = ChunkStorage::from_fn(|at| if at.y() == 1 { water } else { BlockId::AIR });
        assert!(world.insert_fluid_layer(here, sheet));
    }
    game.flow.distrusts_generated = true;
    game.budget.waiting = 0;
    game.load(beside);
    let borders = |game: &Game| {
        let schedule = &game.flow.schedule;
        (schedule.borders(), schedule.borders_dropped)
    };
    assert_eq!(borders(&game), (0, 1));
    game.settle();
    assert_eq!(game.level(at(32, 1, 16)), None);
    game.unload(beside);
    game.budget.waiting = 1;
    game.load(beside);
    assert_eq!(borders(&game), (1, 1));
    game.settle();
    assert_eq!(game.level(at(32, 1, 16)), Some(1));
}

/// The borders of chunks that left take nothing of the budget: the one still there is read in the
/// first tick. Failed before: those of the chunks gone were passed over first, eight a tick.
#[test]
fn the_borders_of_chunks_gone_use_no_budget() {
    let mut game = Game::new(&[]);
    game.flow.distrusts_generated = true;
    game.budget.borders = 1;
    let water = game.id("water");
    let wet = |game: &mut Game, chunk| {
        for world in [&mut game.world, &mut game.client] {
            assert!(world.insert_fluid_layer(chunk, ChunkStorage::Uniform(water)));
        }
    };
    let there = ChunkPos::new(100, 0, 0);
    for x in 0..20 {
        let chunk = ChunkPos::new(x, 0, 0);
        game.load_air(chunk);
        wet(&mut game, chunk);
    }
    for x in 0..20 {
        game.unload(ChunkPos::new(x, 0, 0));
    }
    game.load_air(there);
    wet(&mut game, there);
    game.load(ChunkPos::new(101, 0, 0));
    assert_eq!(game.flow.schedule.borders(), 1);
    game.tick();
    assert!(game.flow.border_cells > 0);
}
