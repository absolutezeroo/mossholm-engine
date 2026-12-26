//! Shapes, needs, groups and variants past their bounds: refused while decoding.

use super::*;

/// An option tag the decoder does not know, and a group the registry refuses,
/// are refused with their typed errors: a needed face that is no face too.
#[test]
fn a_bad_need_option_or_group_is_refused() {
    let canonical = preimage_of(&typed_lamp());
    // The lamp's group, `01 0a "core:lamps"`, found by its bytes; its default value is right
    // before, its declared shape sets right after.
    let name_at = canonical
        .windows(10)
        .position(|window| window == b"core:lamps")
        .unwrap();
    let group_at = name_at - 2;
    assert_eq!(
        canonical.get(group_at - 1..group_at + 2),
        Some(&[0, 1, 10][..])
    );
    let refused = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let with = |at: usize, byte: u8| {
        let mut bytes = canonical.clone();
        *bytes.get_mut(at).unwrap() = byte;
        bytes
    };
    assert_eq!(
        refused(&with(group_at, 2)),
        Err(SnapshotError::BadOption(2))
    );
    // The unlit lamp's set ends with its need, `03 01` (below, the whole face): a face byte
    // past the six faces, an area the tables lack, an area naming nothing (not canonical).
    let set = canonical
        .windows(12)
        .position(|window| window == [2, 2, 0, 0, 1, 0, 0, 0, 4, 3, 1, 1])
        .unwrap();
    assert_eq!(refused(&with(set + 9, 9)), Err(SnapshotError::BadNeed(9)));
    assert_eq!(
        refused(&with(set + 10, 7)),
        Err(SnapshotError::BadShapeRef(7))
    );
    assert_eq!(
        refused(&with(set + 10, 0)),
        Err(SnapshotError::NonCanonical)
    );
    // No needed face but an area: not canonical either (review of B3-5a).
    assert_eq!(refused(&with(set + 9, 0)), Err(SnapshotError::NonCanonical));
    // The `on` list, `01 09 "core:lamp"` after the group: a name that is no type, and a count
    // past the types (two).
    let on_at = name_at + 10;
    assert_eq!(canonical.get(on_at..on_at + 2), Some(&[1, 9][..]));
    let mut unknown = canonical.clone();
    unknown
        .get_mut(on_at + 2..on_at + 11)
        .unwrap()
        .copy_from_slice(b"core:lamq");
    assert!(matches!(
        refused(&unknown),
        Err(SnapshotError::InvalidRegistry(RegistryError::Type(
            game_voxel::registry::TypeError::UnknownSupportBlock { .. }
        )))
    ));
    assert!(matches!(
        refused(&with(on_at, 3)),
        Err(SnapshotError::TooMany {
            what: "blocks a type stands on",
            ..
        })
    ));
    // Review of B3-5a: a list a hostile server sent unsorted (two types, both real) is refused
    // by the registry, never re-sorted.
    let both = |first: &[u8], second: &[u8]| {
        let mut list = vec![2, u8::try_from(first.len()).unwrap()];
        list.extend(first);
        list.push(u8::try_from(second.len()).unwrap());
        list.extend(second);
        list
    };
    let mut unsorted = canonical.get(..on_at).unwrap().to_vec();
    unsorted.extend(both(b"core:lamp", b"core:air"));
    unsorted.extend(canonical.get(on_at + 11..).unwrap());
    assert!(matches!(
        refused(&unsorted),
        Err(SnapshotError::InvalidRegistry(RegistryError::Type(
            game_voxel::registry::TypeError::InvalidSupportBlocks(_)
        )))
    ));
    // Each list within the types (two), but the lists together past the ids (three): the
    // air type and the lamp both name both types.
    let air_type: &[u8] =
        b"\x08core:air\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x09";
    let air_at = canonical
        .windows(air_type.len())
        .position(|window| window == air_type)
        .unwrap();
    let mut over = canonical.get(..air_at + 12).unwrap().to_vec();
    over.extend(both(b"core:air", b"core:lamp"));
    over.extend(canonical.get(air_at + 13..on_at).unwrap());
    over.extend(both(b"core:air", b"core:lamp"));
    over.extend(canonical.get(on_at + 11..).unwrap());
    assert!(matches!(
        refused(&over),
        Err(SnapshotError::TooMany {
            what: "blocks types stand on",
            ..
        })
    ));
    // The group replaced by an empty one, and by one without a namespace.
    for group in ["", "nogroup"] {
        let mut bytes = canonical.get(..group_at + 1).unwrap().to_vec();
        bytes.extend(postcard::to_stdvec(group).unwrap());
        bytes.extend(canonical.get(name_at + 10..).unwrap());
        assert!(
            matches!(
                refused(&bytes),
                Err(SnapshotError::InvalidRegistry(RegistryError::Type(
                    game_voxel::registry::TypeError::InvalidGroup(_)
                )))
            ),
            "{group:?}"
        );
    }
}

/// A hostile shape table is refused with a typed error: a set naming a shape or a
/// footprint the tables lack, a selection box leaving its cell, more boxes than a shape may
/// have.
#[test]
fn a_bad_shape_table_is_refused() {
    let canonical = preimage_of(&typed_lamp());
    let find = |bytes: &[u8]| {
        canonical
            .windows(bytes.len())
            .position(|window| window == bytes)
            .unwrap()
    };
    let refused = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let with = |at: usize, byte: u8| {
        let mut bytes = canonical.clone();
        *bytes.get_mut(at).unwrap() = byte;
        bytes
    };
    // The lamp's sets, as pinned: off `2 2 0 0 1 0 0 0 4`, on `1 1 1 1 1 2 1 1 3f`.
    let off_set = find(&[2, 2, 0, 0, 1, 0, 0, 0, 4]);
    assert_eq!(
        refused(&with(off_set, 9)),
        Err(SnapshotError::BadShapeRef(9))
    );
    let on_set = find(&[1, 1, 1, 1, 1, 2, 1, 1, 0x3f]);
    assert_eq!(
        refused(&with(on_set + 5, 5)),
        Err(SnapshotError::BadShapeRef(5))
    );
    // The lower half's box `0 0 0 16 8 16`, after its box count: a top of 17 leaves the cell
    // (fine for a collision box, not for the selection the same shape also is).
    let half = find(&[1, 0, 0, 0, 16, 8, 16]);
    assert!(matches!(
        refused(&with(half + 5, 17)),
        Err(SnapshotError::BadShape(_))
    ));
    assert!(matches!(
        refused(&with(half, 9)),
        Err(SnapshotError::TooMany {
            what: "boxes of a shape",
            ..
        })
    ));
}

/// Review of B3-1a: declared shape sets are bounded by the type's states and, all together, by
/// the ids, before any of them is turned into shapes: a hostile server cannot make a client
/// allocate past its ids.
#[test]
fn declared_shape_sets_are_bounded_by_states_and_ids() {
    let canonical = preimage_of(&typed_lamp());
    // The lamp's two declared sets, `02 00 01`, right after its group.
    let name_at = canonical
        .windows(10)
        .position(|window| window == b"core:lamps")
        .unwrap();
    // After the group, its `on` list (`01 09 "core:lamp"`, B3-5a), then the sets.
    let sets_at = name_at + 10 + 2 + 9;
    assert_eq!(canonical.get(sets_at..sets_at + 3), Some(&[2, 0, 1][..]));
    let refused = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let with = |byte: u8| {
        let mut bytes = canonical.clone();
        *bytes.get_mut(sets_at).unwrap() = byte;
        bytes
    };
    assert_eq!(
        refused(&with(1)),
        Err(SnapshotError::ShapeSetCount { sets: 1, states: 2 })
    );
    assert!(matches!(
        refused(&with(3)),
        Err(SnapshotError::TooMany {
            what: "shape sets of a block type",
            max: 2
        })
    ));
    // Four ids; a type of 2 x 2 states declaring its four sets uses the whole budget, and a
    // second type declaring one more set is refused before anything is read further.
    let mut hostile = vec![CONTENT_HASH_VERSION, 4];
    for _ in 0..4 {
        hostile.extend([1, b'a', 0, 0, 0, 0]);
    }
    hostile.extend([2]); // two types
    hostile.extend([1, b't', 2]); // name, two properties
    hostile.extend([1, b'p', 2, 1, b'a', 1, b'b']);
    hostile.extend([1, b'q', 2, 1, b'a', 1, b'b']);
    // No default, group, `on`; four sets, no corners, no connected variants, no full faces,
    // no swing, no joined group, no light, no sky cap, not branching, no fluid, holds none,
    // no surface, not climbed, no motion, not pressed, dampening nothing, leaving nothing,
    // of one cell, mined at once, with no part in signals.
    hostile.extend([0, 0, 0, 4]);
    hostile.extend([0; 23]);
    hostile.extend([1, b'u', 0, 0, 0, 0, 1, 0]); // no property; one set past the budget
    assert!(matches!(
        refused(&hostile),
        Err(SnapshotError::TooMany {
            what: "shape sets of block types",
            max: 4
        })
    ));
}

/// A hostile server's corner variants are refused from their declared
/// counts: none or one per state, all types together at most one per id, each naming shapes
/// the tables hold and valid for their role.
#[test]
fn corner_variants_are_bounded_and_checked() {
    let refused = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    // Four ids, a type of 2 x 2 states, no declared sets.
    let head = |corners: u8| {
        let mut hostile = vec![CONTENT_HASH_VERSION, 4];
        for _ in 0..4 {
            hostile.extend([1, b'a', 0, 0, 0, 0]);
        }
        hostile.extend([2, 1, b't', 2]); // two types, the first with two properties
        hostile.extend([1, b'p', 2, 1, b'a', 1, b'b']);
        hostile.extend([1, b'q', 2, 1, b'a', 1, b'b']);
        hostile.extend([0, 0, 0, 0, corners]); // no default, group, `on`, sets; its corners
        hostile
    };
    // Three corner entries for four states.
    assert!(matches!(
        refused(&head(3)),
        Err(SnapshotError::CornerCount {
            corners: 3,
            states: 4
        })
    ));
    // Four entries use the whole budget (one per id); a second type's one is past it.
    let mut over = head(4);
    over.extend([0; 4 * 8]);
    // No connected variants, full faces, swing, joined group, light, sky cap, branching, fluid
    // nor held fluid, nor surface, climb, motion, press, dampening, remains, cells, mining time
    // or signal.
    over.extend([0; 18]);
    over.extend([1, b'u', 0, 0, 0, 0, 0, 1]); // no property, sets; one corner entry
    assert!(matches!(
        refused(&over),
        Err(SnapshotError::TooMany {
            what: "corner variants of block types",
            max: 4
        })
    ));
    // A real registry's corners: a reference to a missing shape, and a selection box rising
    // past the cell (a collision shape named as a selection).
    let registry = crate::blocks::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "stairs.ron",
                "(color: (1, 1, 1), components: [orientable(family: horizontal), corners, \
                 shape(collision: boxes([(0, 0, 0, 16, 8, 16), (6, 0, 6, 10, 24, 10)]), \
                 selection: boxes([(0, 0, 0, 16, 8, 16)]))])",
            ),
        ],
    )
    .unwrap();
    let canonical = preimage_of(&registry);
    // The stairs' type: its name, then `facing` and its values, its default, group, `on`, its
    // four sets, then its four corner entries.
    let name = b"\x0fmossholm:stairs\x01";
    let type_at = canonical
        .windows(name.len())
        .rposition(|window| window == name)
        .unwrap();
    let facing: &[u8] = b"\x06facing\x04\x05north\x04east\x05south\x04west";
    let after = type_at + name.len();
    assert_eq!(canonical.get(after..after + facing.len()), Some(facing));
    // Default (one value), no group, no `on`, four sets of one byte each.
    let sets_at = after + facing.len() + 2 + 1 + 1;
    assert_eq!(canonical.get(sets_at), Some(&4));
    let corners_at = sets_at + 1 + 4;
    assert_eq!(canonical.get(corners_at), Some(&4));
    let with = |at: usize, byte: u8| {
        let mut bytes = canonical.clone();
        *bytes.get_mut(at).unwrap() = byte;
        bytes
    };
    assert_eq!(
        refused(&with(corners_at + 1, 120)),
        Err(SnapshotError::BadShapeRef(120))
    );
    // The first corner's selection named as its collision (which rises to 24).
    let collision = *canonical.get(corners_at + 1).unwrap();
    assert!(matches!(
        refused(&with(corners_at + 2, collision)),
        Err(SnapshotError::BadShape(_))
    ));
}

/// Review of C1-C4: a hostile server's connected variants are refused from their declared
/// counts (none or one set per state, all types together at most one per id), before they
/// are allocated when the type cannot be connected (no group, or corners), with a full-faces
/// byte that is 0 or 1, and each naming shapes the tables hold, valid for their role.
#[test]
fn connected_variants_are_bounded_and_checked() {
    let refused = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    // Four ids, a type of 2 x 2 states with a group, no declared sets, no corners.
    let head = |group: bool, corners: u8, connections: u8| {
        let mut hostile = vec![CONTENT_HASH_VERSION, 4];
        for _ in 0..4 {
            hostile.extend([1, b'a', 0, 0, 0, 0]);
        }
        hostile.extend([2, 1, b't', 2]); // two types, the first with two properties
        hostile.extend([1, b'p', 2, 1, b'a', 1, b'b']);
        hostile.extend([1, b'q', 2, 1, b'a', 1, b'b']);
        hostile.push(0); // no default
        if group {
            hostile.extend([1, 3, b'a', b':', b'g']);
        } else {
            hostile.push(0);
        }
        hostile.extend([0, 0, corners]); // no `on`, no sets; its corners
        hostile.extend(std::iter::repeat_n(0, usize::from(corners) * 8));
        hostile.push(connections);
        hostile
    };
    // Three entries for four states.
    assert!(matches!(
        refused(&head(true, 0, 3)),
        Err(SnapshotError::ConnectionCount {
            connections: 3,
            states: 4
        })
    ));
    // Without a group, or with corners: refused before anything is allocated.
    for (group, corners) in [(false, 0), (true, 4)] {
        assert_eq!(
            refused(&head(group, corners, 4)),
            Err(SnapshotError::InvalidRegistry(RegistryError::Type(
                game_voxel::registry::TypeError::BadConnections("t".to_owned())
            ))),
            "group {group}, corners {corners}"
        );
    }
    // A connection flags byte past its two bits (full faces, vertical).
    let mut bad_flag = head(true, 0, 4);
    bad_flag.extend([0; 4 * CONNECTION_VARIANTS * 2]);
    bad_flag.push(4);
    assert_eq!(refused(&bad_flag), Err(SnapshotError::BadOption(4)));
    // Four entries use the whole budget (one per id); a second type's one is past it.
    let mut over = head(true, 0, 4);
    over.extend([0; 4 * CONNECTION_VARIANTS * 2]);
    // No full faces, swing, joined group, light, sky cap, branching, fluid, held fluid,
    // surface, climb, motion, press, dampening, remains, cells, mining time nor signal.
    over.extend([0; 17]);
    over.extend([1, b'u', 0, 0, 1, 3, b'a', b':', b'g', 0, 0, 0, 1]); // one entry
    assert!(matches!(
        refused(&over),
        Err(SnapshotError::TooMany {
            what: "connected variants of block types",
            max: 4
        })
    ));
    // A real fence's variants: a reference to a missing shape, and a selection rising past
    // the cell (a tall post's collision named as a fence variant's selection).
    let registry = crate::blocks::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "fence.ron",
                "(color: (1, 1, 1), components: [connects(group: \"mossholm:wood\"), \
                 connected(post: [(6, 0, 6, 10, 16, 10)], arm: [(7, 6, 0, 9, 9, 6), (7, 12, 0, \
                 9, 15, 6)])])",
            ),
            (
                "post.ron",
                "(color: (1, 1, 1), components: [shape(collision: boxes([(6, 0, 6, 10, 24, \
                 10)]))])",
            ),
        ],
    )
    .unwrap();
    let canonical = preimage_of(&registry);
    let tall = registry
        .shape_tables()
        .shapes()
        .iter()
        .position(|shape| shape.boxes().iter().any(|one| one.max[1] > 16))
        .unwrap();
    // The fence's type: its name, no property or default, its group, no `on`, one set (an
    // index of one byte), no corners, then its one entry of variants.
    let group = b"\x0emossholm:fence\x00\x00\x01\x0dmossholm:wood\x00\x01";
    let after = canonical
        .windows(group.len())
        .position(|window| window == group)
        .unwrap()
        + group.len();
    assert_eq!(canonical.get(after + 1..after + 3), Some(&[0, 1][..]));
    let entry = after + 3;
    let with = |at: usize, byte: u8| {
        let mut bytes = canonical.clone();
        *bytes.get_mut(at).unwrap() = byte;
        bytes
    };
    assert_eq!(
        refused(&with(entry, 120)),
        Err(SnapshotError::BadShapeRef(120))
    );
    assert!(matches!(
        refused(&with(entry + 1, u8::try_from(tall).unwrap())),
        Err(SnapshotError::BadShape(_))
    ));
}

/// Review of C1-C4: the shape table's bound is computed from what the types declared (two
/// shapes per set, eight per corner state, 32 per connected state, two per id for the flags'
/// sets, plus the empty and full shapes), and one shape past it is refused from the count.
#[test]
fn the_shape_table_is_bounded_by_what_the_types_declare() {
    let canonical = preimage_of(&typed_lamp());
    // The rows (three ids, each a type and state), then the shape count (3).
    let rows: &[u8] = &[3, 1, 0, 0, 1, 1, 0, 1, 1, 1, 3];
    let count_at = canonical
        .windows(rows.len())
        .position(|window| window == rows)
        .unwrap()
        + rows.len()
        - 1;
    // Two declared sets (the lamp's) and three ids: 2 + 2 x 2 + 3 x 2.
    let mut over = canonical.clone();
    *over.get_mut(count_at).unwrap() = 13;
    assert_eq!(
        verify_cached(hash_preimage(&over), &over),
        Err(SnapshotError::TooMany {
            what: "shapes",
            max: 12
        })
    );
}

/// A ramp's byte that says no ramp of its box is refused, as the loader would refuse it.
#[test]
fn a_ramp_byte_is_checked() {
    let registry = crate::blocks::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "ramp.ron",
                "(color: (1, 1, 1), components: [shape(collision: ramp(from: 4, to: 12))])",
            ),
        ],
    )
    .unwrap();
    let canonical = preimage_of(&registry);
    // Its box, then the byte: rising to +Z (3) from 4.
    let shape = [1, 0, 0, 0, 16, 12, 16, 1 + 3 + 4 * 4];
    let at = canonical
        .windows(shape.len())
        .position(|window| window == shape)
        .unwrap()
        + shape.len()
        - 1;
    let with = |byte: u8| {
        let mut bytes = canonical.clone();
        *bytes.get_mut(at).unwrap() = byte;
        verify_cached(hash_preimage(&bytes), &bytes)
    };
    assert!(with(1 + 3 + 4 * 4).is_ok());
    // From 12 to 12, from 15 to 12, and from past its cell.
    for byte in [1 + 4 * 12, 4 + 4 * 15, 0xff] {
        assert!(
            matches!(with(byte), Err(SnapshotError::BadShape(_))),
            "byte {byte}"
        );
    }
}
