//! What a chunk's triangles are counted as, and what is said to keep its faces from merging.

use super::*;
use crate::mesher::census;

fn counted(padded: &PaddedChunk) -> Vec<(BlockId, BlockTriangles)> {
    census(padded, &registry(), &appearances())
}

fn ground() -> Vec<([i32; 3], BlockId)> {
    stone_at(cuboid([0, 0, 0], [32, 1, 32]))
}

/// The faces of [`ground`]: its top, its bottom and its four sides.
const GROUND_FACES: u64 = 2 * 32 * 32 + 4 * 32;

#[test]
fn even_ground_merges_whole() {
    let all = counted(&sample_blocks(ORIGIN, &ground()));
    let merging = Merging {
        faces: GROUND_FACES,
        quads: 6,
        without_occlusion: 6,
        without_light: 6,
        without_shading: 6,
    };
    let stone = BlockTriangles {
        drawn: 12,
        model: 0,
        merging,
    };
    assert_eq!(all, [(STONE, stone)]);
}

/// Light that changes from cell to cell cuts the ground up, and it alone is told of.
#[test]
fn what_light_keeps_apart_is_told_apart() {
    let lit = |p: BlockPos| [(p.x & 15) as u8, 0, 0, 15];
    let padded = sample_blocks(ORIGIN, &ground()).with_light(ORIGIN, lit);
    let [(_, stone)] = counted(&padded)[..] else {
        panic!("one block");
    };
    let merging = stone.merging;
    assert!(merging.quads > 32, "{merging:?}");
    assert_eq!(merging.without_occlusion, merging.quads);
    assert_eq!(merging.without_light, 6);
    assert_eq!(merging.without_shading, 6);
}

/// The shade at the foot of a block cuts the ground up, and it alone is told of.
#[test]
fn what_occlusion_keeps_apart_is_told_apart() {
    let mut blocks = ground();
    blocks.push(([16, 1, 16], STONE));
    let [(_, stone)] = counted(&sample_blocks(ORIGIN, &blocks))[..] else {
        panic!("one block");
    };
    let merging = stone.merging;
    // One face of the ground is hidden, and the block shows five.
    assert_eq!(merging.faces, GROUND_FACES + 4);
    assert!(merging.without_occlusion < merging.quads, "{merging:?}");
    assert_eq!(merging.without_light, merging.quads);
    assert_eq!(merging.without_shading, merging.without_occlusion);
}

/// Every triangle of the mesh is counted once, whatever draws it, and only the merging of cubes is told.
#[test]
fn every_triangle_has_its_block() {
    let blocks = [
        ([4, 0, 4], STONE),
        ([5, 0, 4], GRASS),
        ([9, 0, 9], SLAB),
        ([12, 0, 9], coral(3)),
        ([15, 0, 9], LEAVES),
    ];
    let padded = sample_blocks(ORIGIN, &blocks);
    let all = counted(&padded);
    let mesh = mesh_greedy(&padded, &registry(), &appearances());
    let drawn: u64 = all.iter().map(|(_, block)| block.drawn).sum();
    assert_eq!(drawn, mesh.indices.len() as u64 / 3);
    assert_eq!(all.len(), blocks.len());
    for (block, triangles) in all {
        let is_cube = [STONE, GRASS, LEAVES].contains(&block);
        let quads = if is_cube { triangles.drawn / 2 } else { 0 };
        assert_eq!(triangles.merging.quads, quads, "{block:?}");
    }
}
