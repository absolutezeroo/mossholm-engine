//! The grid's integer coordinates in Bevy's world space (`Vec3`, one unit = one block), for
//! rendering, gizmos and aiming only: the simulation never reads them back.

use bevy::math::Vec3;
use game_voxel::{BlockPos, CHUNK_SIZE, ChunkPos, SUB_BLOCK_UNITS, SubBlockPos, far::TileKey};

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

/// Where vertical slice `slice` of far tile `key`'s mesh starts, in blocks (ADR 0046): the
/// tile's first block column, and `slice` times the tile's span up (`game_voxel`'s
/// `SurfaceSlice`, positions in samples from that bottom). The slice's entity is scaled by
/// `key.cell()`, blocks per sample.
pub fn tile_slice_origin(key: TileKey, slice: i32) -> Vec3 {
    let (x, z) = key.origin();
    // Within the world (±32,768 blocks, a tile's span at most 512): exact in `f32`.
    Vec3::new(x as f32, (slice * key.span()) as f32, z as f32)
}

/// The chunk column holding world point `point` (floored).
pub fn chunk_column_at(point: Vec3) -> (i32, i32) {
    let size = CHUNK_SIZE as f32;
    (
        (point.x / size).floor() as i32,
        (point.z / size).floor() as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A far tile's slice starts at the tile's first column and `slice` spans up; a level 2
    /// tile (a sample every 4 blocks) spans 128 blocks.
    #[test]
    fn a_tile_slice_starts_at_its_tile_and_slice() {
        let key = TileKey::new(2, -3, 5).expect("a tile in the world");
        assert_eq!(key.span(), 128);
        assert_eq!(tile_slice_origin(key, -1), Vec3::new(-384.0, -128.0, 640.0));
        assert_eq!(chunk_column_at(Vec3::new(-0.5, 9.0, 32.0)), (-1, 1));
        assert_eq!(chunk_column_at(Vec3::new(31.99, 0.0, -32.0)), (0, -1));
    }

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
