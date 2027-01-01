//! Damaged, truncated, oversized and non-canonical snapshots: refused, before they cost anything.

use super::*;

#[test]
fn one_flipped_bit_is_a_hash_mismatch() {
    let core = core();
    let hash = hash_of(&core);
    let mut preimage = preimage_of(&core);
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
    let mut preimage = preimage_of(&core());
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
    let canonical = preimage_of(&registry);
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
    let mut preimage = preimage_of(&core());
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
            // Shape tables: the empty and full shapes, each with its ramp's byte, nothing else.
            vec![2, 0, 0, 1, 0, 0, 0, 16, 16, 16, 0, 0, 0],
            // No block tag (ADR 0040), no item type (ADR 0023), a bare hand that strikes nobody (ADR 0101), nothing that
            // flies (ADR 0106), nothing that stacks may carry (ADR 0107), no body nor one players have (ADR 0055), no screen (ADR 0071), no sky nor one worlds have (ADR 0080),
            // no gauge (ADR 0086), no kind of place nor recipe (ADR 0092), no block worked (ADR 0041), no fluid
            // poured (ADR 0047), no mode nor one that worlds propose (ADR 0099).
            vec![0; 17],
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
    let hash = hash_of(&core());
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
    let hash = hash_of(&core());
    let declared = u32::try_from(MAX_SNAPSHOT_LEN).unwrap();
    assert!(matches!(
        verify_snapshot(hash, declared, &frame),
        Err(SnapshotError::Decompress(_))
    ));
}

#[test]
fn a_frame_shorter_than_declared_is_a_length_mismatch() {
    let preimage = preimage_of(&core());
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
    let canonical = preimage_of(&registry);
    let (&version, rest) = canonical.split_first().unwrap();
    let (&count, rest) = rest.split_first().unwrap();
    let overlong = [&[version, count | 0x80, 0x00][..], rest].concat();
    let wrong = hash_of(&core());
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
        snapshot_of(&big),
        Err(SnapshotError::TooLarge {
            what: "preimage",
            ..
        })
    ));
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
