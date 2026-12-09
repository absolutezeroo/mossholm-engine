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
mod tests {
    use game_voxel::{BlockPos, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS};

    use super::*;
    use crate::test_app::{FLOWER, STONE, UNKNOWN, test_registry};
    use crate::{PLAYER_HALF_WIDTH, PLAYER_HEIGHT, TERMINAL_FALL_SPEED, player_aabb};

    const U: i32 = SUB_BLOCK_UNITS;

    /// `move_aabb` with the test registry.
    fn move_aabb(world: &VoxelWorld, aabb: Aabb, delta: SubBlockPos) -> MoveResult {
        super::move_aabb(world, test_registry(), aabb, delta)
    }

    /// Air world with chunks `-1..=0` loaded on every axis (64³ blocks around the origin).
    fn air_world() -> VoxelWorld {
        let mut world = VoxelWorld::default();
        for y in -1..=0 {
            for z in -1..=0 {
                for x in -1..=0 {
                    world.insert_chunk(ChunkPos::new(x, y, z), ChunkStorage::default());
                }
            }
        }
        world
    }

    /// `air_world` with a stone floor whose top face is `y = 0` (blocks at y = -1).
    fn floor_world() -> VoxelWorld {
        let mut world = air_world();
        for z in -32..32 {
            for x in -32..32 {
                world.set_block(BlockPos::new(x, -1, z), STONE);
            }
        }
        world
    }

    fn feet(x: i32, y: i32, z: i32) -> SubBlockPos {
        SubBlockPos::new(x, y, z)
    }

    #[test]
    fn falls_exactly_onto_the_floor() {
        let world = floor_world();
        let start = feet(U / 2, U / 3, U / 2);
        let r = move_aabb(&world, player_aabb(start), feet(0, -U, 0));
        assert!(r.hit_y && !r.hit_x && !r.hit_z && !r.frozen);
        assert_eq!(r.moved, feet(0, -U / 3, 0), "feet end exactly on y = 0");

        // Standing on the floor: gravity is clamped to 0 and still reports the contact.
        let r = move_aabb(&world, player_aabb(feet(U / 2, 0, U / 2)), feet(0, -126, 0));
        assert!(r.hit_y);
        assert_eq!(r.moved, feet(0, 0, 0));
    }

    #[test]
    fn standing_exactly_on_a_face_does_not_read_the_row_above() {
        // The top of the box lies exactly on a block boundary: the block right above it must
        // not block a horizontal move ((max - 1) >> 12 rule).
        let mut world = floor_world();
        let height_blocks = (PLAYER_HEIGHT + U - 1) / U;
        world.set_block(BlockPos::new(1, height_blocks, 0), STONE);
        let aabb = Aabb {
            min: feet(0, 0, 0),
            max: feet(U, height_blocks * U, U),
        };
        let r = move_aabb(&world, aabb, feet(U / 2, 0, 0));
        assert!(!r.hit_x);
        assert_eq!(r.moved.x, U / 2);
    }

    #[test]
    fn slides_along_a_wall() {
        let mut world = floor_world();
        // Wall: plane x = 2 (blocks at x = 2), two blocks high, along z.
        for z in -10..10 {
            for y in 0..2 {
                world.set_block(BlockPos::new(2, y, z), STONE);
            }
        }
        let start = feet(2 * U - PLAYER_HALF_WIDTH - 100, 0, 0);
        let r = move_aabb(&world, player_aabb(start), feet(300, -126, 400));
        assert!(r.hit_x && r.hit_y && !r.hit_z);
        assert_eq!(
            r.moved,
            feet(100, 0, 400),
            "x stops on the face, z keeps going"
        );
    }

    #[test]
    fn corner_stops_both_axes() {
        let mut world = floor_world();
        for i in -5..=5 {
            world.set_block(BlockPos::new(2, 0, i), STONE); // wall x = 2
            world.set_block(BlockPos::new(i, 0, 2), STONE); // wall z = 2
        }
        let start = feet(
            2 * U - PLAYER_HALF_WIDTH - 50,
            0,
            2 * U - PLAYER_HALF_WIDTH - 70,
        );
        let r = move_aabb(&world, player_aabb(start), feet(500, 0, 400));
        assert!(r.hit_x && r.hit_z);
        assert_eq!(r.moved, feet(50, 0, 70));
    }

    #[test]
    fn diagonal_past_a_corner_keeps_the_dominant_axis() {
        // A single block at the diagonal: only resolved by the axis order.
        let mut world = air_world();
        world.set_block(BlockPos::new(1, 0, 1), STONE);
        // Box [0, U) on x and z, just short of block (1, 0, 1) on both axes.
        let aabb = Aabb {
            min: feet(0, 0, 0),
            max: feet(U, U, U),
        };
        // X dominant: X moves freely first (the box does not overlap z = 1 yet), then Z hits.
        let r = move_aabb(&world, aabb, feet(200, 0, 100));
        assert_eq!((r.hit_x, r.hit_z), (false, true));
        assert_eq!(r.moved, feet(200, 0, 0));
        // Z dominant: the reverse.
        let r = move_aabb(&world, aabb, feet(100, 0, 200));
        assert_eq!((r.hit_x, r.hit_z), (true, false));
        assert_eq!(r.moved, feet(0, 0, 200));
    }

    #[test]
    fn ceiling_stops_a_jump() {
        let mut world = floor_world();
        world.set_block(BlockPos::new(0, 2, 0), STONE); // ceiling face at y = 2
        let r = move_aabb(&world, player_aabb(feet(U / 2, 0, U / 2)), feet(0, 1138, 0));
        assert!(r.hit_y);
        assert_eq!(r.moved.y, 2 * U - PLAYER_HEIGHT);
    }

    #[test]
    fn no_tunneling_at_terminal_velocity() {
        let mut world = air_world();
        // A single thin layer of blocks at y = -20, far below.
        for z in -2..2 {
            for x in -2..2 {
                world.set_block(BlockPos::new(x, -20, z), STONE);
            }
        }
        let mut pos = feet(U / 2, 0, U / 2);
        for _ in 0..100 {
            let r = move_aabb(&world, player_aabb(pos), feet(0, -TERMINAL_FALL_SPEED, 0));
            pos.y += r.moved.y;
        }
        assert_eq!(pos.y, -19 * U, "landed on top of the layer");

        // Even a 10-block delta in one call cannot cross it.
        let r = move_aabb(
            &world,
            player_aabb(feet(U / 2, -15 * U, U / 2)),
            feet(0, -10 * U, 0),
        );
        assert_eq!(r.moved.y, -4 * U);
    }

    #[test]
    fn crosses_a_chunk_border_in_negative_coordinates() {
        let mut world = floor_world();
        // Walk west from chunk 0 into chunk -1 (x = -1 is its last block, x = -32 its first,
        // where the wall stands): block lookups must floor, not truncate, negative coordinates.
        for y in 0..2 {
            world.set_block(BlockPos::new(-32, y, 0), STONE);
        }
        let mut pos = feet(U / 2, 0, U / 2);
        let mut last = MoveResult::default();
        for _ in 0..300 {
            last = move_aabb(&world, player_aabb(pos), feet(-600, -126, 0));
            assert!(!last.frozen && last.hit_y);
            pos = SubBlockPos::new(pos.x + last.moved.x, pos.y, pos.z);
        }
        assert!(last.hit_x);
        assert_eq!(
            pos.x,
            -31 * U + PLAYER_HALF_WIDTH,
            "stopped against the wall face"
        );
        assert_eq!(pos.y, 0, "never fell through the floor at the border");
    }

    /// Outside the world is a wall, not an unknown cell: its chunks never load, so a freeze
    /// there would last forever (ADR 0026 amendment).
    #[test]
    fn the_world_ceiling_is_solid_not_unknown() {
        let top = game_voxel::WORLD_MAX_Y;
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, top / 32 - 1, 0), ChunkStorage::default());
        let head_room = U / 2;
        let r = move_aabb(
            &world,
            player_aabb(feet(U / 2, top * U - PLAYER_HEIGHT - head_room, U / 2)),
            feet(0, 2 * U, 0),
        );
        assert!(!r.frozen && r.hit_y, "{r:?}");
        assert_eq!(r.moved, feet(0, head_room, 0));
    }

    #[test]
    fn freezes_when_a_swept_cell_is_unknown() {
        let mut world = floor_world();
        world.remove_chunk(ChunkPos::new(0, -1, 0));
        // Standing in chunk (0, 0, 0): the gravity probe reaches the floor row in chunk y = -1.
        let r = move_aabb(
            &world,
            player_aabb(feet(U / 2, 0, U / 2)),
            feet(300, -126, 0),
        );
        assert_eq!(
            r,
            MoveResult {
                frozen: true,
                ..MoveResult::default()
            }
        );

        // High enough in the air, the swept region stays loaded: the box moves.
        let r = move_aabb(
            &world,
            player_aabb(feet(U / 2, U, U / 2)),
            feet(300, -126, 0),
        );
        assert!(!r.frozen);
        assert_eq!(r.moved, feet(300, -126, 0));
    }

    #[test]
    fn leaves_a_block_it_already_overlaps() {
        let mut world = floor_world();
        world.set_block(BlockPos::new(0, 0, 0), STONE);
        let aabb = Aabb::block(BlockPos::new(0, 0, 0));
        let r = move_aabb(&world, aabb, feet(300, 0, 0));
        assert!(!r.hit_x);
        assert_eq!(r.moved.x, 300);
    }

    #[test]
    fn only_solid_blocks_collide_and_unknown_ids_are_solid() {
        let start = feet(U / 2, U / 3, U / 2);
        for (block, solid) in [(STONE, true), (UNKNOWN, true), (FLOWER, false)] {
            let mut world = air_world();
            world.set_block(BlockPos::new(0, -1, 0), block);
            let r = move_aabb(&world, player_aabb(start), feet(0, -U, 0));
            assert_eq!(r.hit_y, solid, "{block:?}");
        }
    }
}
