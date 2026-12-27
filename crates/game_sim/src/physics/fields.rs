//! What the fields around it do to a body (ADR 0093): drawn towards the middle of a block, or pushed away
//! from it. Pure and in integers, as all that moves here; a world without a field costs nothing.
//!
//! What a field draws weighs nothing, and is held once it is there: a body that goes past the middle would
//! come back, and so on for ever. What a field pushes away keeps its weight.

use game_voxel::{
    BlockPos, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos,
    motion::{Field, MAX_FIELD_REACH},
};

use super::surface::per_tick;
use crate::TICK_HZ;
use crate::world::{VoxelWorld, within_field};

/// How near the middle of a field that draws it a body is held there: half a block.
const HELD: i32 = SUB_BLOCK_UNITS / 2;
/// How fast a held body goes to that middle, along each axis: a tenth of a block in a tick.
const HELD_STEP: i32 = SUB_BLOCK_UNITS / 10;
/// What a field adds to a speed in a tick, below which it does nothing: less would leave a body without
/// weight hanging at the edge.
const LEAST: i64 = 4;

/// What the fields do to a body this tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Drawn {
    /// It goes to the middle of one, that far away, and stays there.
    Held(SubBlockPos),
    /// They pull and push it.
    Pulled {
        /// What they add to its speed, together.
        by: SubBlockPos,
        /// The speed that way past which they add nothing.
        most: i32,
        /// Whether one of them draws it, which takes its weight.
        weightless: bool,
    },
}

/// What the fields of `world` do to a body whose middle is at `point`; `None` where none acts. One in a chunk
/// that is not loaded does nothing until it is.
pub(super) fn drawn_at(world: &VoxelWorld, point: SubBlockPos) -> Option<Drawn> {
    if !world.has_fields() {
        return None;
    }
    let (low, high) = corners(point.block(), MAX_FIELD_REACH);
    let (low, high) = (low.chunk(), high.chunk());
    // The one that holds it: the nearest, then that of the lowest cell.
    let mut held: Option<(i64, BlockPos, SubBlockPos)> = None;
    let mut by = [0_i64; 3];
    let (mut most, mut weightless) = (0, false);
    // All that reach it, not the nearest few: the force would change at once where another becomes one of those,
    // and a body going round such a place gains there at each turn what the air takes from it.
    for x in low.x..=high.x {
        for y in low.y..=high.y {
            for z in low.z..=high.z {
                for (cell, field) in world.acting_fields(ChunkPos::new(x, y, z)) {
                    let Some((to, square)) = within_field(cell, &field, point) else {
                        continue;
                    };
                    if !field.repels
                        && square <= i64::from(HELD) * i64::from(HELD)
                        && held.is_none_or(|(least, of, _)| (square, cell) < (least, of))
                    {
                        held = Some((square, cell, to));
                    }
                    let distance = square.isqrt();
                    let adds = added(&field, distance);
                    if adds < LEAST {
                        continue;
                    }
                    most = most.max(per_tick(field.max_speed));
                    weightless |= !field.repels;
                    // At the very middle there is no way out but one of our own: up.
                    let (to, distance) = if distance == 0 {
                        (SubBlockPos::new(0, -1, 0), 1)
                    } else {
                        (to, distance)
                    };
                    let signed = if field.repels { -adds } else { adds };
                    for (sum, along) in by.iter_mut().zip([to.x, to.y, to.z]) {
                        *sum += i64::from(along) * signed / distance;
                    }
                }
            }
        }
    }
    if let Some((_, _, to)) = held {
        return Some(Drawn::Held(to));
    }
    let [x, y, z] = by.map(units);
    // One that acts has a speed to give.
    (most > 0).then_some(Drawn::Pulled {
        by: SubBlockPos::new(x, y, z),
        most,
        weightless,
    })
}

/// What `field` adds to a speed in a tick, `distance` units from its middle.
fn added(field: &Field, distance: i64) -> i64 {
    let ticks = i64::from(TICK_HZ);
    let whole = i64::from(field.strength) * i64::from(SUB_BLOCK_UNITS) / (1000 * ticks * ticks);
    if !field.fades {
        return whole;
    }
    let reach = i64::from(field.reach) * i64::from(SUB_BLOCK_UNITS);
    whole * (reach - distance).max(0) / reach.max(1)
}

/// The cells that far from `cell` along every axis.
fn corners(cell: BlockPos, far: u8) -> (BlockPos, BlockPos) {
    let by = |by: i32| {
        BlockPos::new(
            cell.x.saturating_add(by),
            cell.y.saturating_add(by),
            cell.z.saturating_add(by),
        )
    };
    let far = i32::from(far);
    (by(-far), by(far))
}

/// A sum of at most 512 speeds (64 fields in each of 8 chunks), far below what an `i32` holds.
fn units(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(0)
}

impl Drawn {
    /// Whether the body has no weight.
    pub const fn weightless(&self) -> bool {
        match self {
            Self::Held(_) => true,
            Self::Pulled { weightless, .. } => *weightless,
        }
    }

    /// `vel`, the speed the body would have without them. They bring it to their own, and never slow one that
    /// goes that way faster.
    pub fn moves(&self, vel: SubBlockPos) -> SubBlockPos {
        match *self {
            Self::Held(to) => {
                let step = |along: i32| along.clamp(-HELD_STEP, HELD_STEP);
                SubBlockPos::new(step(to.x), step(to.y), step(to.z))
            }
            Self::Pulled { by, most, .. } => {
                let dot = |a: SubBlockPos, b: SubBlockPos| {
                    i64::from(a.x) * i64::from(b.x)
                        + i64::from(a.y) * i64::from(b.y)
                        + i64::from(a.z) * i64::from(b.z)
                };
                // Two that undo each other leave nothing.
                let force = dot(by, by).isqrt();
                if force == 0 {
                    return vel;
                }
                let already = dot(vel, by) / force;
                let adds = force.min((i64::from(most) - already).max(0));
                let with = |vel: i32, by: i32| vel + units(i64::from(by) * adds / force);
                SubBlockPos::new(with(vel.x, by.x), with(vel.y, by.y), with(vel.z, by.z))
            }
        }
    }
}

#[cfg(test)]
mod tests;
