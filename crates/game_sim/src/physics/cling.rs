//! Holding on to solid blocks: a body that can climbs their sides, goes along them and under them, and
//! stays there at rest (ADR 0097's amendment on climbing). No block says it: any that stops the body
//! holds it, unlike a climbable one, which anybody climbs from inside its cell (ADR 0051).
//!
//! Asked for with [`MoveInput::CLING`] by a body that has [`Modes::CLING`], which no body has unless its
//! file says so. What is held is found again at each tick, by a short push: the **side** in front of
//! the body, the way of its yaw brought to the nearest quarter turn, or what is just **over** it. So
//! nothing is remembered but that it held on ([`MoveState::clinging`], [`MoveState::under`]), and a
//! block taken away lets it go.

use game_protocol::MoveInput;
use game_voxel::{BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};

use crate::VoxelWorld;
use crate::physics::body::{BodyMotion, Posture};
use crate::physics::collision::{Collide, move_aabb};
use crate::physics::player::{
    INV_SQRT_2, MoveState, PlayerState, in_posture, mul_q16, wish_direction,
};

/// How near a body must be to what it takes hold of, and how hard it holds on: it is pushed as far
/// toward it at each tick, so that it follows what is a little farther, and goes over an edge.
pub const CLING_REACH: i32 = SUB_BLOCK_UNITS / 8;
/// The engine's own body's speed while it holds on, units/tick: 2.5 blocks per second.
pub(crate) const CLING_SPEED: i32 = 341;
/// The same with SPRINT: 1.6 times it.
pub(crate) const CLING_SPRINT: i32 = 546;

/// What a body holds on to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hold {
    /// The side of a block, the way of these steps on X and Z: one is 0, the other 1 or -1.
    Side(i32, i32),
    /// What is over it.
    Under,
}

/// What a tick asked to hold on comes to.
pub(super) enum Clung {
    /// Nothing is there to hold: it moves as any body.
    Nothing,
    /// A cell it needs is not loaded: it stays where it is.
    Frozen,
    Moved(PlayerState),
}

/// The tick of a body that asks to hold on. `state` is it before the tick, `next` the same with the
/// buttons and the modes of this one, and `input` is what the body may do of what was asked.
///
/// - It takes hold of the side it faces with JUMP or SNEAK, or keeps the one it has; else of what is
///   over it, unless it holds SNEAK. One that stands on the ground takes hold only with JUMP.
/// - On a side, JUMP goes up, SNEAK down, RIGHT and LEFT along it. Past the top, its push takes it
///   over the edge, where it holds nothing any more.
/// - Under something it goes the way of its yaw as on the ground, and takes the side it comes to with
///   SNEAK. From a side to what is over it, it turns away from the side.
/// - It goes at its own speed ([`crate::ClingMotion`]) at once, and neither falls nor is moved by
///   blocks or fluids. Going down onto the ground, it lets go.
pub(super) fn cling(
    state: &PlayerState,
    mut next: PlayerState,
    whole: &BodyMotion,
    input: MoveInput,
    world: &VoxelWorld,
    registry: &BlockRegistry,
) -> Clung {
    let held = |button: u8| input.buttons & button != 0;
    let sign = |plus: u8, minus: u8| i32::from(held(plus)) - i32::from(held(minus));
    let (jump, sneak) = (held(MoveInput::JUMP), held(MoveInput::SNEAK));
    if state.movement.on_ground && !jump {
        return Clung::Nothing;
    }
    next.posture = in_posture(whole, state, Posture::Standing, world, registry);
    let body = whole.held(next.posture);
    let start = body.aabb(state.pos);
    let touch = |by: SubBlockPos| move_aabb(world, registry, start, by, Collide::Blocks);

    let (x, z) = faced_side(input.yaw);
    let side = touch(SubBlockPos::new(x * CLING_REACH, 0, z * CLING_REACH));
    let over = touch(SubBlockPos::new(0, CLING_REACH, 0));
    if side.frozen || over.frozen {
        return Clung::Frozen;
    }
    let was_on_a_side = state.movement.clinging() && !state.movement.under();
    let beside = side.hit_x || side.hit_z;
    let hold = if beside && (was_on_a_side || jump || sneak) {
        Hold::Side(x, z)
    } else if over.hit_y && !sneak {
        Hold::Under
    } else if beside {
        Hold::Side(x, z)
    } else {
        return Clung::Nothing;
    };

    let speed = if held(MoveInput::SPRINT) {
        body.cling.sprint
    } else {
        body.cling.speed
    };
    // Its own way, then the push that holds it.
    let (own, push) = match hold {
        Hold::Side(x, z) => {
            let up = sign(MoveInput::JUMP, MoveInput::SNEAK);
            let along = sign(MoveInput::RIGHT, MoveInput::LEFT);
            let speed = if up != 0 && along != 0 {
                mul_q16(speed, INV_SQRT_2)
            } else {
                speed
            };
            // The right of (x, z) is (-z, x).
            let own = SubBlockPos::new(-z * along * speed, up * speed, x * along * speed);
            (own, SubBlockPos::new(x * CLING_REACH, 0, z * CLING_REACH))
        }
        Hold::Under => {
            let (x, z) = wish_direction(input.yaw, input.buttons);
            let own = SubBlockPos::new(mul_q16(speed, x), 0, mul_q16(speed, z));
            (own, SubBlockPos::new(0, CLING_REACH, 0))
        }
    };
    let result = touch(plus(own, push));
    if result.frozen {
        return Clung::Frozen;
    }
    next.pos = plus(state.pos, result.moved);
    // The push is not its velocity: past an edge it would throw it.
    next.vel = SubBlockPos::new(
        if result.hit_x { 0 } else { own.x },
        if result.hit_y { 0 } else { own.y },
        if result.hit_z { 0 } else { own.z },
    );
    let on_ground = result.hit_y && own.y < 0;
    next.movement = MoveState {
        on_ground,
        coyote_ticks: 0,
        jump_buffer_ticks: 0,
        jumping: false,
        ..next.movement
    };
    if !on_ground {
        next.movement.prev_modes |= match hold {
            Hold::Side(..) => MoveInput::CLING,
            Hold::Under => MoveInput::CLING | MoveState::UNDER,
        };
    }
    Clung::Moved(next)
}

const fn plus(a: SubBlockPos, b: SubBlockPos) -> SubBlockPos {
    SubBlockPos::new(a.x + b.x, a.y + b.y, a.z + b.z)
}

/// The step on X and Z toward the side that a body of `yaw` holds on to: its heading to the nearest quarter
/// turn, north being -Z and a quarter turn further -X.
pub const fn faced_side(yaw: u16) -> (i32, i32) {
    match yaw.wrapping_add(1 << 13) >> 14 {
        0 => (0, -1),
        1 => (-1, 0),
        2 => (0, 1),
        _ => (1, 0),
    }
}
