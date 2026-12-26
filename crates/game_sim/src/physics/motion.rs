//! Blocks that slow, carry or blow a body (ADR 0051, amendment of 2026-12-22): which ones act
//! on it this tick ([`motion_at`]), read before its move, for `player.rs` to apply. Pure and in
//! integers, like the surfaces beside it; a registry where no block moves bodies costs nothing.

use game_voxel::{
    BlockId, BlockPos, BlockRegistry, Face, SubBlockPos,
    motion::{Carry, Drag, Lift},
};

use crate::physics::body::BodyMotion;
use crate::physics::player::{VERTICAL_DRAG, damp};
use crate::physics::surface::{floor_below, part_at, per_tick};
use crate::physics::trig::Q16_ONE;
use crate::{TICK_HZ, VoxelWorld};

/// What moves a body this tick, besides itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Moving {
    /// The strongest of each value among the cells the body is in.
    pub drag: Option<Drag>,
    /// The floor's, or a thin cover's on it.
    pub carry: Option<Carry>,
    /// For each direction (`Face::ALL`'s order), the nearest block pushing that way, its speed
    /// already faded.
    pub lifts: [Option<Lift>; 6],
}

/// What moves `body` with its feet at `feet`: the drags of the cells its middle column crosses,
/// the floor's carry, the lifts of those cells and of the blocks reaching them. `None` if one of
/// its own cells is in an unloaded chunk (the caller freezes the body). A lift is not looked
/// for past an unloaded cell: a client still missing that chunk mispredicts until it comes,
/// where freezing would hold it for a block that may not exist.
pub fn motion_at(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    body: &BodyMotion,
    feet: SubBlockPos,
) -> Option<Moving> {
    let mut moving = Moving::default();
    let Some(reach) = registry.motion_reach() else {
        return Some(moving);
    };
    let bottom = feet.block();
    let top = SubBlockPos::new(feet.x, feet.y + body.height - 1, feet.z).block();
    let column = || (bottom.y..=top.y).map(|y| BlockPos::new(bottom.x, y, bottom.z));
    for pos in column() {
        for motion in parts(world, pos)?.map(|part| registry.motion(part)) {
            if let Some(drag) = motion.drag {
                moving.drag = Some(moving.drag.map_or(drag, |other| stronger(drag, other)));
            }
            if let Some(lift) = motion.lift {
                nearest(&mut moving, lift, 0);
            }
        }
    }
    let carried = |point| Some(registry.motion(part_at(world, registry, point)?).carry);
    moving.carry = carried(feet)?;
    if moving.carry.is_none() {
        moving.carry = carried(floor_below(feet))?;
    }
    // The blocks reaching the body: from each of its cells, back along each direction, until
    // something that collides.
    for (direction, reach) in Face::ALL.into_iter().zip(reach) {
        let mut found: Option<(u8, Lift)> = None;
        // A block above or below is before the body's nearest cell only.
        let starts = match direction {
            Face::PosY => bottom.y..=bottom.y,
            Face::NegY => top.y..=top.y,
            _ => bottom.y..=top.y,
        };
        for start in starts.map(|y| BlockPos::new(bottom.x, y, bottom.z)) {
            let mut pos = start;
            for distance in 1..=reach {
                pos = direction.opposite().neighbor(pos);
                let Some(cell) = parts(world, pos) else {
                    break;
                };
                let mut stops = false;
                for part in cell {
                    if let Some(lift) = registry.motion(part).lift
                        && lift.toward == direction
                        && distance <= lift.reach
                        && found.is_none_or(|(other, _)| distance < other)
                    {
                        found = Some((distance, lift));
                    }
                    stops |= !registry.collision(part).is_empty();
                }
                if stops {
                    break;
                }
            }
        }
        if let Some((distance, lift)) = found {
            nearest(&mut moving, lift, distance);
        }
    }
    Some(moving)
}

/// The blocks of the cell at `pos`, air outside the world; `None` in an unloaded chunk.
fn parts(world: &VoxelWorld, pos: BlockPos) -> Option<impl Iterator<Item = BlockId>> {
    let cell = if pos.is_in_world() {
        world.cell(pos)?
    } else {
        game_voxel::Cell::single(BlockId::AIR)
    };
    Some(cell.parts())
}

/// The more slowing of each value.
fn stronger(a: Drag, b: Drag) -> Drag {
    Drag {
        speed: a.speed.min(b.speed),
        fall: a.fall.min(b.fall),
        rise: a.rise.min(b.rise),
        jump: a.jump.min(b.jump),
        sprint: a.sprint && b.sprint,
        sneaking: a.sneaking || b.sneaking,
    }
}

/// Keeps `lift`, `distance` cells away, unless a nearer one already pushes its way.
fn nearest(moving: &mut Moving, lift: Lift, distance: u8) {
    let slot = Face::ALL
        .iter()
        .zip(&mut moving.lifts)
        .find_map(|(face, slot)| (*face == lift.toward).then_some(slot));
    if let Some(slot @ None) = slot {
        let speed = if lift.fades {
            // From its whole speed in its own cell to a last share in the farthest one.
            let cells = u32::from(lift.reach) + 1;
            let left = cells.saturating_sub(u32::from(distance));
            u16::try_from(u32::from(lift.speed) * left / cells).unwrap_or(lift.speed)
        } else {
            lift.speed
        };
        *slot = Some(Lift { speed, ..lift });
    }
}

/// The push of the lifts along one axis: units per tick, positive towards the axis' positive
/// side.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Push {
    positive: bool,
    /// The speed it brings the body to.
    speed: i32,
    /// The most it adds in a tick.
    step: i32,
}

/// What two opposite lifts do together: the stronger pushes with the difference of their
/// speeds, in its own time; equal ones cancel.
fn net(negative: Option<Lift>, positive: Option<Lift>) -> Option<Push> {
    let speed = |lift: Option<Lift>| lift.map_or(0, |lift| per_tick(lift.speed));
    let difference = speed(positive) - speed(negative);
    let stronger = if difference > 0 { positive } else { negative }?;
    let speed = difference.abs();
    let ticks = i32::try_from(u32::from(stronger.time_ms) * TICK_HZ / 1000)
        .unwrap_or(i32::MAX)
        .max(1);
    (speed > 0).then_some(Push {
        positive: difference > 0,
        speed,
        // Rounded up: a slow lift still moves.
        step: (speed + ticks - 1) / ticks,
    })
}

/// `passive`, the speed a body is left with this tick without its own effort, pushed: at least a
/// step more than it, or than `before`, the speed it had, up to the push's speed. So friction,
/// gravity and drag do not hold a push back, and a body already faster is not slowed.
fn pushed(push: Push, before: i32, passive: i32) -> i32 {
    let sign = if push.positive { 1 } else { -1 };
    let (before, passive) = (sign * before, sign * passive);
    sign * (before
        .max(passive)
        .saturating_add(push.step)
        .min(push.speed))
    .max(passive)
}

/// `after`, the velocity along an axis of a body walking by `walk` this tick, pushed. Against the
/// push it walks in air that moves: it loses the push's speed, however long that one takes to
/// carry a body along. Otherwise its walk adds to what the push does to the rest ([`pushed`]).
fn walked(push: Push, before: i32, after: i32, walk: i32, momentum: i32) -> i32 {
    let sign = if push.positive { 1 } else { -1 };
    if sign * walk < 0 {
        let lost = i64::from(Q16_ONE - momentum) * i64::from(push.speed) / i64::from(Q16_ONE);
        return after + sign * i32::try_from(lost).unwrap_or(push.speed);
    }
    pushed(push, before, after - walk) + walk
}

/// What a body does itself this tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Effort {
    /// Its walk's part of the horizontal velocity.
    pub walk_x: i32,
    pub walk_z: i32,
    /// The share of its horizontal velocity it keeps in a tick, Q16.
    pub momentum: i32,
    /// Whether its vertical velocity is its own: a jump, a climb.
    pub vertical: bool,
    pub sneaking: bool,
}

/// `after`, the velocity a body would have this tick, with the lifts of `moving` (ADR 0051), from
/// `before`, the one it had. A push acts on what the body does not do itself, and its `effort`
/// adds to it: one walks slower against a weak push and is carried back by a strong one. A
/// lift that floats takes the body's weight off.
pub fn blown(
    moving: &Moving,
    before: SubBlockPos,
    after: SubBlockPos,
    effort: Effort,
) -> SubBlockPos {
    let acting = moving
        .lifts
        .map(|lift| lift.filter(|lift| lift.sneaking || !effort.sneaking));
    // `Face::ALL`'s order: −X, +X, −Y, +Y, −Z, +Z.
    let [west, east, down, up, north, south] = acting;
    let mut velocity = after;
    if let Some(push) = net(west, east) {
        velocity.x = walked(push, before.x, after.x, effort.walk_x, effort.momentum);
    }
    if let Some(push) = net(north, south) {
        velocity.z = walked(push, before.z, after.z, effort.walk_z, effort.momentum);
    }
    let sideways = [west, east, north, south];
    if !effort.vertical && sideways.iter().flatten().any(|lift| lift.floats) {
        velocity.y = velocity.y.max(damp(before.y, VERTICAL_DRAG));
    }
    if let Some(push) = net(down, up) {
        // A jump or a climb starts from its own speed, not from the one it replaces.
        let from = if effort.vertical {
            velocity.y
        } else {
            before.y
        };
        velocity.y = pushed(push, from, velocity.y);
    }
    velocity
}

#[cfg(test)]
mod tests;
