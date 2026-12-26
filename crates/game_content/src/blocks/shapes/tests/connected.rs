//! Fences, walls and what they join: their variants and what those are refused.

use super::*;

/// A fence of two rails per arm (ADR 0034 amendment of 2026-12-19).
const FENCE: &str = "(color: (1, 2, 3), opaque: false, components: [connects(group: \
                     \"mossholm:wood\"), connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, \
                     0, 9, 9, 6), (7, 12, 0, 9, 15, 6)])])";

/// A fence compiles into its post (the state's own shapes: it offers only the post on its
/// sides, hides nothing) and its 16 variants: the arm turned toward each joined side, arms
/// across the post merged into rails through it, so a cross of two rails per arm fits the
/// box cap (5 boxes). Its neighbours choose the variant.
#[test]
fn a_fence_compiles_into_a_post_and_sixteen_variants() {
    use game_voxel::{Cell, shape::ShapeVariant};
    let registry = load("fence", FENCE).unwrap();
    let fence = id(&registry, "mossholm:fence");
    let post = bx([6, 0, 6], [10, 16, 10]);
    assert_eq!(registry.collision(fence).boxes(), [post]);
    assert_eq!(registry.occluded_faces(fence), 0);
    assert!(registry.derives_from_neighbours(fence));
    let at = |mask: u8| {
        registry
            .collision_at(fence, Some(ShapeVariant::Connected(mask)))
            .boxes()
            .to_vec()
    };
    assert_eq!(at(0), [post]);
    // North only: the post and the north arm's two rails.
    assert_eq!(
        at(0b0001),
        [
            bx([6, 0, 6], [10, 16, 10]),
            bx([7, 6, 0], [9, 9, 6]),
            bx([7, 12, 0], [9, 15, 6])
        ]
    );
    // North and south: the rails run through the post.
    assert_eq!(
        at(0b0101),
        [
            bx([6, 0, 6], [10, 16, 10]),
            bx([7, 6, 0], [9, 9, 16]),
            bx([7, 12, 0], [9, 15, 16])
        ]
    );
    assert_eq!(at(0b1111).len(), 5);
    // East: the arm turned toward +X.
    assert!(at(0b0010).contains(&bx([10, 6, 7], [16, 9, 9])));
    // Its neighbours choose: another fence of its group north, air on the other sides, and
    // west a cell not loaded yet (never joined).
    let neighbour = |face| match face {
        game_voxel::Face::NegZ => Some(Cell::single(fence)),
        game_voxel::Face::NegX => None,
        _ => Some(Cell::single(BlockId::AIR)),
    };
    assert_eq!(
        registry.variant_at(fence, neighbour),
        Some(ShapeVariant::Connected(0b0001))
    );
}

/// What a connected block may not be: without a group, with another trait shaping it, rising
/// past the cell (one block tall), without an arm.
#[test]
fn a_connected_block_is_refused_where_its_shape_would_be_ambiguous() {
    let with = |extra: &str| FENCE.replace("components: [", &format!("components: [{extra}"));
    assert_has(
        &errors(
            "fence",
            &FENCE.replace("connects(group: \"mossholm:wood\"), ", ""),
        ),
        "`connected` needs `connects`: the group says which blocks it joins",
    );
    assert_has(
        &errors("fence", &with("orientable(family: horizontal), corners, ")),
        "`connected` and `corners` on one block",
    );
    assert_has(
        &errors("fence", &with("shape(collision: full), ")),
        "`connected` and `shape` on one block",
    );
    assert_has(
        &errors(
            "fence",
            &FENCE.replace("(6, 0, 6, 10, 16, 10)", "(6, 0, 6, 10, 24, 10)"),
        ),
        "one block tall",
    );
    assert_has(
        &errors(
            "fence",
            &FENCE.replace("arm: [(7, 6, 0, 9, 9, 6), (7, 12, 0, 9, 15, 6)]", "arm: []"),
        ),
        "needs a `post` and an `arm`",
    );
}

/// A fence's variants and full-faces choice reach a client through the snapshot unchanged;
/// a pack of many fence geometries passes the snapshot's bound, computed from what the types
/// declare (a fixed ten shapes per id refused it).
#[test]
fn fences_go_through_the_snapshot_and_many_fit_its_bound() {
    use game_voxel::shape::ShapeVariant;
    let registry = load("fence", FENCE).unwrap();
    let built = crate::snapshot::build_snapshot(
        &registry,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &crate::gauges::GaugeTable::default(),
    )
    .unwrap();
    let verified =
        crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed)
            .unwrap();
    let client = verified.registry();
    assert_eq!(client, &registry.without_aliases());
    let fence = id(client, "mossholm:fence");
    for mask in 0..16 {
        assert_eq!(
            client.collision_at(fence, Some(ShapeVariant::Connected(mask))),
            registry.collision_at(fence, Some(ShapeVariant::Connected(mask)))
        );
    }
    // Forty fences of different posts: about sixteen shapes each, past ten per id.
    let mut files = vec![("air.ron".to_owned(), AIR.to_owned())];
    for width in 0..40u8 {
        // Posts spanning the rails' gap (6 to 10) so opposite arms merge through them.
        let (lo, hi) = (width % 6, 10 + width / 6);
        files.push((
            format!("fence_{width:02}.ron"),
            FENCE.replace(
                "(6, 0, 6, 10, 16, 10)",
                &format!("({lo}, 0, {lo}, {hi}, 16, {hi})"),
            ),
        ));
    }
    files.sort();
    let many = load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    assert!(many.shape_tables().shapes().len() > 10 * many.len() + 2);
    let built = crate::snapshot::build_snapshot(
        &many,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &crate::gauges::GaugeTable::default(),
    )
    .unwrap();
    crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
}

/// Both meshers draw fences as the variant their neighbours choose (ADR 0034 amendment of
/// 2026-12-19), from the padded sample: two fences side by side draw their rails toward each
/// other, a lone one its post only; the two meshers alike, vertex for vertex.
#[test]
fn fences_are_drawn_with_the_arms_their_neighbours_choose() {
    use game_voxel::{
        BlockPos, ChunkPos,
        appearance::BlockAppearances,
        mesher::{PaddedChunk, mesh_greedy, mesh_naive},
    };
    let registry = load("fence", FENCE).unwrap();
    let fence = id(&registry, "mossholm:fence");
    let (a, b) = (BlockPos::new(4, 4, 4), BlockPos::new(5, 4, 4));
    let sample = |pair: bool| {
        PaddedChunk::sample(ChunkPos::new(0, 0, 0), |pos| {
            if pos == a || (pair && pos == b) {
                fence
            } else {
                BlockId::AIR
            }
        })
    };
    let appearances = BlockAppearances::default();
    // The top faces of the upper rails (y 15), as x ranges in sixteenths.
    let rail_tops = |mesh: &game_voxel::mesher::ChunkMesh| {
        let mut tops: Vec<(i32, i32)> = (0..mesh.positions.len())
            .step_by(4)
            .filter(|&first| {
                mesh.normals[first] == [0.0, 1.0, 0.0]
                    && (mesh.positions[first][1] - 4.9375).abs() < 1e-4
            })
            .map(|first| {
                let xs = (first..first + 4).map(|i| (mesh.positions[i][0] * 16.0) as i32);
                (xs.clone().min().unwrap(), xs.max().unwrap())
            })
            .collect();
        tops.sort_unstable();
        tops
    };
    let pair = mesh_naive(&sample(true), &registry, &appearances);
    // Each fence's rail runs to the other: a's from its post to its east side, b's from its
    // west side to its post (the post's own top is at y 16, not 15).
    assert_eq!(rail_tops(&pair), [(64 + 10, 80), (80, 80 + 6)]);
    assert!(rail_tops(&mesh_naive(&sample(false), &registry, &appearances)).is_empty());
    let vertices = |mesh: &game_voxel::mesher::ChunkMesh| {
        let mut all: Vec<String> = (0..mesh.positions.len())
            .map(|i| {
                format!(
                    "{:?} {:?} {:?}",
                    mesh.positions[i], mesh.normals[i], mesh.uvs[i]
                )
            })
            .collect();
        all.sort();
        all
    };
    assert_eq!(
        vertices(&pair),
        vertices(&mesh_greedy(&sample(true), &registry, &appearances))
    );
}

/// A wall (`straight_post: false`, the owner's choice of 2026-12-19): in a straight run its
/// post is gone and the two arms meet in one smooth box; at a corner or an end it keeps it.
/// What the state offers is what every variant shares: nothing on top (a straight run stops
/// at 14), the middle of its foot below.
#[test]
fn a_wall_is_smooth_in_line_and_offers_what_every_variant_shares() {
    use game_voxel::{Face, shape::ShapeVariant};
    let wall = "(color: (1, 2, 3), components: [connects(group: \"mossholm:stone\"), \
                connected(post: [(4, 0, 4, 12, 16, 12)], arm: [(5, 0, 0, 11, 14, 8)], \
                straight_post: false)])";
    let registry = load("wall", wall).unwrap();
    let wall = id(&registry, "mossholm:wall");
    let at = |mask: u8| {
        registry
            .collision_at(wall, Some(ShapeVariant::Connected(mask)))
            .boxes()
            .to_vec()
    };
    let post = bx([4, 0, 4], [12, 16, 12]);
    assert_eq!(at(0b0101), [bx([5, 0, 0], [11, 14, 16])]);
    assert_eq!(at(0b1010), [bx([0, 0, 5], [16, 14, 11])]);
    assert_eq!(
        at(0b0011),
        [
            post,
            bx([5, 0, 0], [11, 14, 8]),
            bx([8, 0, 5], [16, 14, 11])
        ]
    );
    assert_eq!(
        at(0b1111),
        [
            bx([0, 0, 5], [16, 14, 11]),
            post,
            bx([5, 0, 0], [11, 14, 16])
        ]
    );
    assert_eq!(
        registry.support_offered(wall, Face::PosY),
        FaceSupport::None
    );
    assert_eq!(
        registry.support_offered(wall, Face::NegY),
        Shape::collision(vec![bx([5, 0, 5], [11, 16, 11])])
            .unwrap()
            .face_support(Face::NegY)
    );
    // Review of C1-C4: arms that do not meet stay apart when the post is dropped (nothing
    // bridges them: never a wall the variant did not draw).
    let short = load(
        "wall",
        "(color: (1, 2, 3), components: [connects(group: \"mossholm:stone\"), \
         connected(post: [(4, 0, 4, 12, 16, 12)], arm: [(5, 0, 0, 11, 14, 4)], \
         straight_post: false)])",
    )
    .unwrap();
    let short_wall = id(&short, "mossholm:wall");
    assert_eq!(
        short
            .collision_at(short_wall, Some(ShapeVariant::Connected(0b0101)))
            .boxes(),
        [bx([5, 0, 0], [11, 14, 4]), bx([5, 0, 12], [11, 14, 16])]
    );
    // A fence keeps its post in line, and offers its post's top.
    let fences = load("fence", FENCE).unwrap();
    let fence = id(&fences, "mossholm:fence");
    assert_eq!(
        fences.support_offered(fence, Face::PosY),
        Shape::collision(vec![bx([6, 0, 6], [10, 16, 10])])
            .unwrap()
            .face_support(Face::PosY)
    );
}

/// One that `collides: false` is aimed at and drawn as any, stops nobody, and offers nothing to stand
/// on nor hides a face.
#[test]
fn a_connected_block_may_stop_nobody() {
    use game_voxel::{Face, shape::ShapeVariant};
    let source = "(color: (1, 2, 3), opaque: false, components: [connects(group: \"mossholm:wood\"), \
                  connected(post: [(6, 0, 6, 10, 1, 10)], arm: [(6, 0, 0, 10, 1, 6)], \
                  collides: false)])";
    let registry = load("line", source).unwrap();
    let line = id(&registry, "mossholm:line");
    for mask in 0..16 {
        let variant = Some(ShapeVariant::Connected(mask));
        assert!(registry.collision_at(line, variant).boxes().is_empty());
        let aimed = registry.selection_at(line, variant);
        assert!(!aimed.boxes().is_empty(), "{mask}");
    }
    assert_eq!(registry.occluded_faces(line), 0);
    for face in Face::ALL {
        assert_eq!(registry.support_offered(line, face), FaceSupport::None);
    }
}
