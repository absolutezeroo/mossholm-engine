//! Shapes from components: the defaults, the turn of each orientation, supports
//! named per face, `SOLID` derived, and every refusal at its line.

mod connected;
mod corners;
mod halves;
mod ramps;

use game_voxel::{
    BlockFlags, BlockId, BlockRegistry,
    appearance::{BlockAppearance, BlockAppearances, FaceFlags, FaceTexture},
    shape::Footprint,
};

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use crate::{LoadError, blocks::load_engine_pack};

const AIR: &str = "(solid: false, opaque: false, color: (0, 0, 0))";

fn load(name: &str, src: &str) -> Result<BlockRegistry, LoadError> {
    let mut files = vec![
        ("air.ron".to_owned(), AIR.to_owned()),
        (format!("{name}.ron"), src.to_owned()),
    ];
    files.sort();
    load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files)
}

/// A look of its own for every state, so that nothing of two states merges.
fn looks_apart(registry: &BlockRegistry) -> BlockAppearances {
    let look = |id: usize| BlockAppearance {
        faces: [FaceTexture {
            layer: u16::try_from(id).unwrap(),
            flags: FaceFlags::default(),
        }; 6],
        ..BlockAppearance::MISSING
    };
    BlockAppearances::new((0..registry.len()).map(look).collect())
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
        "fence.ron:1:39: state `mossholm:fence[half=top]`: a ramp or a collision box rising past",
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
        assert!(game_voxel::appearance::FINE_TURNS.contains(&left));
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

/// A block laid on its back or hung by it: its back against what holds it, its bottom the way it
/// faces, and never mirrored.
#[test]
fn a_mount_lays_or_hangs_the_block_the_way_it_faces() {
    let sides = [
        ("north", Face::NegZ),
        ("east", Face::PosX),
        ("south", Face::PosZ),
        ("west", Face::NegX),
    ];
    for (facing, way) in sides {
        for (mount, held) in [("below", Face::NegY), ("above", Face::PosY)] {
            let values = [("facing", facing), ("mount", mount)].into_iter().collect();
            let turn = turn_of(&values);
            assert_eq!(turn.face(Face::PosZ), held, "{facing} {mount}");
            assert_eq!(turn.face(Face::NegY), way, "{facing} {mount}");
            // A turn, not a mirror: right, up and back stay a right-handed frame.
            let offset = |local| turn.face(local).offset();
            let ([ax, ay, az], [bx, by, bz]) = (offset(Face::PosX), offset(Face::PosY));
            let cross = [ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx];
            assert_eq!(cross, offset(Face::PosZ), "{facing} {mount}");
        }
        let upright = |mount: Option<&'static str>| {
            let values = [("facing", facing)]
                .into_iter()
                .chain(mount.map(|mount| ("mount", mount)))
                .collect();
            turn_of(&values)
        };
        assert_eq!(upright(Some("behind")), upright(None));
    }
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
    crate::snapshot::build_snapshot(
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

/// What a state needs to stand turns with it (here upside down), its area too.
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
