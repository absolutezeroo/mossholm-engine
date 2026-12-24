//! What a block stands on and joins: supports, connection groups, tapered stacks and branches.

use super::*;

/// Step B1-10: `requires_support` and `connects` are carried by the block type; both are per
/// type (root list only), and a group is a `namespace:name` id of any pack.
#[test]
fn support_and_connection_groups_compile_into_the_type() {
    let registry = load(&[
        block(
            "fence",
            r#"(color: (1, 1, 1), components: [connects(group: "othermod:wooden_fences")])"#,
        ),
        block(
            "gate",
            r#"(color: (1, 1, 1), components: [connects(group: "othermod:wooden_fences"), orientable(family: horizontal)])"#,
        ),
        block(
            "flower",
            "(solid: false, color: (1, 1, 1), components: [requires_support(side: below)])",
        ),
        block("stone", "(color: (1, 1, 1))"),
    ])
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (fence, gate, flower, stone) = (
        id("mossholm:fence"),
        id("mossholm:gate[facing=east]"),
        id("mossholm:flower"),
        id("mossholm:stone"),
    );
    assert!(registry.connects(fence, gate) && registry.connects(gate, fence));
    assert!(!registry.connects(fence, stone) && !registry.connects(stone, stone));
    // Step B3-5a: what a state needs to stand (the whole face below by default).
    assert_eq!(
        registry.required_support(flower),
        Some(game_voxel::Need {
            face: game_voxel::Face::NegY,
            area: game_voxel::FaceSupport::Full,
        })
    );
    assert_eq!(registry.required_support(fence), None);
    let found = errors(&[
        block(
            "badgroup",
            r#"(color: (1, 1, 1), components: [connects(group: "no namespace")])"#,
        ),
        block(
            "perstate",
            r#"(color: (1, 1, 1), properties: { "lit": bool }, permutations: [(when: { "lit": true }, components: [requires_support(side: below)])])"#,
        ),
        block(
            "side",
            "(color: (1, 1, 1), components: [requires_support(side: beside)])",
        ),
        block(
            "longgroup",
            &format!(
                r#"(color: (1, 1, 1), components: [connects(group: "a:{}")])"#,
                "a".repeat(game_voxel::MAX_BLOCK_NAME_LEN)
            ),
        ),
    ]);
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/longgroup.ron:1:"));
    assert_has(
        &found,
        "connection group `no namespace` is not a `namespace:name` id",
    );
    assert_has(
        &found,
        "`requires_support` is the same for every state: it belongs in the root `components` list",
    );
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/side.ron:1:"));
}

/// Step B3-5a: `on` names the blocks a type stands on, blocks of the pack, each once; a bad
/// name is reported at its component's line.
#[test]
fn the_blocks_a_type_stands_on_are_blocks_of_the_pack() {
    let registry = load(&[
        block("dirt", "(color: (1, 1, 1))"),
        block(
            "flower",
            r#"(solid: false, color: (1, 1, 1), components: [requires_support(side: below, on: ["mossholm:grass", "mossholm:dirt"])])"#,
        ),
        block("grass", "(color: (1, 1, 1))"),
        block("stone", "(color: (1, 1, 1))"),
    ])
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let flower = id("mossholm:flower");
    // Sorted whatever the file's order.
    assert_eq!(
        registry.support_on(flower),
        ["mossholm:dirt".to_owned(), "mossholm:grass".to_owned()]
    );
    assert!(registry.stands_on(flower, id("mossholm:dirt")));
    assert!(registry.stands_on(flower, id("mossholm:grass")));
    assert!(!registry.stands_on(flower, id("mossholm:stone")));
    let found = errors(&[
        block("dirt", "(color: (1, 1, 1))"),
        block(
            "flower",
            "(solid: false, color: (1, 1, 1), components: [\n  requires_support(side: below, on: [\"mossholm:dirt\", \"mossholm:dirt\", \"mossholm:moss\"]),\n])",
        ),
    ]);
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/flower.ron:2:"));
    assert_has(&found, "`on` names `mossholm:dirt` twice");
    assert_has(
        &found,
        "`on` names `mossholm:moss`, which is no block of the pack",
    );
    // All lists together name at most one block per block of the pack (the snapshot's bound,
    // review of B3-5a): three blocks with air, four names in all, refused at the list that
    // crosses it.
    let found = errors(&[
        block(
            "dirt",
            r#"(color: (1, 1, 1), components: [requires_support(side: below, on: ["mossholm:air", "mossholm:flower"])])"#,
        ),
        block(
            "flower",
            "(solid: false, color: (1, 1, 1), components: [\n  requires_support(side: below, on: [\"mossholm:dirt\", \"mossholm:flower\"]),\n])",
        ),
    ]);
    assert_has(&found, &format!("{ENGINE_DIR}/blocks/flower.ron:2:"));
    assert_has(
        &found,
        "the `on` lists of the pack name more blocks in all than the pack has (3)",
    );
}

/// Caves step C7: a speleothem's segment shows the part its stack gives it, read from the
/// cells below and above (never stored): the base against the rock, middles, the tip at the
/// free end; a stalactite (`half=top`) the same upside down.
#[test]
fn a_speleothem_takes_its_part_from_its_stack() {
    use game_voxel::{BlockId, Cell, Face, ShapeVariant};
    let registry = crate::test_support::shipped_registry();
    let id = |name: &str| registry.id_of(name).unwrap();
    let up = id("mossholm_survival:dripstone_spike[half=bottom]");
    let down = id("mossholm_survival:dripstone_spike[half=top]");
    let stone = id("mossholm_survival:stone");
    assert!(registry.derives_from_neighbours(up));
    // The x span of the part `id` shows between `below` and `above`.
    let part = |id: BlockId, below: BlockId, above: BlockId| {
        let variant = registry.variant_at(id, |face| match face {
            Face::NegY => Some(Cell::single(below)),
            Face::PosY => Some(Cell::single(above)),
            _ => Some(Cell::single(BlockId::AIR)),
        });
        assert!(matches!(variant, Some(ShapeVariant::Connected(_))));
        let shape = registry.selection_at(id, variant);
        let first = shape.boxes()[0];
        (first.min[0], first.max[0])
    };
    // The x span of each part's first (lowest) box: a flared foot, a column, a tip's step.
    let (base, middle, tip) = ((1, 15), (3, 13), (4, 12));
    // A stalagmite: rock below and more stack above is the base.
    assert_eq!(part(up, stone, up), base);
    assert_eq!(part(up, up, up), middle);
    assert_eq!(part(up, up, BlockId::AIR), tip);
    // Alone on the rock: a tip.
    assert_eq!(part(up, stone, BlockId::AIR), tip);
    // A stalactite: rock above and more stack below is the base, the tip hangs.
    assert_eq!(part(down, down, stone), base);
    assert_eq!(part(down, down, down), middle);
    assert_eq!(part(down, BlockId::AIR, down), tip);
    // A stalactite meeting a stalagmite: both continue, a column.
    assert_eq!(part(up, up, down), middle);
    // It stands on what it grows from: a centred 2 × 2 the tip's point itself offers.
    assert!(registry.stands_on(up, up) && registry.stands_on(up, stone));
    assert!(registry.stands_on(down, down) && registry.stands_on(down, stone));
    assert!(!registry.stands_on(up, BlockId::AIR));
}

/// `tapered` needs `half` and `connects`, and no other shape-giving component.
#[test]
fn a_speleothem_is_refused_where_its_stack_cannot_work() {
    let tapered = "tapered(base: [(2, 0, 2, 14, 16, 14)], middle: [(4, 0, 4, 12, 16, 12)], tip: [(6, 0, 6, 10, 16, 10)])";
    let alone = errors(&[block(
        "spike",
        &format!("(color: (1, 2, 3), opaque: false, components: [{tapered}])"),
    )]);
    assert_has(&alone, "`tapered` needs `connects`");
    assert_has(&alone, "`tapered` needs `half`");
    let with_slab = errors(&[block(
        "spike",
        &format!(
            "(color: (1, 2, 3), opaque: false, components: [half, half_cell, connects(group: \"mossholm:g\"), {tapered}])"
        ),
    )]);
    assert_has(&with_slab, "`tapered` and `half_cell` on one block");
    let rising = errors(&[block(
        "spike",
        "(color: (1, 2, 3), opaque: false, components: [half, connects(group: \"mossholm:g\"), tapered(base: [(2, 0, 2, 14, 20, 14)], middle: [(4, 0, 4, 12, 16, 12)], tip: [(6, 0, 6, 10, 16, 10)])])",
    )]);
    assert_has(&rising, "rises past the cell");
}

/// A branching block (forests stage B2, ADR 0034 amendment of 2026-12-21): `branching`
/// generates the reserved `radius`, 1 to 8 (default 8), each state's radius read from its
/// value whatever the block's other properties; each state's own shapes are its core,
/// colliding from `solid_from`, offering and hiding faces at radius 8 only, `OPAQUE` there
/// only; never placeable when the file says so.
#[test]
fn a_branching_block_is_its_core_per_radius() {
    use game_voxel::{BlockFlags, Box16, Face, FaceSupport};
    let registry = load(&[block(
        "vine",
        r#"(color: (1, 1, 1), placeable: false, properties: { "mossy": bool }, components: [branching(solid_from: 3)])"#,
    )])
    .unwrap();
    let id = |mossy: bool, r: u8| {
        registry
            .id_of(&format!("mossholm:vine[mossy={mossy},radius={r}]"))
            .unwrap()
    };
    let vine = registry.block_type(id(false, 1)).unwrap();
    assert_eq!(registry.default_state(vine), Some(id(false, 8)));
    for mossy in [false, true] {
        for r in 1..=8 {
            let at = id(mossy, r);
            assert_eq!(registry.branch(at), Some((r, 3)), "radius {r}");
            assert!(registry.derives_from_neighbours(at));
            let core = vec![Box16 {
                min: [8 - r; 3],
                max: [8 + r; 3],
            }];
            assert_eq!(registry.selection(at).boxes(), core.as_slice(), "{r}");
            let solid = r >= 3;
            assert_eq!(!registry.collision(at).is_empty(), solid, "{r}");
            if solid {
                assert_eq!(registry.collision(at).boxes(), core.as_slice(), "{r}");
            }
            assert_eq!(registry.is(at, BlockFlags::SOLID), solid, "{r}");
            assert_eq!(registry.is(at, BlockFlags::OPAQUE), r == 8, "{r}");
            assert!(!registry.is(at, BlockFlags::PLACEABLE), "{r}");
            for face in Face::ALL {
                assert_eq!(registry.occludes(at, face), r == 8, "{r} {face:?}");
                let offered = if r == 8 {
                    FaceSupport::Full
                } else {
                    FaceSupport::None
                };
                assert_eq!(registry.support_offered(at, face), offered, "{r} {face:?}");
            }
        }
    }
    // `solid_from: 9`: nothing collides, even the full cube.
    let ghost = load(&[block(
        "ghost",
        "(color: (1, 1, 1), opaque: false, components: [branching(solid_from: 9)])",
    )])
    .unwrap();
    let full = ghost.id_of("mossholm:ghost[radius=8]").unwrap();
    assert!(ghost.collision(full).is_empty());
    assert!(!ghost.is(full, BlockFlags::OPAQUE) && !ghost.occludes(full, Face::PosY));
}

/// Each rule of `branching` is refused: `solid_from` outside 1 to 9 at its line, a component
/// that would shape or orient it (in the root list or a permutation), and a file declaring
/// the reserved `radius` itself.
#[test]
fn a_branching_block_is_refused_where_its_branches_cannot_be() {
    for solid_from in [0, 10] {
        let found = errors(&[block(
            "vine",
            &format!("(color: (1, 1, 1),\n components: [branching(solid_from: {solid_from})])"),
        )]);
        assert_has(&found, "vine.ron:2:");
        assert_has(
            &found,
            &format!("`solid_from: {solid_from}` is not a radius"),
        );
    }
    for other in [
        "half",
        "half_cell",
        "orientable(family: axis)",
        "corners",
        r#"connects(group: "mossholm:vines")"#,
        "connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 9, 6)])",
        "tapered(base: [(1, 0, 1, 15, 16, 15)], middle: [(3, 0, 3, 13, 16, 13)], tip: [(7, 0, 7, 9, 16, 9)])",
        "requires_support(side: below)",
        "shape(collision: full)",
        "support(faces: { up: full })",
    ] {
        let kind = other.split('(').next().unwrap();
        let found = errors(&[block(
            "vine",
            &format!("(color: (1, 1, 1), components: [branching(solid_from: 3), {other}])"),
        )]);
        assert_has(&found, &format!("`branching` and `{kind}` on one block"));
    }
    let found = errors(&[block(
        "vine",
        r#"(color: (1, 1, 1), properties: { "wet": bool }, components: [branching(solid_from: 3)], permutations: [(when: { "wet": true }, components: [shape(collision: full)])])"#,
    )]);
    assert_has(&found, "`branching` and `shape` on one block");
    let found = errors(&[block(
        "vine",
        r#"(color: (1, 1, 1), properties: { "radius": int(1, 4) })"#,
    )]);
    assert_has(
        &found,
        "`radius` is reserved: the `branching` trait generates it",
    );
    let found = errors(&[block(
        "vine",
        r#"(color: (1, 1, 1), properties: { "wet": bool }, permutations: [(when: { "wet": true }, components: [branching(solid_from: 3)])])"#,
    )]);
    assert_has(&found, "`branching` is the same for every state");
}
