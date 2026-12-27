//! The blocks a flow washes away, and what they leave.

use game_content::blocks::{FluidReaction, FluidTurns};

use super::reactions::reaction;
use super::{Game, at, leaving, with_reactions};
use crate::edit::frame::flow::*;

/// A floodable block goes, one that shares its cell stays wet, and a full block or one that is
/// neither stops the flow.
#[test]
fn a_flow_washes_shares_or_goes_round() {
    let mut game = Game::new(&[(0, 0)]);
    game.put(at(11, 1, 10), "cobweb");
    game.put(at(9, 1, 10), "oak_planks_fence");
    game.put(at(10, 1, 11), "stone");
    game.pour(at(10, 1, 10), "water");
    game.settle();
    assert_eq!(game.world.block(at(11, 1, 10)), Some(BlockId::AIR));
    assert_eq!(game.level(at(11, 1, 10)), Some(1));
    let fence = game.id("oak_planks_fence");
    assert_eq!(game.world.block(at(9, 1, 10)), Some(fence));
    let shares = game.registry.holds_fluid(Cell::single(fence));
    assert_eq!(game.level(at(9, 1, 10)).is_some(), shares);
    assert_eq!(game.level(at(10, 1, 11)), None);
}

/// Each block a fluid takes the place of is said once, as it was; one it goes round, or shares its cell
/// with, is not.
#[test]
fn what_a_flow_washes_away_is_said_once() {
    let mut game = Game::of(leaving(), &[(0, 0)]);
    let (web, tuft) = (at(11, 1, 10), at(9, 1, 10));
    game.put(web, "cobweb");
    game.put(tuft, "test_tuft");
    game.put(at(10, 1, 11), "oak_planks_fence");
    game.pour(at(10, 1, 10), "water");
    let mut found = Vec::new();
    for _ in 0..200 {
        found.extend(game.tick_seen(|_| true, &[]));
    }
    let mut washed: Vec<_> = (found.iter())
        .map(|gone| (gone.pos, gone.block, gone.way, gone.gives.clone()))
        .collect();
    washed.sort_by_key(|&(pos, ..)| pos);
    let expected = [(tuft, "test_tuft"), (web, "cobweb")];
    let expected = expected.map(|(pos, name)| (pos, game.id(name), Way::Washed, Gives::Own));
    assert_eq!(washed, expected);
}

/// What a washed block leaves takes its cell: the fluid comes in when it may lie there, and goes
/// round it as round any other block when not.
#[test]
fn a_washed_block_leaves_another() {
    let mut game = Game::of(leaving(), &[(0, 0)]);
    let (wet, dry) = (at(11, 1, 10), at(9, 1, 10));
    game.put(wet, "test_tuft");
    game.put(dry, "test_crumb");
    game.pour(at(10, 1, 10), "water");
    game.settle();
    assert_eq!(game.block(wet), game.id("test_stem"));
    assert_eq!(game.level(wet), Some(1));
    assert_eq!(game.block(dry), game.id("test_lump"));
    assert_eq!(game.level(dry), None);
    assert_eq!(game.level(at(8, 1, 10)), Some(4), "round it");
    assert!(game.residency.is_modified(ChunkPos::new(0, 0, 0)));
}

/// Nothing is left around a player: the fluid comes in as if nothing was to be.
#[test]
fn a_washed_block_never_closes_on_a_player() {
    let mut game = Game::of(leaving(), &[(0, 0)]);
    let crumb = at(9, 1, 10);
    game.put(crumb, "test_crumb");
    game.pour(at(10, 1, 10), "water");
    let half = game_voxel::SUB_BLOCK_UNITS / 2;
    let mut feet = game_voxel::SubBlockPos::from_block(crumb);
    feet.x += half;
    feet.z += half;
    let inside = game_sim::BodyMotion::DEFAULT.aabb(feet);
    for _ in 0..200 {
        game.tick_seen(|_| true, &[inside]);
    }
    assert_eq!(game.block(crumb), BlockId::AIR);
    assert_eq!(game.level(crumb), Some(1));
    game.same_as_client();
}

/// Whether what is left would stand hangs on a chunk that is not loaded: the flow waits, and goes
/// on once it is there.
#[test]
fn a_wash_waits_for_the_chunk_that_holds_what_is_left() {
    for (held, left) in [(true, "test_tassel"), (false, "air")] {
        let mut game = Game::of(leaving(), &[(0, 0)]);
        // A basin of one cell under the top of the chunk, open to the drape alone.
        let (source, drape) = (at(10, 31, 10), at(11, 31, 10));
        for pos in [
            at(10, 30, 10),
            at(11, 30, 10),
            at(9, 31, 10),
            at(10, 31, 9),
            at(10, 31, 11),
        ] {
            game.put(pos, "stone");
        }
        game.put(drape, "test_drape");
        game.pour(source, "water");
        for _ in 0..200 {
            game.tick();
        }
        assert_eq!(game.block(drape), game.id("test_drape"));
        assert_eq!(game.level(drape), None);

        game.load_air(ChunkPos::new(0, 1, 0));
        if held {
            game.put(Face::PosY.neighbor(drape), "stone");
        }
        game.settle();
        assert_eq!(game.block(drape), game.id(left));
        assert_eq!(game.level(drape).is_some(), !held);
    }
}

/// A block a reaction turns into a fluid is not washed away: it leaves nothing.
#[test]
fn a_block_turned_into_a_fluid_leaves_nothing() {
    let turns = FluidReaction {
        turns: FluidTurns::Other,
        ..reaction("test_crumb", &[("water", 1)])
    };
    let mut game = Game::of(with_reactions(leaving(), &[turns]), &[(0, 0)]);
    let crumb = at(11, 1, 10);
    game.put(crumb, "test_crumb");
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    assert_eq!(game.block(crumb), BlockId::AIR);
    assert_eq!(game.world.fluid(crumb), Some(game.id("water")));
}
