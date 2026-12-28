//! Gliding (ADR 0086): only a body it is lent to does, on its way down, as long as JUMP is held; slowly
//! down and far across. And a flight lent the same way.

use super::*;
use crate::physics::body::GlideMotion;

const JUMP: u8 = MoveInput::JUMP;
const FORWARD: u8 = MoveInput::FORWARD;
const GLIDER: BodyMotion = BodyMotion {
    lent: Modes::GLIDE,
    ..BodyMotion::DEFAULT
};

/// In the air, `blocks` over the floor, at rest.
fn aloft(blocks: i32) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(0, blocks * U, 0),
        movement: MoveState::default(),
        ..standing()
    }
}

fn run(body: &BodyMotion, mut state: PlayerState, buttons: u8, ticks: u32) -> PlayerState {
    let world = floor_world();
    for _ in 0..ticks {
        super::super::step_player(&mut state, body, input(0, buttons), &world, test_registry());
    }
    state
}

#[test]
fn a_glider_comes_down_slowly_and_goes_far() {
    let glides = run(&GLIDER, aloft(20), JUMP | FORWARD, 90);
    assert!(glides.movement.gliding() && !glides.movement.flying());
    assert_eq!(glides.vel.y, -GLIDE_FALL);
    assert!(glides.vel.z < -SPRINT_SPEED, "{:?}", glides.vel);
    let (down, across) = (20 * U - glides.pos.y, -glides.pos.z);
    assert!(across > 3 * down, "{across} across for {down} down");
    // Not lent, not held, or folded with SNEAK: a fall as any other.
    let falls = run(&BodyMotion::DEFAULT, aloft(20), JUMP | FORWARD, 20);
    assert!(!falls.movement.gliding());
    let let_go = run(&GLIDER, aloft(20), FORWARD, 20);
    assert_eq!((let_go.pos, let_go.vel), (falls.pos, falls.vel));
    let folded = run(&GLIDER, aloft(20), JUMP | MoveInput::SNEAK, 20);
    assert!(!folded.movement.gliding() && folded.vel.y < -2 * GLIDE_FALL);
    // The body has the last word.
    let grounded = BodyMotion {
        can: Modes::ALL.without(Modes::GLIDE),
        ..GLIDER
    };
    assert_eq!(run(&grounded, aloft(20), JUMP | FORWARD, 20).pos, falls.pos);
}

/// Opened in a fall, it slows over a few ticks, and never pushes the body up.
#[test]
fn a_fast_fall_is_slowed_little_by_little() {
    let mut state = aloft(28);
    state.vel.y = -TERMINAL_FALL_SPEED;
    let mut last = state.vel.y;
    let mut ticks = 0;
    while state.vel.y != -GLIDE_FALL {
        state = run(&GLIDER, state, JUMP, 1);
        assert!(state.vel.y > last && state.vel.y <= -GLIDE_FALL, "{ticks}");
        last = state.vel.y;
        ticks += 1;
    }
    assert!((10..=20).contains(&ticks), "{ticks}");
    let fell = 28 * U - state.pos.y;
    assert!((6 * U..10 * U).contains(&fell), "{fell}");
}

/// The jump held from the ground rises as high as any, then glides; on the ground it is over.
#[test]
fn a_held_jump_goes_on_as_a_glide_to_the_ground() {
    let mut own = standing();
    let mut glider = standing();
    let mut glided = 0;
    for tick in 0..300 {
        own = run(&BodyMotion::DEFAULT, own, JUMP, 1);
        glider = run(&GLIDER, glider, JUMP, 1);
        if own.vel.y > 0 {
            assert_eq!(own, glider, "tick {tick}: it rises as any");
        }
        glided += i32::from(glider.movement.gliding());
        assert!(!(glider.movement.gliding() && glider.movement.on_ground));
    }
    assert!(glided > 10, "{glided}");
    assert!(glider.movement.on_ground && glider.pos.y == 0);
    assert_eq!(glider.vel.y, 0);
}

/// Flying comes first, and a dead body does nothing.
#[test]
fn a_flier_and_the_dead_do_not_glide() {
    let buttons = JUMP | MoveInput::FLY;
    let flies = run(&GLIDER, can_fly(aloft(5)), buttons, 5);
    assert!(flies.movement.flying() && !flies.movement.gliding());
    let mut dead = aloft(20);
    dead.abilities.inert = true;
    assert!(!run(&GLIDER, dead, JUMP, 20).movement.gliding());
}

/// No bit a client sends makes a glide.
#[test]
fn a_client_cannot_say_it_glides() {
    let mut state = aloft(20);
    let forged = MoveInput {
        modes: u8::MAX,
        ..input(0, JUMP)
    };
    super::super::step_player(
        &mut state,
        &BodyMotion::DEFAULT,
        forged,
        &floor_world(),
        test_registry(),
    );
    assert_eq!(state.movement.prev_modes, 0);
}

/// Each value of a glide moves the glider.
#[test]
fn a_glide_is_its_bodys_own() {
    let own = run(&GLIDER, aloft(20), JUMP | FORWARD, 30);
    let GlideMotion {
        momentum,
        accel,
        fall,
    } = GLIDER.glide;
    for glide in [
        GlideMotion {
            momentum: momentum - 1000,
            ..GLIDER.glide
        },
        GlideMotion {
            accel: accel + 5,
            ..GLIDER.glide
        },
        GlideMotion {
            fall: fall * 2,
            ..GLIDER.glide
        },
    ] {
        let body = BodyMotion { glide, ..GLIDER };
        assert_ne!(run(&body, aloft(20), JUMP | FORWARD, 30).pos, own.pos);
    }
}

/// A flight lent flies at the base speed at most, and through no block; its own grant is not lessened by it.
#[test]
fn a_flight_lent_is_no_more_than_a_plain_one() {
    let lent = BodyMotion {
        lent: Modes::FLY,
        ..BodyMotion::DEFAULT
    };
    let asked = MoveAbilities {
        max_fly_speed: 6,
        noclip: true,
        ..MoveAbilities::default()
    };
    let has = asked.within(&lent);
    assert_eq!((has.fly, has.max_fly_speed, has.noclip), (true, 0, false));
    let granted = MoveAbilities { fly: true, ..asked };
    assert_eq!(granted.within(&lent), granted);
    let flies = run(&lent, aloft(5), MoveInput::FLY, 30);
    assert!(flies.movement.flying() && flies.pos.y == 5 * U);
    let kept = BodyMotion {
        can: Modes::ALL.without(Modes::FLY),
        ..lent
    };
    assert!(!asked.within(&kept).fly);
    // Over in the air: it falls.
    let over = run(&BodyMotion::DEFAULT, flies, MoveInput::FLY, 5);
    assert!(!over.movement.flying() && over.pos.y < 5 * U);
}
