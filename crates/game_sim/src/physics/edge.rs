//! Keeping a walking body on what it stands on (ADR 0055, `edge_guard`): how much of a tick's
//! sideways move leaves something under it.

use game_voxel::{Aabb, BlockRegistry, SubBlockPos};

use crate::VoxelWorld;
use crate::physics::collision::{Collide, move_aabb};

/// A move is cut to this many parts at most: a tick's walk to within a few thousandths of a block.
const PARTS: i32 = 64;

/// `sideways` cut so that `aabb`, once there, has a floor at most `drop` units lower: along an
/// edge it slides, against it it stops, over it by all but a last part of its box. The walls count
/// (the move stops at them), and a floor in an unloaded chunk is none: never a guess. Two
/// sweeps of the box away from an edge, about twenty sliding along one, 44 at most in a corner.
pub(crate) fn kept_on_ground(
    world: &VoxelWorld,
    registry: &BlockRegistry,
    aabb: Aabb,
    sideways: SubBlockPos,
    drop: i32,
) -> SubBlockPos {
    let stands = |x: i32, z: i32| {
        let sweep = |from: Aabb, by| move_aabb(world, registry, from, by, Collide::Blocks);
        let there = sweep(aabb, SubBlockPos::new(x, 0, z));
        // The move itself freezes the body then.
        there.frozen || {
            let down = sweep(aabb.translated(there.moved), SubBlockPos::new(0, -drop, 0));
            !down.frozen && down.hit_y
        }
    };
    let cut = |x: i32, z: i32| {
        if stands(x, z) {
            return (x, z);
        }
        let part = |parts: i32| (x * parts / PARTS, z * parts / PARTS);
        let (mut low, mut high) = (0, PARTS);
        while high - low > 1 {
            let middle = low + (high - low) / 2;
            let (x, z) = part(middle);
            if stands(x, z) {
                low = middle;
            } else {
                high = middle;
            }
        }
        part(low)
    };
    if stands(sideways.x, sideways.z) {
        return sideways;
    }
    let ((x, _), (_, z)) = (cut(sideways.x, 0), cut(0, sideways.z));
    let (x, z) = cut(x, z);
    SubBlockPos::new(x, 0, z)
}
