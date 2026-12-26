//! `game_voxel::chunk::scan_supports` on real block types (ADR 0038): the need table, the interior
//! judged against the chunk itself, the border lists per face, mixed supporters, a generated
//! chunk's interior left alone, and a proptest against coordinate arithmetic.

use game_voxel::{
    BlockId, BlockRegistry, CHUNK_SIZE, ChunkStorage, Face, LocalPos,
    chunk::{SupportNeeds, scan_supports},
};
use proptest::prelude::*;

use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};

/// Air, stone, a flower needing the face below, a lantern (`half=top` hangs from above), a
/// sconce needing part of the face behind it, two slabs, a door of two cells standing on the lower.
fn registry() -> BlockRegistry {
    crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "door.ron",
                "(color: (3, 3, 3), components: [requires_support(side: below), multi_cell(cells: [(0, 1, 0)])])",
            ),
            (
                "flower.ron",
                "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
            ),
            (
                "lantern.ron",
                "(solid: false, opaque: false, color: (9, 9, 0), components: [half, requires_support(side: below)])",
            ),
            (
                "other_slab.ron",
                "(color: (2, 2, 2), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
            (
                "sconce.ron",
                "(solid: false, opaque: false, color: (9, 9, 0), components: [orientable(family: horizontal), requires_support(side: behind, area: area([(6, 10, 10, 14)]))])",
            ),
            (
                "slab.ron",
                "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
            ("stone.ron", "(color: (5, 5, 5))"),
        ],
    )
    .unwrap()
}

fn id(registry: &BlockRegistry, name: &str) -> BlockId {
    registry
        .resolve_name(name)
        .and_then(|key| registry.id_of(&key))
        .unwrap_or_else(|| panic!("{name}"))
}

fn at(x: u16, y: u16, z: u16) -> LocalPos {
    LocalPos::new(x, y, z).unwrap()
}

#[test]
fn the_need_table_is_the_registrys_rule_for_every_id() {
    for registry in [registry(), crate::test_support::shipped_registry()] {
        let needs = SupportNeeds::of(&registry);
        for id in registry.ids() {
            let mut faces = registry
                .required_support(id)
                .map_or(0, |need| 1 << need.face as u8);
            for face in Face::ALL {
                if registry.part_across(id, face).is_some() {
                    faces |= 1 << face as u8;
                }
            }
            assert_eq!(needs.faces(id), faces, "{:?}", registry.name(id));
        }
        assert_eq!(needs.faces(BlockId(u16::MAX)), 0);
    }
    let test = registry();
    let needs = SupportNeeds::of(&test);
    let [down, up] = [Face::NegY, Face::PosY].map(|face| 1_u8 << face as u8);
    assert_eq!(needs.faces(id(&test, "mossholm:flower")), down);
    assert_eq!(needs.faces(id(&test, "mossholm:lantern[half=top]")), up);
    // Its floor and its upper part; the lower one alone.
    assert_eq!(needs.faces(id(&test, "mossholm:door[part=0]")), down | up);
    assert_eq!(needs.faces(id(&test, "mossholm:door[part=1]")), down);
    assert!(!needs.is_empty());
}

#[test]
fn the_interior_is_judged_and_borders_wait_for_their_neighbour() {
    let registry = registry();
    let needs = SupportNeeds::of(&registry);
    let [flower, stone, hanging, slab_low, other_high] = [
        "mossholm:flower",
        "mossholm:stone",
        "mossholm:lantern[half=top]",
        "mossholm:slab[half_cell=bottom]",
        "mossholm:other_slab[half_cell=top]",
    ]
    .map(|name| id(&registry, name));
    let mut blocks = ChunkStorage::default();
    let mut parts = ChunkStorage::default();
    // On stone: stands. On air: owed a break.
    blocks.set(at(4, 5, 4), stone);
    blocks.set(at(4, 6, 4), flower);
    blocks.set(at(8, 6, 8), flower);
    // On a mixed cell whose halves fill it: stands (the supporter read whole).
    blocks.set(at(12, 5, 12), slab_low);
    parts.set(at(12, 5, 12), other_high);
    blocks.set(at(12, 6, 12), flower);
    // On a bottom slab alone: its top offers nothing.
    blocks.set(at(14, 5, 14), slab_low);
    blocks.set(at(14, 6, 14), flower);
    // At the borders: a flower on the bottom face, a lantern hanging from the top one.
    blocks.set(at(3, 0, 3), flower);
    blocks.set(at(5, 31, 5), hanging);

    let scan = scan_supports(&blocks, Some(&parts), &needs, &registry, true);
    assert_eq!(scan.unsupported, [at(8, 6, 8), at(14, 6, 14)]);
    assert_eq!(scan.border(Face::NegY), [at(3, 0, 3)]);
    assert_eq!(scan.border(Face::PosY), [at(5, 31, 5)]);
    for face in [Face::NegX, Face::PosX, Face::NegZ, Face::PosZ] {
        assert!(scan.border(face).is_empty());
    }
    // A generated chunk: its interior is the generator's, its borders are still owed.
    let generated = scan_supports(&blocks, Some(&parts), &needs, &registry, false);
    assert!(generated.unsupported.is_empty());
    assert_eq!(generated.borders, scan.borders);
}

#[test]
fn a_sconce_waits_for_the_neighbour_behind_it() {
    let registry = registry();
    let needs = SupportNeeds::of(&registry);
    let east = id(&registry, "mossholm:sconce[facing=east]");
    let face = registry.required_support(east).unwrap().face;
    let mut blocks = ChunkStorage::default();
    let edge = match face {
        Face::NegX => at(0, 9, 9),
        Face::PosX => at(31, 9, 9),
        Face::NegZ => at(9, 9, 0),
        Face::PosZ => at(9, 9, 31),
        other => panic!("a sconce needs a side, not {other:?}"),
    };
    blocks.set(edge, east);
    let scan = scan_supports(&blocks, None, &needs, &registry, true);
    assert_eq!(scan.border(face), [edge]);
    assert!(scan.unsupported.is_empty());
}

#[test]
fn a_chunk_without_dependents_costs_its_palette_only() {
    let registry = registry();
    let needs = SupportNeeds::of(&registry);
    let stone = id(&registry, "mossholm:stone");
    for blocks in [
        ChunkStorage::Uniform(BlockId::AIR),
        ChunkStorage::Uniform(stone),
        ChunkStorage::from_fn(|pos| {
            if pos.index() % 3 == 0 {
                stone
            } else {
                BlockId::AIR
            }
        }),
    ] {
        assert!(scan_supports(&blocks, None, &needs, &registry, true).is_empty());
    }
    // A registry where nothing needs a support: nothing is ever read.
    let plain = crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("stone.ron", "(color: (5, 5, 5))"),
        ],
    )
    .unwrap();
    assert!(SupportNeeds::of(&plain).is_empty());
}

proptest! {
    /// Against coordinate arithmetic: every cell needing a support lands in the border list of
    /// its face when the support is past the chunk's edge, else in the interior list exactly
    /// when the cell inside does not support it.
    #[test]
    fn the_scan_matches_coordinate_arithmetic(
        cells in prop::collection::vec((0u16..32, 0u16..32, 0u16..32, 0usize..6), 0..300),
    ) {
        let registry = registry();
        let needs = SupportNeeds::of(&registry);
        let doors = ["mossholm:door[part=0]", "mossholm:door[part=1]"];
        let [lower, upper] = doors.map(|name| id(&registry, name));
        let palette = [
            lower,
            upper,
            id(&registry, "mossholm:stone"),
            id(&registry, "mossholm:flower"),
            id(&registry, "mossholm:lantern[half=top]"),
            id(&registry, "mossholm:sconce[facing=north]"),
        ];
        let mut blocks = ChunkStorage::default();
        for &(x, y, z, block) in &cells {
            blocks.set(at(x, y, z), palette[block]);
        }
        let scan = scan_supports(&blocks, None, &needs, &registry, true);
        let size = i32::from(u16::try_from(CHUNK_SIZE).unwrap());
        let mut unsupported = Vec::new();
        let mut borders: [Vec<LocalPos>; 6] = Default::default();
        for pos in LocalPos::all() {
            let id = blocks.get(pos);
            // What it needs there: another part of the door, or something to stand on.
            let part = match id {
                _ if id == lower => Some((Face::PosY, upper)),
                _ if id == upper => Some((Face::NegY, lower)),
                _ => None,
            };
            let support = registry
                .required_support(id)
                .map(|need| (need.face, None));
            let mut lost = false;
            for (face, part) in part
                .map(|(face, part)| (face, Some(part)))
                .into_iter()
                .chain(support)
            {
                let (dx, dy, dz) = match face {
                    Face::NegX => (-1, 0, 0),
                    Face::PosX => (1, 0, 0),
                    Face::NegY => (0, -1, 0),
                    Face::PosY => (0, 1, 0),
                    Face::NegZ => (0, 0, -1),
                    Face::PosZ => (0, 0, 1),
                };
                let (x, y, z) = (
                    i32::from(pos.x()) + dx,
                    i32::from(pos.y()) + dy,
                    i32::from(pos.z()) + dz,
                );
                let inside = [x, y, z].iter().all(|c| (0..size).contains(c));
                if !inside {
                    borders[face as usize].push(pos);
                    continue;
                }
                let across = blocks.get(at(
                    u16::try_from(x).unwrap(),
                    u16::try_from(y).unwrap(),
                    u16::try_from(z).unwrap(),
                ));
                lost |= match part {
                    Some(part) => across != part,
                    None => !registry.stands_on(id, across),
                };
            }
            if lost {
                unsupported.push(pos);
            }
        }
        prop_assert_eq!(scan.unsupported, unsupported);
        prop_assert_eq!(scan.borders, borders);
    }
}
