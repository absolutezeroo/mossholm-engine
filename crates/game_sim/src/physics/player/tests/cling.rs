//! Holding on to solid blocks (`physics/cling.rs`): up a wall and over it, along it, under a ceiling and
//! from one to the other, at rest for as long as it asks; and only for a body that may.

use super::*;
use crate::physics::cling::{CLING_REACH, CLING_SPEED};

const JUMP: u8 = MoveInput::JUMP;
const SNEAK: u8 = MoveInput::SNEAK;
const FORWARD: u8 = MoveInput::FORWARD;
const RIGHT: u8 = MoveInput::RIGHT;
/// Half a block wide and as high, and it holds on.
const CLIMBER: BodyMotion = BodyMotion {
    half_width: U / 4,
    height: U / 2,
    eyes: U / 4,
    can: Modes::ALL,
    ..BodyMotion::DEFAULT
};
/// Facing south, a half turn.
const SOUTH: u16 = 1 << 15;

/// A wall three blocks high on the row `z` = -3, and a ceiling over `y` = 6.
fn walls() -> VoxelWorld {
    let mut world = floor_world();
    for x in -8..8 {
        for y in 0..3 {
            world.set_block(BlockPos::new(x, y, -3), STONE);
        }
        for z in -8..8 {
            world.set_block(BlockPos::new(x, 6, z), STONE);
        }
    }
    world
}

/// Its feet at `y`, against the wall in front of it.
fn beside(y: i32) -> PlayerState {
    PlayerState {
        pos: SubBlockPos::new(U / 2, y, -2 * U + U / 4),
        movement: MoveState {
            on_ground: y == 0,
            ..MoveState::default()
        },
        ..standing()
    }
}

/// `ticks` of `buttons` facing `yaw`, asking to hold on.
fn hold(
    body: &BodyMotion,
    mut state: PlayerState,
    (yaw, buttons): (u16, u8),
    ticks: u32,
    world: &VoxelWorld,
) -> PlayerState {
    let asked = MoveInput {
        modes: MoveInput::CLING,
        ..input(yaw, buttons)
    };
    for _ in 0..ticks {
        super::super::step_player(&mut state, body, asked, world, test_registry());
    }
    state
}

#[test]
fn it_goes_up_a_wall_and_stays_where_it_stops() {
    let world = walls();
    let up = hold(&CLIMBER, beside(0), (0, JUMP), 10, &world);
    assert_eq!(up.pos.y, 10 * CLING_SPEED);
    assert!(up.movement.clinging() && !up.movement.under() && !up.movement.on_ground);
    let rests = hold(&CLIMBER, up, (0, NONE), 200, &world);
    assert_eq!((rests.pos, rests.vel), (up.pos, SubBlockPos::default()));
    // Not a tick changes anything: such a body need not be stepped.
    assert_eq!(hold(&CLIMBER, rests, (0, NONE), 1, &world), rests);
    // It goes along it, at the same speed.
    let along = hold(&CLIMBER, rests, (0, RIGHT), 5, &world);
    assert_eq!(along.pos.x - rests.pos.x, 5 * CLING_SPEED);
    assert_eq!((along.pos.y, along.pos.z), (rests.pos.y, rests.pos.z));
    // And down onto the ground, where it lets go.
    let down = hold(&CLIMBER, along, (0, SNEAK), 30, &world);
    assert!(down.movement.on_ground && !down.movement.clinging());
    assert_eq!(down.pos.y, 0);
}

#[test]
fn past_the_top_of_a_wall_it_stands_on_it() {
    let world = walls();
    let mut state = beside(0);
    for _ in 0..60 {
        state = hold(&CLIMBER, state, (0, JUMP | FORWARD), 1, &world);
        if !state.movement.clinging() && state.pos.y > 0 {
            break;
        }
    }
    assert!(state.pos.y >= 3 * U, "{:?}", state.pos);
    let over = hold(&CLIMBER, state, (0, FORWARD), 6, &world);
    let lands = hold(&CLIMBER, over, (0, NONE), 30, &world);
    assert!(lands.movement.on_ground);
    assert_eq!(lands.pos.y, 3 * U);
}

/// Without the right, without asking, or taking off: a body as any other.
#[test]
fn only_a_body_that_may_and_asks_holds_on() {
    let world = walls();
    let falls = |body: &BodyMotion, state, modes| {
        let mut state = state;
        let asked = MoveInput {
            modes,
            ..input(0, NONE)
        };
        for _ in 0..10 {
            super::super::step_player(&mut state, body, asked, &world, test_registry());
        }
        state.pos.y < U && !state.movement.clinging()
    };
    let start = beside(U);
    let cannot = BodyMotion {
        can: Modes::ALL.without(Modes::CLING),
        ..CLIMBER
    };
    assert!(!falls(&CLIMBER, start, MoveInput::CLING));
    assert!(falls(&CLIMBER, start, 0));
    assert!(falls(&cannot, start, MoveInput::CLING | MoveState::UNDER));
    // Wider: against the wall, not in it.
    let mut wide = start;
    wide.pos.z = -2 * U + BodyMotion::DEFAULT.half_width;
    assert!(falls(&BodyMotion::DEFAULT, wide, u8::MAX));
    let mut dead = start;
    dead.abilities.inert = true;
    assert!(falls(&CLIMBER, dead, MoveInput::CLING));
    let flies = hold(
        &CLIMBER,
        can_fly(start),
        (0, MoveInput::FLY | JUMP),
        3,
        &world,
    );
    assert!(flies.movement.flying() && !flies.movement.clinging());
}

/// On the ground it walks past a wall: only JUMP takes hold of it.
#[test]
fn on_its_feet_it_does_not_hold_the_wall_beside_it() {
    let world = walls();
    let stands = hold(&CLIMBER, beside(0), (0, NONE), 5, &world);
    assert!(stands.movement.on_ground && !stands.movement.clinging());
    let sneaks = hold(&CLIMBER, beside(0), (0, SNEAK), 5, &world);
    assert!(sneaks.movement.on_ground && !sneaks.movement.clinging());
}

/// From a wall to what is over it by turning away, and back with SNEAK.
#[test]
fn it_goes_from_a_wall_to_a_ceiling_and_back() {
    let mut world = walls();
    for y in 3..6 {
        world.set_block(BlockPos::new(0, y, -3), STONE);
    }
    let top = 6 * U - CLIMBER.height;
    let up = hold(&CLIMBER, beside(4 * U), (0, JUMP), 60, &world);
    assert!(up.movement.clinging() && !up.movement.under());
    assert_eq!(up.pos.y, top);
    let away = hold(&CLIMBER, up, (SOUTH, FORWARD), 10, &world);
    assert!(away.movement.under() && away.movement.clinging());
    assert_eq!(away.pos.y, top);
    assert_eq!(away.pos.z - up.pos.z, 10 * CLING_SPEED);
    let rests = hold(&CLIMBER, away, (SOUTH, NONE), 1, &world);
    assert_eq!(
        hold(&CLIMBER, rests, (SOUTH, NONE), 100, &world),
        rests,
        "it hangs"
    );
    let back = hold(&CLIMBER, away, (0, FORWARD), 20, &world);
    assert!(back.movement.under(), "it stays under it against the wall");
    let down = hold(&CLIMBER, back, (0, SNEAK), 5, &world);
    assert!(down.movement.clinging() && !down.movement.under());
    assert_eq!(down.pos.y, top - 5 * CLING_SPEED);
    // SNEAK away from any wall lets go.
    let falls = hold(&CLIMBER, away, (SOUTH, SNEAK), 5, &world);
    assert!(!falls.movement.clinging() && falls.vel.y < 0);
}

/// What held it is taken away: it falls. And what it needs is not loaded: it waits.
#[test]
fn it_falls_when_nothing_is_left_and_waits_for_what_is_not_loaded() {
    let mut world = walls();
    let held = hold(&CLIMBER, beside(U), (0, NONE), 3, &world);
    assert!(held.movement.clinging());
    for y in 0..3 {
        world.set_block(BlockPos::new(0, y, -3), BlockId::AIR);
    }
    let falls = hold(&CLIMBER, held, (0, NONE), 5, &world);
    assert!(!falls.movement.clinging() && falls.pos.y < held.pos.y);
    let edge = PlayerState {
        pos: SubBlockPos::new(U / 2, U, -32 * U + U / 4),
        movement: MoveState::default(),
        ..standing()
    };
    let waits = hold(&CLIMBER, edge, (0, NONE), 5, &world);
    assert_eq!((waits.pos, waits.vel), (edge.pos, SubBlockPos::default()));
}

/// It is drawn against what it was a little away from.
#[test]
fn it_closes_the_last_gap() {
    let world = walls();
    let mut near = beside(U);
    near.pos.z += CLING_REACH - 1;
    let held = hold(&CLIMBER, near, (0, NONE), 1, &world);
    assert_eq!(held.pos, beside(U).pos);
    near.pos.z += 2;
    assert!(
        !hold(&CLIMBER, near, (0, NONE), 1, &world)
            .movement
            .clinging()
    );
}
