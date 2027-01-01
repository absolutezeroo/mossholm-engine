//! A stack of items lying in the world (ADR 0091): a small box that falls, slides, floats and is carried
//! by the blocks that move players, one tick at a time ([`step_lying`]). Pure and in integers: the server
//! steps the real one, the client draws the way of its own with the same function. What its item says of it is a
//! [`LyingMotion`], which both have.
//!
//! A tick reads nothing but the world and the body, so one that a tick leaves as it was rests: it stays there
//! until a cell near it changes, and need not be stepped until then.

use game_voxel::motion::{LyingMotion, MAX_LYING_BOUNCE};
use game_voxel::surface::Surface;
use game_voxel::{Aabb, BlockPos, BlockRegistry, Face, SUB_BLOCK_UNITS, SubBlockPos};
use serde::{Deserialize, Serialize};

use super::body::{BodyMotion, FallMotion};
use super::collision::{Collide, move_aabb, overlaps_solid, rising_cells};
use super::fields::{Drawn, drawn_at};
use super::motion::{Effort, blown, motion_at};
use super::player::{
    AIR_MOMENTUM, GRAVITY, TERMINAL_FALL_SPEED, VELOCITY_EPSILON, VERTICAL_DRAG, carry_of, damp,
    mul_q16,
};
use super::surface::{GroundMotion, per_tick, rebound, surface_at};
use super::swim::{fluid_contact, retention};
use super::trig::{Q16_ONE, cos_q16, sin_q16};
use crate::VoxelWorld;

/// Half of its box's width: the box is a quarter of a block wide and high.
pub const LYING_HALF: i32 = SUB_BLOCK_UNITS / 8;
/// Its box's height.
const HEIGHT: i32 = SUB_BLOCK_UNITS / 4;
/// How fast one that does not float goes down in a fluid: 1.9 blocks per second.
const SINKS: i32 = HEIGHT / 4;
/// The most a tick moves one that a field draws, along each axis and in units, for it to rest there.
const CREEPS: i32 = 1;
/// The share of its vertical speed it keeps in a tick in a fluid, Q16.
const FLUID_KEPT: i32 = 3 * Q16_ONE / 4;
/// How far a tick takes it out of a block it is in: a tenth of a block.
const OUT_STEP: i32 = SUB_BLOCK_UNITS / 10;
/// How fast it is thrown: 6 blocks per second.
const THROW_SPEED: i32 = SUB_BLOCK_UNITS / 5;
/// What is added upwards to a throw, so that one straight ahead makes a curve.
const THROW_RISE: i32 = SUB_BLOCK_UNITS / 15;
/// How far below the eyes a thrown one starts.
const BELOW_EYES: i32 = 3 * SUB_BLOCK_UNITS / 10;
/// The fastest to a side that one leaves a block, and how fast it jumps out of it.
const TOSS_SPREAD: i32 = SUB_BLOCK_UNITS / 15;
const TOSS_RISE: i32 = 2 * SUB_BLOCK_UNITS / 15;
/// How fast a block throws one by a side: 4 blocks per second.
const CAST_SPEED: i32 = 2 * SUB_BLOCK_UNITS / 15;

/// What the functions made for players read of it: its size, and how the engine's body falls.
const AS_BODY: BodyMotion = BodyMotion {
    half_width: LYING_HALF,
    height: HEIGHT,
    ..BodyMotion::DEFAULT
};

/// Where a stack lies and how it moves.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, Serialize, Deserialize)]
pub struct LyingBody {
    /// The middle of the bottom of its box.
    pub at: SubBlockPos,
    /// In units per tick.
    pub vel: SubBlockPos,
    /// Whether it was on something at the end of the last tick.
    pub grounded: bool,
}

impl LyingBody {
    /// One that lies still at `at` until its next tick says otherwise.
    #[must_use]
    pub fn still(at: SubBlockPos) -> Self {
        Self {
            at,
            ..Self::default()
        }
    }

    /// One thrown by a body whose eyes are at `eyes`, the way it looks (`yaw` and `pitch` as in
    /// `MoveInput`). It starts within that body's own box, so never in a block.
    #[must_use]
    pub fn thrown(eyes: SubBlockPos, yaw: u16, pitch: i8) -> Self {
        // A quarter of a turn is 16,384.
        let up = i32::from(pitch.max(-127)) * 16_384 / 127;
        let angle = u16::try_from(up.rem_euclid(65_536)).unwrap_or(0);
        let ahead = mul_q16(THROW_SPEED, cos_q16(angle));
        Self {
            at: SubBlockPos::new(eyes.x, eyes.y - BELOW_EYES, eyes.z),
            vel: SubBlockPos::new(
                -mul_q16(ahead, sin_q16(yaw)),
                mul_q16(THROW_SPEED, sin_q16(angle)) + THROW_RISE,
                -mul_q16(ahead, cos_q16(yaw)),
            ),
            grounded: false,
        }
    }

    /// One that jumps out of the middle of `cell`, a little to a side that `draw` picks.
    #[must_use]
    pub fn tossed(cell: BlockPos, draw: u32) -> Self {
        let corner = SubBlockPos::from_block(cell);
        let half = SUB_BLOCK_UNITS / 2;
        let [a, b, ..] = draw.to_le_bytes();
        let side = |byte: u8| (i32::from(byte) - 128) * TOSS_SPREAD / 128;
        Self {
            at: SubBlockPos::new(
                corner.x + half,
                corner.y + half - HEIGHT / 2,
                corner.z + half,
            ),
            vel: SubBlockPos::new(side(a), TOSS_RISE, side(b)),
            grounded: false,
        }
    }

    /// One that a block at `cell` throws by its side `side`: from the middle of the cell beside it, that way
    /// and a little to a side that `draw` picks.
    #[must_use]
    pub fn cast(cell: BlockPos, side: Face, draw: u32) -> Self {
        let tossed = Self::tossed(side.neighbor(cell), draw);
        let [x, y, z] = side.offset().map(|along| along * CAST_SPEED);
        // Upwards and downwards there is nothing to jump over.
        let rise = if y == 0 { tossed.vel.y } else { y };
        Self {
            vel: SubBlockPos::new(tossed.vel.x + x, rise, tossed.vel.z + z),
            ..tossed
        }
    }

    /// Its box.
    #[must_use]
    pub fn aabb(&self) -> Aabb {
        Aabb::from_feet(self.at, LYING_HALF, HEIGHT)
    }

    /// Its middle: what a field draws, or pushes away.
    #[must_use]
    pub fn middle(&self) -> SubBlockPos {
        SubBlockPos::new(self.at.x, self.at.y + HEIGHT / 2, self.at.z)
    }

    /// The cell its middle is in: where it is said to lie.
    #[must_use]
    pub fn cell(&self) -> BlockPos {
        self.middle().block()
    }
}

/// `body`, of an item that moves as `motion` says, one tick later: the same when it rests. `None` when a cell it needs is in an unloaded chunk: it
/// waits where it is, neither falling nor at rest.
#[must_use]
pub fn step_lying(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    body: &LyingBody,
    motion: &LyingMotion,
) -> Option<LyingBody> {
    let aabb = body.aabb();
    if rising_cells(aabb).any(|cell| world.block(cell).is_none()) {
        return None;
    }
    let contact = fluid_contact(world, registry, aabb)?;
    let moving = motion_at(world, registry, &AS_BODY, body.at)?;
    let surface = surface_at(world, registry, body.at)?;
    if overlaps_solid(world, registry, aabb) {
        return Some(leave_block(world, registry, body));
    }

    let drawn = drawn_at(world, body.middle());
    let (carry_x, carry_z) = carry_of(&moving, body.grounded, false, false);
    let momentum = match &contact {
        Some(contact) => retention(contact.motion.half_life_ms),
        None if body.grounded => slides(GroundMotion::on(&AS_BODY.walk, surface).momentum, motion),
        None => AIR_MOMENTUM,
    };
    let mut vel = body.vel;
    if let Some(contact) = &contact {
        let current = per_tick(contact.motion.current);
        vel.x = towards(vel.x, carry_x + mul_q16(current, contact.flow.0), momentum);
        vel.z = towards(vel.z, carry_z + mul_q16(current, contact.flow.1), momentum);
        vel.y = towards(vel.y, rises(contact.height, motion), FLUID_KEPT);
    } else if let Some(drawn) = &drawn {
        vel = glides(vel, (carry_x, carry_z), momentum, (drawn, motion));
    } else {
        vel.x = towards(vel.x, carry_x, momentum);
        vel.z = towards(vel.z, carry_z, momentum);
        let (weight, fastest) = falls(motion);
        vel.y = damp((vel.y - weight).max(-fastest), VERTICAL_DRAG);
    }
    if let Some(drag) = moving.drag {
        let share = |v: i32| v * i32::from(drag.speed) / 1000;
        vel.x = share(vel.x);
        vel.z = share(vel.z);
        vel.y = vel.y.clamp(-per_tick(drag.fall), per_tick(drag.rise));
    }
    let effort = Effort {
        momentum,
        ..Effort::default()
    };
    vel = blown(&moving, body.vel, vel, effort);
    if let Some(drawn) = &drawn {
        vel = drawn.moves(vel);
    }

    let moved = move_aabb(world, registry, aabb, vel, Collide::Blocks);
    if moved.frozen {
        return None;
    }
    let at = SubBlockPos::new(
        body.at.x + moved.moved.x,
        body.at.y + moved.moved.y,
        body.at.z + moved.moved.z,
    );
    let mut grounded = false;
    if moved.hit_x {
        vel.x = thrown_back((body.vel.x, vel.x), motion);
    }
    if moved.hit_z {
        vel.z = thrown_back((body.vel.z, vel.z), motion);
    }
    if moved.hit_y {
        let landed = vel.y < 0;
        vel.y = if landed {
            let floor = surface_at(world, registry, at)?;
            let back = lands((body.vel.y, vel.y), floor, motion, contact.is_some());
            grounded = back.is_none();
            back.unwrap_or(0)
        } else {
            thrown_back((body.vel.y, vel.y), motion)
        };
    }
    let next = LyingBody { at, vel, grounded };
    if drawn.is_some() && creeps(body, &next) {
        return Some(LyingBody {
            grounded,
            ..LyingBody::still(body.at)
        });
    }
    Some(next)
}

/// What one that moves as `motion` says gains in a tick as it falls, and its fastest fall.
fn falls(motion: &LyingMotion) -> (i32, i32) {
    let share = i32::from(motion.gravity);
    (
        GRAVITY * share / 100,
        TERMINAL_FALL_SPEED * share.min(100) / 100,
    )
}

/// How fast it goes up in a fluid that covers `covered` of it: up while that is more than when it floats, down
/// while it is less.
fn rises(covered: i32, motion: &LyingMotion) -> i32 {
    let Some(out) = motion.floats else {
        return -SINKS;
    };
    let floats = HEIGHT * (100 - i32::from(out)) / 100;
    let aim = (covered.min(HEIGHT) - floats) / 4;
    if aim.abs() < VELOCITY_EPSILON { 0 } else { aim }
}

/// What it keeps of its speed on a floor that lets others keep `kept`, Q16.
fn slides(kept: i32, motion: &LyingMotion) -> i32 {
    let lost = i64::from(Q16_ONE - kept) * 100;
    let lost = lost.checked_div(i64::from(motion.slides));
    let most = i64::from(Q16_ONE);
    let lost = lost.map_or(most, |lost| lost.clamp(0, most));
    Q16_ONE - i32::try_from(lost).unwrap_or(Q16_ONE)
}

/// The least speed at which its own bounce throws it back.
const THROWN_BACK: i32 = AS_BODY.fall.min_rebound();

/// Its own bounce, for one that comes against a block at a speed that is `now`, and `was` a tick before: nothing for a
/// slow one, nor for what this tick alone pushes there. So one that rests against a block, however hard something
/// holds it there, stays.
fn springs((was, now): (i32, i32), motion: &LyingMotion) -> u8 {
    let came = if was.signum() == now.signum() {
        was.abs().min(now.abs())
    } else {
        0
    };
    if came < THROWN_BACK { 0 } else { motion.bounce }
}

/// The upward speed it has after it came down on `floor` ([`springs`]), whose bounce its own is added to, never past
/// [`MAX_LYING_BOUNCE`] by it. `None`: it stays there. `wet`: in a fluid, which brings it down whatever its weight.
fn lands(speeds: (i32, i32), floor: Surface, motion: &LyingMotion, wet: bool) -> Option<i32> {
    let both = floor.bounce.saturating_add(springs(speeds, motion));
    let floor = Surface {
        bounce: both.min(MAX_LYING_BOUNCE).max(floor.bounce),
        ..floor
    };
    let (weight, _) = falls(motion);
    // A light one comes down in a fluid as fast as any, and would be thrown back each time, for ever.
    let weight = if wet { weight.max(GRAVITY) } else { weight };
    let fall = FallMotion {
        gravity: weight,
        falling: weight,
        ..AS_BODY.fall
    };
    rebound(-speeds.1, floor, false, &fall).filter(|&up| up > 0)
}

/// The speed it has after `speeds` ([`springs`]) led it into a wall or a ceiling.
fn thrown_back(speeds: (i32, i32), motion: &LyingMotion) -> i32 {
    -speeds.1 * i32::from(springs(speeds, motion)) / 100
}

/// The speed of one that `drawn` acts on, before what that adds. The air holds it up and down as it does to
/// the sides: one that falls keeps more, and would go up and down for long around the height where what pushes
/// it bears its weight. And a slow speed is not brought to nothing, as it is elsewhere: that would hold back
/// what a weak field begins to move. Each tick still takes one unit of it at least, so it comes to rest.
fn glides(
    vel: SubBlockPos,
    carry: (i32, i32),
    momentum: i32,
    (drawn, motion): (&Drawn, &LyingMotion),
) -> SubBlockPos {
    let kept = |vel: i32, aim: i32| aim + mul_q16(vel - aim, momentum);
    let (weight, fastest) = falls(motion);
    let weight = if drawn.weightless() { 0 } else { weight };
    let falls = mul_q16(vel.y, AIR_MOMENTUM) - weight;
    SubBlockPos::new(
        kept(vel.x, carry.0),
        falls.max(-fastest),
        kept(vel.z, carry.1),
    )
}

/// Whether a tick took `body` nowhere, `next` being what it made of it: the fields around it bear one another,
/// its weight or what it leans on, but for the units lost in rounding.
fn creeps(body: &LyingBody, next: &LyingBody) -> bool {
    let little = |from: SubBlockPos, to: SubBlockPos| {
        [to.x - from.x, to.y - from.y, to.z - from.z]
            .iter()
            .all(|along| along.abs() <= CREEPS)
    };
    little(body.at, next.at) && little(SubBlockPos::default(), next.vel)
}

/// `velocity` brought towards `aim`, which it reaches exactly, keeping `kept` (Q16) of what parts them.
fn towards(velocity: i32, aim: i32, kept: i32) -> i32 {
    aim + damp(velocity - aim, kept)
}

/// `body`, whose box is in a block, one tick on its way out: back into the cell its middle is in when that one has
/// room, else by the nearest side whose cell has, else up. It stays where it is under the world's ceiling.
fn leave_block(world: &VoxelWorld, registry: &BlockRegistry, body: &LyingBody) -> LyingBody {
    let cell = body.cell();
    let (low, high) = (
        SubBlockPos::from_block(cell),
        SubBlockPos::from_block(BlockPos::new(cell.x + 1, cell.y + 1, cell.z + 1)),
    );
    // Its middle's own cell has room: only its edge is in the block beside it.
    let inside = SubBlockPos::new(
        body.at.x.clamp(low.x + LYING_HALF, high.x - LYING_HALF),
        body.at.y.min(high.y - HEIGHT),
        body.at.z.clamp(low.z + LYING_HALF, high.z - LYING_HALF),
    );
    if inside != body.at && !overlaps_solid(world, registry, LyingBody::still(inside).aabb()) {
        let nearer = |from: i32, to: i32| from + (to - from).clamp(-OUT_STEP, OUT_STEP);
        return LyingBody::still(SubBlockPos::new(
            nearer(body.at.x, inside.x),
            nearer(body.at.y, inside.y),
            nearer(body.at.z, inside.z),
        ));
    }
    let aabb = body.aabb();
    // How far it is, that way, from being wholly out of the cell.
    let ways = [
        (Face::NegX, aabb.max.x - low.x),
        (Face::PosX, high.x - aabb.min.x),
        (Face::NegZ, aabb.max.z - low.z),
        (Face::PosZ, high.z - aabb.min.z),
    ];
    let along = |face: Face, distance: i32| {
        let [x, y, z] = face.offset();
        SubBlockPos::new(x * distance, y * distance, z * distance)
    };
    let side = ways
        .into_iter()
        .filter(|&(face, distance)| {
            !overlaps_solid(world, registry, aabb.translated(along(face, distance)))
        })
        .min_by_key(|&(_, distance)| distance);
    let (face, distance) = side.unwrap_or((Face::PosY, OUT_STEP));
    if side.is_none() && !face.neighbor(cell).is_in_world() {
        return LyingBody::still(body.at);
    }
    let step = along(face, distance.clamp(1, OUT_STEP));
    LyingBody {
        at: SubBlockPos::new(body.at.x + step.x, body.at.y + step.y, body.at.z + step.z),
        vel: along(face, OUT_STEP),
        grounded: false,
    }
}

#[cfg(test)]
mod tests;
