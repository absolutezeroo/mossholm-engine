//! The registry's shape tables (step B3-1a): the flags' meaning by default, declared shapes
//! per state, aliases and placeholders, deduplication, the checks.

use super::super::{
    AIR_NAME, BlockDef, BlockFlags, BlockRegistry, BlockType, BlockTypeDef, PropertyDef,
    RegistryError, RowState, TypeError,
};
use super::*;
use crate::chunk::storage::BlockId;
use crate::shape::{ALL_FACES, Box16, FaceSupport, Footprint};
use crate::spatial::raycast::Face;

fn def(name: &str, flags: BlockFlags) -> BlockDef {
    BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    }
}

fn type_def(name: &str, shapes: Vec<StateShapes>) -> BlockTypeDef {
    BlockTypeDef {
        name: name.to_owned(),
        shapes,
        ..BlockTypeDef::default()
    }
}

fn solid() -> BlockFlags {
    BlockFlags::SOLID.union(BlockFlags::OPAQUE)
}

/// A bottom slab: collides and is selected as its lower half, offers its bottom face whole
/// and nothing on top, hides only the face below it.
fn slab_bottom() -> StateShapes {
    let half = Box16 {
        min: [0; 3],
        max: [16, 8, 16],
    };
    StateShapes {
        collision: Shape::collision(vec![half]).unwrap(),
        selection: Shape::selection(vec![half]).unwrap(),
        support: [
            FaceSupport::None,
            FaceSupport::None,
            FaceSupport::Full,
            FaceSupport::None,
            FaceSupport::None,
            FaceSupport::None,
        ],
        occludes: 1 << Face::NegY as u8,
        needs: None,
    }
}

/// Without declared shapes, every id keeps today's meaning of its flags; the empty and full
/// shapes are always at 0 and 1.
#[test]
fn an_untyped_registry_keeps_the_meaning_of_its_flags() {
    let registry = BlockRegistry::new(vec![
        def(AIR_NAME, BlockFlags::default()),
        def("mossholm:stone", solid()),
        def("mossholm:flower", BlockFlags::default()),
    ])
    .unwrap();
    let id = |name: &str| registry.id_of(name).unwrap();
    assert!(registry.collision(id("mossholm:stone")).is_full());
    assert!(registry.collision(id("mossholm:flower")).is_empty());
    assert!(registry.selection(id("mossholm:flower")).is_full());
    assert!(registry.selection(BlockId::AIR).is_empty());
    assert_eq!(
        registry.support_offered(id("mossholm:stone"), Face::PosY),
        FaceSupport::Full
    );
    assert_eq!(
        registry.support_offered(id("mossholm:flower"), Face::PosY),
        FaceSupport::None
    );
    assert!(registry.occludes(id("mossholm:stone"), Face::NegZ));
    assert!(!registry.occludes(id("mossholm:flower"), Face::NegZ));
    let tables = registry.shape_tables();
    assert!(tables.shape(EMPTY_SHAPE).is_empty() && tables.shape(FULL_SHAPE).is_full());
    // An id past the end reads as an unknown block: solid and opaque.
    let unknown = BlockId(99);
    assert!(registry.collision(unknown).is_full() && registry.occludes(unknown, Face::PosX));
    assert_eq!(
        registry.support_offered(unknown, Face::PosY),
        FaceSupport::Full
    );
}

/// Declared shapes go to each state; two states with the same shapes share one set; a
/// shape used twice is stored once.
#[test]
fn declared_shapes_are_per_state_and_shared() {
    let slab = PropertyDef {
        name: "half".to_owned(),
        values: vec!["bottom".to_owned(), "top".to_owned()],
    };
    let mut top = slab_bottom();
    let upper = Box16 {
        min: [0, 8, 0],
        max: [16; 3],
    };
    top.collision = Shape::collision(vec![upper]).unwrap();
    top.selection = Shape::selection(vec![upper]).unwrap();
    let slab_type = BlockTypeDef {
        properties: vec![slab],
        default: vec![0],
        ..type_def("mossholm:slab", vec![slab_bottom(), top.clone()])
    };
    let registry = BlockRegistry::with_types(
        vec![
            def(AIR_NAME, BlockFlags::default()),
            def("mossholm:slab[half=bottom]", solid()),
            def("mossholm:slab[half=top]", solid()),
        ],
        vec![type_def(AIR_NAME, Vec::new()), slab_type],
    )
    .unwrap();
    let id = |name: &str| registry.id_of(name).unwrap();
    let (bottom, top_id) = (
        id("mossholm:slab[half=bottom]"),
        id("mossholm:slab[half=top]"),
    );
    assert_eq!(registry.state_shapes(bottom), Some(slab_bottom()));
    assert_eq!(registry.state_shapes(top_id), Some(top));
    assert!(!registry.occludes(bottom, Face::PosY) && registry.occludes(bottom, Face::NegY));
    // Each half shape stored once, beside the empty and full shapes.
    assert_eq!(registry.shape_tables().shapes().len(), 4);
    assert_eq!(registry.type_defs()[1].shapes.len(), 2);
}

/// A world's rows: an alias row shares its canonical state's set; a placeholder keeps its
/// flags' meaning (solid, like an unknown block).
#[test]
fn aliases_share_their_state_and_placeholders_keep_their_flags() {
    let registry = BlockRegistry::with_states(
        vec![
            def(AIR_NAME, BlockFlags::default()),
            def("mossholm:slab", solid()),
            def("mossholm:old_slab", solid()),
            def("mossholm:gone", BlockFlags::UNKNOWN_BLOCK),
        ],
        vec![
            type_def(AIR_NAME, Vec::new()),
            type_def("mossholm:slab", vec![slab_bottom()]),
        ],
        vec![
            Some(RowState {
                block: BlockType(0),
                index: 0,
            }),
            Some(RowState {
                block: BlockType(1),
                index: 0,
            }),
            Some(RowState {
                block: BlockType(1),
                index: 0,
            }),
            None,
        ],
    )
    .unwrap();
    assert_eq!(
        registry.shape_set_index(BlockId(1)),
        registry.shape_set_index(BlockId(2))
    );
    assert_eq!(registry.state_shapes(BlockId(2)), Some(slab_bottom()));
    assert!(registry.collision(BlockId(3)).is_full());
}

/// A type's shapes are one per state or none; an occlusion bit past the sixth face is refused.
#[test]
fn bad_declared_shapes_are_refused() {
    let types = |shapes| {
        vec![
            type_def(AIR_NAME, Vec::new()),
            type_def("mossholm:slab", shapes),
        ]
    };
    let defs = || {
        vec![
            def(AIR_NAME, BlockFlags::default()),
            def("mossholm:slab", solid()),
        ]
    };
    assert!(matches!(
        BlockRegistry::with_types(defs(), types(vec![slab_bottom(), slab_bottom()])),
        Err(RegistryError::Type(TypeError::ShapeCount(_)))
    ));
    let mut bad = slab_bottom();
    bad.occludes = ALL_FACES + 1;
    assert!(matches!(
        BlockRegistry::with_types(defs(), types(vec![bad])),
        Err(RegistryError::Type(TypeError::BadOcclusion(_)))
    ));
}

/// The tables are built in one order whatever the call: a registry rebuilt from its own
/// definitions has the same tables (what a client's registry from the snapshot relies on).
#[test]
fn the_tables_are_deterministic() {
    let build = || {
        BlockRegistry::with_types(
            vec![
                def(AIR_NAME, BlockFlags::default()),
                def("mossholm:flower", BlockFlags::default()),
                def("mossholm:slab", solid()),
            ],
            vec![
                type_def(AIR_NAME, Vec::new()),
                type_def("mossholm:flower", Vec::new()),
                type_def("mossholm:slab", vec![slab_bottom()]),
            ],
        )
        .unwrap()
    };
    let (a, b) = (build(), build());
    assert_eq!(a.shape_tables(), b.shape_tables());
    // The declared set first (index 0), then the flags' sets in id order.
    assert_eq!(a.shape_set_index(BlockId(2)), Some(0));
    assert_eq!(a.shape_set_index(BlockId::AIR), Some(1));
}

/// Review of B3-1a: a footprint covering the whole face is `Full`, an empty one `None`: two
/// contents meaning the same share one set (and hash alike).
#[test]
fn a_full_or_empty_footprint_is_the_plain_support() {
    let build = |top: FaceSupport, bottom: FaceSupport| {
        let mut shapes = slab_bottom();
        shapes.support[Face::PosY as usize] = top;
        shapes.support[Face::NegY as usize] = bottom;
        BlockRegistry::with_types(
            vec![
                def(AIR_NAME, BlockFlags::default()),
                def("mossholm:slab", solid()),
            ],
            vec![
                type_def(AIR_NAME, Vec::new()),
                type_def("mossholm:slab", vec![shapes]),
            ],
        )
        .unwrap()
    };
    let plain = build(FaceSupport::Full, FaceSupport::None);
    let footprints = build(
        FaceSupport::Footprint(Footprint::FULL),
        FaceSupport::Footprint(Footprint([0; 16])),
    );
    assert_eq!(plain, footprints);
    assert_eq!(
        footprints.support_offered(BlockId(1), Face::PosY),
        FaceSupport::Full
    );
    assert!(footprints.shape_tables().footprints().is_empty());
}

/// A fence's 16 variants: a post, and an arm toward each side of the mask (ADR 0034
/// amendment of 2026-12-19); collision and selection alike.
fn fence_variants() -> [crate::shape::CornerShapes; crate::shape::CONNECTION_VARIANTS] {
    let post = Box16 {
        min: [6, 0, 6],
        max: [10, 16, 10],
    };
    let arms = [
        Box16 {
            min: [7, 6, 0],
            max: [9, 15, 6],
        },
        Box16 {
            min: [10, 6, 7],
            max: [16, 15, 9],
        },
        Box16 {
            min: [7, 6, 10],
            max: [9, 15, 16],
        },
        Box16 {
            min: [0, 6, 7],
            max: [6, 15, 9],
        },
    ];
    std::array::from_fn(|mask| {
        let mut boxes = vec![post];
        boxes.extend(
            (0..4)
                .filter(|bit| mask & (1 << bit) != 0)
                .map(|bit| arms[bit]),
        );
        crate::shape::CornerShapes {
            collision: Shape::collision(boxes.clone()).unwrap(),
            selection: Shape::selection(boxes).unwrap(),
        }
    })
}

/// Fences of two groups (wood: `fence_a` and `fence_b`, two types; stone: `fence_c`), one
/// of the wood group refusing full faces (`fence_n`), a stone block and a bottom slab.
fn connected_registry() -> BlockRegistry {
    // The state's own shapes are its post's: it offers only the post on its sides.
    let post = fence_variants()[0].clone();
    let shapes = StateShapes {
        support: Face::ALL.map(|face| post.collision.face_support(face)),
        collision: post.collision,
        selection: post.selection,
        occludes: 0,
        needs: None,
    };
    let fence = |name: &str, group: &str, full_faces: bool| BlockTypeDef {
        name: name.to_owned(),
        connects: Some(group.to_owned()),
        shapes: vec![shapes.clone()],
        connections: vec![fence_variants()],
        connects_full_faces: full_faces,
        connects_vertically: false,
        ..BlockTypeDef::default()
    };
    BlockRegistry::with_types(
        vec![
            def(AIR_NAME, BlockFlags::default()),
            def("mossholm:fence_a", BlockFlags::SOLID),
            def("othermod:fence_b", BlockFlags::SOLID),
            def("mossholm:fence_c", BlockFlags::SOLID),
            def("mossholm:fence_n", BlockFlags::SOLID),
            def("mossholm:slab", solid()),
            def("mossholm:stone", solid()),
        ],
        vec![
            type_def(AIR_NAME, Vec::new()),
            fence("mossholm:fence_a", "mossholm:wood", true),
            fence("othermod:fence_b", "mossholm:wood", true),
            fence("mossholm:fence_c", "mossholm:stone", true),
            fence("mossholm:fence_n", "mossholm:wood", false),
            type_def("mossholm:slab", vec![slab_bottom()]),
            type_def("mossholm:stone", Vec::new()),
        ],
    )
    .unwrap()
}

/// The mask (ADR 0034 amendment of 2026-12-19), every one of the 16 neighbourhoods: a side
/// connects to a fence of its group (another type, another namespace: witness T4), never to
/// another group's, to a full face only when the type accepts them, never to a slab's half
/// face, nor to an unknown cell; a placeholder offers full faces; a mixed cell is its halves
/// together. The variant chosen is the mask's.
#[test]
fn a_connected_block_joins_its_group_and_full_faces() {
    use crate::shape::{CONNECTION_FACES, ShapeVariant};
    let registry = connected_registry();
    let id = |name: &str| registry.id_of(name).unwrap();
    let (a, b, c, n) = (
        id("mossholm:fence_a"),
        id("othermod:fence_b"),
        id("mossholm:fence_c"),
        id("mossholm:fence_n"),
    );
    let around = |cells: [Option<crate::Cell>; 4]| {
        move |face: Face| {
            CONNECTION_FACES
                .iter()
                .position(|&one| one == face)
                .and_then(|i| cells[i])
        }
    };
    let one = |block| Some(crate::Cell::single(block));
    // Every neighbourhood of same-group fences (the other type) and air.
    for mask in 0..16u8 {
        let cells: [Option<crate::Cell>; 4] = std::array::from_fn(|bit| {
            one(if mask & (1 << bit) != 0 {
                b
            } else {
                BlockId::AIR
            })
        });
        assert_eq!(
            registry.connection_mask(a, around(cells)),
            mask,
            "{mask:04b}"
        );
        let variant = registry.variant_at(a, around(cells));
        assert_eq!(variant, Some(ShapeVariant::Connected(mask)));
        assert_eq!(
            registry.collision_at(a, variant).boxes().len(),
            1 + mask.count_ones() as usize
        );
    }
    let mask = |fence, cell| registry.connection_mask(fence, around([cell, None, None, None]));
    assert_eq!(mask(a, one(c)), 0, "another group");
    assert_eq!(mask(c, one(a)), 0, "symmetric");
    assert_eq!(mask(a, one(id("mossholm:stone"))), 1, "a full face");
    assert_eq!(
        mask(n, one(id("mossholm:stone"))),
        0,
        "a type refusing full faces"
    );
    assert_eq!(mask(n, one(a)), 1, "but its group");
    assert_eq!(
        mask(a, one(id("mossholm:slab"))),
        0,
        "a slab's side is half a face"
    );
    assert_eq!(mask(a, None), 0, "unknown");
    assert_eq!(
        mask(a, one(BlockId(99))),
        1,
        "a placeholder offers full faces"
    );
    // A non-connected block has no variant.
    assert_eq!(registry.variant_at(id("mossholm:stone"), |_| None), None);
}

/// Connected variants come one set per state, with a `connects` group, never with corners.
#[test]
fn connected_variants_need_a_group_and_exclude_corners() {
    let build = |change: fn(&mut BlockTypeDef)| {
        let mut fence = BlockTypeDef {
            name: "mossholm:fence".to_owned(),
            connects: Some("mossholm:wood".to_owned()),
            connections: vec![fence_variants()],
            ..BlockTypeDef::default()
        };
        change(&mut fence);
        BlockRegistry::with_types(
            vec![
                def(AIR_NAME, BlockFlags::default()),
                def("mossholm:fence", BlockFlags::SOLID),
            ],
            vec![type_def(AIR_NAME, Vec::new()), fence],
        )
    };
    assert!(build(|_| {}).is_ok());
    for change in [
        (|f: &mut BlockTypeDef| f.connects = None) as fn(&mut BlockTypeDef),
        |f| f.connections.push(fence_variants()),
        |f| f.corners = vec![Default::default()],
    ] {
        assert!(matches!(
            build(change),
            Err(RegistryError::Type(TypeError::BadConnections(_)))
        ));
    }
}

/// A branching type `name` of radius 1 to 8 (ADR 0034 amendment of 2026-12-21): its states'
/// own shapes are their cores, its thin branches (radius 1 and 2) pass through.
fn branching_type(name: &str) -> BlockTypeDef {
    use crate::shape::branch_boxes;
    let shapes = (1..=8u8)
        .map(|r| {
            let core = branch_boxes(r, [0; 6], 1);
            let collision = Shape::collision(branch_boxes(r, [0; 6], 3)).unwrap();
            StateShapes {
                support: Face::ALL.map(|face| collision.face_support(face)),
                collision,
                selection: Shape::selection(core).unwrap(),
                occludes: if r == 8 { ALL_FACES } else { 0 },
                needs: None,
            }
        })
        .collect();
    BlockTypeDef {
        name: name.to_owned(),
        properties: vec![PropertyDef {
            name: "radius".to_owned(),
            values: (1..=8).map(|r: u8| r.to_string()).collect(),
        }],
        default: vec![7],
        shapes,
        branching: Some(super::super::Branching {
            radii: (1..=8).collect(),
            solid_from: 3,
        }),
        ..BlockTypeDef::default()
    }
}

fn branching_registry() -> BlockRegistry {
    let mut defs = vec![def(AIR_NAME, BlockFlags::default())];
    for name in ["test:coral", "test:vine"] {
        defs.extend((1..=8).map(|r| def(&format!("{name}[radius={r}]"), BlockFlags::SOLID)));
    }
    defs.push(def("test:slab", solid()));
    defs.push(def("test:stone", solid()));
    BlockRegistry::with_types(
        defs,
        vec![
            type_def(AIR_NAME, Vec::new()),
            branching_type("test:coral"),
            branching_type("test:vine"),
            type_def("test:slab", vec![slab_bottom()]),
            type_def("test:stone", Vec::new()),
        ],
    )
    .unwrap()
}

/// Every cell of a branch's boxes, voxel by voxel (sixteenths), and the same cells from the
/// definition: the core `|c - 8| < r` on every axis, an arm beyond the core's face on its axis
/// and within `|c - 8| < a` on the two others.
fn branch_voxels(boxes: &[Box16]) -> std::collections::BTreeSet<[u8; 3]> {
    let mut set = std::collections::BTreeSet::new();
    for one in boxes {
        for x in one.min[0]..one.max[0] {
            for y in one.min[1]..one.max[1] {
                for z in one.min[2]..one.max[2] {
                    assert!(set.insert([x, y, z]), "boxes overlap at {:?}", [x, y, z]);
                }
            }
        }
    }
    set
}

fn branch_by_definition(
    r: u8,
    arms: [u8; 6],
    min_radius: u8,
) -> std::collections::BTreeSet<[u8; 3]> {
    let inside = |c: u8, w: u8| {
        // Voxel `c` covers c..c+1: inside the centred band of half-width w when 8-w <= c < 8+w.
        c >= 8 - w && c < 8 + w
    };
    let mut set = std::collections::BTreeSet::new();
    for x in 0..16u8 {
        for y in 0..16u8 {
            for z in 0..16u8 {
                let p = [x, y, z];
                let core = r >= min_radius && p.iter().all(|&c| inside(c, r));
                let arm = Face::ALL.into_iter().any(|face| {
                    let a = arms[face as usize].min(r);
                    if a == 0 || a < min_radius {
                        return false;
                    }
                    let (axis, positive) = crate::shape::face_axis(face);
                    let along = if positive {
                        p[axis] >= 8 + r
                    } else {
                        p[axis] < 8 - r
                    };
                    along && (0..3).filter(|&o| o != axis).all(|o| inside(p[o], a))
                });
                if core || arm {
                    set.insert(p);
                }
            }
        }
    }
    set
}

proptest::proptest! {
    /// A branch's boxes are disjoint, at most seven, valid for both roles, and cover exactly
    /// the core and arms of the definition (ADR 0034 amendment of 2026-12-21).
    #[test]
    fn a_branch_is_its_core_and_arms(
        r in 1u8..=8,
        arms in proptest::array::uniform6(0u8..=8),
        min_radius in 1u8..=4,
    ) {
        let boxes = crate::shape::branch_boxes(r, arms, min_radius);
        proptest::prop_assert!(boxes.len() <= 7);
        proptest::prop_assert!(Shape::selection(boxes.clone()).is_ok());
        proptest::prop_assert!(Shape::collision(boxes.clone()).is_ok());
        proptest::prop_assert_eq!(branch_voxels(&boxes), branch_by_definition(r, arms, min_radius));
    }
}

/// Six-face connections (option M): toward the same type the thinner radius, toward another
/// type nothing, below a full face the own radius, nothing toward a slab's half face, an
/// unknown cell or a mixed cell; two touching branches' arms meet on the same square.
#[test]
fn a_branch_joins_its_own_type_at_the_thinner_radius() {
    use crate::Cell;
    use crate::shape::ShapeVariant;
    let registry = branching_registry();
    let coral = |r: u8| registry.id_of(&format!("test:coral[radius={r}]")).unwrap();
    let vine = registry.id_of("test:vine[radius=3]").unwrap();
    let stone = registry.id_of("test:stone").unwrap();
    let slab = registry.id_of("test:slab").unwrap();
    assert!(registry.derives_from_neighbours(coral(5)));
    assert_eq!(registry.branch(coral(5)), Some((5, 3)));
    assert_eq!(registry.branch(stone), None);
    let arms_of = |id, around: &dyn Fn(Face) -> Option<Cell>| registry.branch_arms(id, around);
    let at = |face: Face, cell: Cell| move |f: Face| (f == face).then_some(cell);
    // Same type: the thinner of the two, both ways.
    assert_eq!(
        arms_of(coral(5), &at(Face::PosX, Cell::single(coral(2))))[Face::PosX as usize],
        2
    );
    assert_eq!(
        arms_of(coral(2), &at(Face::NegX, Cell::single(coral(5))))[Face::NegX as usize],
        2
    );
    assert_eq!(
        arms_of(coral(4), &at(Face::PosY, Cell::single(coral(4))))[Face::PosY as usize],
        4
    );
    // Another type never joins, even when touching.
    assert_eq!(
        arms_of(coral(5), &at(Face::PosX, Cell::single(vine))),
        [0; 6]
    );
    // Below: a full face holds the stem at its own radius; a side full face does not join.
    assert_eq!(
        arms_of(coral(3), &at(Face::NegY, Cell::single(stone)))[Face::NegY as usize],
        3
    );
    assert_eq!(
        arms_of(coral(3), &at(Face::NegX, Cell::single(stone))),
        [0; 6]
    );
    // A slab's top half face is no full face; unknown and air join nothing.
    assert_eq!(
        arms_of(coral(3), &at(Face::NegY, Cell::single(slab))),
        [0; 6]
    );
    assert_eq!(arms_of(coral(3), &|_| None), [0; 6]);
    assert_eq!(
        arms_of(coral(3), &|_| Some(Cell::single(BlockId::AIR))),
        [0; 6]
    );
    // The variant carries the arms, and its shapes are built from them.
    let variant = registry.variant_at(coral(5), at(Face::PosX, Cell::single(coral(2))));
    let mut expected = [0; 6];
    expected[Face::PosX as usize] = 2;
    assert_eq!(variant, Some(ShapeVariant::Branch { arms: expected }));
    let selection = registry.selection_at(coral(5), variant);
    assert_eq!(
        selection.boxes(),
        Shape::selection(crate::shape::branch_boxes(5, expected, 1))
            .unwrap()
            .boxes()
    );
    // Two touching branches' arms meet on one square: coral(5)'s arm toward +x ends at x 16
    // with half-width 2, coral(2)'s toward -x starts at x 0 with half-width 2.
    let east = crate::shape::branch_boxes(5, expected, 1);
    let mut west_arms = [0; 6];
    west_arms[Face::NegX as usize] = 2;
    let west = crate::shape::branch_boxes(2, west_arms, 1);
    let face_at = |boxes: &[Box16], x: u8| {
        boxes
            .iter()
            .filter(|b| b.min[0] == x || b.max[0] == x)
            .map(|b| (b.min[1], b.max[1], b.min[2], b.max[2]))
            .collect::<Vec<_>>()
    };
    assert_eq!(face_at(&east, 16), face_at(&west, 0));
}

/// Thin branches pass through (the owner's choice: `solid_from: 3`): a radius-2 branch is selected
/// but collides with nothing, a radius-3 one collides; an arm thinner than 3 off a thick
/// branch does not collide either.
#[test]
fn thin_branches_are_selected_but_never_collide() {
    use crate::Cell;
    let registry = branching_registry();
    let coral = |r: u8| registry.id_of(&format!("test:coral[radius={r}]")).unwrap();
    let alone = registry.variant_at(coral(2), |_| Some(Cell::single(BlockId::AIR)));
    assert!(registry.collision_at(coral(2), alone).is_empty());
    assert!(!registry.selection_at(coral(2), alone).is_empty());
    let thick = registry.variant_at(coral(3), |_| Some(Cell::single(BlockId::AIR)));
    assert!(!registry.collision_at(coral(3), thick).is_empty());
    let with_thin = registry.variant_at(coral(6), |face| {
        Some(Cell::single(if face == Face::PosX {
            coral(2)
        } else {
            BlockId::AIR
        }))
    });
    let collision = registry.collision_at(coral(6), with_thin);
    assert_eq!(collision.boxes().len(), 1, "the core only: {collision:?}");
    assert_eq!(registry.selection_at(coral(6), with_thin).boxes().len(), 2);
}

/// A branching type is refused with a radius per state missing or out of 1 to 8, a
/// `solid_from` outside 1 to 9, or corners or connected variants beside it.
#[test]
fn branching_is_refused_where_its_branches_cannot_be() {
    let refused = |change: &dyn Fn(&mut BlockTypeDef)| {
        let mut coral = branching_type("test:coral");
        change(&mut coral);
        let mut defs = vec![def(AIR_NAME, BlockFlags::default())];
        defs.extend((1..=8).map(|r| def(&format!("test:coral[radius={r}]"), BlockFlags::SOLID)));
        BlockRegistry::with_types(defs, vec![type_def(AIR_NAME, Vec::new()), coral])
    };
    assert!(refused(&|_| {}).is_ok());
    let bad = |change: &dyn Fn(&mut BlockTypeDef)| {
        assert!(
            matches!(
                refused(change),
                Err(RegistryError::Type(TypeError::BadBranching(_)))
            ),
            "{:?}",
            refused(change)
        );
    };
    bad(&|t| t.branching.as_mut().unwrap().radii.pop().map_or((), |_| ()));
    bad(&|t| t.branching.as_mut().unwrap().radii[0] = 0);
    bad(&|t| t.branching.as_mut().unwrap().radii[7] = 9);
    bad(&|t| t.branching.as_mut().unwrap().solid_from = 0);
    bad(&|t| t.branching.as_mut().unwrap().solid_from = 10);
    // Corner variants beside it (review of B2: this rule's mutation survived).
    bad(&|t| t.corners = vec![Default::default(); 8]);
    // Connected variants beside it, with the group they need (else `BadConnections` first).
    bad(&|t| {
        t.connects = Some("test:group".to_owned());
        t.connections = vec![fence_variants(); 8];
    });
}
