//! The grid's integer coordinates in Bevy's world space (`Vec3`, one unit = one block), for
//! rendering, gizmos and aiming only: the simulation never reads them back.

use bevy::math::Vec3;
use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos};

/// A fixed-point position (1/4096 block) in world space.
pub fn sub_block_to_vec3(pos: SubBlockPos) -> Vec3 {
    Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) / SUB_BLOCK_UNITS as f32
}

/// The lowest corner of block `block`.
pub fn block_min(block: BlockPos) -> Vec3 {
    Vec3::new(block.x as f32, block.y as f32, block.z as f32)
}

/// The block holding point `point` (floored, so negative coordinates fall in the block
/// below; a point past `i32` saturates, far outside the world).
pub fn block_at(point: Vec3) -> BlockPos {
    BlockPos::new(
        point.x.floor() as i32,
        point.y.floor() as i32,
        point.z.floor() as i32,
    )
}

/// The lowest corner of chunk `pos`, in blocks.
pub fn chunk_origin(pos: ChunkPos) -> Vec3 {
    Vec3::new(pos.x as f32, pos.y as f32, pos.z as f32) * CHUNK_SIZE as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_point_converts_to_blocks() {
        assert_eq!(
            sub_block_to_vec3(SubBlockPos::new(4096, -2048, 6144)),
            Vec3::new(1.0, -0.5, 1.5)
        );
    }

    #[test]
    fn a_point_is_in_the_block_below_it() {
        assert_eq!(
            block_at(Vec3::new(-0.25, 2.0, 3.999)),
            BlockPos::new(-1, 2, 3)
        );
        assert_eq!(
            block_at(block_min(BlockPos::new(-7, 0, 9))),
            BlockPos::new(-7, 0, 9)
        );
    }

    #[test]
    fn blocks_and_chunks_start_at_their_lowest_corner() {
        assert_eq!(
            block_min(BlockPos::new(-1, 2, 3)),
            Vec3::new(-1.0, 2.0, 3.0)
        );
        assert_eq!(
            chunk_origin(ChunkPos::new(-1, 2, 0)),
            Vec3::new(-32.0, 64.0, 0.0)
        );
    }
}
