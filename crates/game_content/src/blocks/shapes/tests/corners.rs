//! Corner blocks: their variants made from the straight shape and read from the neighbours.

use super::*;

const STAIRS: &str = "(color: (1, 1, 1), components: [orientable(family: horizontal), half, corners, \
     shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])";

/// A block with `corners` gets four variants per state, made from its shape: an
/// outer corner keeps the high part in one back quarter, an inner one adds a side's half;
/// each turns with its state, and the state's occlusion and support are what every variant
/// shares.
#[test]
fn corner_variants_are_made_from_the_straight_shape() {
    use game_voxel::shape::{CellTurn, Corner, Shape};
    let registry = load("stairs", STAIRS).unwrap();
    let north = id(&registry, "mossholm:stairs[facing=north,half=bottom]");
    let bottom = bx([0, 0, 0], [16, 8, 16]);
    let at = |corner| {
        registry
            .collision_at(north, Some(game_voxel::shape::ShapeVariant::Corner(corner)))
            .boxes()
            .to_vec()
    };
    assert_eq!(at(Corner::OuterLeft), [bottom, bx([0, 8, 8], [8, 16, 16])]);
    assert_eq!(
        at(Corner::OuterRight),
        [bottom, bx([8, 8, 8], [16, 16, 16])]
    );
    // Inner corners: no two boxes overlap (each face drawn once).
    assert_eq!(
        at(Corner::InnerLeft),
        [
            bottom,
            bx([0, 8, 0], [8, 16, 8]),
            bx([0, 8, 8], [16, 16, 16])
        ]
    );
    assert_eq!(
        at(Corner::InnerRight),
        [
            bottom,
            bx([0, 8, 8], [16, 16, 16]),
            bx([8, 8, 0], [16, 16, 8])
        ]
    );
    // No corner: the straight shape; the selection follows the collision here.
    assert_eq!(
        *registry.collision_at(north, None),
        *registry.collision(north)
    );
    assert_eq!(
        registry
            .selection_at(
                north,
                Some(game_voxel::shape::ShapeVariant::Corner(Corner::OuterLeft))
            )
            .boxes(),
        at(Corner::OuterLeft)
    );
    // Turned with the state: east is north turned three quarters.
    let east = id(&registry, "mossholm:stairs[facing=east,half=bottom]");
    for corner in Corner::ALL {
        let turned: Shape = registry
            .collision_at(north, Some(game_voxel::shape::ShapeVariant::Corner(corner)))
            .turned(CellTurn::about_y(3))
            .unwrap();
        assert_eq!(
            *registry.collision_at(east, Some(game_voxel::shape::ShapeVariant::Corner(corner))),
            turned,
            "{corner:?}"
        );
    }
    // A top half's corners are flipped: the high part below.
    let top = id(&registry, "mossholm:stairs[facing=north,half=top]");
    assert_eq!(
        registry
            .collision_at(
                top,
                Some(game_voxel::shape::ShapeVariant::Corner(Corner::OuterLeft))
            )
            .boxes(),
        [bx([0, 0, 8], [8, 8, 16]), bx([0, 8, 0], [16, 16, 16])]
    );
    // What every variant shares: the bottom half. It hides only the face below, and offers
    // the lower half of each side (the back no longer whole: an outer corner leaves part of
    // it open).
    assert_eq!(registry.occluded_faces(north), 1 << Face::NegY as u8);
    assert_eq!(
        registry.support_offered(north, Face::NegY),
        FaceSupport::Full
    );
    assert_eq!(
        registry.support_offered(north, Face::PosY),
        FaceSupport::None
    );
    assert_eq!(
        registry.support_offered(north, Face::PosZ),
        area(0, 0, 16, 8)
    );
}

/// The corner a block forms, read from its front and back neighbours.
#[test]
fn a_corner_is_read_from_the_front_and_back_neighbours() {
    use game_voxel::shape::Corner;
    let registry = load("stairs", STAIRS).unwrap();
    let stairs = |facing: &str, half: &str| {
        id(
            &registry,
            &format!("mossholm:stairs[facing={facing},half={half}]"),
        )
    };
    let north = stairs("north", "bottom");
    let corner = |around: &[(Face, BlockId)]| {
        registry
            .corner_at(north, |face| {
                around
                    .iter()
                    .find(|(at, _)| *at == face)
                    .map(|(_, block)| *block)
            })
            .map(game_voxel::shape::ShapeVariant::Corner)
    };
    // Nothing around, or blocks forming no corners: straight.
    assert_eq!(corner(&[]), None);
    let air = BlockId::AIR;
    assert_eq!(corner(&[(Face::PosZ, air), (Face::NegZ, air)]), None);
    // Behind it (its back is south, +Z), one facing east (its back west, the left of a
    // north-facing block): an outer corner on the left; facing west, on the right.
    assert_eq!(
        corner(&[(Face::PosZ, stairs("east", "bottom"))]),
        Some(game_voxel::shape::ShapeVariant::Corner(Corner::OuterLeft))
    );
    assert_eq!(
        corner(&[(Face::PosZ, stairs("west", "bottom"))]),
        Some(game_voxel::shape::ShapeVariant::Corner(Corner::OuterRight))
    );
    // In front of it, one facing east: an inner corner on the left.
    assert_eq!(
        corner(&[(Face::NegZ, stairs("east", "bottom"))]),
        Some(game_voxel::shape::ShapeVariant::Corner(Corner::InnerLeft))
    );
    assert_eq!(
        corner(&[(Face::NegZ, stairs("west", "bottom"))]),
        Some(game_voxel::shape::ShapeVariant::Corner(Corner::InnerRight))
    );
    // Another half, or a parallel one: straight.
    assert_eq!(corner(&[(Face::PosZ, stairs("east", "top"))]), None);
    assert_eq!(corner(&[(Face::PosZ, stairs("south", "bottom"))]), None);
    // A straight run on the other side keeps it straight: across from the outer corner's
    // side, and on the inner corner's side.
    assert_eq!(
        corner(&[(Face::PosZ, stairs("east", "bottom")), (Face::PosX, north),]),
        None
    );
    assert_eq!(
        corner(&[(Face::NegZ, stairs("east", "bottom")), (Face::NegX, north),]),
        None
    );
    // The outer corner is read first.
    assert_eq!(
        corner(&[
            (Face::PosZ, stairs("east", "bottom")),
            (Face::NegZ, stairs("west", "bottom")),
        ]),
        Some(game_voxel::shape::ShapeVariant::Corner(Corner::OuterLeft))
    );
    // A block forming no corners never forms one.
    let plain = load(
        "plain",
        "(color: (1, 1, 1), components: [orientable(family: horizontal)])",
    )
    .unwrap();
    let plain_north = id(&plain, "mossholm:plain[facing=north]");
    assert!(!plain.forms_corners(plain_north));
    assert!(registry.forms_corners(north));
    assert_eq!(plain.corner_at(plain_north, |_| Some(plain_north)), None);
}

/// `corners` needs a horizontal facing, and holds only in the root list.
#[test]
fn corners_need_a_horizontal_facing() {
    assert_has(
        &errors("bad", "(color: (1, 1, 1), components: [corners])"),
        "`corners` needs `orientable(family: horizontal)`",
    );
    assert_has(
        &errors(
            "axis",
            "(color: (1, 1, 1), components: [orientable(family: axis), corners])",
        ),
        "`corners` needs `orientable(family: horizontal)`",
    );
    assert_has(
        &errors(
            "perm",
            r#"(color: (1, 1, 1), properties: { "lit": bool }, components: [orientable(family: horizontal)], permutations: [(when: { "lit": true }, components: [corners])])"#,
        ),
        "`corners` is the same for every state",
    );
}

/// Corner variants go through the snapshot: a client's registry has them.
#[test]
fn corner_variants_go_through_the_snapshot() {
    use game_voxel::shape::Corner;
    let registry = load("stairs", STAIRS).unwrap();
    let built = crate::snapshot::build_snapshot(
        &registry,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
    .unwrap();
    let verified =
        crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed)
            .unwrap();
    let client = verified.registry();
    assert_eq!(client, &registry.without_aliases());
    let north = id(client, "mossholm:stairs[facing=north,half=bottom]");
    assert_eq!(
        client.collision_at(
            north,
            Some(game_voxel::shape::ShapeVariant::Corner(Corner::InnerRight))
        ),
        registry.collision_at(
            north,
            Some(game_voxel::shape::ShapeVariant::Corner(Corner::InnerRight))
        )
    );
}

/// Both meshers draw stairs forming corners as the corner their neighbours make,
/// read from the padded sample. Facing north with one facing east behind: the upper step's
/// top is only over the back left quarter.
#[test]
fn stairs_are_drawn_as_their_corner() {
    use game_voxel::{
        BlockPos, ChunkPos,
        mesher::{PaddedChunk, mesh_greedy, mesh_naive},
    };
    let registry = load("stairs", STAIRS).unwrap();
    let north = id(&registry, "mossholm:stairs[facing=north,half=bottom]");
    let east = id(&registry, "mossholm:stairs[facing=east,half=bottom]");
    let at = BlockPos::new(4, 4, 4);
    let behind = Face::PosZ.neighbor(at);
    let sample = |with_behind: bool| {
        PaddedChunk::sample(ChunkPos::new(0, 0, 0), |pos| {
            if pos == at {
                north
            } else if with_behind && pos == behind {
                east
            } else {
                BlockId::AIR
            }
        })
    };
    // The x extent of the faces looking up at the top of the cell `at`.
    let tops = |mesh: &game_voxel::mesher::ChunkMesh| -> Vec<[f32; 3]> {
        let mut tops: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .zip(&mesh.normals)
            .filter(|(position, normal)| {
                **normal == [0.0, 1.0, 0.0]
                    && position[1] == 5.0
                    && (4.0..=5.0).contains(&position[2])
            })
            .map(|(position, _)| *position)
            .collect();
        tops.sort_by(|a, b| a.partial_cmp(b).unwrap());
        tops
    };
    let appearances = looks_apart(&registry);
    let straight = mesh_naive(&sample(false), &registry, &appearances);
    assert!(
        tops(&straight).iter().any(|p| p[0] == 5.0),
        "straight: full width"
    );
    let corner = mesh_naive(&sample(true), &registry, &appearances);
    let corner_tops = tops(&corner);
    assert!(!corner_tops.is_empty());
    assert!(
        corner_tops.iter().all(|p| p[0] <= 4.5 && p[2] >= 4.5),
        "outer left: only the back left quarter, {corner_tops:?}"
    );
    // The greedy mesher draws boxes through the same code.
    let greedy = mesh_greedy(&sample(true), &registry, &appearances);
    assert_eq!(tops(&greedy), corner_tops);
}
