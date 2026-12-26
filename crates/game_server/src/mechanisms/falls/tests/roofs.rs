//! Roofs: how far a side holds them, how they cave in, and what checking them costs.

use super::up;
use crate::edit::test_game::{Game, at, body};
use crate::mechanisms::falls::*;
use crate::mechanisms::updates::Judges;

/// Over nothing, a block stays at most its span away from what stands, through blocks that span
/// too: built out from a wall, one step too far comes down; so does all a prop alone held.
#[test]
fn a_roof_holds_within_its_span() {
    let mut game = Game::new();
    game.fill(0..9, 2..3, 5..6, "rock");
    game.set(at(0, 9, 5), "rock");
    for x in [1, 2] {
        game.tick(&[(at(x, 9, 5), "roof")]);
    }
    game.settle();
    assert_eq!(game.made(), (0, 0, 0));
    game.tick(&[(at(3, 9, 5), "roof")]);
    assert_eq!(game.name(at(3, 9, 5)), "air");
    assert_eq!(game.name(at(3, 3, 5)), "roof", "three steps from the wall");

    // One that stands on a prop holds as the wall does.
    game.set(at(4, 8, 5), "rock");
    game.tick(&[(at(4, 9, 5), "roof")]);
    game.tick(&[(at(3, 9, 5), "roof")]);
    game.settle();
    assert_eq!(game.made(), (1, 1, 0));
    game.tick(&[(at(4, 8, 5), "air")]);
    game.settle();
    let left: Vec<String> = (0..5).map(|x| game.name(at(x, 9, 5))).collect();
    assert_eq!(left, ["rock", "roof", "roof", "air", "air"]);
    assert_eq!(game.made(), (3, 3, 0));
}

/// Only a full side of a block that never falls holds a roof: neither a loose block, nor one that
/// leaves part of that side open, nor one a fall goes through.
#[test]
fn a_roof_is_held_by_full_sides_alone() {
    for (beside, holds) in [
        ("rock", true),
        ("post", false),
        ("heap", false),
        ("reed", false),
        ("air", false),
    ] {
        let mut game = Game::new();
        game.set(at(4, 9, 5), beside);
        game.tick(&[(up(9), "roof")]);
        let left = if holds { "roof" } else { "air" };
        assert_eq!(game.name(up(9)), left, "beside {beside}");
        assert_eq!(game.name(at(4, 9, 5)), beside, "not asked to fall");
    }
}

/// A roof wider than its blocks span caves in from what was cut of it, each layer less than the one
/// under, until a dome holds.
#[test]
fn a_wide_roof_caves_in_to_a_dome() {
    let mut game = Game::new();
    game.fill(0..9, 2..12, 0..9, "roof");
    game.fill(1..8, 3..9, 1..8, "air");
    game.fill(0..9, 2..3, 0..9, "rock");
    game.settle();
    assert_eq!(game.made(), (0, 0, 0), "nothing changed near it");
    game.tick(&[(at(4, 9, 4), "air")]);
    game.settle();
    for x in 0..9 {
        for z in 0..9 {
            // Three steps or more from every wall.
            let caved = (3..=5).contains(&x) && (3..=5).contains(&z);
            let found = [9, 10, 11].map(|y| game.name(at(x, y, z)));
            let lowest = if caved { "air" } else { "roof" };
            assert_eq!(found, [lowest, "roof", "roof"], "at {x}, {z}");
        }
    }
    assert_eq!(game.made(), (8, 8, 0));
    assert_eq!(game.name(at(3, 3, 3)), "roof", "on the floor");
}

/// A run leaves behind what something beside it still holds.
#[test]
fn a_run_comes_down_up_to_what_its_side_holds() {
    let mut game = Game::new();
    game.stack(9, &["rock", "roof", "roof", "roof"]);
    game.set(at(6, 12, 5), "rock");
    game.tick(&[(up(9), "air")]);
    game.settle();
    game.holds(2, &["rock", "roof", "roof", "air"]);
    game.holds(9, &["air", "air", "air", "roof", "air"]);
    assert_eq!(game.made(), (1, 2, 0));
}

/// A block that hangs first is held by a prop put in time.
#[test]
fn a_prop_put_in_time_holds_a_roof() {
    let mut game = Game::new();
    game.set(at(0, 9, 5), "rock");
    for x in [1, 2] {
        game.set(at(x, 9, 5), "creak");
    }
    game.tick(&[(at(0, 9, 5), "air")]);
    assert_eq!(game.updates.falls.turns.len(), 2, "both hang");
    game.tick(&[(at(3, 9, 5), "rock")]);
    game.settle();
    assert_eq!(game.made(), (0, 0, 0));
    game.tick(&[(at(3, 9, 5), "air")]);
    game.settle();
    assert_eq!(game.made(), (2, 2, 0));
}

/// What a chunk not loaded may hold stays until it loads. A chunk that leaves takes what waits
/// for its neighbours with it, past a corner too.
#[test]
fn a_roof_waits_for_the_chunk_that_may_hold_it() {
    let edge = |y| at(31, y, 5);
    let mut game = Game::new();
    game.set(edge(2), "rock");
    game.tick(&[(edge(9), "roof")]);
    game.settle();
    assert_eq!(game.name(edge(9)), "roof");
    assert_eq!(game.updates.catch_up.waiting(), 1);
    game.load(ChunkPos::new(1, 0, 0), ChunkStorage::default());
    game.settle();
    assert_eq!(game.name(edge(9)), "air");
    assert_eq!(game.name(edge(3)), "roof");

    let home = ChunkPos::new(0, 0, 0);
    let catch_up = &mut game.updates.catch_up;
    catch_up.park(at(31, 9, 31), home.offset(1, 0, 1));
    catch_up.unloaded(home);
    assert_eq!(catch_up.waiting(), 0);
}

/// A run stopped on its way down goes on past what would have held it: in a shaft, neither a
/// long fall, nor a player, nor a chunk not loaded leaves it on the walls.
#[test]
fn a_fall_cut_short_never_holds_by_the_walls() {
    let shaft = || {
        let mut game = Game::new();
        game.fill(4..7, 0..60, 4..7, "rock");
        game.fill(5..6, 3..60, 5..6, "air");
        game.set(at(5, 50, 5), "roof");
        // The wall opens where it starts.
        game.fill(4..7, 50..51, 4..5, "air");
        game.fill(4..7, 50..51, 6..7, "air");
        game.set(at(4, 50, 5), "air");
        game.set(at(6, 50, 5), "air");
        game.updates.push(up(50));
        game
    };
    let mut game = shaft();
    game.budget.falls.distance = 7;
    game.settle();
    game.holds(2, &["rock", "roof", "air"]);

    let mut game = shaft();
    game.bodies = vec![body(up(20))];
    game.tick(&[]);
    assert_eq!(game.name(up(22)), "roof", "over the player");
    game.bodies.clear();
    game.settle();
    game.holds(2, &["rock", "roof", "air"]);
    assert!(game.updates.falls.stopped.is_empty());
}

/// Stopped over a chunk not loaded, a run lands there when what it holds stops it: it turns, or
/// breaks, as if it had come down on it at once.
#[test]
fn a_fall_cut_short_lands_where_it_stopped() {
    for (falling, under, landed) in [
        ("clay", "rock", "crust"),
        ("heap", "rock", "heap"),
        ("heap", "post", "air"),
        ("turns", "post", "crust"),
    ] {
        let mut game = Game::empty();
        let (low, high) = (up(31).chunk(), up(32).chunk());
        game.load(high, ChunkStorage::default());
        game.tick(&[(up(40), falling)]);
        assert_eq!(game.name(up(32)), falling);
        let mut below = ChunkStorage::default();
        below.set(up(31).split().1, game.id(under));
        game.load(low, below);
        game.settle();
        assert_eq!(game.name(up(32)), landed, "{falling} over {under}");
        assert!(game.updates.falls.stopped.is_empty());
    }
}

/// A load judges no roof: every natural one of a chunk edited once would come down, far from the
/// edit.
#[test]
fn a_load_leaves_roofs_alone() {
    let mut game = Game::empty();
    let mut blocks = ChunkStorage::default();
    blocks.set(up(9).split().1, game.id("roof"));
    blocks.set(up(0).split().1, game.id("roof"));
    game.load(up(9).chunk(), blocks);
    assert_eq!(game.updates.catch_up.candidates(), 0);
    assert_eq!(game.updates.catch_up.waiting(), 0);
    game.settle();
    assert_eq!(game.made(), (0, 0, 0));
}

/// A `chance` is drawn each time a block is judged: about as many come down as it says, the
/// others stay until something near them changes.
#[test]
fn a_chance_leaves_the_others_hanging() {
    let mut game = Game::new();
    game.budget.updates = 1_000;
    let all: Vec<BlockPos> = (0..20)
        .flat_map(|x| (0..20).map(move |z| at(x, 9, z)))
        .collect();
    for &pos in &all {
        game.set(pos, "risky");
        game.updates.push(pos);
    }
    game.tick(&[]);
    let (_, first, _) = game.made();
    assert!((50..=150).contains(&first), "{first} of 400 at one in four");
    assert!(game.is_calm());
    for &pos in &all {
        game.updates.owe_falling(&game.world, pos, Judges::Queue);
    }
    game.tick(&[]);
    let (_, both, _) = game.made();
    assert!(both > first, "drawn again");

    // On their way down, none is drawn again: every one that came to the unloaded chunk goes on.
    let mut below = ChunkStorage::default();
    let floor = game.id("rock");
    for (x, z) in (0..20).flat_map(|x| (0..20).map(move |z| (x, z))) {
        below.set(at(x, -9, z).split().1, floor);
    }
    game.load(ChunkPos::new(0, -1, 0), below);
    game.settle();
    let landed = all
        .iter()
        .filter(|pos| game.name(at(pos.x, -8, pos.z)) == "risky");
    // The rock under one column stops its own.
    let on_rock = u64::from(game.name(up(9)) == "air");
    assert_eq!(landed.count() as u64, both - on_rock);
}

/// The wider the span, the more a judgement counts for among the tick's checks.
#[test]
fn a_wide_span_costs_more_checks() {
    let content = |span| FallRule {
        area: FaceSupport::Full,
        delay_ms: 0,
        max_distance: None,
        bad_landing: BadLanding::Breaks,
        in_fluid: InFluid::Sinks,
        becomes: None,
        span,
        chance: 1000,
    };
    let game = Game::empty();
    let heap = Cell::single(game.id("heap"));
    let weights = [0, 2, 4, game_content::blocks::MAX_FALL_SPAN].map(|span| {
        let rules = BTreeMap::from([("mossholm:heap".to_owned(), content(span))]);
        FallRules::new(&rules, &game.registry).weight(heap)
    });
    assert_eq!(weights, [1, 1, 2, 5]);
}
