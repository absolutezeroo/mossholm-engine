//! Axis-by-axis sweep of a box through the voxel world (ADR 0008, Minecraft method).
//!
//! Pure functions, no Bevy: the client prediction and the server run exactly this code.

use game_voxel::{Aabb, BlockFlags, BlockRegistry, SubBlockPos};

use crate::VoxelWorld;

/// Outcome of [`move_aabb`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct MoveResult {
    /// Displacement actually applied (the requested delta, clamped by the solid blocks).
    pub moved: SubBlockPos,
    /// `true` on an axis where a block stopped the movement (that velocity component must be
    /// zeroed by the caller).
    pub hit_x: bool,
    pub hit_y: bool,
    pub hit_z: bool,
    /// A cell needed for the sweep is in an unloaded chunk: nothing moved, nothing was hit.
    pub frozen: bool,
}

/// Moves `aabb` by `delta` through `world`, one axis at a time: Y first, then the horizontal
/// axis with the largest movement (X on a tie), then the other one.
///
/// Every axis is clamped against every solid block of the region swept by the whole move, so
/// nothing can tunnel through a block, whatever the speed. Only the blocked component stops,
/// so the box slides along walls. A box already overlapping a block (e.g. a block placed on it)
/// ignores that block and can walk out of it.
///
/// Blocks with [`BlockFlags::SOLID`] in `registry` collide, as full cubes; ids missing from
/// it are solid. Cells outside the world (`BlockPos::is_in_world`: the ceiling at
/// `WORLD_MAX_Y`, the floor at `WORLD_MIN_Y`, the horizontal border) are solid too: a wall,
/// since their chunks never exist (ADR 0026 amendment). If any other cell of the swept region
/// is unknown (chunk not loaded), the box does not move at all (`frozen`): an unloaded chunk
/// is never read as air.
///
/// Cost grows with the swept volume: callers bound `delta` (terminal velocity).
pub fn move_aabb(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    delta: SubBlockPos,
) -> MoveResult {
    let swept = Aabb {
        min: SubBlockPos::new(
            aabb.min.x + delta.x.min(0),
            aabb.min.y + delta.y.min(0),
            aabb.min.z + delta.z.min(0),
        ),
        max: SubBlockPos::new(
            aabb.max.x + delta.x.max(0),
            aabb.max.y + delta.y.max(0),
            aabb.max.z + delta.z.max(0),
        ),
    };

    // Collect the solid blocks once. `cells()` has a fixed order, so the result is deterministic
    // (it would be anyway: clamping takes a minimum, which does not depend on the order).
    let mut solids: Vec<Aabb> = Vec::new();
    for cell in swept.cells() {
        // Outside the world first: its chunks are never loaded, so it would freeze forever.
        if !cell.is_in_world() {
            solids.push(Aabb::block(cell));
            continue;
        }
        match world.block(cell) {
            None => {
                return MoveResult {
                    frozen: true,
                    ..MoveResult::default()
                };
            }
            Some(block) if registry.is(block, BlockFlags::SOLID) => solids.push(Aabb::block(cell)),
            Some(_) => {}
        }
    }

    let mut result = MoveResult::default();
    let mut current = aabb;

    let dy = clamp_axis(&solids, current, Axis::Y, delta.y);
    result.hit_y = dy != delta.y;
    result.moved.y = dy;
    current = current.translated(SubBlockPos::new(0, dy, 0));

    // Dominant horizontal axis first (Minecraft since 1.14): moving diagonally into a corner
    // keeps the larger component.
    let order = if delta.x.abs() >= delta.z.abs() {
        [Axis::X, Axis::Z]
    } else {
        [Axis::Z, Axis::X]
    };
    for axis in order {
        match axis {
            Axis::X => {
                let dx = clamp_axis(&solids, current, Axis::X, delta.x);
                result.hit_x = dx != delta.x;
                result.moved.x = dx;
                current = current.translated(SubBlockPos::new(dx, 0, 0));
            }
            Axis::Z => {
                let dz = clamp_axis(&solids, current, Axis::Z, delta.z);
                result.hit_z = dz != delta.z;
                result.moved.z = dz;
                current = current.translated(SubBlockPos::new(0, 0, dz));
            }
            Axis::Y => {}
        }
    }
    result
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
    Z,
}

/// `(min, max)` of `b` on `axis`.
fn span(b: Aabb, axis: Axis) -> (i32, i32) {
    match axis {
        Axis::X => (b.min.x, b.max.x),
        Axis::Y => (b.min.y, b.max.y),
        Axis::Z => (b.min.z, b.max.z),
    }
}

/// Shortens `d` (movement of `moving` along `axis`) so that `moving` does not enter any of
/// `solids`. Only blocks that strictly overlap `moving` on the two other axes can block it.
fn clamp_axis(solids: &[Aabb], moving: Aabb, axis: Axis, mut d: i32) -> i32 {
    let others: [Axis; 2] = match axis {
        Axis::X => [Axis::Y, Axis::Z],
        Axis::Y => [Axis::X, Axis::Z],
        Axis::Z => [Axis::X, Axis::Y],
    };
    for &solid in solids {
        let overlaps_others = others.iter().all(|&o| {
            let (a_min, a_max) = span(moving, o);
            let (b_min, b_max) = span(solid, o);
            a_min < b_max && b_min < a_max
        });
        if !overlaps_others {
            continue;
        }
        let (m_min, m_max) = span(moving, axis);
        let (s_min, s_max) = span(solid, axis);
        if d > 0 && m_max <= s_min {
            d = d.min(s_min - m_max);
        } else if d < 0 && m_min >= s_max {
            d = d.max(s_max - m_min);
        }
    }
    d
}

#[cfg(test)]
mod tests;
