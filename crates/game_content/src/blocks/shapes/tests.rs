//! Shapes from components (step B3-1b): the defaults, the turn of each orientation, supports
//! named per face, `SOLID` derived, and every refusal at its line.

use game_voxel::{BlockFlags, BlockId, BlockRegistry, Footprint};

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use crate::{LoadError, load_engine_pack};

const AIR: &str = "(solid: false, opaque: false, color: (0, 0, 0))";

fn load(name: &str, src: &str) -> Result<BlockRegistry, LoadError> {
    let mut files = vec![
        ("air.ron".to_owned(), AIR.to_owned()),
        (format!("{name}.ron"), src.to_owned()),
    ];
    files.sort();
    load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files)
}

fn errors(name: &str, src: &str) -> Vec<String> {
    match load(name, src) {
        Err(LoadError::Invalid(errors)) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("expected a refused load, got {other:?}"),
    }
}

fn assert_has(errors: &[String], expected: &str) {
    assert!(
        errors.iter().any(|error| error.contains(expected)),
        "{expected:?} not in {errors:#?}"
    );
}

fn id(registry: &BlockRegistry, key: &str) -> BlockId {
    registry.id_of(key).unwrap_or_else(|| panic!("no {key}"))
}

fn bx(min: [u8; 3], max: [u8; 3]) -> Box16 {
    Box16 { min, max }
}

/// Rows `v0..v1` holding bits `u0..u1`.
fn area(u0: u8, v0: usize, u1: u8, v1: usize) -> FaceSupport {
    let mask = ((1_u32 << u1) - (1_u32 << u0)) as u16;
    let mut rows = [0; 16];
    rows[v0..v1].fill(mask);
    FaceSupport::of_footprint(Footprint(rows))
}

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

#[test]
fn a_block_without_shape_components_keeps_its_flags_shapes() {
    let registry = load("stone", "(color: (1, 2, 3))").unwrap();
    let stone = id(&registry, "mossholm:stone");
    let block = registry.block_type(stone).unwrap();
    assert!(registry.type_shape_sets(block).is_empty(), "declares none");
    assert_eq!(
        registry.state_shapes(stone),
        Some(StateShapes::of_flags(true, true, false))
    );
}

/// The defaults equal the flags' meaning: a `support` alone changes only the faces it names.
#[test]
fn unnamed_faces_and_shapes_keep_the_flags_meaning() {
    let registry = load(
        "mat",
        "(solid: false, color: (1, 2, 3), components: [support(faces: { up: full })])",
    )
    .unwrap();
    let mat = id(&registry, "mossholm:mat");
    let mut expected = StateShapes::of_flags(false, true, false);
    expected.support[Face::PosY as usize] = FaceSupport::Full;
    assert_eq!(registry.state_shapes(mat), Some(expected));
    assert!(!registry.is(mat, BlockFlags::SOLID));
    // `solid: false` with a collision: the collision decides (`solid` is only its default).
    let registry = load(
        "post",
        "(solid: false, opaque: false, color: (1, 2, 3), \
         components: [shape(collision: boxes([(6, 0, 6, 10, 24, 10)]), selection: boxes([(6, 0, 6, 10, 16, 10)]))])",
    )
    .unwrap();
    let post = id(&registry, "mossholm:post");
    assert!(registry.is(post, BlockFlags::SOLID));
    assert_eq!(
        registry.support_offered(post, Face::PosY),
        area(6, 6, 10, 10),
        "the post's top, past the cell"
    );
    assert_eq!(
        registry.support_offered(post, Face::NegX),
        FaceSupport::None
    );
    assert!(!registry.occludes(post, Face::NegY), "not opaque");
}

/// Each `facing` turns the shapes and the supports named in the local frame together (the
/// audit's T1, for shapes): a plate at the front with a support on its left half.
#[test]
fn each_facing_turns_shapes_and_named_supports_together() {
    let registry = load(
        "plate",
        "(color: (1, 2, 3), opaque: false, components: [\
            orientable(family: facing),\
            shape(collision: boxes([(0, 0, 0, 16, 16, 4)])),\
            support(faces: { front: area([(0, 0, 8, 16)]), back: full }),\
        ])",
    )
    .unwrap();
    // (facing, the plate's box, the face its front turns to, the front's area there).
    for (facing, plate, front, offered) in [
        (
            "north",
            bx([0, 0, 0], [16, 16, 4]),
            Face::NegZ,
            area(0, 0, 8, 16),
        ),
        (
            "south",
            bx([0, 0, 12], [16, 16, 16]),
            Face::PosZ,
            area(8, 0, 16, 16),
        ),
        (
            "east",
            bx([12, 0, 0], [16, 16, 16]),
            Face::PosX,
            area(0, 0, 8, 16),
        ),
        (
            "west",
            bx([0, 0, 0], [4, 16, 16]),
            Face::NegX,
            area(8, 0, 16, 16),
        ),
        (
            "up",
            bx([0, 12, 0], [16, 16, 16]),
            Face::PosY,
            area(0, 0, 8, 16),
        ),
        (
            "down",
            bx([0, 0, 0], [16, 4, 16]),
            Face::NegY,
            area(0, 0, 8, 16),
        ),
    ] {
        let state = id(&registry, &format!("mossholm:plate[facing={facing}]"));
        assert_eq!(
            registry.collision(state),
            &Shape::collision(vec![plate]).unwrap(),
            "{facing}"
        );
        assert_eq!(registry.support_offered(state, front), offered, "{facing}");
        // Its front covers that face whole, yet it hides nothing: it is not opaque.
        assert!(!registry.occludes(state, front), "{facing}");
        let back = Face::ALL
            .into_iter()
            .find(|&face| face.offset() == front.offset().map(|d| -d))
            .unwrap();
        assert_eq!(
            registry.support_offered(state, back),
            FaceSupport::Full,
            "{facing}: `back: full` turns too"
        );
    }
}

#[test]
fn a_log_lays_its_shape_along_its_axis() {
    let registry = load(
        "beam",
        "(color: (1, 2, 3), components: [orientable(family: axis), \
         shape(collision: boxes([(4, 0, 4, 12, 16, 12)]))])",
    )
    .unwrap();
    for (axis, beam) in [
        ("y", bx([4, 0, 4], [12, 16, 12])),
        ("x", bx([0, 4, 4], [16, 12, 12])),
        ("z", bx([4, 4, 0], [12, 12, 16])),
    ] {
        let state = id(&registry, &format!("mossholm:beam[axis={axis}]"));
        assert_eq!(
            registry.collision(state),
            &Shape::collision(vec![beam]).unwrap(),
            "{axis}"
        );
    }
}

/// A permutation's `shape` replaces the root's for the states it matches.
#[test]
fn a_permutation_changes_the_shape_of_its_states() {
    let registry = load(
        "lamp",
        r#"(color: (1, 2, 3), properties: { "lit": bool },
            components: [shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))],
            permutations: [(when: { "lit": true }, components: [shape(collision: full)])])"#,
    )
    .unwrap();
    let off = id(&registry, "mossholm:lamp[lit=false]");
    let on = id(&registry, "mossholm:lamp[lit=true]");
    assert!(!registry.collision(off).is_full());
    assert!(registry.collision(on).is_full());
    assert!(registry.occludes(on, Face::PosY) && !registry.occludes(off, Face::PosY));
}

#[test]
fn a_tall_collision_cannot_tip_over() {
    let found = errors(
        "fence",
        "(color: (1, 2, 3), components: [half, shape(collision: boxes([(6, 0, 6, 10, 24, 10)]))])",
    );
    // At the line and column of the `shape` the state takes.
    assert_has(
        &found,
        "fence.ron:1:39: state `mossholm:fence[half=top]`: a collision box rising past",
    );
    assert_eq!(found.len(), 1, "the bottom half holds it: {found:#?}");
    // Turning about the vertical keeps it.
    assert!(
        load(
            "fence",
            "(color: (1, 2, 3), components: [orientable(family: horizontal), \
             shape(collision: boxes([(6, 0, 6, 10, 24, 10)]))])",
        )
        .is_ok()
    );
}

/// Each bad component is refused at its line and column, every one of a file at once.
#[test]
fn bad_shapes_and_supports_are_refused_where_they_are_written() {
    let src = "(color: (1, 2, 3), components: [\n\
        shape(),\n\
        support(faces: {}),\n\
    ], permutations: [\n\
        (when: { \"half\": \"top\" }, components: [shape(selection: empty)]),\n\
        (when: { \"half\": \"bottom\" }, components: [shape(collision: boxes([(0, 0, 0, 17, 8, 16)]))]),\n\
    ])";
    let src = src.replace("components: [\n", "components: [half,\n");
    let found = errors("bad", &src);
    assert_has(&found, "bad.ron:2:1: components[1]: `shape` sets neither");
    assert_has(
        &found,
        "bad.ron:3:1: components[2]: `support` names no face",
    );
    assert_has(
        &found,
        "permutations[0].components[0]: selection: a block is always selectable",
    );
    assert_has(
        &found,
        "permutations[1].components[0]: collision: a box is empty or leaves its cell",
    );
    // One load each, so each is the only component of its kind.
    for (component, expected) in [
        (
            "shape(collision: boxes([(0,0,0,1,1,1),(1,0,0,2,1,1),(2,0,0,3,1,1),(3,0,0,4,1,1),\
             (4,0,0,5,1,1),(5,0,0,6,1,1),(6,0,0,7,1,1),(7,0,0,8,1,1),(8,0,0,9,1,1)]))",
            "components[0]: collision: a shape has more than 8 boxes",
        ),
        (
            "support(faces: { up: area([]) })",
            "components[0]: up: an `area` lists no rectangle",
        ),
        (
            "support(faces: { left: area([(4, 4, 4, 8)]) })",
            "components[0]: left: the rectangle (4, 4, 4, 8) is empty",
        ),
        (
            "support(faces: { up: area([(0,0,1,1),(1,0,2,1),(2,0,3,1),(3,0,4,1),(4,0,5,1),\
             (5,0,6,1),(6,0,7,1),(7,0,8,1),(8,0,9,1)]) })",
            "components[0]: up: an `area` has more than 8 rectangles",
        ),
        ("support(faces: { top: full })", "components[0]"),
    ] {
        let found = errors(
            "bad",
            &format!("(color: (1, 2, 3), components: [{component}])"),
        );
        assert_has(&found, expected);
        assert_eq!(found.len(), 1, "{found:#?}");
    }
}

#[test]
fn the_turn_of_each_state_comes_from_its_reserved_properties() {
    let values = |pairs: &[(&'static str, &'static str)]| pairs.iter().copied().collect();
    assert_eq!(turn_of(&values(&[])), CellTurn::IDENTITY);
    assert_eq!(turn_of(&values(&[("facing", "north")])), CellTurn::IDENTITY);
    assert_eq!(
        turn_of(&values(&[("facing", "east")])),
        CellTurn::about_y(3)
    );
    assert_eq!(turn_of(&values(&[("axis", "y")])), CellTurn::IDENTITY);
    assert_eq!(
        turn_of(&values(&[("facing", "west"), ("half", "top")])),
        CellTurn::FLIP_Y.then(CellTurn::about_y(1))
    );
    // Sixteenths of a turn clockwise from north: the shapes make the nearest quarter turn
    // (halfway, the one before), counted counter-clockwise, and the look the rest.
    for (rotation, quarters, left) in [
        ("0", 0, 0),
        ("1", 0, -1),
        ("2", 0, -2),
        ("3", 3, 1),
        ("4", 3, 0),
        ("7", 2, 1),
        ("8", 2, 0),
        ("10", 2, -2),
        ("12", 1, 0),
        ("14", 1, -2),
        ("15", 0, 1),
    ] {
        let state = values(&[("rotation", rotation)]);
        assert_eq!(turn_of(&state), CellTurn::about_y(quarters), "{rotation}");
        assert_eq!(fine_turn_of(&state), left, "{rotation}");
        assert!(game_voxel::FINE_TURNS.contains(&left));
        let flipped = values(&[("rotation", rotation), ("half", "top")]);
        let turn = CellTurn::FLIP_Y.then(CellTurn::about_y(quarters));
        assert_eq!(turn_of(&flipped), turn, "{rotation}");
        assert_eq!(fine_turn_of(&flipped), left, "{rotation}");
    }
    for unknown in ["16", "-1", "200", "north", ""] {
        let state = values(&[("rotation", unknown)]);
        assert_eq!(turn_of(&state), CellTurn::IDENTITY, "{unknown}");
        assert_eq!(fine_turn_of(&state), 0, "{unknown}");
    }
    assert_eq!(fine_turn_of(&values(&[("facing", "east")])), 0);
    // A plain property of another name never turns a block.
    assert_eq!(turn_of(&values(&[("lit", "true")])), CellTurn::IDENTITY);
}

/// Review of B3-1b: a fence's collision rising past its cell is selected only up to the
/// cell's top, and the registry passes the snapshot's own check (the selection role is
/// re-checked there).
#[test]
fn a_fence_is_selected_inside_its_cell_and_its_snapshot_verifies() {
    let registry = load(
        "fence",
        "(color: (1, 2, 3), opaque: false, \
         components: [shape(collision: boxes([(6, 0, 6, 10, 24, 10)]))])",
    )
    .unwrap();
    let fence = id(&registry, "mossholm:fence");
    assert_eq!(
        registry.collision(fence),
        &Shape::collision(vec![bx([6, 0, 6], [10, 24, 10])]).unwrap()
    );
    assert_eq!(
        registry.selection(fence),
        &Shape::selection(vec![bx([6, 0, 6], [10, 16, 10])]).unwrap()
    );
    crate::build_snapshot(&registry).unwrap();
}

/// A permutation's `shape` replaces the root's whole: a field it leaves out is the flags'
/// default, not the root's.
#[test]
fn a_permutations_shape_replaces_the_roots_whole() {
    let registry = load(
        "lamp",
        r#"(color: (1, 2, 3), properties: { "lit": bool },
            components: [shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))],
            permutations: [(when: { "lit": true }, components: [
                shape(selection: boxes([(0, 0, 0, 16, 8, 16)])),
            ])])"#,
    )
    .unwrap();
    let on = id(&registry, "mossholm:lamp[lit=true]");
    assert!(registry.collision(on).is_full(), "`solid`'s full cube");
    assert!(!registry.selection(on).is_full());
}

#[test]
fn empty_box_lists_and_repeated_faces_are_refused() {
    for (component, expected) in [
        (
            "shape(collision: boxes([]))",
            "collision: `boxes` lists no box: write `empty`",
        ),
        (
            "shape(selection: boxes([]))",
            "selection: a block is always selectable",
        ),
        (
            "support(faces: { up: full, up: none })",
            "the face `up` is named twice",
        ),
    ] {
        let found = errors(
            "bad",
            &format!("(color: (1, 2, 3), components: [{component}])"),
        );
        assert_has(&found, expected);
        assert_eq!(found.len(), 1, "{found:#?}");
    }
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

/// Step B3-5a: what a state needs to stand turns with it (here upside down), its area too.
#[test]
fn a_needed_support_turns_with_its_state() {
    let registry = load(
        "torch",
        "(solid: false, opaque: false, color: (1, 2, 3), components: [half, \
         requires_support(side: below, area: area([(7, 4, 9, 6)]))])",
    )
    .unwrap();
    let state = |half: &str| id(&registry, &format!("mossholm:torch[half={half}]"));
    let bottom = registry.required_support(state("bottom")).unwrap();
    assert_eq!(bottom.face, Face::NegY);
    // u = x 7..9, v = z 4..6 on the floor; flipped, the same columns on the ceiling (z kept).
    assert_eq!(bottom.area, area(7, 4, 9, 6));
    let top = registry.required_support(state("top")).unwrap();
    assert_eq!((top.face, top.area), (Face::PosY, area(7, 4, 9, 6)));
    // Without an area, the whole face; without the component, nothing.
    let flower = load(
        "flower",
        "(solid: false, opaque: false, color: (1, 2, 3), components: [requires_support(side: below)])",
    )
    .unwrap();
    assert_eq!(
        flower
            .required_support(id(&flower, "mossholm:flower"))
            .map(|need| need.area),
        Some(FaceSupport::Full)
    );
}

#[test]
fn a_needed_area_is_checked_where_it_is_written() {
    for (component, expected) in [
        (
            "requires_support(side: below, area: none)",
            "needs nothing: drop the component",
        ),
        (
            "requires_support(side: below, area: area([(4, 4, 4, 8)]))",
            "area: the rectangle (4, 4, 4, 8) is empty",
        ),
    ] {
        let found = errors(
            "bad",
            &format!("(color: (1, 2, 3), components: [{component}])"),
        );
        assert_has(&found, expected);
        assert_eq!(found.len(), 1, "{found:#?}");
    }
}

const STAIRS: &str = "(color: (1, 1, 1), components: [orientable(family: horizontal), half, corners, \
     shape(collision: boxes([(0, 0, 0, 16, 8, 16), (0, 8, 8, 16, 16, 16)]))])";

/// Step B3-6a: a block with `corners` gets four variants per state, made from its shape: an
/// outer corner keeps the high part in one back quarter, an inner one adds a side's half;
/// each turns with its state, and the state's occlusion and support are what every variant
/// shares.
#[test]
fn corner_variants_are_made_from_the_straight_shape() {
    use game_voxel::{CellTurn, Corner, Shape};
    let registry = load("stairs", STAIRS).unwrap();
    let north = id(&registry, "mossholm:stairs[facing=north,half=bottom]");
    let bottom = bx([0, 0, 0], [16, 8, 16]);
    let at = |corner| {
        registry
            .collision_at(north, Some(game_voxel::ShapeVariant::Corner(corner)))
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
                Some(game_voxel::ShapeVariant::Corner(Corner::OuterLeft))
            )
            .boxes(),
        at(Corner::OuterLeft)
    );
    // Turned with the state: east is north turned three quarters.
    let east = id(&registry, "mossholm:stairs[facing=east,half=bottom]");
    for corner in Corner::ALL {
        let turned: Shape = registry
            .collision_at(north, Some(game_voxel::ShapeVariant::Corner(corner)))
            .turned(CellTurn::about_y(3))
            .unwrap();
        assert_eq!(
            *registry.collision_at(east, Some(game_voxel::ShapeVariant::Corner(corner))),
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
                Some(game_voxel::ShapeVariant::Corner(Corner::OuterLeft))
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

/// Step B3-6a: the corner a block forms, read from its front and back neighbours.
#[test]
fn a_corner_is_read_from_the_front_and_back_neighbours() {
    use game_voxel::Corner;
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
            .map(game_voxel::ShapeVariant::Corner)
    };
    // Nothing around, or blocks forming no corners: straight.
    assert_eq!(corner(&[]), None);
    let air = BlockId::AIR;
    assert_eq!(corner(&[(Face::PosZ, air), (Face::NegZ, air)]), None);
    // Behind it (its back is south, +Z), one facing east (its back west, the left of a
    // north-facing block): an outer corner on the left; facing west, on the right.
    assert_eq!(
        corner(&[(Face::PosZ, stairs("east", "bottom"))]),
        Some(game_voxel::ShapeVariant::Corner(Corner::OuterLeft))
    );
    assert_eq!(
        corner(&[(Face::PosZ, stairs("west", "bottom"))]),
        Some(game_voxel::ShapeVariant::Corner(Corner::OuterRight))
    );
    // In front of it, one facing east: an inner corner on the left.
    assert_eq!(
        corner(&[(Face::NegZ, stairs("east", "bottom"))]),
        Some(game_voxel::ShapeVariant::Corner(Corner::InnerLeft))
    );
    assert_eq!(
        corner(&[(Face::NegZ, stairs("west", "bottom"))]),
        Some(game_voxel::ShapeVariant::Corner(Corner::InnerRight))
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
        Some(game_voxel::ShapeVariant::Corner(Corner::OuterLeft))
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

/// Step B3-6a: `corners` needs a horizontal facing, and holds only in the root list.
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

/// Step B3-6a: corner variants go through the snapshot: a client's registry has them.
#[test]
fn corner_variants_go_through_the_snapshot() {
    use game_voxel::Corner;
    let registry = load("stairs", STAIRS).unwrap();
    let built = crate::build_snapshot(&registry).unwrap();
    let verified =
        crate::verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    let client = verified.registry();
    assert_eq!(client, &registry.without_aliases());
    let north = id(client, "mossholm:stairs[facing=north,half=bottom]");
    assert_eq!(
        client.collision_at(
            north,
            Some(game_voxel::ShapeVariant::Corner(Corner::InnerRight))
        ),
        registry.collision_at(
            north,
            Some(game_voxel::ShapeVariant::Corner(Corner::InnerRight))
        )
    );
}

/// Step B3-6c: both meshers draw stairs forming corners as the corner their neighbours make,
/// read from the padded sample. Facing north with one facing east behind: the upper step's
/// top is only over the back left quarter.
#[test]
fn stairs_are_drawn_as_their_corner() {
    use game_voxel::{BlockAppearances, BlockPos, ChunkPos, PaddedChunk, mesh_greedy, mesh_naive};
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
    let tops = |mesh: &game_voxel::ChunkMesh| -> Vec<[f32; 3]> {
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
    let appearances = BlockAppearances::default();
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
    use game_voxel::{Cell, ShapeVariant};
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
    use game_voxel::ShapeVariant;
    let registry = load("fence", FENCE).unwrap();
    let built = crate::build_snapshot(&registry).unwrap();
    let verified =
        crate::verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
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
    let built = crate::build_snapshot(&many).unwrap();
    crate::verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
}

/// Both meshers draw fences as the variant their neighbours choose (ADR 0034 amendment of
/// 2026-12-19), from the padded sample: two fences side by side draw their rails toward each
/// other, a lone one its post only; the two meshers alike, vertex for vertex.
#[test]
fn fences_are_drawn_with_the_arms_their_neighbours_choose() {
    use game_voxel::{BlockAppearances, BlockPos, ChunkPos, PaddedChunk, mesh_greedy, mesh_naive};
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
    let rail_tops = |mesh: &game_voxel::ChunkMesh| {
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
    let vertices = |mesh: &game_voxel::ChunkMesh| {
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
    use game_voxel::{Face, ShapeVariant};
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
