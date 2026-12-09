//! Player movement for one tick, as a pure function (ADR 0008), testable without an `App`. The
//! ECS wrapper is in `movement.rs`.
//!
//! Units: lengths in 1/4096 of a block (`SubBlockPos`), velocities in 1/4096 of a block **per
//! tick**, factors in Q16 (65 536 = 1.0). Every constant is per tick at [`crate::TICK_HZ`] = 30:
//! changing the tick rate means re-deriving all of them.
//!
//! Derivation (see `reports/Boucle jouable voxel locale.md`): Minecraft values at 20 Hz,
//! converted to 30 Hz (a per-tick factor `d` becomes `d^(20/30)`, an acceleration in
//! blocks/tick² is multiplied by `(20/30)²`), except the jump, which is derived from the target
//! feel (height `h` = 1.25 block, apex after `t` = 0.30 s: `g = 2h/t²`, `v0 = 2h/t`).
//!
//! Fly mode (ADR 0026): with `MoveInput::FLY` held **and** the server-granted
//! [`MoveAbilities::fly`], gravity is off, JUMP moves up and SNEAK down; collisions stay on.

use bevy::prelude::Component;
use game_protocol::MoveInput;
use game_voxel::{Aabb, BlockRegistry, SubBlockPos};
use serde::{Deserialize, Serialize};

use crate::VoxelWorld;
use crate::physics::collision::move_aabb;
use crate::physics::trig::{Q16_ONE, cos_q16, sin_q16};

/// Half of the player box width on X and Z: 0.6 block wide = 2457.6 units, rounded to 2458.
pub const PLAYER_HALF_WIDTH: i32 = 1229;
/// Player box height: 1.8 block = 7372.8 units, rounded to 7373.
pub const PLAYER_HEIGHT: i32 = 7373;

/// Horizontal velocity kept per tick on the ground, Q16: `(0.6 × 0.91)^(2/3)` = 0.6680.
pub const GROUND_MOMENTUM: i32 = 43_780;
/// Horizontal velocity kept per tick in the air, Q16: `0.91^(2/3)` = 0.9391.
pub const AIR_MOMENTUM: i32 = 61_542;
/// Vertical velocity kept per tick, Q16: `0.98^(2/3)` = 0.9866.
pub const VERTICAL_DRAG: i32 = 64_659;
/// Ground acceleration while walking: `top × (1 − momentum)` = 589 × 0.332, top speed ≈ 588
/// units/tick = 4.31 m/s (Minecraft walk: 4.317 m/s).
pub const WALK_ACCEL: i32 = 196;
/// Ground acceleration while sprinting: top speed ≈ 763 units/tick = 5.59 m/s (Minecraft: 5.61).
pub const SPRINT_ACCEL: i32 = 254;
/// Ground acceleration while sneaking: 0.3 × walk, top speed ≈ 175 units/tick = 1.28 m/s.
pub const SNEAK_ACCEL: i32 = 59;
/// Air control: Minecraft 0.02 block/tick² × (20/30)² = 0.0089 block = 36 units. Its top speed
/// (≈ 535 units/tick) is close to walking speed, so a jump keeps the run's momentum.
pub const AIR_ACCEL: i32 = 36;
/// Gravity, units/tick²: `2h/t²` = 27.8 m/s² = 0.0309 block/tick². Applied every tick, also on
/// the ground, so the floor contact is detected every tick.
pub const GRAVITY: i32 = 126;
/// Vertical velocity set by a jump: `2h/t` = 8.33 m/s = 0.2778 block/tick. With discrete
/// integration and [`VERTICAL_DRAG`], the real apex is ≈ 1.29 block (tested), not 1.25.
pub const JUMP_VELOCITY: i32 = 1138;
/// Maximum fall speed, units/tick: 2 blocks/tick = 60 m/s. Drag alone would settle near 2.3.
/// Bounds the swept volume of `move_aabb` and keeps every product far from overflow.
pub const TERMINAL_FALL_SPEED: i32 = 2 * game_voxel::SUB_BLOCK_UNITS;
/// A velocity component whose magnitude drops below this after drag becomes 0, like
/// Minecraft's 0.003 block/tick at 20 Hz (× 20/30 × 4096 ≈ 8 units/tick).
pub const VELOCITY_EPSILON: i32 = 8;
/// Ticks after leaving the ground during which a jump is still accepted (100 ms).
pub const COYOTE_TICKS: u8 = 3;
/// Ticks a jump press is remembered while it cannot be performed, press tick included (133 ms).
pub const JUMP_BUFFER_TICKS: u8 = 4;
/// `1/√2` in Q16: a diagonal wish direction is not longer than a straight one.
pub const INV_SQRT_2: i32 = 46_341;

/// Velocity kept per tick while flying, on every axis, Q16: 0.8. Snappier than Minecraft's
/// flight (0.91 at 20 Hz): a top speed `a / (1 − 0.8)` = 5 × the acceleration, reached at 90 %
/// in about 10 ticks (0.34 s), and a stop in about as long.
pub const FLY_MOMENTUM: i32 = 52_429;
/// Horizontal acceleration while flying: top speed ≈ 1490 units/tick = 10.9 m/s (Minecraft
/// flight: 10.9 m/s), about twice the sprint.
pub const FLY_ACCEL: i32 = 298;
/// Horizontal acceleration while flying and sprinting: top speed ≈ 2980 units/tick = 21.8 m/s
/// (Minecraft sprint flight: 21.6 m/s). Below 1 block per tick, and every product stays far
/// from overflow.
pub const FLY_SPRINT_ACCEL: i32 = 596;
/// Vertical acceleration while flying (JUMP up, SNEAK down): top speed ≈ 1025 units/tick =
/// 7.5 m/s. SPRINT does not change it.
pub const FLY_VERTICAL_ACCEL: i32 = 205;

/// What the server allows this player's movement to do (ADR 0026). Granted by the server
/// only (never from a client message), replicated to every client and predicted by its owner,
/// so prediction and replay read the same value as the server. A change at tick T costs the
/// owner one rollback.
///
/// Wire format: postcard, field order is part of the protocol. A new ability (noclip) is a new
/// field at the end and a protocol bump.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct MoveAbilities {
    /// May fly: `MoveInput::FLY` is honoured. Without it the bit is cleared before use.
    pub fly: bool,
}

/// Movement state besides position and velocity. Everything that influences the next tick
/// lives here (never in a `Local` or a timer), so a rollback restores it: it is replicated and
/// predicted along with `SimPos` and `SimVel`.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct MoveState {
    /// The last tick ended standing on a block.
    pub on_ground: bool,
    /// Remaining airborne ticks during which a jump is still accepted (coyote time).
    pub coyote_ticks: u8,
    /// Remaining ticks during which a buffered jump press can still trigger a jump.
    pub jump_buffer_ticks: u8,
    /// Buttons of the previous tick, to detect the jump press edge. Masked: `FLY` is kept only
    /// if the abilities allowed it, so it also tells whether the last tick flew
    /// ([`MoveState::flying`]).
    pub prev_buttons: u8,
}

impl MoveState {
    /// The last simulated tick was flying: `MoveInput::FLY` held and allowed by
    /// [`MoveAbilities`] (ADR 0026). Read from [`MoveState::prev_buttons`], so it replicates
    /// with no extra field.
    pub const fn flying(&self) -> bool {
        self.prev_buttons & MoveInput::FLY != 0
    }
}

/// Full simulated state of one player.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub struct PlayerState {
    /// Feet position: center of the bottom face of the box.
    pub pos: SubBlockPos,
    /// Velocity, units per tick.
    pub vel: SubBlockPos,
    pub movement: MoveState,
    /// Read only: what the server allows (fly mode).
    pub abilities: MoveAbilities,
}

/// The player box standing at `feet`.
pub const fn player_aabb(feet: SubBlockPos) -> Aabb {
    Aabb::from_feet(feet, PLAYER_HALF_WIDTH, PLAYER_HEIGHT)
}

/// Advances `state` by one tick with `input`.
///
/// Rules:
/// - opposite buttons cancel out (FORWARD + BACK = no forward movement); SNEAK wins over SPRINT;
/// - `MoveInput::FLY` is cleared unless `state.abilities.fly`: without the capability, the bit
///   changes nothing at all (ADR 0026);
/// - flying (FLY held and allowed): no gravity, JUMP moves up and SNEAK down (both cancel),
///   SPRINT speeds up the horizontal motion only, SNEAK does not slow it; no jump, and the jump
///   buffer and coyote time are cleared; landing does not leave flight;
/// - walking: the jump triggers on the press edge (JUMP now, not on the previous tick), possibly
///   buffered for [`JUMP_BUFFER_TICKS`], if the player is on the ground or left it less than
///   [`COYOTE_TICKS`] ago; holding JUMP never jumps again;
/// - if the move touches an unloaded chunk, the player freezes: position and movement state
///   unchanged, velocity zeroed, so the next tick's input decides (it can move away from the
///   missing chunk at once); the world's border is a wall, never a freeze (see [`move_aabb`]);
/// - collisions follow the `SOLID` flag of `registry` (see [`move_aabb`]), flying or not.
pub fn step_player(
    state: &mut PlayerState,
    input: MoveInput,
    world: &VoxelWorld,
    registry: &BlockRegistry,
) {
    let mut next = *state;
    let mut buttons = input.buttons & MoveInput::ALL_BUTTONS;
    if !next.abilities.fly {
        buttons &= !MoveInput::FLY;
    }
    let held = |button: u8| buttons & button != 0;
    let flying = held(MoveInput::FLY);

    // Jump edge and timers.
    let jump_pressed_now =
        held(MoveInput::JUMP) && next.movement.prev_buttons & MoveInput::JUMP == 0;
    next.movement.prev_buttons = buttons;
    let (wish_x, wish_z) = wish_direction(input.yaw, buttons);
    if flying {
        // A jump buffered or allowed before taking off must not fire after landing.
        next.movement.jump_buffer_ticks = 0;
        next.movement.coyote_ticks = 0;
        let accel = if held(MoveInput::SPRINT) {
            FLY_SPRINT_ACCEL
        } else {
            FLY_ACCEL
        };
        let vertical = i32::from(held(MoveInput::JUMP)) - i32::from(held(MoveInput::SNEAK));
        next.vel.x = damp(next.vel.x, FLY_MOMENTUM) + mul_q16(accel, wish_x);
        next.vel.z = damp(next.vel.z, FLY_MOMENTUM) + mul_q16(accel, wish_z);
        next.vel.y = damp(next.vel.y, FLY_MOMENTUM) + vertical * FLY_VERTICAL_ACCEL;
    } else {
        walk(&mut next, wish_x, wish_z, held, jump_pressed_now);
    }

    // Collision.
    let result = move_aabb(world, registry, player_aabb(next.pos), next.vel);
    if result.frozen {
        // Not the velocity computed towards the missing chunk: kept, it would push the player
        // into it at every tick, so it could not turn back until the chunk arrives.
        state.vel = SubBlockPos::default();
        return;
    }
    next.pos = SubBlockPos::new(
        next.pos.x + result.moved.x,
        next.pos.y + result.moved.y,
        next.pos.z + result.moved.z,
    );
    if result.hit_x {
        next.vel.x = 0;
    }
    if result.hit_z {
        next.vel.z = 0;
    }
    next.movement.on_ground = result.hit_y && next.vel.y < 0;
    if result.hit_y {
        next.vel.y = 0;
    }
    if next.movement.on_ground {
        next.movement.coyote_ticks = COYOTE_TICKS;
    }
    *state = next;
}

/// The walking velocity update of [`step_player`]: ground or air control, then the jump (edge,
/// buffer, coyote time) or drag and gravity.
fn walk(
    next: &mut PlayerState,
    wish_x: i32,
    wish_z: i32,
    held: impl Fn(u8) -> bool,
    jump_pressed_now: bool,
) {
    if jump_pressed_now {
        next.movement.jump_buffer_ticks = JUMP_BUFFER_TICKS;
    }
    let was_on_ground = next.movement.on_ground;
    let can_jump = was_on_ground || next.movement.coyote_ticks > 0;
    if !was_on_ground {
        next.movement.coyote_ticks = next.movement.coyote_ticks.saturating_sub(1);
    }

    // Horizontal: keep part of the velocity, then accelerate towards the wish direction.
    let (momentum, accel) = if !was_on_ground {
        (AIR_MOMENTUM, AIR_ACCEL)
    } else if held(MoveInput::SNEAK) {
        (GROUND_MOMENTUM, SNEAK_ACCEL)
    } else if held(MoveInput::SPRINT) {
        (GROUND_MOMENTUM, SPRINT_ACCEL)
    } else {
        (GROUND_MOMENTUM, WALK_ACCEL)
    };
    next.vel.x = damp(next.vel.x, momentum) + mul_q16(accel, wish_x);
    next.vel.z = damp(next.vel.z, momentum) + mul_q16(accel, wish_z);

    // Vertical: jump, or drag + gravity.
    if next.movement.jump_buffer_ticks > 0 && can_jump {
        next.vel.y = JUMP_VELOCITY;
        next.movement.jump_buffer_ticks = 0;
        next.movement.coyote_ticks = 0;
    } else {
        next.movement.jump_buffer_ticks = next.movement.jump_buffer_ticks.saturating_sub(1);
        next.vel.y = (damp(next.vel.y, VERTICAL_DRAG) - GRAVITY).max(-TERMINAL_FALL_SPEED);
    }
}

/// Wish direction `(x, z)` in Q16 (length ≈ 1.0, or 0), from the movement buttons, turned by
/// `yaw`. Yaw 0 faces −Z, a quarter turn faces −X (see `MoveInput::yaw`).
fn wish_direction(yaw: u16, buttons: u8) -> (i32, i32) {
    let axis =
        |plus: u8, minus: u8| i32::from(buttons & plus != 0) - i32::from(buttons & minus != 0);
    let forward = axis(MoveInput::FORWARD, MoveInput::BACK);
    let right = axis(MoveInput::RIGHT, MoveInput::LEFT);
    let (sin, cos) = (sin_q16(yaw), cos_q16(yaw));
    // Forward vector (-sin, -cos), right vector (cos, -sin): rotation of −Z and +X around +Y.
    let mut x = -forward * sin + right * cos;
    let mut z = -forward * cos - right * sin;
    if forward != 0 && right != 0 {
        x = mul_q16(x, INV_SQRT_2);
        z = mul_q16(z, INV_SQRT_2);
    }
    (x, z)
}

/// `value × factor` with `factor` in Q16, rounded towards zero (so the sign does not change
/// the magnitude). The product is computed in `i64`, and the result saturates instead of
/// wrapping (unreachable with the bounded velocities and factors ≤ 1.0 used here).
fn mul_q16(value: i32, factor: i32) -> i32 {
    let product = i64::from(value) * i64::from(factor) / i64::from(Q16_ONE);
    i32::try_from(product).unwrap_or(if product < 0 { i32::MIN } else { i32::MAX })
}

/// Applies a drag `factor` (Q16) to a velocity component, on its magnitude: `>> 16` on a
/// negative value rounds towards −∞, so −1 would stay −1 forever. Below [`VELOCITY_EPSILON`]
/// the component snaps to 0.
fn damp(v: i32, factor: i32) -> i32 {
    let damped = mul_q16(v, factor);
    if damped.abs() < VELOCITY_EPSILON {
        0
    } else {
        damped
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};

    use super::*;
    use crate::test_app::{STONE, test_registry};

    const U: i32 = SUB_BLOCK_UNITS;
    const NONE: u8 = 0;

    /// `step_player` with the test registry.
    fn step_player(state: &mut PlayerState, input: MoveInput, world: &VoxelWorld) {
        super::step_player(state, input, world, test_registry());
    }

    /// Chunks `-1..=0` on every axis loaded, stone floor with its top face at `y = 0`.
    pub(crate) fn floor_world() -> VoxelWorld {
        let mut world = VoxelWorld::default();
        for y in -1..=0 {
            for z in -1..=0 {
                for x in -1..=0 {
                    world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
                }
            }
        }
        for z in -32..32 {
            for x in -32..32 {
                world.set_block(BlockPos::new(x, -1, z), STONE);
            }
        }
        world
    }

    pub(crate) fn input(yaw: u16, buttons: u8) -> MoveInput {
        MoveInput { yaw, buttons }
    }

    /// A player standing still on the floor at the origin, already settled.
    pub(crate) fn standing() -> PlayerState {
        PlayerState {
            pos: SubBlockPos::new(0, 0, 0),
            vel: SubBlockPos::default(),
            movement: MoveState {
                on_ground: true,
                coyote_ticks: COYOTE_TICKS,
                ..MoveState::default()
            },
            abilities: MoveAbilities::default(),
        }
    }

    fn horizontal_speed_sq(s: &PlayerState) -> i64 {
        i64::from(s.vel.x).pow(2) + i64::from(s.vel.z).pow(2)
    }

    #[test]
    fn standing_player_stays_on_ground() {
        let world = floor_world();
        let mut s = standing();
        for _ in 0..30 {
            step_player(&mut s, input(0, NONE), &world);
            assert_eq!(s, standing());
        }
    }

    #[test]
    fn reaches_walk_top_speed_in_about_a_sixth_of_a_second() {
        let world = floor_world();
        let mut s = standing();
        let mut speeds = Vec::new();
        for _ in 0..20 {
            step_player(&mut s, input(0, MoveInput::FORWARD), &world);
            speeds.push(-s.vel.z);
        }
        assert_eq!(s.vel.x, 0, "yaw 0 walks along -Z only");
        let top = speeds[19];
        assert!((585..=592).contains(&top), "top speed {top} ≈ 4.32 m/s");
        // 5 ticks = 0.167 s: at least 85 % of the top speed (time constant ≈ 1/12 s).
        assert!(speeds[4] * 100 >= top * 85, "{speeds:?}");
        assert!(s.movement.on_ground);
    }

    #[test]
    fn sprint_is_faster_and_sneak_wins_over_sprint() {
        let world = floor_world();
        let run = |buttons: u8| {
            let mut s = standing();
            for _ in 0..30 {
                step_player(&mut s, input(0, buttons), &world);
            }
            -s.vel.z
        };
        let walk = run(MoveInput::FORWARD);
        let sprint = run(MoveInput::FORWARD | MoveInput::SPRINT);
        let sneak = run(MoveInput::FORWARD | MoveInput::SNEAK);
        let both = run(MoveInput::FORWARD | MoveInput::SPRINT | MoveInput::SNEAK);
        assert!((760..=766).contains(&sprint), "sprint {sprint}");
        assert!(sneak < walk / 3 + 5, "sneak {sneak}");
        assert_eq!(both, sneak);
    }

    #[test]
    fn opposite_buttons_cancel_and_fly_without_the_ability_is_ignored() {
        let world = floor_world();
        let all_dirs = MoveInput::FORWARD | MoveInput::BACK | MoveInput::LEFT | MoveInput::RIGHT;
        for buttons in [
            all_dirs,
            MoveInput::FORWARD | MoveInput::BACK,
            MoveInput::FLY,
        ] {
            let mut s = standing();
            step_player(&mut s, input(1234, buttons), &world);
            assert_eq!(s.vel, SubBlockPos::default(), "buttons {buttons:#010b}");
        }
        // Toggling FLY without the ability must not create a jump edge either.
        let mut s = standing();
        step_player(&mut s, input(0, MoveInput::JUMP), &world);
        let mut t = s;
        step_player(&mut s, input(0, MoveInput::JUMP), &world);
        step_player(&mut t, input(0, MoveInput::JUMP | MoveInput::FLY), &world);
        assert_eq!(s, t);
        assert!(!t.movement.flying());
    }

    #[test]
    fn yaw_turns_the_wish_direction() {
        // A quarter turn faces −X; right of −X is −Z.
        assert_eq!(wish_direction(0x4000, MoveInput::FORWARD), (-Q16_ONE, 0));
        assert_eq!(wish_direction(0x4000, MoveInput::RIGHT), (0, -Q16_ONE));
        assert_eq!(wish_direction(0, MoveInput::RIGHT), (Q16_ONE, 0));
        assert_eq!(wish_direction(0x8000, MoveInput::FORWARD), (0, Q16_ONE));
    }

    #[test]
    fn diagonal_is_not_faster() {
        let world = floor_world();
        let run = |yaw: u16, buttons: u8| {
            let mut s = standing();
            for _ in 0..30 {
                step_player(&mut s, input(yaw, buttons), &world);
            }
            horizontal_speed_sq(&s)
        };
        let straight = run(0, MoveInput::FORWARD);
        for yaw in [0, 3000, 0x4000, 50_000] {
            let diagonal = run(yaw, MoveInput::FORWARD | MoveInput::RIGHT);
            assert!(diagonal <= straight, "yaw {yaw}: {diagonal} > {straight}");
            assert!(diagonal * 100 >= straight * 98, "yaw {yaw}: too slow");
        }
    }

    /// Jumps from the floor and returns the highest feet height reached, in units.
    fn jump_apex(world: &VoxelWorld) -> i32 {
        let mut s = standing();
        let mut apex = 0;
        step_player(&mut s, input(0, MoveInput::JUMP), world);
        for _ in 0..60 {
            apex = apex.max(s.pos.y);
            step_player(&mut s, input(0, MoveInput::JUMP), world);
        }
        assert!(s.movement.on_ground && s.pos.y == 0, "landed back");
        apex
    }

    #[test]
    fn discrete_jump_apex_is_between_one_and_two_blocks() {
        let apex = jump_apex(&floor_world());
        // Not the continuous 1.25: semi-implicit Euler with drag gives ≈ 1.29 block.
        assert!(apex > U + U / 10 && apex < 2 * U, "apex {apex}");
    }

    #[test]
    fn jump_clears_a_one_block_step() {
        let mut world = floor_world();
        for z in -32..-2 {
            for x in -32..32 {
                world.set_block(BlockPos::new(x, 0, z), STONE); // step face at z = -2
            }
        }
        let mut s = standing();
        let mut jumped = false;
        for _ in 0..60 {
            // Walk forward (−Z); jump once the wall stops the player.
            let buttons = if s.vel.z == 0 && s.pos.z < 0 && !jumped {
                jumped = true;
                MoveInput::FORWARD | MoveInput::JUMP
            } else {
                MoveInput::FORWARD
            };
            step_player(&mut s, input(0, buttons), &world);
        }
        assert!(jumped);
        assert_eq!(s.pos.y, U, "standing on top of the step");
        assert!(s.pos.z < -2 * U - PLAYER_HALF_WIDTH);
    }

    #[test]
    fn negative_velocity_decays_to_exactly_zero() {
        let world = floor_world();
        let mut s = standing();
        s.vel = SubBlockPos::new(-700, 0, -1);
        for _ in 0..30 {
            step_player(&mut s, input(0, NONE), &world);
        }
        assert_eq!(s.vel, SubBlockPos::default());
        // And the helper itself is symmetric.
        for v in 1..2000 {
            assert_eq!(damp(-v, GROUND_MOMENTUM), -damp(v, GROUND_MOMENTUM));
        }
        assert_eq!(damp(-1, GROUND_MOMENTUM), 0);
    }

    #[test]
    fn held_jump_does_not_jump_again() {
        let world = floor_world();
        let mut s = standing();
        let mut jumps = 0;
        for _ in 0..120 {
            let before = s.vel.y;
            step_player(&mut s, input(0, MoveInput::JUMP), &world);
            if s.vel.y > before.max(0) {
                jumps += 1;
            }
        }
        assert_eq!(jumps, 1);
        assert!(s.movement.on_ground);
    }

    /// Walks off a ledge (floor only on z >= 0, player walking towards −Z) and presses jump on
    /// the `airborne`-th tick that starts in the air. Returns whether it jumped.
    fn ledge_jump(airborne: u32) -> bool {
        let mut world = floor_world();
        for z in -32..0 {
            for x in -32..32 {
                world.set_block(BlockPos::new(x, -1, z), BlockId::AIR);
            }
        }
        let mut s = standing();
        s.pos.z = -PLAYER_HALF_WIDTH + 1; // back edge of the box just on the ledge
        while s.movement.on_ground {
            step_player(&mut s, input(0, MoveInput::FORWARD), &world);
        }
        for _ in 1..airborne {
            step_player(&mut s, input(0, MoveInput::FORWARD), &world);
        }
        step_player(
            &mut s,
            input(0, MoveInput::FORWARD | MoveInput::JUMP),
            &world,
        );
        s.vel.y == JUMP_VELOCITY
    }

    #[test]
    fn coyote_time_allows_a_late_jump_for_three_ticks() {
        for airborne in 1..=u32::from(COYOTE_TICKS) {
            assert!(
                ledge_jump(airborne),
                "jump {airborne} ticks after the ledge"
            );
        }
        assert!(!ledge_jump(u32::from(COYOTE_TICKS) + 1));
    }

    /// Drops the player from 3 blocks and presses jump `early` ticks before the tick at which
    /// a jump becomes possible (the first tick after landing). Returns whether it jumped.
    fn buffered_jump(early: u32) -> bool {
        let world = floor_world();
        let mut s = standing();
        s.pos.y = 3 * U;
        s.movement = MoveState::default();
        // Find the landing tick without pressing anything.
        let mut probe = s;
        let mut fall_ticks = 0;
        while !probe.movement.on_ground {
            step_player(&mut probe, input(0, NONE), &world);
            fall_ticks += 1;
        }
        // Tick index `fall_ticks` (0-based) is the first one starting on the ground.
        let press_at = fall_ticks - early;
        for tick in 0..=fall_ticks + 1 {
            let buttons = if tick == press_at {
                MoveInput::JUMP
            } else {
                NONE
            };
            step_player(&mut s, input(0, buttons), &world);
            if s.vel.y == JUMP_VELOCITY {
                return true;
            }
        }
        false
    }

    #[test]
    fn jump_buffer_remembers_a_press_for_four_ticks() {
        for early in 0..u32::from(JUMP_BUFFER_TICKS) {
            assert!(buffered_jump(early), "pressed {early} ticks early");
        }
        assert!(!buffered_jump(u32::from(JUMP_BUFFER_TICKS)));
    }

    #[test]
    fn frozen_in_unloaded_chunk_changes_nothing() {
        let mut world = floor_world();
        world.remove_chunk(ChunkPos::new(0, -1, 0));
        let mut s = standing();
        s.pos = SubBlockPos::new(U / 2, 0, U / 2);
        let before = s;
        // Gravity always probes the row below the feet, which is unknown here.
        for _ in 0..10 {
            step_player(&mut s, input(0, MoveInput::FORWARD), &world);
        }
        assert_eq!(s, before);
        // A jump only sweeps upwards through loaded cells: it is not frozen.
        step_player(&mut s, input(0, MoveInput::JUMP), &world);
        assert_eq!(s.vel.y, JUMP_VELOCITY);
    }

    /// A scripted input sequence: walks a square (a quarter turn every 2 s), jumps, sprints
    /// and strafes, sneaks.
    pub(crate) fn scripted_input(tick: u32) -> MoveInput {
        let yaw = ((tick / 60) % 4) as u16 * 0x4000;
        let mut buttons = MoveInput::FORWARD;
        if tick % 40 < 10 {
            buttons |= MoveInput::JUMP;
        }
        if tick % 70 > 50 {
            buttons |= MoveInput::SPRINT | MoveInput::LEFT;
        }
        if tick % 90 > 80 {
            buttons |= MoveInput::SNEAK;
        }
        input(yaw, buttons)
    }

    #[test]
    fn same_inputs_give_the_same_trajectory() {
        let world = floor_world();
        let run = || {
            let mut s = standing();
            let mut trajectory = Vec::new();
            for tick in 0..300 {
                step_player(&mut s, scripted_input(tick), &world);
                trajectory.push(s);
            }
            trajectory
        };
        let first = run();
        assert_eq!(first, run());
        // The script really moves and jumps.
        assert!(first.iter().any(|s| s.pos.y > U));
        assert!(first.iter().any(|s| s.pos.x.abs() > 4 * U));
    }
    // Fly mode (ADR 0026).

    const FLY: MoveInput = MoveInput {
        yaw: 0,
        buttons: MoveInput::FLY,
    };

    /// `s` with the fly ability.
    fn can_fly(mut s: PlayerState) -> PlayerState {
        s.abilities = MoveAbilities { fly: true };
        s
    }

    /// Runs `ticks` ticks of `buttons` (yaw 0) and returns the final state.
    fn run_buttons(mut s: PlayerState, buttons: u8, ticks: u32, world: &VoxelWorld) -> PlayerState {
        for _ in 0..ticks {
            step_player(&mut s, input(0, buttons), world);
        }
        s
    }

    #[test]
    fn flying_has_no_gravity() {
        let world = floor_world();
        let mut s = can_fly(standing());
        s.pos.y = 5 * U;
        s.movement = MoveState::default();
        for _ in 0..60 {
            step_player(&mut s, FLY, &world);
            assert_eq!(s.pos.y, 5 * U, "hovers");
            assert_eq!(s.vel, SubBlockPos::default());
            assert!(s.movement.flying());
        }
        // The same hover without the ability falls.
        let mut t = s;
        t.abilities = MoveAbilities::default();
        step_player(&mut t, FLY, &world);
        assert!(t.vel.y < 0 && !t.movement.flying());
    }

    #[test]
    fn jump_flies_up_sneak_flies_down_and_the_floor_stops_the_descent() {
        let world = floor_world();
        let up = run_buttons(
            can_fly(standing()),
            MoveInput::FLY | MoveInput::JUMP,
            30,
            &world,
        );
        assert!(
            (1020..=1030).contains(&up.vel.y),
            "vertical top {}",
            up.vel.y
        );
        assert!(
            up.pos.y > 6 * U,
            "about 7.5 blocks in one second: {}",
            up.pos.y
        );
        assert!(!up.movement.on_ground);
        assert_eq!(up.movement.jump_buffer_ticks, 0);

        // Both cancel: the upward speed decays to a hover.
        let both = run_buttons(
            up,
            MoveInput::FLY | MoveInput::JUMP | MoveInput::SNEAK,
            60,
            &world,
        );
        assert_eq!(both.vel.y, 0);

        let down = run_buttons(both, MoveInput::FLY | MoveInput::SNEAK, 120, &world);
        assert_eq!(down.pos.y, 0, "stopped by the floor");
        assert!(down.movement.on_ground, "pressing down into the floor");
        assert!(down.movement.flying(), "landing does not leave flight");
        assert_eq!(down.vel.y, 0);
    }

    #[test]
    fn fly_is_faster_than_sprint_and_sprint_flight_faster_still() {
        let world = floor_world();
        let top = |buttons: u8| {
            // From the +Z end of the loaded area: 60 ticks of sprint flight cover about 40
            // blocks towards -Z, all inside it (a frozen player has no velocity to measure).
            let mut s = can_fly(standing());
            s.pos = SubBlockPos::new(0, 2 * U, 28 * U);
            -run_buttons(s, buttons, 60, &world).vel.z
        };
        let fly = top(MoveInput::FLY | MoveInput::FORWARD);
        let fly_sprint = top(MoveInput::FLY | MoveInput::FORWARD | MoveInput::SPRINT);
        assert!((1485..=1495).contains(&fly), "fly {fly} ≈ 10.9 m/s");
        assert!(
            (2975..=2985).contains(&fly_sprint),
            "sprint flight {fly_sprint} ≈ 21.8 m/s"
        );
        let sprint = -run_buttons(
            standing(),
            MoveInput::FORWARD | MoveInput::SPRINT,
            60,
            &world,
        )
        .vel
        .z;
        assert!(fly > sprint && fly_sprint > fly);
        // While flying, SNEAK means down: it does not slow the horizontal motion (here it
        // pushes into the floor).
        let on_floor = |buttons: u8| -run_buttons(can_fly(standing()), buttons, 60, &world).vel.z;
        assert_eq!(
            on_floor(MoveInput::FLY | MoveInput::FORWARD | MoveInput::SNEAK),
            on_floor(MoveInput::FLY | MoveInput::FORWARD)
        );
    }

    #[test]
    fn flying_collides_with_ceilings_and_walls() {
        let mut world = floor_world();
        for z in -32..32 {
            for x in -32..32 {
                world.set_block(BlockPos::new(x, 4, z), STONE); // ceiling, bottom face at y = 4
            }
        }
        for y in 0..4 {
            for x in -32..32 {
                world.set_block(BlockPos::new(x, y, -4), STONE); // wall, face at z = -3
            }
        }
        let up = run_buttons(
            can_fly(standing()),
            MoveInput::FLY | MoveInput::JUMP,
            60,
            &world,
        );
        assert_eq!(up.pos.y, 4 * U - PLAYER_HEIGHT, "head against the ceiling");
        assert_eq!(up.vel.y, 0);

        let ahead = run_buttons(
            can_fly(standing()),
            MoveInput::FLY | MoveInput::FORWARD | MoveInput::SPRINT,
            60,
            &world,
        );
        assert_eq!(ahead.pos.z, -3 * U + PLAYER_HALF_WIDTH, "against the wall");
        assert_eq!(ahead.vel.z, 0);
    }

    #[test]
    fn leaving_flight_falls_and_lands_without_a_stale_jump() {
        let world = floor_world();
        // Jump, then start flying in the air with JUMP held: the buffered press is dropped.
        let mut s = can_fly(standing());
        step_player(&mut s, input(0, MoveInput::JUMP), &world);
        let s = run_buttons(s, MoveInput::FLY | MoveInput::JUMP, 20, &world);
        assert!(s.pos.y > 3 * U);
        assert_eq!(
            (s.movement.jump_buffer_ticks, s.movement.coyote_ticks),
            (0, 0)
        );
        // FLY released: gravity is back, the player lands and does not jump again.
        let landed = run_buttons(s, MoveInput::JUMP, 120, &world);
        assert_eq!(landed.pos.y, 0);
        assert!(landed.movement.on_ground && !landed.movement.flying());
        assert_eq!(landed.vel, SubBlockPos::default());
    }

    #[test]
    fn flying_into_an_unloaded_chunk_freezes() {
        let mut world = floor_world();
        world.remove_chunk(ChunkPos::new(0, 0, -1));
        let mut s = can_fly(standing());
        s.pos = SubBlockPos::new(U / 2, U, U / 2);
        let s = run_buttons(s, MoveInput::FLY | MoveInput::FORWARD, 30, &world);
        assert!(s.pos.z >= 0, "stopped before the unloaded chunk");
        assert_eq!(
            run_buttons(s, MoveInput::FLY | MoveInput::FORWARD, 5, &world),
            s
        );
    }

    /// The scripted walk with FLY toggled on and off, flying up then down.
    fn scripted_flight(tick: u32) -> MoveInput {
        let mut input = scripted_input(tick);
        if tick % 100 >= 30 {
            input.buttons |= MoveInput::FLY;
        }
        if tick % 100 >= 70 {
            input.buttons = (input.buttons & !MoveInput::JUMP) | MoveInput::SNEAK;
        }
        input
    }

    #[test]
    fn same_flight_inputs_give_the_same_trajectory() {
        let world = floor_world();
        let run = |abilities: MoveAbilities| {
            let mut s = standing();
            s.abilities = abilities;
            (0..300)
                .map(|tick| {
                    step_player(&mut s, scripted_flight(tick), &world);
                    s
                })
                .collect::<Vec<_>>()
        };
        let flying = run(MoveAbilities { fly: true });
        assert_eq!(flying, run(MoveAbilities { fly: true }));
        assert!(flying.iter().any(|s| s.movement.flying()));
        assert!(
            flying.iter().any(|s| s.pos.y > 2 * U),
            "flies higher than a jump"
        );
        // Without the ability, the very same inputs are the walk with FLY cleared.
        let walking = run(MoveAbilities::default());
        assert_ne!(walking, flying);
        let mut s = standing();
        for (tick, expected) in (0..300).zip(&walking) {
            let mut input = scripted_flight(tick);
            input.buttons &= !MoveInput::FLY;
            step_player(&mut s, input, &world);
            assert_eq!(&s, expected, "tick {tick}");
        }
    }

    proptest::proptest! {
        /// Without the ability, any input sequence gives exactly the trajectory of the same
        /// sequence with FLY cleared: a client setting the bit gains nothing.
        #[test]
        fn fly_bit_without_the_ability_changes_nothing(
            inputs in proptest::collection::vec(
                (proptest::num::u16::ANY, proptest::num::u8::ANY),
                1..120,
            ),
            start_y in 0..(8 * U),
        ) {
            let world = floor_world();
            let mut with_bit = standing();
            with_bit.pos.y = start_y;
            with_bit.movement = MoveState::default();
            let mut without = with_bit;
            for (yaw, buttons) in inputs {
                step_player(&mut with_bit, input(yaw, buttons | MoveInput::FLY), &world);
                step_player(&mut without, input(yaw, buttons & !MoveInput::FLY), &world);
                proptest::prop_assert_eq!(with_bit, without);
            }
        }

        /// With the ability, flight speeds stay bounded by the fly top speeds whatever the
        /// inputs: nothing builds up past the constants.
        #[test]
        fn flight_speed_is_bounded(
            inputs in proptest::collection::vec(
                (proptest::num::u16::ANY, proptest::num::u8::ANY),
                1..120,
            ),
        ) {
            let world = floor_world();
            let mut s = can_fly(standing());
            s.pos.y = 4 * U;
            for (yaw, buttons) in inputs {
                step_player(&mut s, input(yaw, buttons | MoveInput::FLY), &world);
                proptest::prop_assert!(horizontal_speed_sq(&s) <= 2990 * 2990, "{:?}", s.vel);
                proptest::prop_assert!(s.vel.y.abs() <= 1030, "{:?}", s.vel);
            }
        }
    }

    // World border and loaded-area edge (ADR 0026 amendment).

    /// Empty chunks at `chunk_x × chunk_y × (-1..=0)` in chunk units, with a stone floor at
    /// `floor_y` (block units) under every column, if any.
    fn chunks_world(chunk_xs: &[i32], chunk_ys: &[i32], floor_y: Option<i32>) -> VoxelWorld {
        let mut world = VoxelWorld::default();
        for &cy in chunk_ys {
            for cz in -1..=0 {
                for &cx in chunk_xs {
                    world.insert_chunk(ChunkPos::new(cx, cy, cz), ChunkStorage::default());
                }
            }
        }
        if let Some(y) = floor_y {
            for &cx in chunk_xs {
                for z in -32..32 {
                    for x in cx * 32..cx * 32 + 32 {
                        world.set_block(BlockPos::new(x, y, z), STONE);
                    }
                }
            }
        }
        world
    }

    #[test]
    fn flying_up_stops_at_the_world_ceiling_and_comes_back_down() {
        use game_voxel::WORLD_MAX_Y;
        // The highest chunk layer of the world; the one above is outside it, never loaded.
        let top = WORLD_MAX_Y / 32 - 1;
        let world = chunks_world(&[-1, 0], &[top], None);
        let mut s = can_fly(standing());
        s.pos = SubBlockPos::new(U / 2, (WORLD_MAX_Y - 6) * U, U / 2);
        s.movement = MoveState::default();
        let up = run_buttons(s, MoveInput::FLY | MoveInput::JUMP, 30, &world);
        assert_eq!(
            up.pos.y,
            WORLD_MAX_Y * U - PLAYER_HEIGHT,
            "head against the ceiling"
        );
        assert_eq!(up.vel.y, 0, "stopped, not frozen with its upward speed");
        let down = run_buttons(up, MoveInput::FLY | MoveInput::SNEAK, 10, &world);
        assert!(down.pos.y < up.pos.y - U, "flies back down: {}", down.pos.y);
        // Releasing FLY there falls instead of hanging in the air.
        let mut fall = up;
        step_player(&mut fall, input(0, NONE), &world);
        assert!(fall.vel.y < 0 && fall.pos.y < up.pos.y);
    }

    #[test]
    fn the_horizontal_world_border_is_a_wall_walking_and_flying() {
        use game_voxel::WORLD_HALF_EXTENT;
        // The last chunk column before +X's border; the next one is outside the world.
        let last = WORLD_HALF_EXTENT / 32 - 1;
        let world = chunks_world(&[last - 1, last], &[-1, 0], Some(-1));
        let start = SubBlockPos::new((WORLD_HALF_EXTENT - 4) * U, 0, U / 2);
        let wall = WORLD_HALF_EXTENT * U - PLAYER_HALF_WIDTH;
        // Yaw 0 looks towards -Z, so RIGHT is +X.
        let mut walker = standing();
        walker.pos = start;
        let walker = run_buttons(walker, MoveInput::RIGHT | MoveInput::SPRINT, 60, &world);
        assert_eq!(walker.pos.x, wall, "against the border");
        assert_eq!(walker.vel.x, 0);
        assert!(walker.movement.on_ground);

        let mut flyer = can_fly(standing());
        flyer.pos = SubBlockPos::new(start.x, 2 * U, start.z);
        let flyer = run_buttons(
            flyer,
            MoveInput::FLY | MoveInput::RIGHT | MoveInput::SPRINT,
            60,
            &world,
        );
        assert_eq!(flyer.pos.x, wall);
        assert_eq!(flyer.vel.x, 0);
        // And back the other way at once.
        let back = run_buttons(flyer, MoveInput::FLY | MoveInput::LEFT, 5, &world);
        assert!(back.pos.x < wall);
    }

    #[test]
    fn a_frozen_player_can_turn_back_at_once() {
        let mut world = floor_world();
        world.remove_chunk(ChunkPos::new(0, 0, -1));
        let mut s = can_fly(standing());
        s.pos = SubBlockPos::new(U / 2, U, U / 2);
        // Flies towards -Z until the unloaded chunk stops it.
        let frozen = run_buttons(s, MoveInput::FLY | MoveInput::FORWARD, 30, &world);
        assert_eq!(
            frozen.vel,
            SubBlockPos::default(),
            "frozen: velocity zeroed"
        );
        assert!(frozen.pos.z >= 0);
        // Pushing on keeps it there; backing off moves it from the next tick.
        assert_eq!(
            run_buttons(frozen, MoveInput::FLY | MoveInput::FORWARD, 5, &world).pos,
            frozen.pos
        );
        let mut back = frozen;
        step_player(
            &mut back,
            input(0, MoveInput::FLY | MoveInput::BACK),
            &world,
        );
        assert!(back.pos.z > frozen.pos.z, "moved away: {:?}", back.pos);
    }
}
