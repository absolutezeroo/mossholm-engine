//! What the greedy mesher merges and what it never does.

use super::*;

/// A limb of four cells along x draws only its outside (no core face its
/// arm covers, no arm face against the core, no arm end against the next cell's), and
/// every box of it, the cores included, lies along x.
#[test]
fn a_limb_draws_its_outside_only_with_its_bark_along_it() {
    let limb: Vec<_> = (4..8).map(|x| ([x, 10, 10], coral(3))).collect();
    let (naive, merged) = assert_same_surface(ORIGIN, &limb);
    // Inner cells: one box through the cell (`branch_boxes`), its four sides; end cells:
    // the core's four sides, its open end, and one arm's four.
    assert_eq!(quads(&naive), 2 * 4 + 2 * 9);
    // Merged: four sides as long as the limb, and its two ends.
    assert_eq!(quads(&merged), 4 + 2);
    let layers = layers_where(&naive, |_| true);
    assert!(layers.iter().all(|l| (60..66).contains(l)), "{layers:?}");
    // A lone branch is its core, upright.
    let (lone, _) = assert_same_surface(ORIGIN, &[([5, 5, 5], coral(2))]);
    assert_eq!(quads(&lone), 6);
    assert!(
        layers_where(&lone, |_| true)
            .iter()
            .all(|l| (50..56).contains(l))
    );
    // On glass (a full support that hides nothing) its stem's arm reaches down and its end
    // stays drawn: the core's five open faces, the arm's sides and end, the glass's six.
    let (on_glass, _) = assert_same_surface(ORIGIN, &[([5, 4, 5], GLASS), ([5, 5, 5], coral(2))]);
    assert_eq!(quads(&on_glass), 5 + 5 + 6);
    // Another type beside it never joins: two lone cores.
    let (apart, _) = assert_same_surface(ORIGIN, &[([5, 5, 5], coral(3)), ([6, 5, 5], vine(3))]);
    assert_eq!(quads(&apart), 12);
}

/// A floor of slabs is one top and one bottom, and one face per row of its cells' sides, which a
/// slab beside does not hide.
#[test]
fn boxes_side_by_side_merge() {
    let floor: Vec<_> = cuboid([4, 0, 4], [12, 1, 12]).map(|p| (p, SLAB)).collect();
    let (naive, merged) = assert_same_surface(ORIGIN, &floor);
    assert_eq!(quads(&naive), 8 * 8 * 6);
    assert_eq!(quads(&merged), 2 + 4 * 8);
}

/// A stem standing on stone keeps its bark upright, its end against the
/// stone hidden, while the limb leaving it lies along x from the stem's arm on.
#[test]
fn a_stem_stands_upright_and_its_limb_lies_along_its_axis() {
    let blocks = [
        ([10, 0, 10], STONE),
        ([10, 1, 10], coral(4)),
        ([10, 2, 10], coral(4)),
        ([11, 2, 10], coral(2)),
        ([12, 2, 10], coral(2)),
    ];
    let (naive, _) = assert_same_surface(ORIGIN, &blocks);
    // The stem: its cores and vertical arms upright (the core's thickest arm is vertical).
    let stem = layers_where(&naive, |c| c[0] < 10.76 && c[1] > 1.0);
    assert!(
        !stem.is_empty() && stem.iter().all(|l| (50..56).contains(l)),
        "{stem:?}"
    );
    // From the stem's arm toward +x on: along x.
    let limb = layers_where(&naive, |c| c[0] > 10.76 && c[1] > 1.0);
    assert!(
        !limb.is_empty() && limb.iter().all(|l| (60..66).contains(l)),
        "{limb:?}"
    );
    // Nothing is drawn on the stone's top under the stem (its end lies on a full face).
    assert!(
        layers_where(&naive, |c| (c[1] - 1.0).abs() < 1e-3
            && (c[0] - 10.5).abs() < 0.3)
        .iter()
        .all(|l| *l < 50)
    );
    // A limb along z lies along z.
    let along_z = [([5, 5, 5], coral(3)), ([5, 5, 6], coral(3))];
    let (naive, _) = assert_same_surface(ORIGIN, &along_z);
    assert!(
        layers_where(&naive, |_| true)
            .iter()
            .all(|l| (70..76).contains(l))
    );
}

/// ADR 0022 amendment of 2026-12-21: a leaf's face toward the same leaf
/// is drawn only when no third such leaf lies behind that one, so a canopy keeps its hull
/// and one inner layer.
#[test]
fn a_canopy_draws_its_hull_and_one_inner_layer() {
    // A row of four leaves along x: 2 hull faces and 2 inner ones on x (the two middle
    // pairs culled), 16 side faces.
    let row: Vec<_> = (3..7).map(|x| ([x, 5, 5], LEAVES)).collect();
    let (naive, _) = assert_same_surface(ORIGIN, &row);
    assert_eq!(quads(&naive), 20);
    // Two leaves: nothing behind either, nothing culled.
    let pair: Vec<_> = (3..5).map(|x| ([x, 5, 5], LEAVES)).collect();
    assert_eq!(quads(&assert_same_surface(ORIGIN, &pair).0), 12);
    // A closed 32 × 32 × 8 canopy: 3,072 hull faces, as many inner ones, against 49,152
    // before the rule (every leaf face drawn).
    let canopy: Vec<_> = cuboid([0, 10, 0], [32, 18, 32])
        .map(|p| (p, LEAVES))
        .collect();
    let (naive, greedy) = assert_same_surface(ORIGIN, &canopy);
    assert_eq!(quads(&naive), 6144);
    println!("canopy: {} greedy quads", quads(&greedy));
    // Across a chunk border the cell two beyond is unknown: the face is drawn.
    let across: Vec<_> = (29..35).map(|x| ([x, 5, 5], LEAVES)).collect();
    let (naive, _) = assert_same_surface(ORIGIN, &across);
    let toward_east = |mesh: &ChunkMesh| {
        mesh.normals
            .iter()
            .step_by(4)
            .filter(|n| **n == [1.0, 0.0, 0.0])
            .count()
    };
    // Cells 29, 30, 31 of the chunk: 29 and 30 culled (the leaf behind is 31, then 32 in
    // the padding), 31 drawn (33 lies beyond the padding).
    assert_eq!(toward_east(&naive), 1);
    // Leaves beside glass of the same look, or another kind of block: never culled.
    let mixed = [([3, 5, 5], LEAVES), ([4, 5, 5], GLASS), ([5, 5, 5], LEAVES)];
    assert_eq!(quads(&assert_same_surface(ORIGIN, &mixed).0), 18);
}

#[test]
fn lone_block_is_six_unit_quads() {
    let (_, greedy) = assert_same_surface(ORIGIN, &stone_at([[5, 5, 5]]));
    assert_eq!(quads(&greedy), 6);
}

#[test]
fn full_chunk_in_air_is_six_quads() {
    let (naive, greedy) = assert_same_surface(ORIGIN, &stone_at(cuboid([0; 3], [32; 3])));
    assert_eq!(quads(&naive), 6 * 32 * 32);
    assert_eq!(quads(&greedy), 6);
}

/// Grass over stone covering the chunk and its neighbours: the top and the bottom are one
/// quad each, whose UVs run 0..32 (tiled by the sampler, turned per cell by the shader).
#[test]
fn flat_ground_is_one_quad_per_side() {
    let mut blocks = stone_at(cuboid([-1, 0, -1], [33, 3, 33]));
    blocks.extend(cuboid([-1, 3, -1], [33, 4, 33]).map(|p| (p, GRASS)));
    let (naive, greedy) = assert_same_surface(ORIGIN, &blocks);
    assert_eq!(quads(&naive), 2 * 32 * 32);
    assert_eq!(quads(&greedy), 2);
    let mut uvs = greedy.uvs.clone();
    uvs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    uvs.dedup();
    assert_eq!(uvs, [[0.0, 0.0], [0.0, 32.0], [32.0, 0.0], [32.0, 32.0]]);
    assert!(greedy.textures.iter().any(|t| {
        t.flags
            .contains(FaceFlags::RANDOM_ROTATION.union(FaceFlags::TINTED))
    }));
}

/// Nothing can merge on a 3D checkerboard: as many quads as the naive mesh.
#[test]
fn checkerboard_merges_nothing() {
    let blocks = stone_at(cuboid([0; 3], [32; 3]).filter(|p| (p[0] + p[1] + p[2]) % 2 == 0));
    let (naive, greedy) = assert_same_surface(ORIGIN, &blocks);
    assert_eq!(quads(&greedy), quads(&naive));
}

/// Alike blocks merge whatever their id; a different tint stops the merge.
#[test]
fn merge_follows_the_look_not_the_id() {
    let row = |other: BlockId| {
        (4..8)
            .map(|x| ([x, 5, 5], if x % 2 == 0 { STONE } else { other }))
            .collect::<Vec<_>>()
    };
    let (_, twins) = assert_same_surface(ORIGIN, &row(STONE_TWIN));
    assert_eq!(quads(&twins), 6);
    let (naive, tinted) = assert_same_surface(ORIGIN, &row(RED_STONE));
    assert_eq!(quads(&tinted), quads(&naive));
    assert_eq!(quads(&tinted), 18);
}

/// Glass hides nothing and darkens nothing, an unknown id is opaque with the missing
/// texture: same surface as the naive mesh in a mix of both on stone.
/// ADR 0022 stage D: leaves (cutout) beside glass of the very same look never merge into
/// one quad, and splitting the mesh puts every leaves quad in the cutout bucket and every
/// other in the opaque one, the faces unchanged.
#[test]
fn a_cutout_face_never_merges_with_an_opaque_one_and_splits_off() {
    let mut blocks = stone_at(cuboid([0, 0, 0], [16, 1, 16]));
    blocks.extend(cuboid([2, 1, 2], [6, 2, 6]).map(|p| (p, GLASS)));
    blocks.extend(cuboid([6, 1, 2], [10, 2, 6]).map(|p| (p, LEAVES)));
    let (_, greedy) = assert_same_surface(ORIGIN, &blocks);
    let registry = registry();
    let appearances = appearances();
    let all = unit_faces(&greedy, &appearances);
    let ChunkBuckets {
        opaque,
        cutout,
        translucent,
        ..
    } = greedy.clone().split_buckets(&registry, &appearances);
    assert!(translucent.is_empty(), "no fluid");
    assert!(!cutout.is_empty() && !opaque.is_empty());
    assert!(cutout.blocks.iter().all(|&block| block == LEAVES));
    assert!(opaque.blocks.iter().all(|&block| block != LEAVES));
    assert_eq!(quads(&opaque) + quads(&cutout), quads(&greedy));
    // Every leaves top face, and only those, is cut out: 4 × 4 cells looking up.
    let up_area = |mesh: &ChunkMesh| -> f32 {
        mesh.positions
            .as_chunks::<4>()
            .0
            .iter()
            .zip(mesh.normals.as_chunks::<4>().0)
            .filter(|(_, normals)| normals[0] == [0.0, 1.0, 0.0])
            .map(|(corners, _)| {
                let span = |axis: usize| {
                    let values = corners.iter().map(|corner| corner[axis]);
                    values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
                };
                span(0) * span(2)
            })
            .sum()
    };
    assert_eq!(up_area(&cutout), 16.0);
    let mut parts = unit_faces(&opaque, &appearances);
    parts.extend(unit_faces(&cutout, &appearances));
    parts.sort();
    assert_eq!(parts, all);
    // A mesh without cutout blocks is kept whole.
    let plain = mesh_greedy(
        &sample_blocks(ORIGIN, &stone_at([[1, 1, 1]])),
        &registry,
        &appearances,
    );
    let split = plain.clone().split_buckets(&registry, &appearances);
    assert!(split.cutout.is_empty() && split.translucent.is_empty());
    assert_eq!(split.opaque, plain);
}

/// The same for a block seen through beside one of the very same look seen whole.
#[test]
fn a_translucent_face_never_merges_with_an_opaque_one() {
    let mut blocks = stone_at(cuboid([0, 0, 0], [4, 1, 4]));
    blocks.extend(cuboid([4, 0, 0], [8, 1, 4]).map(|p| (p, STONE_TWIN)));
    let padded = sample_blocks(ORIGIN, &blocks);
    let registry = registry();
    let plain = appearances();
    let through = |id: u16| BlockId(id) == STONE_TWIN;
    let looks = plain
        .clone()
        .with_translucent((0..9).map(through).collect());
    let merged = mesh_greedy(&padded, &registry, &plain);
    let split = mesh_greedy(&padded, &registry, &looks);
    assert!(quads(&split) > quads(&merged));
    let ChunkBuckets {
        opaque,
        translucent,
        ..
    } = split.split_buckets(&registry, &looks);
    assert!(!opaque.is_empty() && !translucent.is_empty());
    for (mesh, block, from) in [(opaque, STONE, 0.0), (translucent, STONE_TWIN, 4.0)] {
        assert!(mesh.blocks.iter().all(|&one| one == block));
        let mut across = mesh.positions.iter().map(|p| p[0]);
        assert!(
            across.all(|x| (from..=from + 4.0).contains(&x)),
            "{block:?}"
        );
    }
}

/// Seen from afar (ADR 0022 amendment of 2026-12-26), a canopy inside its chunk is its hull alone,
/// among the opaque faces, and hides what it touches.
#[test]
fn a_canopy_seen_from_afar_is_its_hull_alone() {
    let (registry, looks) = (registry(), filled_leaves(appearances()));
    let mut blocks: Vec<_> = cuboid([4, 10, 4], [28, 18, 28])
        .map(|p| (p, LEAVES))
        .collect();
    // A stem up to it.
    blocks.extend(stone_at(cuboid([15, 4, 15], [16, 10, 16])));
    let near = mesh_greedy(&sample_blocks(ORIGIN, &blocks), &registry, &looks);
    let split = near.clone().split_buckets(&registry, &looks);
    assert!(!split.cutout.is_empty(), "near, it has its holes");
    let padded = sample_blocks(ORIGIN, &blocks).from_afar(&looks);
    let naive = mesh_naive(&padded, &registry, &looks);
    let far = mesh_greedy(&padded, &registry, &looks);
    assert_same_faces(&unit_faces(&far, &looks), &unit_faces(&naive, &looks));
    let count = |mesh: &ChunkMesh, block| mesh.blocks.iter().filter(|&&b| b == block).count() / 4;
    // Two faces of 24 × 24 and four of 24 × 8, less the one on the stem, whose own top is hidden.
    assert_eq!(count(&naive, LEAVES), 2 * 24 * 24 + 4 * 24 * 8 - 1);
    assert_eq!(count(&naive, STONE), 6 * 4 + 1);
    assert!(quads(&far) < quads(&near));
    let split = far.clone().split_buckets(&registry, &looks);
    assert!(split.cutout.is_empty());
    assert_eq!(split.opaque, far);
}

/// The chunk beside may be drawn with its holes, through which the border is seen: from afar a
/// chunk still draws every face that looks at such a block past its border.
#[test]
fn a_chunk_seen_from_afar_is_closed_at_its_border() {
    let (registry, looks) = (registry(), filled_leaves(appearances()));
    let mut blocks: Vec<_> = (28..36).map(|x| ([x, 5, 5], LEAVES)).collect();
    blocks.extend((28..32).map(|x| ([x, 8, 5], STONE)));
    blocks.extend((32..36).map(|x| ([x, 8, 5], LEAVES)));
    let toward = |chunk: ChunkPos, normal: [f32; 3]| {
        let mesh = mesh_naive(
            &sample_blocks(chunk, &blocks).from_afar(&looks),
            &registry,
            &looks,
        );
        let at = mesh.normals.iter().zip(&mesh.positions).step_by(4);
        at.filter(|(n, _)| **n == normal)
            .map(|(_, p)| p[0])
            .collect::<Vec<_>>()
    };
    let west = toward(ORIGIN, [1.0, 0.0, 0.0]);
    assert_eq!(west, [32.0, 32.0], "the leaves' and the stone's");
    // The stone past the border hides the leaves against it, as it does near.
    assert_eq!(toward(ChunkPos::new(1, 0, 0), [-1.0, 0.0, 0.0]), [0.0]);
}
