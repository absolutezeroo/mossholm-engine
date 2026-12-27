//! Light in the greedy mesh: the same as the naive one's at every corner, and even light merges.

use super::*;

/// ADR 0042: a corner's light is the average of the cells in front of it that light can
/// be in; the corner cell behind two opaque sides is left out, as AO leaves it.
#[test]
fn a_corners_light_is_the_average_of_the_open_cells_in_front() {
    let lit = |p: BlockPos| {
        if [p.x, p.y, p.z] == [5, 6, 5] {
            [15, 0, 0, 0]
        } else {
            [0; 4]
        }
    };
    let top_of = |blocks: &[([i32; 3], BlockId)]| {
        let padded = sample_blocks(ORIGIN, blocks).with_light(ORIGIN, lit);
        let mesh = mesh_naive(&padded, &registry(), &appearances());
        (0..mesh.positions.len())
            .filter(|&i| mesh.normals[i] == [0.0, 1.0, 0.0] && mesh.positions[i][1] == 6.0)
            .map(|i| (mesh.positions[i], mesh.light[i]))
            .collect::<Vec<_>>()
    };
    // Alone: each corner averages four open cells, one lit: 15 × 17 / 4, rounded.
    for (_, light) in top_of(&[([5, 5, 5], STONE)]) {
        assert_eq!(light, [64, 0, 0, 0]);
    }
    // Opaque cells beside the corner (4, 5): its cell behind them is left out, so the
    // front cell alone lights it.
    let walled = top_of(&[([5, 5, 5], STONE), ([4, 6, 5], STONE), ([5, 6, 4], STONE)]);
    let corner = walled
        .iter()
        .find(|(position, _)| position[0] == 5.0 && position[2] == 5.0)
        .unwrap();
    assert_eq!(corner.1, [255, 0, 0, 0]);
}

/// ADR 0042: flat ground under even light still merges into one quad per face.
#[test]
fn even_light_keeps_flat_ground_one_quad() {
    let ground: Vec<([i32; 3], BlockId)> = (0..32)
        .flat_map(|x| (0..32).map(move |z| ([x, 0, z], STONE)))
        .collect();
    let even = sample_blocks(ORIGIN, &ground).with_light(ORIGIN, |_| [3, 7, 11, 15]);
    let at_once = sample_blocks(ORIGIN, &ground).with_one_light([3, 7, 11, 15]);
    assert!(even == at_once);
    let mesh = mesh_greedy(&even, &registry(), &appearances());
    let up = mesh
        .normals
        .iter()
        .filter(|n| **n == [0.0, 1.0, 0.0])
        .count();
    assert_eq!(up, 4, "one quad on top");
    assert!(mesh.light.iter().all(|light| *light == [51, 119, 187, 255]));
}

/// A box's faces have one light each, their cell's: they merge as far as it goes.
#[test]
fn a_limb_merges_as_far_as_its_light() {
    let limb: Vec<_> = (4..8).map(|x| ([x, 10, 10], coral(3))).collect();
    let quads_lit = |east: u8| {
        let light = |p: BlockPos| [if p.x < 6 { 5 } else { east }, 0, 0, 0];
        let padded = sample_blocks(ORIGIN, &limb).with_light(ORIGIN, light);
        quads(&mesh_greedy(&padded, &registry(), &appearances()))
    };
    assert_eq!(quads_lit(5), 4 + 2);
    assert_eq!(quads_lit(9), 2 * 4 + 2);
}
