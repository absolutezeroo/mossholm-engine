//! Half blocks: their states, and the cells two of them share.

use super::*;

#[test]
fn a_slab_has_its_four_shapes_in_each_half() {
    let registry = load(
        "slab",
        "(color: (1, 2, 3), components: [half, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    )
    .unwrap();
    let bottom = id(&registry, "mossholm:slab[half=bottom]");
    let top = id(&registry, "mossholm:slab[half=top]");
    let low = Shape::collision(vec![bx([0, 0, 0], [16, 8, 16])]).unwrap();
    let high = Shape::collision(vec![bx([0, 8, 0], [16, 16, 16])]).unwrap();
    assert_eq!(registry.collision(bottom), &low);
    assert_eq!(
        registry.selection(bottom),
        &low,
        "selection follows collision"
    );
    assert_eq!(registry.collision(top), &high);
    assert_eq!(registry.selection(top), &high);
    // Support: the full face on the slab's flat side, the half of each side, nothing on the
    // cut side.
    assert_eq!(
        registry.support_offered(bottom, Face::NegY),
        FaceSupport::Full
    );
    assert_eq!(
        registry.support_offered(bottom, Face::PosY),
        FaceSupport::None
    );
    assert_eq!(registry.support_offered(top, Face::PosY), FaceSupport::Full);
    assert_eq!(registry.support_offered(top, Face::NegY), FaceSupport::None);
    for face in [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ] {
        assert_eq!(registry.support_offered(bottom, face), area(0, 0, 16, 8));
        assert_eq!(registry.support_offered(top, face), area(0, 8, 16, 16));
    }
    // An opaque slab hides only the neighbour against its flat side.
    let hidden = |id| Face::ALL.map(|face| registry.occludes(id, face));
    assert_eq!(hidden(bottom), [false, false, true, false, false, false]);
    assert_eq!(hidden(top), [false, false, false, true, false, false]);
    assert!(registry.is(bottom, BlockFlags::SOLID) && registry.is(top, BlockFlags::SOLID));
}

/// Step B3-2b: the `half_cell` trait's three states from one lower half: `top` flipped, `double`
/// both halves as one full cube (its fast path), solid and hiding every face.
#[test]
fn a_slab_has_a_bottom_a_top_and_a_double_state() {
    let registry = load(
        "slab",
        "(color: (1, 2, 3), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    )
    .unwrap();
    let state = |half: &str| id(&registry, &format!("mossholm:slab[half_cell={half}]"));
    assert_eq!(
        registry.collision(state("bottom")),
        &Shape::collision(vec![bx([0, 0, 0], [16, 8, 16])]).unwrap()
    );
    assert_eq!(
        registry.collision(state("top")),
        &Shape::collision(vec![bx([0, 8, 0], [16, 16, 16])]).unwrap()
    );
    let double = state("double");
    assert!(registry.collision(double).is_full() && registry.selection(double).is_full());
    assert!(
        Face::ALL
            .iter()
            .all(|&face| registry.occludes(double, face))
    );
    assert!(
        Face::ALL
            .iter()
            .all(|&face| registry.support_offered(double, face) == FaceSupport::Full)
    );
    assert!(
        ["bottom", "top", "double"]
            .iter()
            .all(|half| registry.is(state(half), BlockFlags::SOLID))
    );
    // Placed as `bottom` (the default); `double` only by completing a cell.
    assert!(registry.is(state("bottom"), BlockFlags::PLACEABLE));
    assert!(!registry.is(double, BlockFlags::PLACEABLE));
}

/// `half` and `half_cell` both choose the half: one or the other; `half_cell` is a reserved name; a
/// slab cannot double a collision rising past its cell.
#[test]
fn a_slab_is_refused_with_half_a_slab_property_or_a_rising_box() {
    assert_has(
        &errors("both", "(color: (1, 2, 3), components: [half, half_cell])"),
        "`half` and `half_cell` on one block: both choose the half the block takes",
    );
    // Review of M6: a slab's half may share its cell with another slab's.
    assert_has(
        &errors(
            "supported",
            "(color: (1, 2, 3), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, \
             16)])), requires_support(side: below)])",
        ),
        "`half_cell` and `requires_support` on one block",
    );
    assert_has(
        &errors(
            "named",
            r#"(color: (1, 2, 3), properties: { "half_cell": bool })"#,
        ),
        "`half_cell` is reserved: the `half_cell` trait generates it",
    );
    // Review of B3-2b: a slab needs its lower half's shape, kept within y 0 to 8 and filling
    // the cell once doubled.
    assert_has(
        &errors("bare", "(color: (1, 2, 3), components: [half_cell])"),
        "`half_cell` needs `shape`: its states are made from its lower half's shape",
    );
    for (name, boxes, expected) in [
        (
            "tall",
            "(6, 0, 6, 10, 24, 10)",
            "a `half_cell` block's `shape` is its lower half",
        ),
        (
            "cube",
            "(0, 0, 0, 16, 16, 16)",
            "a `half_cell` block's `shape` is its lower half",
        ),
        (
            "thin",
            "(0, 0, 0, 16, 6, 16)",
            "a `half_cell` block's two halves must fill its cell",
        ),
        (
            "strip",
            "(0, 0, 0, 8, 8, 16)",
            "a `half_cell` block's two halves must fill its cell",
        ),
    ] {
        let found = errors(
            name,
            &format!(
                "(color: (1, 2, 3), components: [half_cell, shape(collision: boxes([{boxes}]))])"
            ),
        );
        assert_has(&found, expected);
    }
}

/// The study's test 6, its content half: a slab row stored before the block had the `half_cell`
/// trait (its bare name) resolves to the default state, `bottom` (B1-4's default fill).
#[test]
fn a_slab_row_from_before_the_trait_resolves_to_its_bottom_state() {
    let registry = load(
        "slab",
        "(color: (1, 2, 3), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    )
    .unwrap();
    assert_eq!(
        registry.resolve_name("mossholm:slab").as_deref(),
        Some("mossholm:slab[half_cell=bottom]")
    );
}

/// Step M1 (ADR 0036 amendment of 2026-12-18): a slab's vertical halves are its lower half
/// turned against each side, hiding and supporting only that side.
#[test]
fn a_slab_has_four_vertical_halves() {
    let registry = load(
        "slab",
        "(color: (1, 2, 3), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    )
    .unwrap();
    let state = |side: &str| id(&registry, &format!("mossholm:slab[half_cell={side}]"));
    for (side, face, min, max) in [
        ("north", Face::NegZ, [0, 0, 0], [16, 16, 8]),
        ("south", Face::PosZ, [0, 0, 8], [16, 16, 16]),
        ("west", Face::NegX, [0, 0, 0], [8, 16, 16]),
        ("east", Face::PosX, [8, 0, 0], [16, 16, 16]),
    ] {
        let half = state(side);
        assert_eq!(registry.collision(half).boxes(), [bx(min, max)], "{side}");
        assert_eq!(registry.selection(half).boxes(), [bx(min, max)], "{side}");
        assert_eq!(registry.occluded_faces(half), 1 << face as u8, "{side}");
        assert_eq!(
            registry.support_offered(half, face),
            FaceSupport::Full,
            "{side}"
        );
        assert_eq!(
            registry.support_offered(half, face.opposite()),
            FaceSupport::None,
            "{side}"
        );
        assert!(registry.is(half, BlockFlags::SOLID) && !registry.is(half, BlockFlags::PLACEABLE));
    }
}

/// Step M2 (ADR 0036 amendment): a mixed cell of two slabs is, to its neighbours, the union
/// of its halves: a full cube that collides, hides and supports on every face; one opposite
/// pair of halves, of two slabs, makes it.
#[test]
fn a_mixed_cell_is_its_halves_together() {
    let registry = load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron".to_owned(), AIR.to_owned()),
            (
                "oak_slab.ron".to_owned(),
                "(color: (1, 2, 3), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])"
                    .to_owned(),
            ),
            (
                "stone_slab.ron".to_owned(),
                "(color: (3, 2, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])"
                    .to_owned(),
            ),
        ],
    )
    .unwrap();
    let oak = |side: &str| id(&registry, &format!("mossholm:oak_slab[half_cell={side}]"));
    let stone = |side: &str| id(&registry, &format!("mossholm:stone_slab[half_cell={side}]"));
    for (low, high) in [("bottom", "top"), ("west", "east"), ("north", "south")] {
        let cell = registry.normalize_cell(stone(high), oak(low)).unwrap();
        assert_eq!((cell.first, cell.second), (oak(low), stone(high)), "{low}");
        assert!(registry.cell_collision(cell).is_full(), "{low}");
        assert_eq!(registry.cell_occluded_faces(cell), 0b11_1111, "{low}");
        for face in Face::ALL {
            assert_eq!(registry.cell_support_offered(cell, face), FaceSupport::Full);
        }
        // Together the halves fill the cell; aiming at one is the parts' own selections
        // (step M3).
        assert!(registry.cell_selection(cell).is_full(), "{low}");
    }
    // A single cell reads as its block.
    let single = game_voxel::Cell::single(oak("bottom"));
    assert_eq!(
        registry.cell_collision(single).as_ref(),
        registry.collision(oak("bottom"))
    );
    assert_eq!(
        registry.cell_occluded_faces(single),
        registry.occluded_faces(oak("bottom"))
    );
}

/// Step M6a (review of M4): a block that needs a support stands on a mixed cell by its two
/// parts together: a flower on a cell holding a bottom and a top slab stands (the top half
/// offers the full top face), while on the bottom slab alone it does not; a block that may
/// stand only on named blocks needs each part offering a support there to be one of them.
#[test]
fn a_block_stands_on_a_mixed_cell_by_its_parts_together() {
    let slab = "(color: (1, 2, 3), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])";
    let registry = load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron".to_owned(), AIR.to_owned()),
            ("oak_slab.ron".to_owned(), slab.to_owned()),
            ("stone_slab.ron".to_owned(), slab.to_owned()),
            (
                "flower.ron".to_owned(),
                "(solid: false, opaque: false, color: (1, 2, 3), components: \
                 [requires_support(side: below)])"
                    .to_owned(),
            ),
            (
                "moss.ron".to_owned(),
                "(solid: false, opaque: false, color: (1, 2, 3), components: \
                 [requires_support(side: below, on: [\"mossholm:oak_slab\"])])"
                    .to_owned(),
            ),
        ],
    )
    .unwrap();
    let flower = id(&registry, "mossholm:flower");
    let moss = id(&registry, "mossholm:moss");
    let oak = |side: &str| id(&registry, &format!("mossholm:oak_slab[half_cell={side}]"));
    let stone = |side: &str| id(&registry, &format!("mossholm:stone_slab[half_cell={side}]"));
    let mixed = registry
        .normalize_cell(stone("bottom"), oak("top"))
        .unwrap();
    assert!(registry.stands_on_cell(flower, mixed));
    assert!(!registry.stands_on_cell(flower, game_voxel::Cell::single(stone("bottom"))));
    assert_eq!(
        registry.stands_on_cell(flower, game_voxel::Cell::single(oak("double"))),
        registry.stands_on(flower, oak("double"))
    );
    // The top half (oak) offers the top face: moss stands; stone on top, it does not.
    assert!(registry.stands_on_cell(moss, mixed));
    let stone_on_top = registry
        .normalize_cell(oak("bottom"), stone("top"))
        .unwrap();
    assert!(!registry.stands_on_cell(moss, stone_on_top));
    // Side by side (west and east halves), both touch the top face: both must be allowed.
    let side_by_side = registry.normalize_cell(oak("west"), stone("east")).unwrap();
    assert!(registry.stands_on_cell(flower, side_by_side));
    assert!(!registry.stands_on_cell(moss, side_by_side));
}

/// Step M6b: both meshers draw a mixed cell as its two halves, each with its own block (so
/// its own look), and a cube beside it hides its face against it (the halves together fill
/// the cell); against a lone bottom slab that face shows.
#[test]
fn a_mixed_cell_is_drawn_as_its_two_halves() {
    use game_voxel::{
        BlockAppearances, BlockPos, ChunkMesh, ChunkPos, ChunkStorage, Neighbourhood, PaddedChunk,
        mesh_greedy, mesh_naive,
    };
    let slab = "(color: (1, 2, 3), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])";
    let registry = load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron".to_owned(), AIR.to_owned()),
            ("oak_slab.ron".to_owned(), slab.to_owned()),
            ("stone.ron".to_owned(), "(color: (1, 1, 1))".to_owned()),
            ("stone_slab.ron".to_owned(), slab.to_owned()),
        ],
    )
    .unwrap();
    let low = id(&registry, "mossholm:stone_slab[half_cell=bottom]");
    let high = id(&registry, "mossholm:oak_slab[half_cell=top]");
    let stone = id(&registry, "mossholm:stone");
    let centre = ChunkPos::new(0, 0, 0);
    // A cube beside the mixed cell, and one under its neighbour in front (+Z): that cube's
    // top looks into the cell next to the mixed one, which darkens its AO (review of M6).
    let (at, beside, below_front) = (
        BlockPos::new(4, 4, 4),
        BlockPos::new(5, 4, 4),
        BlockPos::new(4, 3, 5),
    );
    let sample = || {
        PaddedChunk::sample(centre, |pos| {
            if pos == at {
                low
            } else if pos == beside || pos == below_front {
                stone
            } else {
                BlockId::AIR
            }
        })
    };
    let blocks = sample();
    let mut layer = ChunkStorage::default();
    layer.set(at.split().1, high);
    let layers = Neighbourhood::collect(centre, |pos| (pos == centre).then_some(&layer));
    let mixed = sample().with_seconds(&layers);
    // Each face as (block, normal, its lowest corner), sorted.
    let faces = |mesh: &ChunkMesh| {
        let mut faces: Vec<(BlockId, [i32; 3], [i32; 3])> = (0..mesh.positions.len())
            .step_by(4)
            .map(|first| {
                let corner = (first..first + 4)
                    .map(|i| mesh.positions[i].map(|c| (c * 16.0) as i32))
                    .min()
                    .unwrap();
                (
                    mesh.blocks[first],
                    mesh.normals[first].map(|c| c as i32),
                    corner,
                )
            })
            .collect();
        faces.sort();
        faces
    };
    let appearances = BlockAppearances::default();
    let naive_mesh = mesh_naive(&mixed, &registry, &appearances);
    let greedy_mesh = mesh_greedy(&mixed, &registry, &appearances);
    let naive = faces(&naive_mesh);
    assert_eq!(
        naive,
        faces(&greedy_mesh),
        "both meshers draw the same faces"
    );
    // Every vertex alike too (no face merges here: one face per plane and block): position,
    // normal, UV, AO, block and texture.
    let vertices = |mesh: &ChunkMesh| {
        let mut all: Vec<String> = (0..mesh.positions.len())
            .map(|i| {
                format!(
                    "{:?} {:?} {:?} {} {:?} {:?}",
                    mesh.positions[i],
                    mesh.normals[i],
                    mesh.uvs[i],
                    mesh.ao[i],
                    mesh.blocks[i],
                    mesh.textures[i]
                )
            })
            .collect();
        all.sort();
        all
    };
    assert_eq!(vertices(&naive_mesh), vertices(&greedy_mesh));
    // The front cube's top is darkened by the mixed cell (two opaque halves fill it).
    let darkened = (0..naive_mesh.positions.len()).any(|i| {
        naive_mesh.blocks[i] == stone
            && naive_mesh.normals[i] == [0.0, 1.0, 0.0]
            && naive_mesh.positions[i][1] == 4.0
            && naive_mesh.positions[i][2] == 5.0
            && naive_mesh.ao[i] < 3
    });
    assert!(darkened, "the mixed cell darkens the AO beside it");
    // ADR 0036: no faces inside an opaque mixed cell, even when both
    // meshers agree on emitting them. The seam lies at y = 4 + 8/16.
    for mesh in [&naive_mesh, &greedy_mesh] {
        let internal = (0..mesh.positions.len()).step_by(4).any(|i| {
            (mesh.blocks[i] == low || mesh.blocks[i] == high)
                && mesh.normals[i][1] != 0.0
                && mesh.positions[i][1] == 4.5
        });
        assert!(!internal, "a hidden face at the slab seam");
    }
    // The oak half's top at the cell's top, the stone half's bottom at its bottom.
    assert!(
        naive.contains(&(high, [0, 1, 0], [64, 80, 64])),
        "{naive:?}"
    );
    assert!(
        naive.contains(&(low, [0, -1, 0], [64, 64, 64])),
        "{naive:?}"
    );
    // The cube's face against the mixed cell is hidden; against a lone bottom slab it shows.
    let cube_west = |faces: &[(BlockId, [i32; 3], [i32; 3])]| {
        faces.iter().any(|&(block, normal, corner)| {
            block == stone && normal == [-1, 0, 0] && corner == [80, 64, 64]
        })
    };
    assert!(!cube_west(&naive));
    let lone = faces(&mesh_naive(&blocks, &registry, &appearances));
    assert!(cube_west(&lone));
}

/// Audit V4-4b: a lone mixed cell of two opaque halves is drawn as its outer hull only: ten
/// faces (eight half sides and the two ends), never the two at the seam; with a transparent
/// half the seam stays drawn (twelve); each half alone keeps its open face. Every seam axis,
/// both meshers.
#[test]
fn a_mixed_cell_of_opaque_halves_hides_its_seam() {
    use game_voxel::{
        BlockAppearances, BlockPos, ChunkPos, ChunkStorage, Neighbourhood, PaddedChunk,
        mesh_greedy, mesh_naive,
    };
    let slab = |opaque: bool| {
        format!(
            "(color: (1, 2, 3), opaque: {opaque}, components: [half_cell, shape(collision: \
             boxes([(0, 0, 0, 16, 8, 16)]))])"
        )
    };
    let registry = load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron".to_owned(), AIR.to_owned()),
            ("glass_slab.ron".to_owned(), slab(false)),
            ("oak_slab.ron".to_owned(), slab(true)),
            ("stone_slab.ron".to_owned(), slab(true)),
        ],
    )
    .unwrap();
    let centre = ChunkPos::new(0, 0, 0);
    let at = BlockPos::new(4, 4, 4);
    let quads = |first: BlockId, second: BlockId| {
        let blocks =
            PaddedChunk::sample(centre, |pos| if pos == at { first } else { BlockId::AIR });
        let mut layer = ChunkStorage::default();
        layer.set(at.split().1, second);
        let layers = Neighbourhood::collect(centre, |pos| (pos == centre).then_some(&layer));
        let padded = if second == BlockId::AIR {
            blocks
        } else {
            blocks.with_seconds(&layers)
        };
        let appearances = BlockAppearances::default();
        let naive = mesh_naive(&padded, &registry, &appearances).positions.len() / 4;
        let greedy = mesh_greedy(&padded, &registry, &appearances)
            .positions
            .len()
            / 4;
        assert_eq!(naive, greedy);
        naive
    };
    for (low_side, high_side) in [("bottom", "top"), ("north", "south"), ("west", "east")] {
        let half = |material: &str, side: &str| {
            id(
                &registry,
                &format!("mossholm:{material}_slab[half_cell={side}]"),
            )
        };
        let cell = registry
            .normalize_cell(half("stone", low_side), half("oak", high_side))
            .unwrap();
        assert_eq!(quads(cell.first, cell.second), 10, "{low_side}/{high_side}");
        let glassy = registry
            .normalize_cell(half("stone", low_side), half("glass", high_side))
            .unwrap();
        assert_eq!(
            quads(glassy.first, glassy.second),
            12,
            "glass: {low_side}/{high_side}"
        );
        assert_eq!(
            quads(half("stone", low_side), BlockId::AIR),
            6,
            "alone: {low_side}"
        );
    }
}
