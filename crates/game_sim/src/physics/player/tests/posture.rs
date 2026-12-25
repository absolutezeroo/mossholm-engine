//! The postures of a body (ADR 0055): a smaller box is taken at once, a larger one only where it is
//! free, so no posture is a way through a wall.

use game_content::test_support::shipped_registry;

use super::*;
use crate::physics::body::{PostureBox, Postures};

const SNEAK: u8 = MoveInput::SNEAK;
const LOW: PostureBox = PostureBox {
    half_width: 1229,
    height: 6 * U / 5,
    eyes: U,
};
/// Low and wide, as something lying flat.
const FLAT: PostureBox = PostureBox {
    half_width: 3 * U / 4,
    height: 3 * U / 5,
    eyes: U / 2,
};

/// The engine's body, with a box for each posture.
fn body() -> BodyMotion {
    BodyMotion {
        postures: Postures {
            sneaking: Some(LOW),
            swimming: Some(FLAT),
            flying: Some(FLAT),
        },
        ..BodyMotion::DEFAULT
    }
}

fn step(state: &mut PlayerState, input: MoveInput, world: &VoxelWorld) {
    super::super::step_player(state, &body(), input, world, test_registry());
}

fn run(mut state: PlayerState, buttons: u8, ticks: u32, world: &VoxelWorld) -> PlayerState {
    for _ in 0..ticks {
        step(&mut state, input(0, buttons), world);
    }
    state
}

/// `state` allowed to fly, holding a posture.
fn held(mut state: PlayerState, posture: Posture) -> PlayerState {
    state.posture = posture;
    can_fly(state)
}

/// Taken on the tick of the key and left on the tick it goes, however fast; the feet stay.
#[test]
fn a_posture_is_taken_and_left_at_once_in_the_open() {
    let world = floor_world();
    let mut state = standing();
    for buttons in [SNEAK, NONE, SNEAK, SNEAK, NONE] {
        step(&mut state, input(0, buttons), &world);
        let expected = if buttons == SNEAK {
            Posture::Sneaking
        } else {
            Posture::Standing
        };
        assert_eq!(state.posture, expected);
        assert_eq!(state.pos, standing().pos);
        assert!(state.movement.on_ground);
    }
}

/// Under a ceiling a block and a half up: only the low box goes in, at the sneaking speed even
/// once the key is released, and it stands again on the other side.
#[test]
fn it_goes_low_under_a_ceiling_and_stands_past_it() {
    let mut world = floor_world();
    let registry = test_registry();
    // A row of ceiling at y = 1, over z = -4..-2, two blocks high: no way over a standing head.
    for x in -32..32 {
        for y in 1..3 {
            for z in -4..-2 {
                world.set_block(BlockPos::new(x, y, z), STONE);
            }
        }
    }
    let low = BodyMotion {
        postures: Postures {
            sneaking: Some(PostureBox {
                height: U - 1,
                eyes: U / 2,
                ..LOW
            }),
            ..Postures::default()
        },
        ..BodyMotion::DEFAULT
    };
    let forward = MoveInput::FORWARD;
    let go = |state: &mut PlayerState, buttons| {
        super::super::step_player(state, &low, input(0, buttons), &world, registry);
    };
    let mut state = standing();
    for _ in 0..60 {
        go(&mut state, forward);
    }
    assert!(state.pos.z > -2 * U, "standing, the wall stops it");
    while state.pos.z > -5 * U / 2 {
        go(&mut state, forward | SNEAK);
    }
    // Released under the ceiling: kept low, and slow.
    for _ in 0..20 {
        go(&mut state, forward);
        assert_eq!(state.posture, Posture::Sneaking);
    }
    assert_eq!(state.vel.z, -175);
    let mut ticks = 0;
    while state.posture == Posture::Sneaking && ticks < 200 {
        go(&mut state, forward);
        ticks += 1;
    }
    assert_eq!(state.posture, Posture::Standing);
    // Its whole box is past the ceiling, but for the way of its last tick.
    assert!(state.pos.z + 1229 <= -4 * U, "{:?}", state.pos);
}

/// The way through a wall this rule closes: beside a wall, a larger box would overlap it, and a
/// sweep ignores what a box overlaps. The body keeps its box, pushes for two seconds and stays on
/// its side.
#[test]
fn a_box_never_grows_into_a_wall() {
    let mut world = floor_world();
    for y in 0..4 {
        for z in -32..32 {
            world.set_block(BlockPos::new(2, y, z), STONE);
        }
    }
    // Touching the wall's face, x = 2, by the standing box.
    let mut state = held(standing(), Posture::Standing);
    state.pos = SubBlockPos::new(2 * U - 1229, U, U / 2);
    let fly_right = MoveInput::FLY | MoveInput::RIGHT;
    for _ in 0..60 {
        step(&mut state, input(0, fly_right), &world);
        assert_eq!(state.posture, Posture::Standing, "no room to lie flat");
        assert!(state.pos.x <= 2 * U - 1229, "{:?}", state.pos);
    }
    // A step away there is room.
    state = run(state, MoveInput::FLY | MoveInput::LEFT, 10, &world);
    assert_eq!(state.posture, Posture::Flying);
    state = run(state, fly_right, 60, &world);
    assert_eq!(state.pos.x, 2 * U - FLAT.half_width);
}

/// The world's border and an unloaded chunk are no room either.
#[test]
fn a_box_never_grows_into_the_unknown() {
    // Loaded up to x = 32, exclusive.
    let world = chunks_world(&[-1, 0], &[-1, 0], Some(-1));
    let mut state = held(standing(), Posture::Standing);
    state.pos = SubBlockPos::new(32 * U - 1229, U, U / 2);
    step(&mut state, input(0, MoveInput::FLY), &world);
    assert_eq!(state.posture, Posture::Standing);
    assert_eq!(state.pos.x, 32 * U - 1229);
    // Over the feet: a flat body near the top of the loaded chunks does not stand up into the next.
    let mut state = held(standing(), Posture::Flying);
    state.pos = SubBlockPos::new(U / 2, 31 * U, U / 2);
    step(&mut state, input(0, NONE), &world);
    assert_eq!(state.posture, Posture::Flying);
}

/// A tick frozen by a missing chunk changes nothing, the posture included.
#[test]
fn a_frozen_tick_keeps_the_posture() {
    let world = chunks_world(&[-1, 0], &[-1, 0], Some(-1));
    let mut state = held(standing(), Posture::Standing);
    state.pos = SubBlockPos::new(32 * U - 1229, 0, U / 2);
    state.vel.x = 700;
    let before = state;
    step(&mut state, input(0, MoveInput::RIGHT | SNEAK), &world);
    assert_eq!((state.pos, state.posture), (before.pos, before.posture));
}

/// In a fluid deeper than it wades the body lies flat, in a shallow one it stands; out of it, it
/// stands again.
#[test]
fn a_swimmer_lies_flat_and_a_wader_stands() {
    let registry = shipped_registry();
    let id = |name: &str| {
        let key = registry
            .resolve_name(&format!("mossholm_survival:{name}"))
            .unwrap();
        registry.id_of(&key).unwrap()
    };
    let (stone, water) = (id("stone"), id("water"));
    let mut world = floor_world();
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, -1, z), stone);
            // Deep towards -X, dry towards +X.
            if x < 0 {
                for y in 0..4 {
                    world.set_fluid(BlockPos::new(x, y, z), water);
                }
            }
        }
    }
    // Wading deeper than its flat box is high: the depth is not the one that box sees.
    let mut deep_wader = body();
    deep_wader.swim.wade_depth = 3 * U / 2;
    for body in [body(), deep_wader] {
        let postures = |x: i32, buttons: u8| {
            let mut state = standing();
            state.pos.x = x;
            let mut seen = Vec::new();
            for _ in 0..30 {
                super::super::step_player(&mut state, &body, input(0, buttons), &world, &registry);
                seen.push(state.posture);
            }
            (seen, state)
        };
        for buttons in [NONE, MoveInput::JUMP] {
            let (seen, state) = postures(-5 * U, buttons);
            assert_eq!(seen, [Posture::Swimming; 30], "never in turn");
            if buttons == NONE {
                assert!(state.movement.on_ground, "lying on the bottom");
            }
        }
        assert_eq!(postures(5 * U, NONE).0, [Posture::Standing; 30]);
    }
    // A jump out of a puddle is no swim.
    let mut puddle = floor_world();
    for x in -32..32 {
        for z in -32..32 {
            puddle.set_block(BlockPos::new(x, -1, z), stone);
            puddle.set_fluid(BlockPos::new(x, 0, z), water);
        }
    }
    let mut wader = body();
    wader.swim.wade_depth = 3 * U / 2;
    let mut state = standing();
    let mut left_the_ground = false;
    for tick in 0..30 {
        let buttons = if tick % 10 == 0 {
            MoveInput::JUMP
        } else {
            NONE
        };
        super::super::step_player(&mut state, &wader, input(0, buttons), &puddle, &registry);
        left_the_ground |= !state.movement.on_ground;
        assert_eq!(state.posture, Posture::Standing);
    }
    assert!(left_the_ground);
}

/// Coming down from a flight in a gap no box but the flat one fits in: it walks there at the
/// sneaking speed, whichever posture holds it low.
#[test]
fn a_body_kept_flat_is_slow_too() {
    let mut world = floor_world();
    for z in -32..32 {
        for x in -32..32 {
            world.set_block(BlockPos::new(x, 1, z), STONE);
        }
    }
    let state = held(standing(), Posture::Flying);
    let state = run(state, MoveInput::FORWARD | MoveInput::SPRINT, 30, &world);
    assert_eq!((state.posture, state.vel.z), (Posture::Flying, -175));
}

/// The engine's body has no posture but its own: no key gives it another.
#[test]
fn the_engines_body_only_stands() {
    let world = floor_world();
    let mut state = can_fly(standing());
    for buttons in 0..=u8::MAX {
        step_player(&mut state, input(0, buttons), &world);
        assert_eq!(state.posture, Posture::Standing);
    }
}
