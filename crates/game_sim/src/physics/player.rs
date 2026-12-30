//! Player movement for one tick, as a pure function (ADR 0008), testable without an `App`. The
//! ECS wrapper is in `movement.rs`.
//!
//! Units: lengths in 1/4096 of a block (`SubBlockPos`), velocities in 1/4096 of a block **per
//! tick**, factors in Q16 (65 536 = 1.0). Every constant is per tick at [`crate::TICK_HZ`] = 30:
//! changing the tick rate means re-deriving all of them.
//!
//! Derivation (see `reports/Local playable voxel loop.md`): Minecraft values at 20 Hz,
//! converted to 30 Hz (a per-tick factor `d` becomes `d^(20/30)`, an acceleration in
//! blocks/tick² is multiplied by `(20/30)²`), except the jump, which is derived from the target
//! feel (height `h` = 1.25 block, apex after `t` = 0.30 s: `g = 2h/t²`, `v0 = 2h/t`).
//!
//! Those are ordinary ground's: a block's `surface` (ADR 0051) scales the ground momentum, the
//! ground accelerations and the jump, and may send a landing body back up (`surface.rs`); the
//! air, gravity and flight never change. All but [`VERTICAL_DRAG`] are the
//! engine's own body's ([`BodyMotion::DEFAULT`]): the step reads them from the body it moves
//! (`body.rs`, ADR 0055).
//!
//! Fly mode (ADR 0026): with `MoveInput::FLY` held **and** the server-granted
//! [`MoveAbilities::fly`], gravity is off, JUMP moves up and SNEAK down; collisions stay on.
//! The fly speed is a level (`MoveInput::fly_speed`) capped by the server-granted
//! [`MoveAbilities::max_fly_speed`] and looked up in [`FLY_SPEED_FACTORS`].
//!
//! Noclip (ADR 0031): with `MoveInput::NOCLIP` held in `MoveInput::modes`, **while flying**
//! and with the server-granted [`MoveAbilities::noclip`], solid blocks stop nothing; the
//! world's border and unloaded chunks still do. Leaving noclip inside blocks is deferred: a
//! player that noclipped last tick and still overlaps a solid keeps flying and noclipping
//! while its abilities allow both, so releasing a key never entombs it.

use bevy::prelude::Component;
use game_content::bodies::EdgeGuard;
use game_protocol::MoveInput;
use game_voxel::{
    Aabb, BlockRegistry, SubBlockPos,
    motion::{Carry, Drag},
    surface::Surface,
};
use serde::{Deserialize, Serialize};

use crate::VoxelWorld;
use crate::physics::body::{BodyMotion, Modes, Posture, WalkMotion};
use crate::physics::cling::{Clung, cling};
use crate::physics::collision::{
    Collide, MoveResult, climb, grade, move_aabb, overlaps_solid, step_up,
};
use crate::physics::edge::kept_on_ground;
use crate::physics::motion::{Effort, Moving, blown, motion_at};
use crate::physics::surface::{
    GroundMotion, climbs_at, jump_velocity, per_tick, rebound, surface_at,
};
use crate::physics::swim::{FluidContact, fluid_contact, swim};
use crate::physics::trig::{Q16_ONE, cos_q16, sin_q16};

/// Half of the player box width on X and Z: 0.6 block wide = 2457.6 units, rounded to 2458.
pub(crate) const PLAYER_HALF_WIDTH: i32 = 1229;
/// Player box height: 1.8 block = 7372.8 units, rounded to 7373.
pub(crate) const PLAYER_HEIGHT: i32 = 7373;
/// Its eyes above its feet: 1.62 block = 6635.52 units, rounded to 6636.
pub(crate) const PLAYER_EYES: i32 = 6636;
/// How far from its eyes it reaches, to the closest point of a block: 5 blocks.
pub(crate) const PLAYER_REACH: i32 = 5 * game_voxel::SUB_BLOCK_UNITS;

/// Horizontal velocity kept per tick on the ground, Q16: `(0.6 × 0.91)^(2/3)` = 0.6680.
pub(crate) const GROUND_MOMENTUM: i32 = 43_780;
/// Horizontal velocity kept per tick in the air, Q16: `0.91^(2/3)` = 0.9391.
pub(crate) const AIR_MOMENTUM: i32 = 61_542;
/// Vertical velocity kept per tick, Q16: `0.98^(2/3)` = 0.9866.
pub(crate) const VERTICAL_DRAG: i32 = 64_659;
/// Ground acceleration while walking: `top × (1 − momentum)` = 589 × 0.332, top speed ≈ 588
/// units/tick = 4.31 m/s (Minecraft walk: 4.317 m/s).
pub(crate) const WALK_ACCEL: i32 = 196;
/// Ground acceleration while sprinting: top speed ≈ 763 units/tick = 5.59 m/s (Minecraft: 5.61).
pub(crate) const SPRINT_ACCEL: i32 = 254;
/// The top speed [`SPRINT_ACCEL`] gives on ordinary ground, units/tick on each axis.
pub(crate) const SPRINT_SPEED: i32 = 763;
/// Ground acceleration while sneaking: 0.3 × walk, top speed ≈ 175 units/tick = 1.28 m/s.
pub(crate) const SNEAK_ACCEL: i32 = 59;
/// Air control: Minecraft 0.02 block/tick² × (20/30)² = 0.0089 block = 36 units. Its top speed
/// (≈ 535 units/tick) is close to walking speed, so a jump keeps the run's momentum.
pub(crate) const AIR_ACCEL: i32 = 36;
/// Gravity, units/tick²: `2h/t²` = 27.8 m/s² = 0.0309 block/tick². Applied every tick, also on
/// the ground, so the floor contact is detected every tick.
pub(crate) const GRAVITY: i32 = 126;
/// Vertical velocity set by a jump: `2h/t` = 8.33 m/s = 0.2778 block/tick. With discrete
/// integration and [`VERTICAL_DRAG`], the real apex is ≈ 1.29 block (tested), not 1.25.
pub(crate) const JUMP_VELOCITY: i32 = 1138;
/// Maximum fall speed, units/tick: 2 blocks/tick = 60 m/s. Drag alone would settle near 2.3.
/// Bounds the swept volume of `move_aabb` and keeps every product far from overflow.
pub(crate) const TERMINAL_FALL_SPEED: i32 = 2 * game_voxel::SUB_BLOCK_UNITS;
/// A velocity component whose magnitude drops below this after drag becomes 0, like
/// Minecraft's 0.003 block/tick at 20 Hz (× 20/30 × 4096 ≈ 8 units/tick).
pub(crate) const VELOCITY_EPSILON: i32 = 8;
/// Ticks after leaving the ground during which a jump is still accepted (100 ms).
pub(crate) const COYOTE_TICKS: u8 = 3;
/// Ticks a jump press is remembered while it cannot be performed, press tick included (133 ms).
pub(crate) const JUMP_BUFFER_TICKS: u8 = 4;
/// Highest rise a walker steps onto without jumping (ADR 0008 amendment of 2026-12-19, the
/// owner's choice): 9/16 block, bottom halves and half-block steps and a thin layer on a bottom
/// half, never a full block. A simulation constant (client and server must agree), not a setting.
pub(crate) const STEP_HEIGHT: i32 = 9 * game_voxel::SUB_BLOCK_UNITS / 16;
/// `1/√2` in Q16: a diagonal wish direction is not longer than a straight one.
pub(crate) const INV_SQRT_2: i32 = 46_341;

/// Velocity kept per tick while flying, on every axis, Q16: 0.8. Snappier than Minecraft's
/// flight (0.91 at 20 Hz): a top speed `a / (1 − 0.8)` = 5 × the acceleration, reached at 90 %
/// in about 10 ticks (0.34 s), and a stop in about as long.
pub(crate) const FLY_MOMENTUM: i32 = 52_429;
/// Horizontal acceleration while flying at the base speed level (0): top speed ≈ 1490
/// units/tick = 10.9 m/s (Minecraft flight: 10.9 m/s), about twice the sprint. Scaled by the
/// speed level's factor ([`FLY_SPEED_FACTORS`]).
pub(crate) const FLY_ACCEL: i32 = 298;
/// Horizontal acceleration while flying and sprinting at the base speed level: top speed
/// ≈ 2980 units/tick = 21.8 m/s (Minecraft sprint flight: 21.6 m/s). Exactly twice
/// [`FLY_ACCEL`]: sprinting doubles the horizontal speed at every level.
pub(crate) const FLY_SPRINT_ACCEL: i32 = 596;
/// Vertical acceleration while flying (JUMP up, SNEAK down) at the base speed level: top
/// speed ≈ 1025 units/tick = 7.5 m/s. SPRINT does not change it; the speed level does.
pub(crate) const FLY_VERTICAL_ACCEL: i32 = 205;

/// Horizontal velocity kept per tick while gliding, Q16: 0.97, a half-life of 0.76 s. It turns wide.
pub(crate) const GLIDE_MOMENTUM: i32 = 63_570;
/// Horizontal acceleration while gliding: top speed ≈ 1101 units/tick = 8.1 m/s, faster than a sprint
/// and slower than a flight.
pub(crate) const GLIDE_ACCEL: i32 = 34;
/// The fastest a glider comes down: 205 units/tick = 1.5 m/s, more than five blocks across for one down.
pub(crate) const GLIDE_FALL: i32 = 205;
/// Vertical velocity kept per tick by one that falls faster than it glides, Q16: 0.8. From the fastest
/// fall it takes about 17 ticks, and 8 blocks, to be held up: opened too late, it does not save.
pub(crate) const GLIDE_BRAKE: i32 = 52_429;

/// Slowest fly speed level: a quarter of the base fly speed (≈ 2.7 m/s), for precise moves.
pub const FLY_SPEED_MIN: i8 = -4;
/// Fastest fly speed level: eight times the base fly speed (≈ 87 m/s, ≈ 175 m/s sprinting,
/// 5.8 blocks per tick). The integrated server grants it to its host; a dedicated server
/// grants `max_fly_speed` from its configuration.
pub const FLY_SPEED_MAX: i8 = 6;
/// Speed factor of each fly speed level, Q16, from [`FLY_SPEED_MIN`] (index 0) to
/// [`FLY_SPEED_MAX`]: `2^(level / 2)`, rounded to the nearest integer. Geometric steps of √2,
/// like the free camera's scroll (about ×1.22 per line), coarse enough that one wheel notch
/// is felt, fine enough to settle on a speed: 4 notches from the base to ×4, 6 to ×8. Level
/// 0 is exactly `Q16_ONE`, so the base level keeps the speeds above bit for bit.
///
/// Applied to the accelerations: with [`FLY_MOMENTUM`], the top speed is 5 × the acceleration
/// at every level. Bounds at [`FLY_SPEED_MAX`]: horizontal 5 × 2 × 298 × 8 ≈ 23 840
/// units/tick (5.8 blocks) sprinting, vertical 5 × 205 × 8 ≈ 8 200 units/tick (2 blocks), so
/// the region `move_aabb` sweeps stays a few hundred cells at most and every product (velocity
/// × Q16 factor, in `i64`) is far from overflow.
pub const FLY_SPEED_FACTORS: [i32; 11] = [
    16_384,  // -4: × 0.25
    23_170,  // -3: × 0.354
    32_768,  // -2: × 0.5
    46_341,  // -1: × 0.707
    65_536,  //  0: × 1, the base speed
    92_682,  //  1: × 1.41
    131_072, //  2: × 2
    185_364, //  3: × 2.83
    262_144, //  4: × 4
    370_728, //  5: × 5.66
    524_288, //  6: × 8
];
// One factor per level, `FLY_SPEED_MIN..=FLY_SPEED_MAX`.
const _: () = assert!(FLY_SPEED_FACTORS.len() == (FLY_SPEED_MAX - FLY_SPEED_MIN + 1) as usize);

/// The fly speed level a tick flies at: the `requested` level (`MoveInput::fly_speed`, from
/// the client, never trusted) capped by the server-granted `max` ([`MoveAbilities`]), both
/// clamped to the table first, [`FLY_SPEED_MIN`]..=[`FLY_SPEED_MAX`]. Total: any pair of
/// `i8` gives a level of the table.
pub fn fly_speed_level(requested: i8, max: i8) -> i8 {
    clamp_level(requested).min(clamp_level(max))
}

/// The Q16 speed factor of a fly speed `level` ([`FLY_SPEED_FACTORS`]), clamped to the table
/// first.
pub fn fly_speed_factor(level: i8) -> i32 {
    // `clamp_level` keeps the index in `0..FLY_SPEED_FACTORS.len()` (tested); the fallback is
    // unreachable.
    usize::try_from(clamp_level(level) - FLY_SPEED_MIN)
        .ok()
        .and_then(|index| FLY_SPEED_FACTORS.get(index))
        .copied()
        .unwrap_or(Q16_ONE)
}

/// `level` clamped to the table, [`FLY_SPEED_MIN`]..=[`FLY_SPEED_MAX`] (constant bounds in
/// order: `clamp` cannot panic).
fn clamp_level(level: i8) -> i8 {
    level.clamp(FLY_SPEED_MIN, FLY_SPEED_MAX)
}

/// What the server allows this player's movement to do (ADR 0026). Granted by the server
/// only (never from a client message), replicated to every client and predicted by its owner,
/// so prediction and replay read the same value as the server. A change at tick T costs the
/// owner one rollback.
///
/// Wire format: postcard, field order is part of the protocol. A new ability is a new field at the
/// end and a protocol bump.
#[derive(Component, Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct MoveAbilities {
    /// May fly: `MoveInput::FLY` is honoured. Without it the bit is cleared before use.
    pub fly: bool,
    /// Fastest fly speed level allowed (protocol v6, ADR 0026 amendment): the requested
    /// `MoveInput::fly_speed` is capped by it ([`fly_speed_level`]). Default 0, the base fly
    /// speed; out-of-table values are clamped like the requested level.
    pub max_fly_speed: i8,
    /// May noclip (protocol v13, ADR 0031): `MoveInput::NOCLIP` is honoured while flying.
    /// Without it the bit is cleared before use.
    pub noclip: bool,
    /// Does nothing by itself (protocol v44, ADR 0086: a dead player): whatever its input says, its
    /// body stands where it is, or falls.
    pub inert: bool,
    /// Flies all the time, if it may fly at all (protocol v61, ADR 0099): `MoveInput::FLY` is set
    /// whatever its input says.
    pub aloft: bool,
}

impl MoveAbilities {
    /// A creature's: it flies if its body can, at the base speed. Its input is the server's own.
    pub const OF_CREATURES: Self = Self {
        fly: true,
        max_fly_speed: 0,
        noclip: false,
        inert: false,
        aloft: false,
    };

    /// What is left of them in `body`: flight and noclip only where it is capable of them, and
    /// neither when it does nothing by itself. A flight lent to the body counts, at the base speed at most
    /// and never through blocks: those are the server's grant alone.
    #[must_use]
    pub const fn within(self, body: &BodyMotion) -> Self {
        Self {
            fly: (self.fly || body.lent.has(Modes::FLY)) && !self.inert && body.can.has(Modes::FLY),
            max_fly_speed: if self.fly || self.max_fly_speed < 0 {
                self.max_fly_speed
            } else {
                0
            },
            noclip: self.noclip && self.fly && !self.inert && body.can.has(Modes::NOCLIP),
            aloft: self.aloft && self.fly && !self.inert && body.can.has(Modes::FLY),
            ..self
        }
    }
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
    /// Modes in effect on the previous tick (protocol v13, ADR 0031): `MoveInput::NOCLIP`
    /// only if it was honoured ([`MoveState::noclipping`]). Drives the "stay inside" rule,
    /// and tells the client and the save whether the player noclips. `MoveInput::CLING` only if the
    /// body did hold on. [`MoveState::GLIDING`] and [`MoveState::UNDER`] are the simulation's own.
    pub prev_modes: u8,
    /// Rising from a jump that releasing JUMP cuts short (protocol v20, ADR 0055): only for a body
    /// whose `JumpMotion::release` is below its jump.
    pub jumping: bool,
}

impl MoveState {
    /// The bit of [`MoveState::prev_modes`] of a body that glided. No input asks for it: those of
    /// `MoveInput::ALL_MODES` alone are read, and it is none of them.
    pub const GLIDING: u8 = 1 << 7;

    /// The bit of [`MoveState::prev_modes`] of a body that holds on to what is over it. No input asks for
    /// it either.
    pub const UNDER: u8 = 1 << 6;

    /// The last simulated tick held on to a solid block (`cling.rs`): the side of one, the way of the yaw of
    /// that tick, or what is over it ([`Self::under`]). It is not on the ground, and does not fall.
    pub const fn clinging(&self) -> bool {
        self.prev_modes & MoveInput::CLING != 0
    }

    /// The last simulated tick held on to what is over it.
    pub const fn under(&self) -> bool {
        self.prev_modes & Self::UNDER != 0
    }

    /// The last simulated tick glided (ADR 0086), and did not end on the ground. Its fall may still be
    /// faster than it glides: it is slowed over a few ticks.
    pub const fn gliding(&self) -> bool {
        self.prev_modes & Self::GLIDING != 0
    }

    /// The last simulated tick was flying: `MoveInput::FLY` held and allowed by
    /// [`MoveAbilities`] (ADR 0026). Read from [`MoveState::prev_buttons`], so it replicates
    /// with no extra field.
    pub const fn flying(&self) -> bool {
        self.prev_buttons & MoveInput::FLY != 0
    }

    /// The last simulated tick noclipped: flying with `MoveInput::NOCLIP` allowed by
    /// [`MoveAbilities`], or kept inside blocks (ADR 0031). Read from
    /// [`MoveState::prev_modes`].
    pub const fn noclipping(&self) -> bool {
        self.prev_modes & MoveInput::NOCLIP != 0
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
    /// How it holds its body: the box it has.
    pub posture: Posture,
}

/// The engine's own body's box, standing at `feet`.
#[cfg(test)]
pub(crate) const fn player_aabb(feet: SubBlockPos) -> Aabb {
    BodyMotion::DEFAULT.aabb(feet)
}

/// What a body wants this tick, from the buttons held.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Strokes {
    /// The wish direction, Q16.
    pub wish_x: i32,
    pub wish_z: i32,
    /// The same, shorter backward and sideways as the body walks that way.
    pub pace_x: i32,
    pub pace_z: i32,
    pub jump: bool,
    /// JUMP went down this tick.
    pub jump_pressed: bool,
    pub sneak: bool,
    pub sprint: bool,
    /// Kept in a posture it does not ask for: there is no room to leave it.
    pub low: bool,
    /// It would glide, if it is off the ground and does not jump.
    pub glides: bool,
}

// The simulation's own bits are none a client may ask for.
const _: () = assert!(MoveInput::ALL_MODES & (MoveState::GLIDING | MoveState::UNDER) == 0);

/// Advances `state`, of a player whose body is `body`, by one tick with `input`.
///
/// Rules:
/// - opposite buttons cancel out (FORWARD + BACK = no forward movement); SNEAK wins over SPRINT;
/// - `MoveInput::FLY` is cleared unless `state.abilities.fly` or a flight is lent to the body
///   ([`BodyMotion::lent`], ADR 0086): without the capability, the bit changes nothing at all (ADR 0026); it is set for one that is `aloft` (ADR 0099);
/// - flying (FLY held and allowed): no gravity, JUMP moves up and SNEAK down (both cancel),
///   SPRINT speeds up the horizontal motion only, SNEAK does not slow it; no jump, and the jump
///   buffer and coyote time are cleared; landing does not leave flight; every acceleration is
///   scaled by the factor of [`fly_speed_level`]`(input.fly_speed, abilities.max_fly_speed)`;
/// - walking: the jump triggers on the press edge (JUMP now, not on the previous tick), possibly
///   buffered ([`crate::JumpMotion::buffer_ticks`]), if the player is on the ground or has just
///   left it ([`crate::JumpMotion::coyote_ticks`]); holding JUMP never jumps again;
/// - on the ground, the momentum, the accelerations and the jump are those of the surface under
///   the middle of the body ([`surface_at`], ADR 0051), read before the move; if it is in an
///   unloaded chunk, the player freezes as below; flying ignores it;
/// - falling onto a surface with a `bounce` sends the player back up with that share of its
///   landing speed, its `sneak_bounce` while sneaking ([`rebound`]), unless it flies or the
///   rebound would be too low ([`crate::FallMotion::min_rebound`]); it is then in the air, and
///   may still jump on the next tick, which never lowers the rebound;
/// - if the move touches an unloaded chunk, the player freezes: position and movement state
///   unchanged, velocity zeroed, so the next tick's input decides (it can move away from the
///   missing chunk at once); the world's border is a wall, never a freeze (see [`move_aabb`]);
/// - collisions follow the `SOLID` flag of `registry` (see [`move_aabb`]), flying or not,
///   except while noclipping;
/// - with its feet in a climbable cell ([`climbs_at`], ADR 0051), a player that does not fly
///   climbs as the block says ([`game_voxel::surface::Climb`]): up while it holds JUMP or walks into
///   something (each if the block lets it), else down at the sneaking speed, or sliding no
///   faster than the block's; its sideways speed is bounded too. No jump is remembered, and
///   none fires unless the block leaves JUMP to the ordinary one;
/// - blocks may slow it, carry it or blow it ([`motion_at`], ADR 0051), unless it flies: a drag
///   bounds what it does itself, a carrying floor is the frame it walks in, a lift pushes
///   what it does not do itself;
/// - a body that may glide ([`Modes::GLIDE`] in `body.lent`, ADR 0086) does so while it holds JUMP without
///   SNEAK, off the ground, on its way down, and until it lets go, even if something then lifts it:
///   it is slowed to its [`crate::GlideMotion::fall`] and steers at its own speed. Flying, climbing and
///   swimming come first;
/// - in a fluid ([`fluid_contact`], ADR 0047), a body that neither flies nor climbs swims
///   ([`swim`]): towards its wish and the current, up with JUMP, down with SNEAK; pushing
///   against something it could stand on out of the fluid throws it up
///   ([`crate::SwimMotion::ledge_kick`]); a
///   fluid in an unloaded chunk freezes it as above;
/// - `MoveInput::NOCLIP` (in `input.modes`; other mode bits ignored) is cleared unless
///   `state.abilities.noclip`, and honoured only while flying: solid blocks then stop nothing
///   (`Collide::BorderOnly`); a player that noclipped on the previous tick and still overlaps
///   a solid (or an unloaded cell) keeps flying and noclipping, whatever it holds, while its
///   abilities allow both (never entombed by releasing a key; ADR 0031);
/// - `MoveInput::CLING` is cleared unless the body has [`Modes::CLING`], and while it flies; with it, a
///   body beside a solid block or just under one holds on to it, before anything else it may do ([`cling`]);
/// - the body takes the posture of what it does ([`BodyMotion::wanted`], ADR 0055) before it moves,
///   its feet where they are: at once when the new box is inside the one it has, else only if the
///   box is free ([`overlaps_solid`]; an unloaded cell is not). Otherwise it keeps its posture and
///   asks again on the next tick: a sweep ignores what a box already overlaps, so growing into a
///   wall would be a way through it. Kept low by a ceiling, it walks at the sneaking speed.
pub fn step_player(
    state: &mut PlayerState,
    body: &BodyMotion,
    input: MoveInput,
    world: &VoxelWorld,
    registry: &BlockRegistry,
) {
    let whole = body;
    let body = &whole.held(state.posture);
    let was_on_ground = state.movement.on_ground;
    let mut next = *state;
    let mut buttons = input.buttons & MoveInput::ALL_BUTTONS;
    // What the server allows, and what the body is capable of.
    let MoveAbilities {
        fly: may_fly,
        noclip: may_noclip,
        aloft,
        max_fly_speed,
        ..
    } = next.abilities.within(body);
    if !may_fly {
        buttons &= !MoveInput::FLY;
    }
    if !body.can.has(Modes::SPRINT) {
        buttons &= !MoveInput::SPRINT;
    }
    let mut modes = input.modes & MoveInput::ALL_MODES;
    if next.abilities.inert {
        (buttons, modes) = (0, 0);
    }
    if aloft {
        buttons |= MoveInput::FLY;
    }
    if !may_noclip {
        modes &= !MoveInput::NOCLIP;
    }
    // Stay inside: leaving noclip (or flight) inside blocks would entomb the player.
    if next.movement.noclipping()
        && may_noclip
        && may_fly
        && overlaps_solid(world, registry, body.aabb(next.pos))
    {
        buttons |= MoveInput::FLY;
        modes |= MoveInput::NOCLIP;
    }
    let held = |button: u8| buttons & button != 0;
    let flying = held(MoveInput::FLY);
    // On its feet: flying, climbing and swimming, the same key goes down.
    let sneaks = held(MoveInput::SNEAK) && body.can.has(Modes::SNEAK);
    // Noclip only while flying (Luanti's rule): walking through the floor would fall.
    if !flying {
        modes &= !MoveInput::NOCLIP;
    }
    // Kept in the state only by what holds on.
    let clings = modes & MoveInput::CLING != 0 && !flying && body.can.has(Modes::CLING);
    modes &= !MoveInput::CLING;
    let collide = if modes & MoveInput::NOCLIP != 0 {
        Collide::BorderOnly
    } else {
        Collide::Blocks
    };

    // Jump edge and timers.
    let jump_pressed_now =
        held(MoveInput::JUMP) && next.movement.prev_buttons & MoveInput::JUMP == 0;
    next.movement.prev_buttons = buttons;
    next.movement.prev_modes = modes;
    if clings {
        let asked = MoveInput { buttons, ..input };
        match cling(state, next, whole, asked, world, registry) {
            Clung::Nothing => {}
            Clung::Frozen => {
                state.vel = SubBlockPos::default();
                return;
            }
            Clung::Moved(moved) => {
                *state = moved;
                return;
            }
        }
    }
    let (wish_x, wish_z) = wish_direction(input.yaw, buttons);
    // What a walker stands on, or could still jump from.
    let surface = if !flying && (was_on_ground || next.movement.coyote_ticks > 0) {
        let Some(surface) = surface_at(world, registry, next.pos) else {
            state.vel = SubBlockPos::default();
            return;
        };
        body.feels.surface(surface)
    } else {
        Surface::DEFAULT
    };
    let climbing = if flying {
        None
    } else {
        let Some(climbing) = climbs_at(world, registry, next.pos) else {
            state.vel = SubBlockPos::default();
            return;
        };
        climbing
            .filter(|_| body.can.has(Modes::CLIMB))
            .map(|climb| body.climb.of(climb))
    };
    let moving = if flying {
        Moving::default()
    } else {
        let Some(moving) = motion_at(world, registry, body, next.pos) else {
            state.vel = SubBlockPos::default();
            return;
        };
        body.feels.moving(moving)
    };
    // Climbing wins over swimming, and a flier is held by no fluid.
    let mut swimming = if flying || climbing.is_some() {
        None
    } else {
        let Some(contact) = fluid_contact(world, registry, body.aabb(next.pos)) else {
            state.vel = SubBlockPos::default();
            return;
        };
        contact
    };
    let swims = match &mut swimming {
        Some(contact) if whole.postures.swimming.is_some() && whole.can.has(Modes::SWIM) => {
            swims_in(world, registry, whole, next.pos, state, contact)
        }
        _ => false,
    };
    let wanted = whole.wanted(flying, swims, sneaks);
    next.posture = in_posture(whole, state, wanted, world, registry);
    let body = &whole.held(next.posture);
    let low = next.posture != wanted && next.posture != Posture::Standing;
    let start = body.aabb(next.pos);
    let mut effort = Effort::default();
    if flying {
        // A jump buffered or allowed before taking off must not fire after landing.
        next.movement.jump_buffer_ticks = 0;
        next.movement.coyote_ticks = 0;
        next.movement.jumping = false;
        let factor = fly_speed_factor(fly_speed_level(input.fly_speed, max_fly_speed));
        let accel = mul_q16(
            if held(MoveInput::SPRINT) {
                body.fly.sprint_accel
            } else {
                body.fly.accel
            },
            factor,
        );
        let vertical_accel = mul_q16(body.fly.vertical_accel, factor);
        let vertical = i32::from(held(MoveInput::JUMP)) - i32::from(held(MoveInput::SNEAK));
        next.vel.x = damp(next.vel.x, body.fly.momentum) + mul_q16(accel, wish_x);
        next.vel.z = damp(next.vel.z, body.fly.momentum) + mul_q16(accel, wish_z);
        next.vel.y = damp(next.vel.y, body.fly.momentum) + vertical * vertical_accel;
    } else {
        let WalkMotion {
            backward, sideways, ..
        } = body.walk;
        let (pace_x, pace_z) = if body.can.has(Modes::WALK) {
            pace_direction(input.yaw, buttons, backward, sideways)
        } else {
            (0, 0)
        };
        let strokes = Strokes {
            wish_x,
            wish_z,
            pace_x,
            pace_z,
            jump: held(MoveInput::JUMP),
            jump_pressed: jump_pressed_now && !climbing.is_some_and(|climb| climb.jump),
            sneak: sneaks,
            sprint: held(MoveInput::SPRINT),
            low,
            // `state` is still the tick before.
            glides: body.lent.has(Modes::GLIDE)
                && body.can.has(Modes::GLIDE)
                && held(MoveInput::JUMP)
                && !held(MoveInput::SNEAK)
                && climbing.is_none()
                && (state.vel.y <= 0 || state.movement.gliding()),
        };
        effort = match &swimming {
            Some(contact) => {
                let strokes = Strokes {
                    sneak: held(MoveInput::SNEAK),
                    ..strokes
                };
                swim(&mut next, body, contact, surface, strokes, &moving)
            }
            None => walk(&mut next, body, surface, strokes, &moving),
        };
    }
    let jumped = effort.vertical;
    if let Some(climb) = climbing {
        let sideways = per_tick(climb.sideways);
        next.vel.x = next.vel.x.clamp(-sideways, sideways);
        next.vel.z = next.vel.z.clamp(-sideways, sideways);
        // Whether it walks into something is asked of this tick's own move, so it needs no
        // memory of the previous one.
        let pushes = || {
            let sideways = SubBlockPos::new(next.vel.x, 0, next.vel.z);
            let touched = move_aabb(world, registry, start, sideways, collide);
            (wish_x != 0 && touched.hit_x) || (wish_z != 0 && touched.hit_z)
        };
        if held(MoveInput::SNEAK) {
            next.vel.y = -per_tick(climb.sneak_down);
        } else if (climb.jump && held(MoveInput::JUMP)) || (climb.push && pushes()) {
            next.vel.y = per_tick(climb.up);
        } else if !jumped {
            next.vel.y = next.vel.y.max(-per_tick(climb.down));
        }
        // Leaving at the top is no jump.
        next.movement.coyote_ticks = 0;
        next.movement.jumping = false;
        effort.vertical = true;
    }
    let own_rise = next.vel.y;
    next.vel = blown(&moving, state.vel, next.vel, effort);
    // A rise something else gives is not the jump's: letting go does not cut it.
    next.movement.jumping &= next.vel.y <= own_rise;

    // Collision.
    let mut result = move_aabb(world, registry, start, next.vel, collide);
    if result.frozen {
        // Not the velocity computed towards the missing chunk: kept, it would push the player
        // into it at every tick, so it could not turn back until the chunk arrives.
        state.vel = SubBlockPos::default();
        return;
    }
    // Step-up (ADR 0008 amendment of 2026-12-19): a walker on the ground, not jumping, stopped
    // sideways by something low enough.
    let step_height = body.walk.step_height;
    let mut stepped = false;
    // Never against an upward velocity (none reaches the ground today but a jump's, which
    // `jumped` excludes; review of S1): a future push upward is not undone.
    let walking_down = next.vel.y <= 0;
    let on_foot = was_on_ground && walking_down;
    // The edge guard (ADR 0055): the walker's move cut where it would leave nothing under it.
    let guarded = match body.walk.edge_guard {
        EdgeGuard::Never => false,
        EdgeGuard::Sneaking => sneaks || low,
        EdgeGuard::Always => true,
    } && swimming.is_none();
    // Beside a ramp also a body that comes to it from the air (ADR 0008 amendment of 2026-12-25):
    // else each jump up a slope would end against it.
    let climbs = |delta: SubBlockPos, plain: &MoveResult| {
        let steps = if on_foot { step_height } else { 0 };
        let keeps_ground = guarded && on_foot;
        climb(world, registry, start, delta, plain, steps, keeps_ground)
    };
    let may_climb = !flying && !jumped && climbing.is_none() && (on_foot || swimming.is_none());
    if may_climb && result.ramp {
        if let Some(mut step) = climbs(next.vel, &result) {
            if walking_down {
                stepped = step.hit_y;
            } else {
                // Its way up goes on.
                step.hit_y = result.hit_y;
            }
            result = step;
        }
    } else if may_climb
        && on_foot
        && let Some(step) = step_up(world, registry, start, next.vel, &result, step_height)
    {
        result = step;
        stepped = true;
    }
    if guarded
        && !flying
        && was_on_ground
        && !jumped
        && walking_down
        && climbing.is_none()
        && !stepped
    {
        let sideways = SubBlockPos::new(next.vel.x, 0, next.vel.z);
        // Its floor is found with no drop allowed too: it touches it.
        let mut drop = body.walk.step_down.max(1);
        if result.ramp {
            drop = drop.max(grade(sideways));
        }
        let kept = kept_on_ground(world, registry, start, sideways, drop);
        if kept != sideways {
            (next.vel.x, next.vel.z) = (kept.x, kept.z);
            result = move_aabb(world, registry, start, next.vel, collide);
            if result.frozen {
                state.vel = SubBlockPos::default();
                return;
            }
            // Along the edge of a ramp it goes on up.
            if result.ramp
                && let Some(step) = climbs(next.vel, &result)
            {
                stepped = step.hit_y;
                result = step;
            }
        }
    }
    // Ground snap (the same amendment): the same walker leaving the ground follows it
    // down by at most a step instead of falling (half a block would otherwise take about six
    // ticks in the air, longer than coyote time). Beside a ramp it does so in the same tick, though
    // it was still held up at its start, by as much as a ramp goes down. A cell not loaded below: no snap, the fall
    // stands (the next tick's move freezes on it as always).
    if !flying
        && was_on_ground
        && !jumped
        && walking_down
        && climbing.is_none()
        && !stepped
        && (!result.hit_y || result.ramp)
    {
        let mut step_down = body.walk.step_down;
        if result.ramp {
            step_down = step_down.max(grade(result.moved));
        }
        let reach = step_down + result.moved.y.min(0);
        if reach > 0 {
            let after = start.translated(result.moved);
            let down = move_aabb(
                world,
                registry,
                after,
                SubBlockPos::new(0, -reach, 0),
                collide,
            );
            // Else it already stands there.
            let lower = !result.hit_y || down.moved.y < 0;
            if !down.frozen && down.hit_y && lower {
                result.moved.y += down.moved.y;
                result.hit_y = true;
                stepped = true;
            }
        }
    }
    // A way out of the fluid (ADR 0008 amendment of 2026-12-22): a swimmer pushing against
    // something is thrown up when it would be free, and dry, a little higher.
    let leaves_fluid = swimming.is_some()
        && body.can.has(Modes::SWIM)
        && !stepped
        && ((wish_x != 0 && result.hit_x) || (wish_z != 0 && result.hit_z))
        && ledge_above(
            world,
            registry,
            start.translated(result.moved),
            SubBlockPos::new(next.vel.x, 0, next.vel.z),
            body.swim.ledge_reach,
        );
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
    // Stepped up or snapped down: on the ground.
    next.movement.on_ground = stepped || (result.hit_y && next.vel.y < 0);
    if next.movement.on_ground {
        next.movement.prev_modes &= !MoveState::GLIDING;
    }
    // A walker already on the ground presses on it every tick: only a fall bounces.
    let bounced = if next.movement.on_ground && !was_on_ground && !flying && climbing.is_none() {
        // The cells under the landing were read by the move: known.
        surface_at(world, registry, next.pos).and_then(|surface| {
            let surface = body.feels.surface(surface);
            rebound(-next.vel.y, surface, sneaks, &body.fall)
        })
    } else {
        None
    };
    if let Some(up) = bounced {
        next.vel.y = up;
        next.movement.on_ground = false;
        // The next tick only: time for a jump pressed on landing.
        next.movement.coyote_ticks = 1;
    } else {
        if stepped || result.hit_y {
            next.vel.y = 0;
        }
        if next.movement.on_ground {
            next.movement.coyote_ticks = body.jump.coyote_ticks;
        }
    }
    if leaves_fluid {
        next.vel.y = next.vel.y.max(body.swim.ledge_kick);
        next.movement.on_ground = false;
        next.movement.coyote_ticks = 0;
    }
    *state = next;
}

/// The posture the body of `state` takes when it wants `wanted`: that one if its box is inside the one it
/// has, or free; else the one it has.
pub(super) fn in_posture(
    whole: &BodyMotion,
    state: &PlayerState,
    wanted: Posture,
    world: &VoxelWorld,
    registry: &BlockRegistry,
) -> Posture {
    let (has, taken) = (whole.held(state.posture), whole.held(wanted));
    let inside = taken.half_width <= has.half_width && taken.height <= has.height;
    if inside || !overlaps_solid(world, registry, taken.aabb(state.pos)) {
        wanted
    } else {
        state.posture
    }
}

/// Whether the body `aabb` could go `sideways` from `reach` higher, out of any fluid.
fn ledge_above(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    sideways: SubBlockPos,
    reach: i32,
) -> bool {
    let up = SubBlockPos::new(0, reach, 0);
    let rise = move_aabb(world, registry, aabb, up, Collide::Blocks);
    let lifted = aabb.translated(up);
    let over = move_aabb(world, registry, lifted, sideways, Collide::Blocks);
    !rise.frozen
        && !rise.hit_y
        && !over.frozen
        && !over.hit_x
        && !over.hit_z
        && fluid_contact(world, registry, lifted.translated(sideways)) == Some(None)
}

/// Whether a body of `whole`, in the fluid of `contact`, takes its swimming posture: in one deeper
/// than it wades, then for as long as it floats in it. The depth is asked of the standing box
/// whatever the body holds, and put in `contact`: a low box sees no more fluid than its own
/// height, and would stand up and lie down in turn.
fn swims_in(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    whole: &BodyMotion,
    feet: SubBlockPos,
    state: &PlayerState,
    contact: &mut FluidContact,
) -> bool {
    let swam = state.posture == Posture::Swimming;
    match fluid_contact(world, registry, whole.aabb(feet)) {
        // Not known up there: as it was.
        None => swam,
        Some(None) => false,
        Some(Some(standing)) => {
            contact.height = contact.height.max(standing.height);
            standing.height > whole.swim.wade_depth || (swam && !state.movement.on_ground)
        }
    }
}

/// The walking velocity update of [`step_player`]: ground control on `surface` or air control,
/// then the jump (edge, buffer, coyote time) or drag and gravity. What the body did itself:
/// its walk's part of the velocity, and whether the jump fired.
fn walk(
    next: &mut PlayerState,
    body: &BodyMotion,
    surface: Surface,
    strokes: Strokes,
    moving: &Moving,
) -> Effort {
    let Strokes {
        pace_x: wish_x,
        pace_z: wish_z,
        ..
    } = strokes;
    let walking = wish_x != 0 || wish_z != 0;
    let sneaking = strokes.sneak;
    let before = next.vel.y;
    let drag = moving
        .drag
        .filter(|drag| drag.sneaking || !sneaking)
        .unwrap_or(Drag::NONE);
    if strokes.jump_pressed {
        next.movement.jump_buffer_ticks = body.jump.buffer_ticks;
    }
    let was_on_ground = next.movement.on_ground;
    let can_jump = was_on_ground || next.movement.coyote_ticks > 0;
    if !was_on_ground {
        next.movement.coyote_ticks = next.movement.coyote_ticks.saturating_sub(1);
    }
    // Before the horizontal, which a glide steers another way.
    let jump = share_of(surface.jump, drag.jump);
    let jumped = next.movement.jump_buffer_ticks > 0 && can_jump && body.jumps(jump);
    let gliding = strokes.glides && !was_on_ground && !jumped;
    if gliding {
        next.movement.prev_modes |= MoveState::GLIDING;
    }

    // Horizontal: keep part of the velocity, then accelerate towards the wish direction.
    let slow = sneaking || strokes.low;
    let sprints = !slow && strokes.sprint && drag.sprint && surface.sprint;
    let paced = |walk: i32, sprint: i32, sneak: i32| {
        if slow {
            sneak
        } else if sprints {
            sprint
        } else {
            walk
        }
    };
    let (momentum, accel) = if was_on_ground {
        let own = &body.walk;
        let ordinary = paced(own.accel, own.sprint_accel, own.sneak_accel);
        if walking || own.stop_momentum == own.momentum {
            let ground = GroundMotion::on(own, surface);
            (ground.momentum, ground.accel(ordinary))
        } else {
            let stopping = WalkMotion {
                momentum: own.stop_momentum,
                ..*own
            };
            (GroundMotion::on(&stopping, surface).momentum, 0)
        }
    } else if gliding {
        (body.glide.momentum, body.glide.accel)
    } else {
        let own = &body.air;
        let accel = paced(own.accel, own.sprint_accel, own.sneak_accel);
        (own.momentum, accel)
    };
    // A floor that carries is the frame the body walks in: its own speed is relative to it.
    let (carry_x, carry_z) = carry_of(moving, was_on_ground, walking, sneaking);
    // A drag keeps the body at once within its share of the fastest run on this floor, then
    // brings it to its share of the walk.
    let share = |value: i32| value * i32::from(drag.speed) / i32::from(Drag::NONE.speed);
    let floor_speed = if was_on_ground { surface.speed } else { 1000 };
    let most = share(body.walk.sprint_speed * i32::from(floor_speed) / 1000);
    let dragged = drag.speed != Drag::NONE.speed;
    let (walk_x, walk_z) = if dragged {
        (mul_q16(share(accel), wish_x), mul_q16(share(accel), wish_z))
    } else {
        (mul_q16(accel, wish_x), mul_q16(accel, wish_z))
    };
    let own = |velocity: i32, carry: i32, walk: i32| {
        if dragged {
            // Not `damp`: a share of the acceleration may be below what it stops, and the body
            // would never leave its rest.
            let kept = if walk == 0 {
                damp(velocity - carry, momentum)
            } else {
                mul_q16(velocity - carry, momentum)
            };
            (kept + walk).clamp(-most, most) + carry
        } else {
            damp(velocity - carry, momentum) + walk + carry
        }
    };
    next.vel.x = own(next.vel.x, carry_x, walk_x);
    next.vel.z = own(next.vel.z, carry_z, walk_z);

    // Vertical: jump (a surface or the body may allow none), or drag + gravity.
    if jumped {
        // Never lowers a rebound (after which the player may still jump), nor cuts it short.
        let upward = jump_velocity(body, jump);
        next.movement.jumping = body.jump.release < body.jump.velocity && upward > next.vel.y;
        next.vel.y = upward.max(next.vel.y);
        next.movement.jump_buffer_ticks = 0;
        next.movement.coyote_ticks = 0;
        if sprints && walking && body.jump.sprint_boost > 0 {
            let boost = share(body.jump.sprint_boost);
            let (x, z) = boosted(
                (next.vel.x - carry_x, next.vel.z - carry_z),
                (wish_x, wish_z),
                boost,
                most + boost,
            );
            (next.vel.x, next.vel.z) = (x + carry_x, z + carry_z);
        }
    } else {
        next.movement.jump_buffer_ticks = next.movement.jump_buffer_ticks.saturating_sub(1);
        let gravity = if next.vel.y > 0 {
            body.fall.gravity
        } else {
            body.fall.falling
        };
        next.vel.y = (damp(next.vel.y, VERTICAL_DRAG) - gravity).max(-body.fall.max_speed);
        if next.movement.jumping && !strokes.jump {
            next.vel.y = next.vel.y.min(body.jump.release);
        }
        next.movement.jumping &= strokes.jump && next.vel.y > 0;
        let held_up = -body.glide.fall;
        if gliding && next.vel.y < held_up {
            next.vel.y = next.vel.y.max(mul_q16(before, GLIDE_BRAKE)).min(held_up);
        }
    }
    next.vel.y = next.vel.y.clamp(-per_tick(drag.fall), per_tick(drag.rise));
    Effort {
        walk_x,
        walk_z,
        momentum,
        vertical: jumped,
        sneaking,
    }
}

/// `velocity` pushed by `boost` the way of `wish` (Q16), as much less as `wish` is shorter than 1,
/// and no faster than `most` that way. It is the length that is held, not the part along `wish`: a
/// body turning between its jumps would gain at each. One already faster keeps its speed.
pub(crate) fn boosted(velocity: (i32, i32), wish: (i32, i32), boost: i32, most: i32) -> (i32, i32) {
    let length = |(x, z): (i32, i32)| {
        let (x, z) = (i64::from(x), i64::from(z));
        (x * x + z * z).isqrt()
    };
    let pushed = (
        velocity.0 + mul_q16(boost, wish.0),
        velocity.1 + mul_q16(boost, wish.1),
    );
    let limit = (i64::from(most) * length(wish) / i64::from(Q16_ONE)).max(length(velocity));
    let reached = length(pushed);
    if reached <= limit {
        return pushed;
    }
    // Shorter than `pushed`: both fit.
    let held = |value: i32| i32::try_from(i64::from(value) * limit / reached).unwrap_or(value);
    (held(pushed.0), held(pushed.1))
}

/// The velocity `(x, z)` a carrying floor gives a body standing on it.
pub(crate) fn carry_of(
    moving: &Moving,
    grounded: bool,
    walking: bool,
    sneaking: bool,
) -> (i32, i32) {
    moving
        .carry
        .filter(|carry| grounded && carries(*carry, walking, sneaking))
        .map_or((0, 0), |carry| {
            let [x, _, z] = carry.toward.offset();
            (x * per_tick(carry.speed), z * per_tick(carry.speed))
        })
}

/// `part` thousandths of `value`.
pub(crate) fn share_of(value: u16, part: u16) -> u16 {
    u16::try_from(u32::from(value) * u32::from(part) / 1000).unwrap_or(value)
}

/// Whether `carry` takes along a body that walks or not, sneaks or not.
fn carries(carry: Carry, walking: bool, sneaking: bool) -> bool {
    (carry.walking || !walking) && (carry.sneaking || !sneaking)
}

/// Wish direction `(x, z)` in Q16 (length ≈ 1.0, or 0), from the movement buttons, turned by
/// `yaw`. Yaw 0 faces −Z, a quarter turn faces −X (see `MoveInput::yaw`).
pub(super) fn wish_direction(yaw: u16, buttons: u8) -> (i32, i32) {
    pace_direction(yaw, buttons, Q16_ONE, Q16_ONE)
}

/// [`wish_direction`], as long as `backward` (Q16) on its way back and `sideways` to each side.
fn pace_direction(yaw: u16, buttons: u8, backward: i32, sideways: i32) -> (i32, i32) {
    let axis =
        |plus: u8, minus: u8| i32::from(buttons & plus != 0) - i32::from(buttons & minus != 0);
    let forward = axis(MoveInput::FORWARD, MoveInput::BACK);
    let right = axis(MoveInput::RIGHT, MoveInput::LEFT);
    let (sin, cos) = (sin_q16(yaw), cos_q16(yaw));
    // Forward vector (-sin, -cos), right vector (cos, -sin): rotation of −Z and +X around +Y.
    let ahead = |value: i32| {
        let share = if forward < 0 { backward } else { Q16_ONE };
        mul_q16(forward * value, share)
    };
    let aside = |value: i32| mul_q16(right * value, sideways);
    let mut x = aside(cos) - ahead(sin);
    let mut z = -ahead(cos) - aside(sin);
    if forward != 0 && right != 0 {
        x = mul_q16(x, INV_SQRT_2);
        z = mul_q16(z, INV_SQRT_2);
    }
    (x, z)
}

/// `value × factor` with `factor` in Q16, rounded towards zero (so the sign does not change
/// the magnitude). The product is computed in `i64`, and the result saturates instead of
/// wrapping (unreachable with the bounded velocities, drag factors ≤ 1.0 and fly speed factors
/// ≤ 8.0 used here).
pub(crate) fn mul_q16(value: i32, factor: i32) -> i32 {
    let product = i64::from(value) * i64::from(factor) / i64::from(Q16_ONE);
    i32::try_from(product).unwrap_or(if product < 0 { i32::MIN } else { i32::MAX })
}

/// Applies a drag `factor` (Q16) to a velocity component, on its magnitude: `>> 16` on a
/// negative value rounds towards −∞, so −1 would stay −1 forever. Below [`VELOCITY_EPSILON`]
/// the component snaps to 0.
pub(crate) fn damp(v: i32, factor: i32) -> i32 {
    let damped = mul_q16(v, factor);
    if damped.abs() < VELOCITY_EPSILON {
        0
    } else {
        damped
    }
}

#[cfg(test)]
pub(crate) mod tests;
