use std::sync::LazyLock;

use game_voxel::{AIR_NAME, BlockDef, BlockTypeDef, MAX_BLOCK_NAME_LEN, PropertyDef};
use proptest::prelude::*;

use super::*;
use crate::content_hash::content_hash;

fn core() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

fn registry(defs: &[(&str, u8, [u8; 3])]) -> BlockRegistry {
    BlockRegistry::new(
        defs.iter()
            .map(|&(name, flags, color)| BlockDef {
                name: name.to_owned(),
                flags: BlockFlags(flags),
                color,
            })
            .collect(),
    )
    .unwrap()
}

/// The byte length of air's name in `registry`.
fn registry_name_len(registry: &BlockRegistry) -> usize {
    registry.name(game_voxel::BlockId::AIR).unwrap().len()
}

fn compress(preimage: &[u8]) -> Vec<u8> {
    zstd::bulk::compress(preimage, SNAPSHOT_ZSTD_LEVEL).unwrap()
}

/// `preimage` sent as a snapshot announced with `announced`.
fn verify_bytes(announced: ContentHash, preimage: &[u8]) -> Result<VerifiedContent, SnapshotError> {
    let len = u32::try_from(preimage.len()).unwrap();
    verify_snapshot(announced, len, &compress(preimage))
}

#[test]
fn the_shipped_snapshot_round_trips_to_the_same_registry_and_hash() {
    let core = core();
    let built = build_snapshot(&core).unwrap();
    assert_eq!(built.hash, content_hash(&core));
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    // The snapshot carries the types (step B1-5), never their aliases.
    assert_eq!(verified.registry(), &core.without_aliases());
    assert_eq!(verified.hash(), built.hash);
    let cached = verify_cached(built.hash, &encode_preimage(&core)).unwrap();
    assert_eq!(cached, verified);
}

/// A typed registry of names of the `core` era: air, and a lamp with a `lit` property whose
/// two states have ids 1 and 2, and an alias (a pinned layout stays that of the format
/// whatever the base pack is called).
fn typed_lamp() -> BlockRegistry {
    let def = |name: &str, flags, color| BlockDef {
        name: name.to_owned(),
        flags: BlockFlags(flags),
        color,
    };
    BlockRegistry::with_types(
        vec![
            def("core:air", 0, [0, 0, 0]),
            def("core:lamp[lit=false]", 0b11, [1, 2, 3]),
            def("core:lamp[lit=true]", 0b11, [4, 5, 6]),
        ],
        vec![
            BlockTypeDef {
                name: "core:air".to_owned(),
                ..BlockTypeDef::default()
            },
            BlockTypeDef {
                name: "core:lamp".to_owned(),
                properties: vec![PropertyDef {
                    name: "lit".to_owned(),
                    values: vec!["false".to_owned(), "true".to_owned()],
                }],
                default: vec![0],
                aliases: vec!["core:old_lamp".to_owned()],
                // Step B1-10: it connects to its group; what it needs to stand is each state's
                // (B3-5a, in its shapes below).
                connects: Some("core:lamps".to_owned()),
                // Step B3-5a: lamps stand on lamps only.
                support_on: vec!["core:lamp".to_owned()],
                // Step B3-1a: declared shapes, a lower half when off, a cube offering only the
                // centre of its top when on.
                shapes: vec![lamp_off_shapes(), lamp_on_shapes()],
                // ADR 0042: lit, it glows.
                light: vec![
                    game_voxel::Emission::NONE,
                    game_voxel::Emission::new(15, 10, 5).unwrap(),
                ],
                // ADR 0042 amendment of 2026-12-20: a lamp shade caps the sky at 9.
                sky_cap: Some(9),
                ..BlockTypeDef::default()
            },
        ],
    )
    .unwrap()
}

/// A bottom half: collides and is selected as it, offers its bottom face, hides the face below.
fn lamp_off_shapes() -> game_voxel::StateShapes {
    let half = game_voxel::Box16 {
        min: [0; 3],
        max: [16, 8, 16],
    };
    let mut support = [game_voxel::FaceSupport::None; 6];
    support[game_voxel::Face::NegY as usize] = game_voxel::FaceSupport::Full;
    game_voxel::StateShapes {
        collision: game_voxel::Shape::collision(vec![half]).unwrap(),
        selection: game_voxel::Shape::selection(vec![half]).unwrap(),
        support,
        occludes: 1 << game_voxel::Face::NegY as u8,
        // Step B3-5a: off, it needs the whole face below.
        needs: Some(game_voxel::Need {
            face: game_voxel::Face::NegY,
            area: game_voxel::FaceSupport::Full,
        }),
    }
}

/// A full cube whose top offers only its 2 x 2 centre.
fn lamp_on_shapes() -> game_voxel::StateShapes {
    let mut rows = [0; 16];
    rows[7] = 0x0180;
    rows[8] = 0x0180;
    let mut support = [game_voxel::FaceSupport::Full; 6];
    support[game_voxel::Face::PosY as usize] =
        game_voxel::FaceSupport::Footprint(game_voxel::Footprint(rows));
    game_voxel::StateShapes {
        collision: game_voxel::Shape::full(),
        selection: game_voxel::Shape::full(),
        support,
        occludes: game_voxel::ALL_FACES,
        // Lit, only the centre below (the same footprint as its top: one table entry).
        needs: Some(game_voxel::Need {
            face: game_voxel::Face::NegY,
            area: game_voxel::FaceSupport::Footprint(game_voxel::Footprint(rows)),
        }),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The snapshot's payload is the hash's preimage: its layout is the wire's (step N8). This
/// test fails on any layout change, which must bump `CONTENT_HASH_VERSION` and
/// `PROTOCOL_VERSION` before the expected bytes are updated.
#[test]
fn the_preimage_layout_is_pinned() {
    // Untyped: the blocks, then no type and no row.
    let registry = registry(&[("core:air", 0, [0, 0, 0]), ("core:stone", 0b11, [1, 2, 3])]);
    let untyped = [
        &[CONTENT_HASH_VERSION, 2, 8][..],
        b"core:air",
        &[0, 0, 0, 0, 10],
        b"core:stone",
        &[0b11, 1, 2, 3],
        &[0, 0],
        // The shape tables (B3-1a): the empty and full shapes; no footprint; air's set and the
        // stone's (a full cube, every face offered, every face hidden).
        &[2, 0, 1, 0, 0, 0, 16, 16, 16],
        &[0],
        // Each set ends with what it needs to stand (B3-5a): nothing here.
        &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[1, 1, 1, 1, 1, 1, 1, 1, 0x3f, 0, 0],
        // No block tag (ADR 0040).
        &[0],
    ]
    .concat();
    assert_eq!(CONTENT_HASH_VERSION, 15);
    assert_eq!(encode_preimage(&registry), untyped);
    // Typed (version 2, step B1-5): the blocks, the types (name, properties with their values,
    // default value numbers, connection group since B1-10, declared shape sets since B3-1a;
    // never the aliases), then each id's type and state index, then the shape tables (each set
    // with what its state needs to stand since B3-5a).
    let typed = [
        &[CONTENT_HASH_VERSION, 3, 8][..],
        b"core:air",
        &[0, 0, 0, 0, 20],
        b"core:lamp[lit=false]",
        &[0b11, 1, 2, 3, 19],
        b"core:lamp[lit=true]",
        &[0b11, 4, 5, 6],
        &[2, 8],
        b"core:air",
        // No property, no default value, no group, no block it stands on, no declared shapes,
        // no corners (B3-6a), no connected variants and no full faces (fences), no swing (ADR
        // 0041), no joined group, no light (ADR 0042), no sky cap (its amendment of 2026-12-20),
        // not branching (forests stage B2), no fluid (ADR 0047), holds no fluid (its pair rule),
        // no surface (ADR 0051).
        // Nor climbed, nor moving bodies (ADR 0051), nor pressed (ADR 0041), nor dampening light
        // (ADR 0042), nor leaving anything in its place (ADR 0033); of one cell (ADR 0056).
        &[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9,
        ],
        b"core:lamp",
        &[1, 3],
        b"lit",
        &[2, 5],
        b"false",
        &[4],
        b"true",
        // Its default value, its group.
        &[1, 0, 1, 10],
        b"core:lamps",
        // The blocks it stands on (B3-5a), then its two states' declared shape sets.
        &[1, 9],
        b"core:lamp",
        // Its two states' sets, no corners, no connected variants, no full faces, no swing, no
        // joined group, then its two states' light (ADR 0042: dark, then 15 10 5), its sky cap 9,
        // not branching, no fluid, holds no fluid, no surface, not climbed, no motion, not
        // pressed, dampening nothing, leaving nothing, of one cell.
        &[
            2, 0, 1, 0, 0, 0, 0, 0, 2, 0, 0, 0, 15, 10, 5, 1, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
        &[3, 1, 0, 0, 1, 1, 0, 1, 1, 1],
        // The shape tables: empty, full, the lower half; one footprint (rows 7 and 8 hold
        // 0x0180, a varint of two bytes); the lamp's two sets (declared first), then air's.
        &[3, 0, 1, 0, 0, 0, 16, 16, 16, 1, 0, 0, 0, 16, 8, 16],
        &[
            1, 0, 0, 0, 0, 0, 0, 0, 0x80, 3, 0x80, 3, 0, 0, 0, 0, 0, 0, 0,
        ],
        // Each set then its need: the face below (3 = 1 + NegY) and the whole face (1), or the
        // footprint (2 = 2 + its index 0); air's nothing.
        &[3, 2, 2, 0, 0, 1, 0, 0, 0, 4, 3, 1],
        &[1, 1, 1, 1, 1, 2, 1, 1, 0x3f, 3, 2],
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        // No block tag (ADR 0040): its `on` names a block, not a tag.
        &[0],
    ]
    .concat();
    assert_eq!(encode_preimage(&typed_lamp()), typed);
    // The same bytes as a golden `cargo xtask protocol-check` watches.
    insta::assert_snapshot!(format!("{}\n{}", hex(&untyped), hex(&typed)));
}

#[test]
fn a_typed_snapshot_round_trips_without_its_aliases() {
    let lamp = typed_lamp();
    let built = build_snapshot(&lamp).unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    let registry = verified.registry();
    assert_eq!(registry, &lamp.without_aliases());
    let lit = registry.id_of("core:lamp[lit=true]").unwrap();
    let property = registry
        .property_id(registry.block_type(lit).unwrap(), "lit")
        .unwrap();
    assert_eq!(registry.value_name(lit, property), Some("true"));
    // Aliases never reach the hash: a content that only adds one keeps its hash.
    assert_eq!(content_hash(&lamp), content_hash(&lamp.without_aliases()));
}

/// The decoder's bounds: a hostile server's lists are refused from their declared length.
#[test]
fn a_typed_snapshot_past_its_bounds_is_refused_while_decoding() {
    let canonical = encode_preimage(&typed_lamp());
    // Offset of the type count: version, block count, then the three blocks.
    let types_at = 1 + 1 + (1 + 8 + 4) + (1 + 20 + 4) + (1 + 19 + 4);
    assert_eq!(canonical.get(types_at), Some(&2));
    let with = |at: usize, byte: u8| {
        let mut bytes = canonical.clone();
        *bytes.get_mut(at).unwrap() = byte;
        bytes
    };
    let refused = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    // More types than ids.
    assert!(matches!(
        refused(&with(types_at, 4)),
        Err(SnapshotError::TooMany {
            what: "block types",
            max: 3
        })
    ));
    // The lamp's property count (after the air type: name, no property, no default).
    // (since the fences, also no connected variants and no full faces: two more bytes; since
    // ADR 0041, no swing and no joined group: two more; ADR 0042, no light: one more; its
    // amendment of 2026-12-20, no sky cap: one more; forests stage B2, not branching: one more;
    // ADR 0047, no fluid: one more; its pair rule, holds no fluid: one more; ADR 0051, no
    // surface: one more)
    let properties_at = types_at
        + 1
        + 1 // not climbed (ADR 0051)
        + 1 // moving no body (ADR 0051)
        + 1 // not pressed (ADR 0041)
        + 1 // dampening no light (ADR 0042)
        + 1 // leaving nothing (ADR 0033)
        + 1 // of one cell (ADR 0056)
        + (1 + 8 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1 + 1)
        + (1 + 9);
    assert_eq!(canonical.get(properties_at), Some(&1));
    assert!(matches!(
        refused(&with(properties_at, 17)),
        Err(SnapshotError::TooMany {
            what: "properties of a block type",
            ..
        })
    ));
    // The values of `lit`: 3 would outnumber the 3 ids once the others count; 65 is past a
    // property's cap.
    let values_at = properties_at + 1 + 4;
    assert_eq!(canonical.get(values_at), Some(&2));
    assert!(matches!(
        refused(&with(values_at, 65)),
        Err(SnapshotError::TooMany {
            what: "values of a property",
            ..
        })
    ));
    assert!(matches!(
        refused(&with(values_at, 4)),
        Err(SnapshotError::TooMany {
            what: "property values",
            max: 3
        })
    ));
    // A property of fewer than two values, which the bound above relies on.
    for few in [0, 1] {
        assert_eq!(
            refused(&with(values_at, few)),
            Err(SnapshotError::TooFewValues(usize::from(few)))
        );
    }
    // A row naming a state its type lacks is the registry's refusal (the last row's state
    // index, found by its bytes: the rows come before the shape tables).
    let rows = [3, 1, 0, 0, 1, 1, 0, 1, 1, 1];
    let last = canonical
        .windows(rows.len())
        .position(|window| window == rows)
        .unwrap()
        + rows.len()
        - 1;
    assert!(matches!(
        refused(&with(last, 2)),
        Err(SnapshotError::InvalidRegistry(_))
    ));
}
#[test]
fn one_flipped_bit_is_a_hash_mismatch() {
    let core = core();
    let hash = content_hash(&core);
    let mut preimage = encode_preimage(&core);
    // Air's last colour byte (after the version, the block count, the name's length and its
    // 12 bytes, the flags and two colour bytes): the definitions stay valid and canonical.
    assert_eq!(registry_name_len(&core), 12);
    *preimage.get_mut(1 + 1 + 1 + 12 + 1 + 2).unwrap() ^= 1;
    assert!(matches!(
        verify_bytes(hash, &preimage),
        Err(SnapshotError::HashMismatch { announced, .. }) if announced == hash
    ));
    assert!(matches!(
        verify_cached(hash, &preimage),
        Err(SnapshotError::HashMismatch { .. })
    ));
}

#[test]
fn bytes_after_the_definitions_are_refused() {
    let mut preimage = encode_preimage(&core());
    preimage.push(0);
    let hash = hash_preimage(&preimage);
    assert_eq!(
        verify_bytes(hash, &preimage),
        Err(SnapshotError::TrailingBytes(1))
    );
}

/// postcard accepts an overlong varint (`0x82 0x00` for 2): the definitions decode, but their
/// canonical encoding differs from the bytes, so two byte strings would share a meaning.
#[test]
fn a_non_canonical_encoding_is_refused() {
    let registry = registry(&[
        (AIR_NAME, 0, [0, 0, 0]),
        ("mossholm:stone", 0b11, [1, 2, 3]),
    ]);
    let canonical = encode_preimage(&registry);
    let (&version, rest) = canonical.split_first().unwrap();
    let (&count, rest) = rest.split_first().unwrap();
    let overlong = [&[version, count | 0x80, 0x00][..], rest].concat();
    assert_eq!(
        verify_bytes(hash_preimage(&overlong), &overlong),
        Err(SnapshotError::NonCanonical)
    );
}

#[test]
fn another_content_version_is_refused() {
    let mut preimage = encode_preimage(&core());
    *preimage.first_mut().unwrap() = CONTENT_HASH_VERSION + 1;
    assert_eq!(
        verify_bytes(hash_preimage(&preimage), &preimage),
        Err(SnapshotError::UnsupportedContentVersion(
            CONTENT_HASH_VERSION + 1
        ))
    );
    assert_eq!(
        verify_cached(hash_preimage(&[]), &[]),
        Err(SnapshotError::Empty)
    );
}

#[test]
fn an_invalid_registry_is_refused() {
    // A long name and a solid fluid (ADR 0047: every flag bit is known since `LIQUID`), as a
    // hostile server would write them.
    let long = format!("mossholm:{}", "a".repeat(MAX_BLOCK_NAME_LEN));
    for (name, flags) in [
        (long.as_str(), 0),
        ("mossholm:x", (1 << 5) | 1),
        ("Core:x", 0),
    ] {
        let blocks: Vec<(String, u8, [u8; 3])> = vec![
            (AIR_NAME.to_owned(), 0, [0; 3]),
            (name.to_owned(), flags, [0; 3]),
        ];
        let preimage = [
            vec![CONTENT_HASH_VERSION],
            postcard::to_stdvec(&blocks).unwrap(),
            vec![0, 0],
            // Shape tables: the empty and full shapes, nothing else.
            vec![2, 0, 1, 0, 0, 0, 16, 16, 16, 0, 0],
            // No block tag (ADR 0040).
            vec![0],
        ]
        .concat();
        assert!(
            matches!(
                verify_cached(hash_preimage(&preimage), &preimage),
                Err(SnapshotError::InvalidRegistry(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn sizes_past_the_caps_are_refused_before_decompressing() {
    let hash = content_hash(&core());
    let declared = u32::try_from(MAX_SNAPSHOT_LEN + 1).unwrap();
    assert!(matches!(
        verify_snapshot(hash, declared, &[0; 8]),
        Err(SnapshotError::TooLarge {
            what: "declared preimage",
            ..
        })
    ));
    assert!(matches!(
        verify_snapshot(hash, u32::MAX, &[]),
        Err(SnapshotError::TooLarge { .. })
    ));
    let payload = vec![0; MAX_SNAPSHOT_COMPRESSED_LEN + 1];
    assert!(matches!(
        verify_snapshot(hash, 100, &payload),
        Err(SnapshotError::TooLarge {
            what: "payload",
            ..
        })
    ));
    let cached = vec![0; MAX_SNAPSHOT_LEN + 1];
    assert!(matches!(
        verify_cached(hash, &cached),
        Err(SnapshotError::TooLarge { .. })
    ));
}

/// A well-formed 13-byte zstd frame (one RLE block) that declares 1 GiB of content, against
/// the largest preimage a client accepts: zstd refuses a frame declaring more than the
/// capacity before allocating or decompressing anything.
#[test]
fn a_frame_declaring_a_gibibyte_is_refused_without_allocating_it() {
    let frame = [
        0x28, 0xB5, 0x2F, 0xFD, // magic
        0xA0, // single segment, 4-byte content size
        0x00, 0x00, 0x00, 0x40, // 1 GiB
        0x0B, 0x00, 0x00, // last block, RLE, 1 byte
        0x00, // the RLE byte
    ];
    let hash = content_hash(&core());
    let declared = u32::try_from(MAX_SNAPSHOT_LEN).unwrap();
    assert!(matches!(
        verify_snapshot(hash, declared, &frame),
        Err(SnapshotError::Decompress(_))
    ));
}

#[test]
fn a_frame_shorter_than_declared_is_a_length_mismatch() {
    let preimage = encode_preimage(&core());
    let declared = u32::try_from(preimage.len() + 1).unwrap();
    assert_eq!(
        verify_snapshot(hash_preimage(&preimage), declared, &compress(&preimage)),
        Err(SnapshotError::LengthMismatch {
            declared: preimage.len() + 1,
            actual: preimage.len(),
        })
    );
}

/// More entries than a `BlockId` addresses are refused from the declared length, before
/// anything is allocated: the error is the decoder's, not the registry's `TooMany`.
#[test]
fn more_than_65536_entries_are_refused_while_decoding() {
    let entries = u16::MAX as usize + 2;
    let mut preimage = vec![CONTENT_HASH_VERSION];
    preimage.extend(postcard::to_stdvec(&entries).unwrap());
    // Each entry: an empty name, no flags, a black colour (5 bytes).
    for _ in 0..entries {
        preimage.extend([0, 0, 0, 0, 0]);
    }
    assert!(preimage.len() <= MAX_SNAPSHOT_LEN);
    assert!(matches!(
        verify_cached(hash_preimage(&preimage), &preimage),
        Err(SnapshotError::TooMany { what: "blocks", .. })
    ));
}

/// The check order is part of the design: a received snapshot is hashed last, a cached file
/// first. A preimage with two faults shows which check ran first.
#[test]
fn a_snapshot_is_hashed_last_and_a_cached_file_first() {
    let registry = registry(&[
        (AIR_NAME, 0, [0, 0, 0]),
        ("mossholm:stone", 0b11, [1, 2, 3]),
    ]);
    let canonical = encode_preimage(&registry);
    let (&version, rest) = canonical.split_first().unwrap();
    let (&count, rest) = rest.split_first().unwrap();
    let overlong = [&[version, count | 0x80, 0x00][..], rest].concat();
    let wrong = content_hash(&core());
    assert_eq!(
        verify_bytes(wrong, &overlong),
        Err(SnapshotError::NonCanonical)
    );
    assert!(matches!(
        verify_cached(wrong, &overlong),
        Err(SnapshotError::HashMismatch { .. })
    ));
}

#[test]
fn a_registry_past_the_cap_does_not_build() {
    let name_len = MAX_BLOCK_NAME_LEN - "test:".len();
    let mut defs = vec![BlockDef {
        name: AIR_NAME.to_owned(),
        flags: BlockFlags::default(),
        color: [0; 3],
    }];
    defs.extend((1..60_000_u32).map(|i| BlockDef {
        name: format!("test:{i:0>name_len$}"),
        flags: BlockFlags::default(),
        color: [0; 3],
    }));
    let big = BlockRegistry::new(defs).unwrap();
    assert!(matches!(
        build_snapshot(&big),
        Err(SnapshotError::TooLarge {
            what: "preimage",
            ..
        })
    ));
}

fn arbitrary_registry() -> impl Strategy<Value = BlockRegistry> {
    prop::collection::btree_map(
        "[a-z0-9_]{1,12}:[a-z0-9_]{1,12}",
        (0..=BlockFlags::KNOWN.0, any::<[u8; 3]>()),
        0..64,
    )
    .prop_map(|blocks| {
        let mut defs = vec![BlockDef {
            name: AIR_NAME.to_owned(),
            flags: BlockFlags::default(),
            color: [0; 3],
        }];
        defs.extend(blocks.into_iter().filter(|(name, _)| name != AIR_NAME).map(
            |(name, (flags, color))| BlockDef {
                name,
                // A fluid state needs a fluid type (ADR 0047): never in an untyped registry.
                flags: BlockFlags(flags & BlockFlags::KNOWN.0 & !BlockFlags::LIQUID.0),
                color,
            },
        ));
        BlockRegistry::new(defs).unwrap()
    })
}

proptest! {
    #[test]
    fn any_registry_round_trips_through_its_snapshot(registry in arbitrary_registry()) {
        let built = build_snapshot(&registry).unwrap();
        prop_assert_eq!(built.hash, content_hash(&registry));
        let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
        prop_assert_eq!(verified.registry(), &registry);
        prop_assert_eq!(verify_cached(built.hash, &encode_preimage(&registry)).unwrap(), verified);
    }

    /// Hostile bytes, compressed or not: a typed error or a registry, never a panic, and never
    /// an allocation past a cap (the decompression is bounded by the declared length).
    #[test]
    fn arbitrary_bytes_never_panic(
        bytes in prop::collection::vec(any::<u8>(), 0..512),
        declared in 0..=(MAX_SNAPSHOT_LEN as u32 + 16),
        hash in any::<[u8; 32]>(),
    ) {
        let hash = ContentHash(hash);
        let _ = verify_snapshot(hash, declared, &bytes);
        let _ = verify_cached(hash, &bytes);
        let _ = decode_preimage(&bytes);
        let mut versioned = vec![CONTENT_HASH_VERSION];
        versioned.extend(&bytes);
        let _ = decode_preimage(&versioned);
        let _ = verify_snapshot(hash, u32::try_from(versioned.len()).unwrap(), &compress(&versioned));
    }

    /// A registry of ours with some bytes changed or its end cut, under its right hash (audit
    /// A38): a hostile server hashes what it sends. Refused, or a registry with these very bytes.
    #[test]
    fn damaged_registries_are_refused_or_exact(
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..5),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        static EXACT: LazyLock<[Vec<u8>; 2]> =
            LazyLock::new(|| [typed_lamp(), core()].map(|registry| encode_preimage(&registry)));
        for exact in &*EXACT {
            let mut bytes = exact.clone();
            for (at, value) in &changes {
                *at.get_mut(&mut bytes) = *value;
            }
            if let Some(cut) = cut {
                bytes.truncate(cut.index(bytes.len()));
            }
            if let Ok(verified) = verify_cached(hash_preimage(&bytes), &bytes) {
                prop_assert_eq!(encode_preimage(verified.registry()), bytes);
            }
        }
    }
}

/// A type's text past the name bound is refused before it is copied, and the error never
/// carries it (a hostile server's megabytes would reach the log and the title screen).
#[test]
fn a_long_type_name_is_refused_without_being_copied() {
    let long = format!("a:{}", "a".repeat(10_000));
    let mut preimage = vec![CONTENT_HASH_VERSION, 1, 8];
    preimage.extend(b"core:air");
    preimage.extend([0, 0, 0, 0, 1]);
    preimage.extend(postcard::to_stdvec(&long).unwrap());
    let error = verify_cached(hash_preimage(&preimage), &preimage).unwrap_err();
    assert_eq!(
        error,
        SnapshotError::TooLarge {
            what: "block type text",
            len: long.len(),
            max: MAX_BLOCK_NAME_LEN,
        }
    );
    assert!(error.to_string().len() < 200);
}

/// The hand-written encoder equals postcard's encoding on a typed registry with a support and
/// a connection group (step B1-10), not only on the shipped packs.
#[test]
fn the_typed_encoding_is_postcards() {
    let lamp = typed_lamp();
    let expected = [
        vec![CONTENT_HASH_VERSION],
        postcard::to_stdvec(&ContentPreimage::of(&lamp)).unwrap(),
    ]
    .concat();
    assert_eq!(encode_preimage(&lamp), expected);
}

/// Step B1-10: an option tag the decoder does not know, and a group the registry refuses,
/// are refused with their typed errors; step B3-5a: a needed face that is no face too.
#[test]
fn a_bad_need_option_or_group_is_refused() {
    let canonical = encode_preimage(&typed_lamp());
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
            game_voxel::TypeError::UnknownSupportBlock { .. }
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
            game_voxel::TypeError::InvalidSupportBlocks(_)
        )))
    ));
    // Each list within the types (two), but the lists together past the ids (three): the
    // air type and the lamp both name both types.
    let air_type: &[u8] =
        b"\x08core:air\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x09";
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
                    game_voxel::TypeError::InvalidGroup(_)
                )))
            ),
            "{group:?}"
        );
    }
}

/// Step B3-1a: a hostile shape table is refused with a typed error: a set naming a shape or a
/// footprint the tables lack, a selection box leaving its cell, more boxes than a shape may
/// have.
#[test]
fn a_bad_shape_table_is_refused() {
    let canonical = encode_preimage(&typed_lamp());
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
    let canonical = encode_preimage(&typed_lamp());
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
    // of one cell.
    hostile.extend([0, 0, 0, 4]);
    hostile.extend([0; 21]);
    hostile.extend([1, b'u', 0, 0, 0, 0, 1, 0]); // no property; one set past the budget
    assert!(matches!(
        refused(&hostile),
        Err(SnapshotError::TooMany {
            what: "shape sets of block types",
            max: 4
        })
    ));
}

/// Step B3-6a (review): a hostile server's corner variants are refused from their declared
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
    // nor held fluid, nor surface, climb, motion, press, dampening, remains or cells.
    over.extend([0; 16]);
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
    let registry = crate::load_engine_pack(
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
    let canonical = encode_preimage(&registry);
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
                game_voxel::TypeError::BadConnections("t".to_owned())
            ))),
            "group {group}, corners {corners}"
        );
    }
    // A connection flags byte past its two bits (full faces, vertical: caves step C7).
    let mut bad_flag = head(true, 0, 4);
    bad_flag.extend([0; 4 * CONNECTION_VARIANTS * 2]);
    bad_flag.push(4);
    assert_eq!(refused(&bad_flag), Err(SnapshotError::BadOption(4)));
    // Four entries use the whole budget (one per id); a second type's one is past it.
    let mut over = head(true, 0, 4);
    over.extend([0; 4 * CONNECTION_VARIANTS * 2]);
    // No full faces, swing, joined group, light, sky cap, branching, fluid, held fluid,
    // surface, climb, motion, press, dampening, remains nor cells.
    over.extend([0; 15]);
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
    let registry = crate::load_engine_pack(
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
    let canonical = encode_preimage(&registry);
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
    let canonical = encode_preimage(&typed_lamp());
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

/// ADR 0040: a block tag an `on` list names travels with its members as type numbers, and a
/// client's registry resolves the plant's support through it exactly as the server's does.
#[test]
fn a_block_tag_goes_through_the_snapshot() {
    let packs = crate::test_support::shipped_with(&{
        let mut files: Vec<(String, String)> = crate::test_support::GAME_BLOCK_FILES
            .iter()
            .map(|&(name, src)| (name.to_owned(), src.to_owned()))
            .collect();
        files.push((
            "boulder.ron".to_owned(),
            r#"(color: (1, 2, 3), tags: ["mossholm_survival:stone"])"#.to_owned(),
        ));
        files.push((
            "flower.ron".to_owned(),
            r##"(solid: false, opaque: false, color: (1, 2, 3),
                components: [requires_support(side: below, on: ["#mossholm_survival:stone"])])"##
                .to_owned(),
        ));
        files
    });
    let packs = packs.unwrap();
    let server = &packs.registry;
    assert_eq!(server.tag_defs().len(), 1);
    assert_eq!(
        server.tag_defs()[0].members,
        [
            "mossholm_survival:boulder",
            "mossholm_survival:cobblestone_wall",
            "mossholm_survival:stone_wall"
        ]
    );
    let flower = server.id_of("mossholm_survival:flower").unwrap();
    let boulder = server.id_of("mossholm_survival:boulder").unwrap();
    let stone = server.id_of("mossholm_survival:stone").unwrap();
    assert!(server.stands_on(flower, boulder));
    assert!(!server.stands_on(flower, stone), "stone is not in the tag");
    let built = build_snapshot(server).unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.registry(), &server.without_aliases());
    assert_eq!(verified.registry().tag_defs(), server.tag_defs());
}

/// The tag table's bounds: a member past the types and more memberships than ids are refused
/// while decoding, before anything is allocated from them.
#[test]
fn a_tag_table_past_its_bounds_is_refused() {
    let canonical = encode_preimage(&typed_lamp());
    let ends_without_tags = canonical.last() == Some(&0);
    assert!(ends_without_tags);
    let with = |table: &[u8]| {
        let mut bytes = canonical[..canonical.len() - 1].to_vec();
        bytes.extend_from_slice(table);
        bytes
    };
    // One tag `core:t` naming type 9, which the snapshot does not hold.
    let past = with(&[1, 6, b'c', b'o', b'r', b'e', b':', b't', 1, 9]);
    assert_eq!(
        verify_cached(hash_preimage(&past), &past),
        Err(SnapshotError::BadTagMember(9))
    );
    // Two tags of two members each: four memberships for three ids, past the total bound.
    let total = with(&[
        2, 6, b'c', b'o', b'r', b'e', b':', b'a', 2, 0, 1, 6, b'c', b'o', b'r', b'e', b':', b'b',
        2, 0, 1,
    ]);
    assert_eq!(
        verify_cached(hash_preimage(&total), &total),
        Err(SnapshotError::TooMany {
            what: "block tag members",
            max: 3,
        })
    );
    // A well-formed tag no `on` names: a dead tag, refused (one form per table).
    let dead = with(&[1, 6, b'c', b'o', b'r', b'e', b':', b't', 1, 0]);
    assert!(
        matches!(
            verify_cached(hash_preimage(&dead), &dead),
            Err(SnapshotError::InvalidRegistry(_))
        ),
        "{:?}",
        verify_cached(hash_preimage(&dead), &dead)
    );
    // A tag declaring more members than the snapshot has types.
    let many = with(&[1, 6, b'c', b'o', b'r', b'e', b':', b't', 3, 0, 1, 0]);
    assert!(
        matches!(
            verify_cached(hash_preimage(&many), &many),
            Err(SnapshotError::TooMany { .. })
        ),
        "{:?}",
        verify_cached(hash_preimage(&many), &many)
    );
}

/// ADR 0042: a hostile server's light is refused while decoding: a level past 15, a list
/// neither empty nor one per state.
#[test]
fn a_light_past_its_levels_or_counts_is_refused() {
    let preimage = encode_preimage(&typed_lamp());
    let at = preimage
        .windows(7)
        .position(|window| window == [2, 0, 0, 0, 15, 10, 5])
        .unwrap();
    let mut bright = preimage.clone();
    bright[at + 4] = 16;
    assert!(matches!(
        verify_cached(hash_preimage(&bright), &bright),
        Err(SnapshotError::BadLight([16, 10, 5]))
    ));
    let mut short = preimage.clone();
    short[at] = 1;
    assert!(matches!(
        verify_cached(hash_preimage(&short), &short),
        Err(SnapshotError::LightCount {
            lights: 1,
            states: 2
        })
    ));
    // More lights than states: refused by the list's bound, before anything is allocated.
    let mut long = preimage.clone();
    long[at] = 3;
    assert!(matches!(
        verify_cached(hash_preimage(&long), &long),
        Err(SnapshotError::TooMany {
            what: "light of a block type's states",
            ..
        })
    ));
    // Every state dark: the registry keeps no list, so these bytes are not its encoding.
    let mut dark = preimage;
    dark[at + 4..at + 7].copy_from_slice(&[0, 0, 0]);
    assert!(matches!(
        verify_cached(hash_preimage(&dark), &dark),
        Err(SnapshotError::NonCanonical)
    ));
}

/// Review of T1: a hostile sky cap (0, 15, any byte past 14) or option tag is refused, the
/// typed lamp's cap (9) sitting right after its light.
#[test]
fn a_sky_cap_outside_its_levels_or_a_bad_tag_is_refused() {
    let preimage = encode_preimage(&typed_lamp());
    let at = preimage
        .windows(6)
        .position(|window| window == [0, 0, 15, 10, 5, 1])
        .unwrap()
        + 5;
    assert_eq!(preimage[at..at + 2], [1, 9]);
    for cap in [0, 15, 200] {
        let mut bad = preimage.clone();
        bad[at + 1] = cap;
        let result = verify_cached(hash_preimage(&bad), &bad);
        assert!(
            matches!(
                result,
                Err(SnapshotError::InvalidRegistry(
                    game_voxel::RegistryError::Type(game_voxel::TypeError::BadSkyCap(_))
                ))
            ),
            "{cap}: {result:?}"
        );
    }
    let mut tag = preimage;
    tag[at] = 2;
    let result = verify_cached(hash_preimage(&tag), &tag);
    assert!(
        matches!(result, Err(SnapshotError::BadOption(2))),
        "{result:?}"
    );
}

/// Forests stage B2: a branching type goes through the snapshot (an option, `solid_from`,
/// then one radius per state, pinned here), and a hostile one is refused: a radius out of 1 to
/// 8, a count other than its states', a `solid_from` out of 1 to 9 (by the registry), more
/// radii than states (by the decoder), a bad option tag.
#[test]
fn a_branching_type_goes_through_the_snapshot_and_a_hostile_one_is_refused() {
    let registry = crate::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "vine.ron",
                "(color: (1, 1, 1), components: [branching(solid_from: 3)])",
            ),
        ],
    )
    .unwrap();
    let built = build_snapshot(&registry).unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.registry(), &registry.without_aliases());
    let thin = verified
        .registry()
        .id_of("mossholm:vine[radius=2]")
        .unwrap();
    assert_eq!(verified.registry().branch(thin), Some((2, 3)));
    let preimage = encode_preimage(&registry);
    let pinned = [1, 3, 8, 1, 2, 3, 4, 5, 6, 7, 8];
    let at = preimage
        .windows(pinned.len())
        .position(|window| window == pinned)
        .unwrap();
    let refused = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut bad = preimage.clone();
        change(&mut bad);
        verify_cached(hash_preimage(&bad), &bad)
    };
    let bad_branching = |result: Result<VerifiedContent, SnapshotError>| {
        matches!(
            result,
            Err(SnapshotError::InvalidRegistry(
                game_voxel::RegistryError::Type(game_voxel::TypeError::BadBranching(_))
            ))
        )
    };
    for (offset, value) in [(3, 0), (10, 9), (1, 0), (1, 10)] {
        let result = refused(&|bad| bad[at + offset] = value);
        assert!(
            bad_branching(result.clone()),
            "{offset} {value}: {result:?}"
        );
    }
    // Seven radii for eight states.
    let result = refused(&|bad| {
        bad[at + 2] = 7;
        bad.remove(at + 10);
    });
    assert!(bad_branching(result.clone()), "{result:?}");
    // Nine radii: past the states, refused before anything is read.
    let result = refused(&|bad| {
        bad[at + 2] = 9;
        bad.insert(at + 10, 8);
    });
    assert!(
        matches!(result, Err(SnapshotError::TooMany { .. })),
        "{result:?}"
    );
    let result = refused(&|bad| bad[at] = 2);
    assert!(
        matches!(result, Err(SnapshotError::BadOption(2))),
        "{result:?}"
    );
}

/// ADR 0051: a floor whose wet state slides. Its surfaces go through the snapshot (ordinary
/// ground first, then slip 980), and hostile bytes are refused: a slip past 990, a count that
/// is neither none nor one per state, more surfaces than states, and every state ordinary
/// ground (the registry keeps no list then, so those bytes are not its encoding).
#[test]
fn a_surface_goes_through_the_snapshot_and_a_hostile_one_is_refused() {
    let def = |name: &str| BlockDef {
        name: name.to_owned(),
        flags: BlockFlags(0b11),
        color: [1, 2, 3],
    };
    let sliding = game_voxel::Surface {
        slip: 980,
        ..game_voxel::Surface::DEFAULT
    };
    let moving = game_voxel::Motion {
        drag: Some(game_voxel::Drag {
            speed: 200,
            fall: 1000,
            jump: 0,
            sprint: false,
            ..game_voxel::Drag::NONE
        }),
        carry: Some(game_voxel::Carry {
            toward: game_voxel::Face::NegZ,
            speed: 2000,
            walking: true,
            sneaking: false,
        }),
        lift: Some(game_voxel::Lift {
            toward: game_voxel::Face::PosY,
            speed: 5000,
            time_ms: 500,
            reach: 3,
            fades: true,
            floats: false,
            sneaking: true,
        }),
    };
    let registry = BlockRegistry::with_types(
        vec![
            BlockDef {
                name: "core:air".to_owned(),
                flags: BlockFlags(0),
                color: [0, 0, 0],
            },
            def("core:floor[wet=false]"),
            def("core:floor[wet=true]"),
        ],
        vec![
            BlockTypeDef {
                name: "core:air".to_owned(),
                ..BlockTypeDef::default()
            },
            BlockTypeDef {
                name: "core:floor".to_owned(),
                properties: vec![PropertyDef {
                    name: "wet".to_owned(),
                    values: vec!["false".to_owned(), "true".to_owned()],
                }],
                default: vec![0],
                surface: vec![game_voxel::Surface::DEFAULT, sliding],
                climb: vec![None, Some(game_voxel::Climb::DEFAULT)],
                motion: vec![game_voxel::Motion::NONE, moving],
                ..BlockTypeDef::default()
            },
        ],
    )
    .unwrap();
    let wet = registry.id_of("core:floor[wet=true]").unwrap();
    assert_eq!(registry.surface(wet), sliding);
    let built = build_snapshot(&registry).unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.registry().surface(wet), sliding);
    assert_eq!(verified.registry(), &registry.without_aliases());

    assert_eq!(verified.registry().motion(wet), moving);
    assert_eq!(
        verified.registry().climb(wet),
        Some(game_voxel::Climb::DEFAULT)
    );

    // The list: a count of 2, then (600, 1000, 1000, 0) and (980, 1000, 1000, 0) as varints
    // and a byte, each with no sneaking bounce, no cap and sprinting.
    let preimage = encode_preimage(&registry);
    let list = [
        2, 0xD8, 0x04, 0xE8, 0x07, 0xE8, 0x07, 0, 0, 0xFF, 0xFF, 0x03, 1, 0xD4, 0x07, 0xE8, 0x07,
        0xE8, 0x07, 0, 0, 0xFF, 0xFF, 0x03, 1,
        // Then the climbs: a count of 2, none, then 2350, 3000, 3000, 0, by pushing, by jumping.
        2, 0, 1, 0xAE, 0x12, 0xB8, 0x17, 0xB8, 0x17, 0, 1, 1,
        // Then the motions: a count of 2, no part, then a drag (200, 1000, 60000, 0, no sprint,
        // sneaking), a carry (-Z, 2000, walking, not sneaking) and a lift (+Y, 5000, 500 ms, 3
        // cells, fading, not floating, sneaking).
        2, 0, 0, 0, 1, 0xC8, 0x01, 0xE8, 0x07, 0xE0, 0xD4, 0x03, 0, 0, 1, 1, 4, 0xD0, 0x0F, 1, 0, 1,
        3, 0x88, 0x27, 0xF4, 0x03, 3, 1, 0, 1,
    ];
    let at = preimage
        .windows(list.len())
        .position(|window| window == list)
        .unwrap();
    let refused = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let mut too_slippery = preimage.clone();
    too_slippery[at + 13] = 0xDF; // 991
    assert!(matches!(
        refused(&too_slippery),
        Err(SnapshotError::InvalidRegistry(RegistryError::Type(
            game_voxel::TypeError::BadSurface(_)
        )))
    ));
    // One surface for two states, the rest of the bytes in place: the registry's count rule.
    let mut short = preimage.clone();
    short[at] = 1;
    short.drain(at + 13..at + 25);
    assert!(matches!(
        refused(&short),
        Err(SnapshotError::InvalidRegistry(RegistryError::Type(
            game_voxel::TypeError::BadSurface(_)
        )))
    ));
    let mut long = preimage.clone();
    long[at] = 3;
    assert!(matches!(
        refused(&long),
        Err(SnapshotError::TooMany {
            what: "surfaces of a block type's states",
            ..
        })
    ));
    // One climb for two states: the registry's count rule.
    let mut climbed = preimage.clone();
    assert_eq!(climbed[at + 25..at + 28], [2, 0, 1]);
    climbed[at + 25] = 1;
    climbed.remove(at + 26);
    assert!(matches!(
        refused(&climbed),
        Err(SnapshotError::InvalidRegistry(RegistryError::Type(
            game_voxel::TypeError::BadClimb(_)
        )))
    ));
    // A carry upwards: the registry's rule. A direction that is no face: not readable.
    for (face, readable) in [(3, true), (6, false)] {
        let mut turned = preimage.clone();
        let carry = at + 53;
        assert_eq!(turned[carry], 4);
        turned[carry] = face;
        let error = refused(&turned).unwrap_err();
        assert_eq!(
            matches!(
                error,
                SnapshotError::InvalidRegistry(RegistryError::Type(
                    game_voxel::TypeError::BadMotion(_)
                ))
            ),
            readable,
            "{error:?}"
        );
    }
    let mut ordinary = preimage;
    ordinary[at + 13..at + 15].copy_from_slice(&[0xD8, 0x04]);
    assert!(matches!(
        refused(&ordinary),
        Err(SnapshotError::NonCanonical)
    ));
}

/// ADR 0041's amendment: a hostile server's press is refused at its byte: an option or a
/// sneaking that is none, too many faces, a value the property does not have.
#[test]
fn a_press_is_bounded_and_checked() {
    let registry = crate::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "dial.ron",
                r#"(color: (1, 2, 3), properties: { "mode": enum(["low", "mid", "high"]) },
                components: [interact(property: "mode", action: cycle(), faces: [up],
                    sneaking: required)])"#,
            ),
        ],
    )
    .unwrap();
    let preimage = encode_preimage(&registry);
    // Present, property 0, three values each to the next, a face mask (+Y) per state, sneaking.
    let press = [1, 0, 3, 1, 1, 1, 2, 1, 0, 3, 8, 8, 8, 2];
    let at = preimage
        .windows(press.len())
        .position(|window| window == press)
        .unwrap();
    let refused = |offset: usize, byte: u8| {
        let mut bytes = preimage.clone();
        bytes[at + offset] = byte;
        verify_cached(hash_preimage(&bytes), &bytes).unwrap_err()
    };
    assert_eq!(refused(0, 2), SnapshotError::BadOption(2));
    assert_eq!(refused(13, 3), SnapshotError::BadOption(3));
    assert!(matches!(
        refused(2, 65),
        SnapshotError::TooMany {
            what: "values a press goes from",
            ..
        }
    ));
    assert!(matches!(
        refused(9, 4),
        SnapshotError::TooMany {
            what: "pressed faces of a block type's states",
            ..
        }
    ));
    for (offset, byte) in [(1, 1), (4, 3), (4, 0), (10, 1 << 6)] {
        assert!(
            matches!(
                refused(offset, byte),
                SnapshotError::InvalidRegistry(RegistryError::Type(
                    game_voxel::TypeError::BadInteract(_)
                ))
            ),
            "{offset}: {byte}"
        );
    }
}

/// ADR 0042's amendment of 2026-12-23: a hostile server's dampening is refused at its byte: a
/// level past 15, a count that is not the states', and a list the registry would not keep.
#[test]
fn a_dampening_is_bounded_and_checked() {
    let registry = crate::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "shade.ron",
                r#"(color: (1, 2, 3), opaque: false, properties: { "shut": bool }, permutations: [
                    (when: { "shut": true }, components: [dampens(level: 7, green: 12, blue: 0)]),
                ])"#,
            ),
        ],
    )
    .unwrap();
    let preimage = encode_preimage(&registry);
    // Two states, the open one taking nothing.
    let dampens = [2, 0, 0, 0, 7, 12, 0];
    let at = preimage
        .windows(dampens.len())
        .position(|window| window == dampens)
        .unwrap();
    let verified = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let read = verified(&preimage).unwrap();
    let shut = registry.id_of("mossholm:shade[shut=true]").unwrap();
    assert_eq!(read.registry().dampening(shut).channels(), [7, 12, 0]);
    let refused = |offset: usize, byte: u8| {
        let mut bytes = preimage.clone();
        bytes[at + offset] = byte;
        verified(&bytes).unwrap_err()
    };
    assert_eq!(refused(4, 16), SnapshotError::BadLight([16, 12, 0]));
    assert!(matches!(
        refused(0, 3),
        SnapshotError::TooMany {
            what: "dampening of a block type's states",
            ..
        }
    ));
    let mut none = preimage.clone();
    none[at + 4..at + 7].copy_from_slice(&[0, 0, 0]);
    assert!(matches!(verified(&none), Err(SnapshotError::NonCanonical)));
    // One entry for two states.
    let mut short = preimage;
    short.splice(at..at + 7, [1, 7, 12, 0]);
    assert!(matches!(
        verified(&short),
        Err(SnapshotError::InvalidRegistry(RegistryError::Type(
            game_voxel::TypeError::DampeningCount(_)
        )))
    ));
}

/// ADR 0033's amendment of 2026-12-23: what a type leaves in its place crosses the snapshot; a
/// hostile server's is refused at its byte, or by the registry when it names no other block.
#[test]
fn what_a_type_leaves_is_bounded_and_checked() {
    let registry = crate::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("rind.ron", "(color: (1, 2, 3))"),
            (
                "whole.ron",
                r#"(color: (1, 2, 3), components: [becomes(on_break: "mossholm:rind")])"#,
            ),
        ],
    )
    .unwrap();
    let preimage = encode_preimage(&registry);
    // Named for a break alone, its properties kept.
    let remains = [&[1, 1, 13][..], b"mossholm:rind", &[0, 0, 1]].concat();
    let at = preimage
        .windows(remains.len())
        .position(|window| window == remains)
        .unwrap();
    let verified = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let read = verified(&preimage).unwrap();
    let id = |name: &str| registry.id_of(name).unwrap();
    assert_eq!(
        read.registry()
            .left_by(id("mossholm:whole"), game_voxel::Loss::Broken),
        id("mossholm:rind")
    );
    let refused = |offset: usize, byte: u8| {
        let mut bytes = preimage.clone();
        bytes[at + offset] = byte;
        verified(&bytes).unwrap_err()
    };
    assert_eq!(refused(0, 2), SnapshotError::BadOption(2));
    assert_eq!(refused(1, 2), SnapshotError::BadOption(2));
    // `mossholm:rin`, then `d` where the next option's tag is.
    assert_eq!(refused(2, 12), SnapshotError::BadOption(b'd'));
    // A type nobody declares.
    assert!(matches!(
        refused(15, b'g'),
        SnapshotError::InvalidRegistry(_)
    ));
    // Leaving nothing, which is written as no option at all.
    let mut nothing = preimage[..at].to_vec();
    nothing.extend_from_slice(&[1, 0, 0, 0, 1]);
    nothing.extend_from_slice(&preimage[at + remains.len()..]);
    assert!(matches!(
        verified(&nothing).unwrap_err(),
        SnapshotError::InvalidRegistry(_)
    ));
}

/// ADR 0056: where the cells of a type's blocks lie crosses the snapshot; a hostile server's is
/// refused at its byte, or by the registry when the cells make no one block.
#[test]
fn the_cells_of_a_block_are_bounded_and_checked() {
    let registry = crate::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "tall.ron",
                "(color: (1, 2, 3), components: [multi_cell(cells: [(0, 1, 0)], anchors: [1, 0], replaces: false)])",
            ),
        ],
    )
    .unwrap();
    let preimage = encode_preimage(&registry);
    // Its two states, the parts tried, and into air alone.
    let written = [1, 2, 0, 0, 0, 0, 1, 0, 2, 1, 0, 0];
    let at = preimage
        .windows(written.len())
        .position(|window| window == written)
        .unwrap();
    let verified = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let read = verified(&preimage).unwrap();
    assert_eq!(
        read.registry().type_defs(),
        registry.without_aliases().type_defs()
    );
    let refused = |offset: usize, byte: u8| {
        let mut bytes = preimage.clone();
        bytes[at + offset] = byte;
        verified(&bytes).unwrap_err()
    };
    assert_eq!(refused(0, 2), SnapshotError::BadOption(2));
    assert!(matches!(
        refused(1, 3),
        SnapshotError::TooMany {
            what: "cells of a block type's states",
            ..
        }
    ));
    assert!(matches!(
        refused(8, 17),
        SnapshotError::TooMany {
            what: "parts a block type is placed by",
            max: 16
        }
    ));
    // The first part away from itself, the second in its cell or apart from it, a part that is
    // none, or tried twice.
    for (offset, byte) in [(3, 1), (6, 0), (6, 2), (6, 0x80), (9, 2), (10, 1)] {
        assert!(
            matches!(
                refused(offset, byte),
                SnapshotError::InvalidRegistry(RegistryError::Type(
                    game_voxel::TypeError::BadMultiCell(_)
                ))
            ),
            "{offset} {byte}"
        );
    }
}
