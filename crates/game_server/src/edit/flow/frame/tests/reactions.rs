//! What fluids make of each other and of the blocks they touch.

use game_content::{
    FluidOutcome, FluidOutcomes, FluidReaction, FluidSide, FluidSourceState, FluidTurns,
};

use super::{Game, at};
use crate::edit::flow::frame::*;

/// The pack's reactions: a source of lava touched by water is obsidian, its flow is
/// cobblestone, and lava falling onto water makes stone.
#[test]
fn lava_and_water_make_blocks() {
    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    game.pour(at(10, 2, 10), "water");
    game.settle();
    assert_eq!(game.world.block(at(10, 1, 10)), Some(game.id("obsidian")));

    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    game.pour(at(16, 1, 10), "water");
    game.settle();
    let made = game.id("cobblestone");
    assert!(
        (11..16).any(|x| game.world.block(at(x, 1, 10)) == Some(made)),
        "where the flows met"
    );

    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(10, 1, 10), "water");
    game.settle();
    game.pour(at(10, 5, 10), "lava");
    game.settle();
    assert_eq!(game.world.block(at(10, 1, 10)), Some(game.id("stone")));
}

/// A reaction of lava's with `with`, on any side, giving `gives` at once in lava's own cell.
pub(super) fn reaction(with: &str, gives: &[(&str, u32)]) -> FluidReaction {
    let full = |name: &str| format!("mossholm_survival:{name}");
    FluidReaction {
        with: full(with),
        with_state: FluidSourceState::Any,
        side: FluidSide::Any,
        state: FluidSourceState::Any,
        turns: FluidTurns::Own,
        gives: FluidOutcomes(
            gives
                .iter()
                .map(|&(name, weight)| FluidOutcome {
                    name: full(name),
                    weight,
                })
                .collect(),
        ),
        delay_ms: 0,
    }
}

/// Step W11: a fluid reacts with a block it lies against, whole or not, and with no other.
#[test]
fn a_fluid_reacts_with_a_block() {
    for (with, reacts) in [
        ("snow_block", true),
        ("cobblestone_slab", true),
        ("dirt", false),
    ] {
        let mut game = Game::reacting(&[
            reaction("snow_block", &[("obsidian", 1)]),
            reaction("cobblestone_slab", &[("obsidian", 1)]),
        ]);
        game.pour(at(10, 1, 10), "lava");
        game.settle();
        game.set(at(11, 1, 10), with);
        game.settle();
        let made = game.id(if reacts { "obsidian" } else { "air" });
        assert_eq!(game.block(at(10, 1, 10)), made, "{with}");
        assert_ne!(game.block(at(11, 1, 10)), BlockId::AIR, "{with} stays");
    }
}

/// A reaction may turn the block it touches instead, into a block or a fluid's source; a
/// fluid's source into another's.
#[test]
fn a_reaction_turns_the_other() {
    let other = |with, gives: &str, state| FluidReaction {
        turns: FluidTurns::Other,
        with_state: state,
        ..reaction(with, &[(gives, 1)])
    };
    let any = FluidSourceState::Any;
    let mut game = Game::reacting(&[
        other("snow_block", "water", any),
        other("dirt", "cobblestone", any),
    ]);
    game.put(at(11, 1, 10), "snow_block");
    game.put(at(9, 1, 10), "dirt");
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    assert_eq!(game.block(at(9, 1, 10)), game.id("cobblestone"));
    assert_eq!(game.block(at(11, 1, 10)), BlockId::AIR);
    assert_eq!(game.world.fluid(at(11, 1, 10)), Some(game.id("water")));
    assert_eq!(game.world.fluid(at(10, 1, 10)), Some(game.id("lava")));

    // A pool turns whole, source after source, and it ends.
    let mut game = Game::reacting(&[other("water", "lava", FluidSourceState::Source)]);
    for x in 4..9 {
        game.pour(at(x, 1, 10), "water");
    }
    game.settle();
    game.pour(at(9, 1, 10), "lava");
    game.settle();
    let lava = Some(game.id("lava"));
    assert!((4..=9).all(|x| game.world.fluid(at(x, 1, 10)) == lava));
}

/// Several things a reaction may give come as often as their weights say, on one spot too.
#[test]
fn a_reaction_draws_what_it_gives() {
    let mut game = Game::reacting(&[reaction(
        "snow_block",
        &[("cobblestone", 3), ("coal_ore", 1)],
    )]);
    let (common, rare) = (game.id("cobblestone"), game.id("coal_ore"));
    game.put(at(11, 1, 10), "snow_block");
    let mut drawn = [0, 0];
    for _ in 0..400 {
        game.pour(at(10, 1, 10), "lava");
        while game.block(at(10, 1, 10)) == BlockId::AIR {
            game.tick();
        }
        let made = game.block(at(10, 1, 10));
        assert!(made == common || made == rare);
        drawn[usize::from(made == rare)] += 1;
        game.set(at(10, 1, 10), "air");
    }
    assert!((60..=140).contains(&drawn[1]), "a quarter: {drawn:?}");
}

/// A contact lasts `delay_ms` before it acts; broken, it starts over; a restart meanwhile ends
/// the same.
#[test]
fn a_reaction_waits_for_its_contact_to_last() {
    let slow = FluidReaction {
        delay_ms: 2000,
        ..reaction("snow_block", &[("obsidian", 1)])
    };
    let mut game = Game::reacting(&[slow]);
    let (pool, beside) = (at(10, 1, 10), at(11, 1, 10));
    game.pour(pool, "lava");
    game.settle();
    game.set(beside, "snow_block");
    let run = |game: &mut Game, ticks: u32| (0..ticks).for_each(|_| game.tick());
    run(&mut game, 50);
    game.set(beside, "stone");
    run(&mut game, 50);
    assert_eq!(game.block(pool), BlockId::AIR, "broken off");
    game.set(beside, "snow_block");
    run(&mut game, 58);
    assert_eq!(game.block(pool), BlockId::AIR, "not yet");
    run(&mut game, 5);
    let obsidian = game.id("obsidian");
    assert_eq!(game.block(pool), obsidian);

    game.set(pool, "air");
    game.pour(pool, "lava");
    run(&mut game, 30);
    game.restart();
    run(&mut game, 30);
    assert_eq!(game.block(pool), BlockId::AIR, "counted anew");
    game.settle();
    assert_eq!(game.block(pool), obsidian);
}

/// With a delay and its own product as the other, a flow hardens cell after cell.
#[test]
fn a_flow_hardens_little_by_little() {
    let harden = |with| FluidReaction {
        delay_ms: 500,
        side: FluidSide::Beside,
        ..reaction(with, &[("cobblestone", 1)])
    };
    let mut game = Game::reacting(&[harden("snow_block"), harden("cobblestone")]);
    // A gutter, so that the flow is one line.
    for x in 9..14 {
        game.put(at(x, 1, 9), "stone");
        game.put(at(x, 1, 11), "stone");
    }
    game.put(at(9, 1, 10), "stone");
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    assert_eq!(game.level(at(12, 1, 10)), Some(4));
    game.set(at(13, 1, 10), "snow_block");
    let made = game.id("cobblestone");
    let mut hardened = [0; 3];
    while hardened[0] == 0 {
        game.tick();
        for (x, when) in (10..).zip(&mut hardened) {
            if *when == 0 && game.block(at(x, 1, 10)) == made {
                *when = game.now;
            }
        }
        assert!(game.now < 4000, "{hardened:?}");
    }
    let [last, middle, first] = hardened;
    assert!(first + 14 <= middle && middle + 14 <= last, "{hardened:?}");
    game.settle();
}

/// No block forms where a body is: the turn comes again, and it forms once the body left.
#[test]
fn no_block_forms_in_a_body() {
    let mut game = Game::new(&[(0, 0)]);
    let cell = at(10, 1, 10);
    game.pour(cell, "lava");
    game.settle();
    game.pour(at(10, 2, 10), "water");
    for _ in 0..90 {
        game.tick_seen(|_| true, &[Aabb::block(cell)]);
    }
    assert_eq!(game.world.block(cell), Some(BlockId::AIR));
    assert!(game.flow.refused > 0);
    game.settle();
    assert_eq!(game.world.block(cell), Some(game.id("obsidian")));
}
