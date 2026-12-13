use game_voxel::{AIR_NAME, BlockDef, MAX_BLOCK_NAME_LEN};
use proptest::prelude::*;

use super::*;
use crate::content_hash::content_hash;
use crate::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};

fn core() -> BlockRegistry {
    crate::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES).unwrap()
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

fn compress(preimage: &[u8]) -> Vec<u8> {
    zstd::bulk::compress(preimage, SNAPSHOT_ZSTD_LEVEL).unwrap()
}

/// `preimage` sent as a snapshot announced with `announced`.
fn verify_bytes(announced: ContentHash, preimage: &[u8]) -> Result<VerifiedContent, SnapshotError> {
    let len = u32::try_from(preimage.len()).unwrap();
    verify_snapshot(announced, len, &compress(preimage))
}

#[test]
fn the_core_snapshot_round_trips_to_the_same_registry_and_hash() {
    let core = core();
    let built = build_snapshot(&core).unwrap();
    assert_eq!(built.hash, content_hash(&core));
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    // The snapshot carries names, flags and colours; the types come with step B1-5.
    assert_eq!(verified.registry(), &core.without_types());
    assert_eq!(verified.hash(), built.hash);
    let cached = verify_cached(built.hash, &encode_preimage(&core)).unwrap();
    assert_eq!(cached, verified);
}

/// The snapshot's payload is the hash's preimage: its layout is the wire's (step N8). This
/// test fails on any layout change, which must bump `CONTENT_HASH_VERSION` and
/// `PROTOCOL_VERSION` before the expected bytes are updated.
#[test]
fn the_preimage_layout_is_pinned() {
    // Names of the `core` era (the legacy air name is still valid at id 0): the pinned bytes
    // stay those of the format, whatever the base pack is called.
    let registry = registry(&[("core:air", 0, [0, 0, 0]), ("core:stone", 0b11, [1, 2, 3])]);
    let expected = [
        &[CONTENT_HASH_VERSION, 2, 8][..],
        b"core:air",
        &[0, 0, 0, 0, 10],
        b"core:stone",
        &[0b11, 1, 2, 3],
    ]
    .concat();
    assert_eq!(CONTENT_HASH_VERSION, 1);
    assert_eq!(encode_preimage(&registry), expected);
    // The same bytes as a golden `cargo xtask protocol-check` watches.
    let hex: Vec<String> = expected.iter().map(|byte| format!("{byte:02x}")).collect();
    insta::assert_snapshot!(hex.join(" "));
}

#[test]
fn the_hand_written_encoder_is_postcards() {
    let core = core();
    let preimage = ContentPreimage {
        blocks: core
            .iter()
            .map(|(_, name, flags, color)| BlockEntry {
                name: name.to_owned(),
                flags: flags.0,
                color,
            })
            .collect(),
    };
    let mut expected = vec![CONTENT_HASH_VERSION];
    expected.extend(postcard::to_stdvec(&preimage).unwrap());
    assert_eq!(encode_preimage(&core), expected);
}

#[test]
fn one_flipped_bit_is_a_hash_mismatch() {
    let core = core();
    let hash = content_hash(&core);
    let mut preimage = encode_preimage(&core);
    // The last byte is a map colour's: the definitions stay valid and canonical.
    *preimage.last_mut().unwrap() ^= 1;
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
    // A long name and an unknown flag bit, as a hostile server would write them.
    let long = format!("mossholm:{}", "a".repeat(MAX_BLOCK_NAME_LEN));
    for (name, flags) in [(long.as_str(), 0), ("mossholm:x", 1 << 6), ("Core:x", 0)] {
        let preimage = [
            vec![CONTENT_HASH_VERSION],
            postcard::to_stdvec(&ContentPreimage {
                blocks: vec![
                    BlockEntry {
                        name: AIR_NAME.to_owned(),
                        flags: 0,
                        color: [0; 3],
                    },
                    BlockEntry {
                        name: name.to_owned(),
                        flags,
                        color: [0; 3],
                    },
                ],
            })
            .unwrap(),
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

/// More entries than a `BlockId` addresses are refused while decoding (`bounded_blocks`),
/// never decoded whole first: the error is the decoder's, not the registry's `TooMany`.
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
        Err(SnapshotError::Decode(_))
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
                flags: BlockFlags(flags & BlockFlags::KNOWN.0),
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
}
