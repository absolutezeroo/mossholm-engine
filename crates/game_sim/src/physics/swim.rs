//! Bodies in fluids (ADR 0047; ADR 0008 amendment): what fluid a body is in and where
//! it flows ([`fluid_contact`]), and how it moves a swimmer ([`swim`]). Pure and in integers,
//! read from the fluid layer alone: the simulation never computes a flow, it reads levels.
//!
//! A fluid's motion is authored as terminal speeds and half-lives ([`FluidMotion`]). Each tick
//! brings the velocity closer to the speed the body's input and the current aim for, by the
//! share the half-life says, rounded so that it gets there: Minecraft's acceleration under
//! drag, but the authored speeds are reached exactly, where accelerations of a few units would
//! round away several percent of them.

use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, SUB_BLOCK_UNITS, fluid::FluidMotion, motion::Drag,
};
use game_voxel::{SubBlockPos, surface::Surface};

use crate::physics::body::{BodyMotion, Modes};
use crate::physics::motion::{Effort, Moving};
use crate::physics::player::{PlayerState, Strokes, carry_of, mul_q16, share_of};
use crate::physics::surface::{jump_velocity, per_tick};
use crate::physics::trig::Q16_ONE;
use crate::{TICK_HZ, VoxelWorld};

/// The deepest fluid a body standing on the ground jumps from as on dry ground; deeper, JUMP
/// swims up (Minecraft's 0.4 block).
pub(crate) const WADE_DEPTH: i32 = 2 * SUB_BLOCK_UNITS / 5;
/// How far up a swimmer pushing against something looks for a way out of the fluid
/// (Minecraft's 0.6 block).
pub(crate) const LEDGE_REACH: i32 = 3 * SUB_BLOCK_UNITS / 5;
/// The upward speed it is then given, units per tick: Minecraft's 0.3 block per tick at 20 Hz,
/// enough to land on a full block beside a source.
pub(crate) const LEDGE_KICK: i32 = 819;

/// The fluid a body is in.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FluidContact {
    /// The fluid whose surface is the highest among the cells the body is in.
    pub fluid: BlockId,
    pub motion: FluidMotion,
    /// How high it stands above the bottom of the body, in units; above 0.
    pub height: i32,
    /// Where it flows at the middle of the body, `(x, z)` in Q16: length 1.0, or 0 when still.
    pub flow: (i32, i32),
}

/// What a body comes to in a fluid by its own strokes ([`swim`]), in units per tick: for who is to work out its way.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct SwimSpeeds {
    pub across: i32,
    pub sprint: i32,
    pub up: i32,
    pub down: i32,
    /// The share of its speed it keeps in a tick when it does nothing, Q16, below 1.0; while it sprints, sideways.
    pub momentum: i32,
    pub sprint_momentum: i32,
}

impl SwimSpeeds {
    /// Those of `body` in a fluid of `motion`, with nothing else in it.
    #[must_use]
    pub fn of(body: &BodyMotion, motion: &FluidMotion) -> Self {
        let own = &body.swim;
        let up = per_tick(share_of(motion.rise, own.rise));
        let sink = per_tick(motion.sink) * i32::from(own.sink) / 1000;
        Self {
            across: per_tick(share_of(motion.swim, own.speed)),
            sprint: per_tick(share_of(motion.sprint, own.sprint)),
            up,
            down: (up + 2 * sink).max(0),
            momentum: retention(motion.half_life_ms),
            sprint_momentum: retention(motion.sprint_half_life_ms),
        }
    }
}

/// The fluid the body `aabb` is in, `Some(None)` when it is dry. `None` if one of its cells, or
/// the one above a fluid it is in, is in an unloaded chunk: the caller freezes the body, never
/// "dry", or it would fall through a fluid it has not received.
pub fn fluid_contact(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
) -> Option<Option<FluidContact>> {
    let mut found: Option<FluidContact> = None;
    for pos in aabb.cells().filter(|pos| pos.is_in_world()) {
        let fluid = world.fluid(pos)?;
        let Some(motion) = registry.fluid_motion(fluid) else {
            continue;
        };
        let surface = SubBlockPos::from_block(pos).y + depth(world, registry, pos, fluid)?;
        let height = surface - aabb.min.y;
        if height > found.map_or(0, |contact| contact.height) {
            found = Some(FluidContact {
                fluid,
                motion: *motion,
                height,
                flow: (0, 0),
            });
        }
    }
    if let Some(contact) = &mut found {
        contact.flow = flow_through(world, registry, aabb, contact.fluid);
    }
    Some(found)
}

/// The fluid the point `at` is in, `Some(None)` when it is dry; `None` if its cell, or the one above
/// a fluid, is in an unloaded chunk.
pub fn fluid_at(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    at: SubBlockPos,
) -> Option<Option<BlockId>> {
    let pos = at.block();
    if !pos.is_in_world() {
        return Some(None);
    }
    let fluid = world.fluid(pos)?;
    if registry.fluid_motion(fluid).is_none() {
        return Some(None);
    }
    let surface = SubBlockPos::from_block(pos).y + depth(world, registry, pos, fluid)?;
    Some((at.y < surface).then_some(fluid))
}

/// Whether `a` and `b` are states of one fluid.
fn same_fluid(registry: &BlockRegistry, a: BlockId, b: BlockId) -> bool {
    registry.fluid(a).is_some() && registry.block_type(a) == registry.block_type(b)
}

/// How high `fluid` stands in its cell at `pos`, in units: the whole cell under the same fluid.
/// `None` if the cell above is in an unloaded chunk.
fn depth(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    pos: BlockPos,
    fluid: BlockId,
) -> Option<i32> {
    let above = BlockPos::new(pos.x, pos.y + 1, pos.z);
    if above.is_in_world() && same_fluid(registry, fluid, world.fluid(above)?) {
        return Some(SUB_BLOCK_UNITS);
    }
    Some(own_depth(registry, fluid))
}

/// How high `fluid` stands by its level alone, in units.
fn own_depth(registry: &BlockRegistry, fluid: BlockId) -> i32 {
    registry
        .fluid(fluid)
        .map_or(0, |state| i32::from(state.surface()) * SUB_BLOCK_UNITS / 16)
}

/// The direction `fluid` flows through the cells of the middle column of `aabb`, in Q16.
fn flow_through(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    fluid: BlockId,
) -> (i32, i32) {
    let middle = |min: i32, max: i32| min + (max - min) / 2;
    let (x, z) = (
        middle(aabb.min.x, aabb.max.x),
        middle(aabb.min.z, aabb.max.z),
    );
    let bottom = SubBlockPos::new(x, aabb.min.y, z).block();
    let top = SubBlockPos::new(x, aabb.max.y - 1, z).block();
    let (mut sum_x, mut sum_z) = (0_i64, 0_i64);
    for y in bottom.y..=top.y {
        let pos = BlockPos::new(bottom.x, y, bottom.z);
        let Some(here) = known_fluid(world, pos).filter(|&here| same_fluid(registry, fluid, here))
        else {
            continue;
        };
        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
            let beside = BlockPos::new(pos.x + dx, y, pos.z + dz);
            let drop = i64::from(drop_towards(world, registry, here, beside));
            sum_x += i64::from(dx) * drop;
            sum_z += i64::from(dz) * drop;
        }
    }
    let length = (sum_x * sum_x + sum_z * sum_z).isqrt();
    if length == 0 {
        return (0, 0);
    }
    let unit = |sum: i64| i32::try_from(sum * i64::from(Q16_ONE) / length).unwrap_or(0);
    (unit(sum_x), unit(sum_z))
}

/// The fluid at `pos`; `None` outside the world and in an unloaded chunk.
fn known_fluid(world: &VoxelWorld, pos: BlockPos) -> Option<BlockId> {
    pos.is_in_world().then(|| world.fluid(pos)).flatten()
}

/// How much lower than `fluid` the same fluid stands in the cell `beside` it, or in the one
/// under that when `beside` lets it fall there (negative: higher); 0 when neither holds it. A
/// cell not loaded pushes nowhere: freezing would hold a body for a fluid that may not exist.
fn drop_towards(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    fluid: BlockId,
    beside: BlockPos,
) -> i32 {
    let level_at =
        |pos| known_fluid(world, pos).filter(|&other| same_fluid(registry, fluid, other));
    let own = own_depth(registry, fluid);
    if let Some(other) = level_at(beside) {
        return own - own_depth(registry, other);
    }
    let open = beside.is_in_world()
        && world
            .cell(beside)
            .is_some_and(|cell| cell.parts().all(|part| registry.collision(part).is_empty()));
    let below = BlockPos::new(beside.x, beside.y - 1, beside.z);
    match level_at(below).filter(|_| open) {
        // A whole block lower.
        Some(other) => own + SUB_BLOCK_UNITS - own_depth(registry, other),
        None => 0,
    }
}

/// The velocity update of `step_player` for a body in a fluid.
///
/// - The body goes towards its wish at the fluid's swimming speed (`sprint` while it sprints),
///   plus the current; JUMP rises, SNEAK sinks as much faster than the body does by itself,
///   both cancel; sprinting sideways keeps the depth.
/// - Standing in a fluid at most as high as the body wades, JUMP jumps as on dry ground, but for
///   what only dry ground gives (ADR 0055): no sprint boost, and letting go does not cut it.
/// - The drag and the carrying floor of the blocks it is in act on it as on a walker.
pub(crate) fn swim(
    next: &mut PlayerState,
    body: &BodyMotion,
    contact: &FluidContact,
    surface: Surface,
    strokes: Strokes,
    moving: &Moving,
) -> Effort {
    let motion = &contact.motion;
    let grounded = next.movement.on_ground;
    let wading = grounded && contact.height <= body.swim.wade_depth;
    // Wading it goes on its feet; deeper, a body that cannot swim is left to the fluid.
    let mode = if wading { Modes::WALK } else { Modes::SWIM };
    let strokes = if body.can.has(mode) {
        strokes
    } else {
        Strokes {
            wish_x: 0,
            wish_z: 0,
            jump: false,
            sneak: false,
            ..strokes
        }
    };
    let own = &body.swim;
    let walking = strokes.wish_x != 0 || strokes.wish_z != 0;
    let drag = moving
        .drag
        .filter(|drag| drag.sneaking || !strokes.sneak)
        .unwrap_or(Drag::NONE);
    let sprinting = strokes.sprint && drag.sprint && walking && !strokes.sneak;
    let momentum = retention(motion.half_life_ms);
    let (speed, momentum_sideways) = if sprinting {
        let speed = share_of(motion.sprint, own.sprint);
        (speed, retention(motion.sprint_half_life_ms))
    } else {
        (share_of(motion.swim, own.speed), momentum)
    };
    let speed = per_tick(share_of(speed, drag.speed));
    let current = per_tick(share_of(motion.current, own.current));
    let (carry_x, carry_z) = carry_of(moving, grounded, walking, strokes.sneak);
    let aim =
        |wish: i32, flow: i32, carry: i32| mul_q16(speed, wish) + mul_q16(current, flow) + carry;
    let before = next.vel;
    next.vel.x = approach(
        before.x,
        aim(strokes.wish_x, contact.flow.0, carry_x),
        momentum_sideways,
    );
    next.vel.z = approach(
        before.z,
        aim(strokes.wish_z, contact.flow.1, carry_z),
        momentum_sideways,
    );

    // Nothing to jump from but the ground, and only in a shallow fluid.
    next.movement.coyote_ticks = 0;
    next.movement.jumping = false;
    if !wading {
        next.movement.jump_buffer_ticks = 0;
    } else if strokes.jump_pressed {
        next.movement.jump_buffer_ticks = body.jump.buffer_ticks;
    }
    let jump = share_of(surface.jump, drag.jump);
    let jumped = wading && next.movement.jump_buffer_ticks > 0 && body.jumps(jump);
    if jumped {
        next.vel.y = jump_velocity(body, jump);
        next.movement.jump_buffer_ticks = 0;
    } else {
        next.movement.jump_buffer_ticks = next.movement.jump_buffer_ticks.saturating_sub(1);
        let rise = per_tick(share_of(motion.rise, own.rise));
        // At most three times 2,731 units.
        let sink = per_tick(motion.sink) * i32::from(own.sink) / 1000;
        let rises = strokes.jump && !wading;
        let aimed = match (rises, strokes.sneak) {
            (true, false) => rise,
            // The same effort downwards, and the weight.
            // One that floats up more than it can swim down stays where it is.
            (false, true) => -(rise + 2 * sink).max(0),
            _ if sprinting => 0,
            _ => -sink,
        };
        next.vel.y =
            approach(before.y, aimed, momentum).clamp(-per_tick(drag.fall), per_tick(drag.rise));
    }
    let share = |wish: i32| mul_q16(mul_q16(speed, wish), Q16_ONE - momentum_sideways);
    Effort {
        walk_x: share(strokes.wish_x),
        walk_z: share(strokes.wish_z),
        momentum: momentum_sideways,
        vertical: jumped,
        sneaking: strokes.sneak,
    }
}

/// `velocity` a tick closer to `aimed`, keeping `momentum` (Q16) of the difference; at least a
/// unit closer, so it gets there.
fn approach(velocity: i32, aimed: i32, momentum: i32) -> i32 {
    aimed + mul_q16(velocity - aimed, momentum)
}

/// The share of its speed a body keeps in a tick when it keeps half of it in `half_life_ms`,
/// Q16, below 1.0: `2^(-1000 / (TICK_HZ × half_life))`.
pub(crate) fn retention(half_life_ms: u16) -> i32 {
    // At most 1000 / 30 = 33.3 half-lives in a tick.
    kept_after((1000_u64 << 16) / (u64::from(TICK_HZ) * u64::from(half_life_ms.max(1))))
}

/// The share kept after `exponent` half-lives (Q16, at most 40): `2^-exponent` in Q16, below 1.0.
pub(crate) fn kept_after(exponent: u64) -> i32 {
    // By the binary digits of the exponent, each worth a square root of the one before.
    let (whole, fraction) = (exponent >> 16, exponent & 0xffff);
    // Q32, from 1.0; `digit` goes through 2^(-1/2), 2^(-1/4)...
    let mut kept = 1_u64 << 32;
    let mut digit = 1_u64 << 31;
    for bit in (0..16).rev() {
        digit = (digit << 32).isqrt();
        if fraction >> bit & 1 == 1 {
            // `digit` is below 2^32, so the product fits.
            kept = (kept * digit) >> 32;
        }
    }
    i32::try_from((kept >> whole) >> 16)
        .unwrap_or(Q16_ONE)
        .min(Q16_ONE - 1)
}

#[cfg(test)]
mod tests;
