//! What a body is to the simulation (ADR 0055): its box, its eyes and its reach, and what it does
//! in one tick, in the integers of `player.rs`. Every movement function takes the [`BodyMotion`] it
//! moves, and everything else that measures a player asks [`PlayerBody`], so that a pack's bodies
//! will go through the code that serves the engine's own, [`BodyMotion::DEFAULT`].
//!
//! Two values are not here, as they are no body's own: what the vertical velocity loses in a tick
//! (`VERTICAL_DRAG` in `player.rs`), and what ordinary ground takes from a walk
//! ([`crate::GROUND_MOMENTUM`]), from which the slip of the other floors is derived.

use bevy::prelude::*;
use game_voxel::{Aabb, SubBlockPos};

use crate::physics::player::{
    AIR_ACCEL, AIR_MOMENTUM, COYOTE_TICKS, FLY_ACCEL, FLY_MOMENTUM, FLY_SPRINT_ACCEL,
    FLY_VERTICAL_ACCEL, GRAVITY, JUMP_BUFFER_TICKS, JUMP_VELOCITY, PLAYER_EYES, PLAYER_HALF_WIDTH,
    PLAYER_HEIGHT, PLAYER_REACH, SNEAK_ACCEL, SPRINT_ACCEL, SPRINT_SPEED, STEP_HEIGHT,
    TERMINAL_FALL_SPEED, WALK_ACCEL,
};
use crate::physics::swim::{LEDGE_KICK, LEDGE_REACH, WADE_DEPTH};

/// A body as the simulation moves it. Lengths in 1/4096 of a block, velocities in units per tick,
/// accelerations in units per tick², factors in Q16.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BodyMotion {
    /// Half of its box's width, on X and on Z.
    pub half_width: i32,
    /// Its box's height.
    pub height: i32,
    /// Its eyes above its feet: its reach starts there, and so does what its player sees.
    pub eyes: i32,
    /// The farthest it edits, from its eyes to the closest point of a block. The client aims
    /// within it; the server adds a slack for latency.
    pub reach: i32,
    pub walk: WalkMotion,
    pub air: AirMotion,
    pub jump: JumpMotion,
    pub fall: FallMotion,
    pub swim: SwimMotion,
    pub fly: FlyMotion,
}

/// On the ground: what a floor's surface then scales (ADR 0051).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct WalkMotion {
    pub accel: i32,
    pub sprint_accel: i32,
    pub sneak_accel: i32,
    /// The speed its sprint reaches on ordinary ground, which a block's drag leaves a share of.
    pub sprint_speed: i32,
    /// The highest rise it steps onto, and the deepest drop it follows, without jumping or
    /// falling; 0: none.
    pub step_height: i32,
}

/// Off the ground, by its own effort.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct AirMotion {
    /// The share of its horizontal velocity it keeps in a tick.
    pub momentum: i32,
    pub accel: i32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct JumpMotion {
    /// Its upward velocity in the tick it jumps, from ordinary ground.
    pub velocity: i32,
    /// Ticks after leaving the ground during which it may still jump.
    pub coyote_ticks: u8,
    /// Ticks a press is remembered while it cannot jump, the press's own included.
    pub buffer_ticks: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FallMotion {
    pub gravity: i32,
    /// The fastest it falls.
    pub max_speed: i32,
}

/// In a fluid, whose own motion sets the speeds (ADR 0047).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SwimMotion {
    /// The deepest fluid it jumps from as on dry ground, standing on the floor.
    pub wade_depth: i32,
    /// How far up it looks for a way out of the fluid.
    pub ledge_reach: i32,
    /// The upward velocity it leaves the fluid with.
    pub ledge_kick: i32,
}

/// Flying at the base speed level, which the others scale.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FlyMotion {
    /// The share of its velocity it keeps in a tick, on every axis.
    pub momentum: i32,
    pub accel: i32,
    pub sprint_accel: i32,
    pub vertical_accel: i32,
}

impl BodyMotion {
    /// The engine's own body: the ordinary player's.
    pub const DEFAULT: Self = Self {
        half_width: PLAYER_HALF_WIDTH,
        height: PLAYER_HEIGHT,
        eyes: PLAYER_EYES,
        reach: PLAYER_REACH,
        walk: WalkMotion {
            accel: WALK_ACCEL,
            sprint_accel: SPRINT_ACCEL,
            sneak_accel: SNEAK_ACCEL,
            sprint_speed: SPRINT_SPEED,
            step_height: STEP_HEIGHT,
        },
        air: AirMotion {
            momentum: AIR_MOMENTUM,
            accel: AIR_ACCEL,
        },
        jump: JumpMotion {
            velocity: JUMP_VELOCITY,
            coyote_ticks: COYOTE_TICKS,
            buffer_ticks: JUMP_BUFFER_TICKS,
        },
        fall: FallMotion {
            gravity: GRAVITY,
            max_speed: TERMINAL_FALL_SPEED,
        },
        swim: SwimMotion {
            wade_depth: WADE_DEPTH,
            ledge_reach: LEDGE_REACH,
            ledge_kick: LEDGE_KICK,
        },
        fly: FlyMotion {
            momentum: FLY_MOMENTUM,
            accel: FLY_ACCEL,
            sprint_accel: FLY_SPRINT_ACCEL,
            vertical_accel: FLY_VERTICAL_ACCEL,
        },
    };

    /// Its box, standing at `feet`: the centre of the bottom face.
    pub const fn aabb(&self, feet: SubBlockPos) -> Aabb {
        Aabb::from_feet(feet, self.half_width, self.height)
    }
}

/// The body of every player. The client and the server must hold the same one, as they must the
/// same blocks; nothing changes it yet (a pack will, bodies step 8).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Deref)]
pub struct PlayerBody(pub BodyMotion);

impl Default for PlayerBody {
    fn default() -> Self {
        Self(BodyMotion::DEFAULT)
    }
}

impl FallMotion {
    /// The slowest upward velocity a bouncing floor gives the body (ADR 0051), a rebound of about
    /// 3 cm under the engine's gravity: below it the body lands instead of trembling on the floor.
    pub const fn min_rebound(&self) -> i32 {
        2 * self.gravity
    }
}
