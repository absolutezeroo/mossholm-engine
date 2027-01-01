mod bytes;
mod light;
mod shapes;
mod types;

use std::sync::LazyLock;

use game_voxel::{
    AIR_NAME,
    registry::{BlockDef, BlockTypeDef, MAX_BLOCK_NAME_LEN, PropertyDef},
};
use proptest::prelude::*;

use super::*;
use crate::bodies::Body;
use crate::content_hash::content_hash;
use crate::improvements::{Improvement, ImprovementTable};
use crate::items::ItemError;
use crate::modes::ModeRules;
use game_voxel::{BlockFlags, ItemTypeId};

fn core() -> BlockRegistry {
    crate::test_support::shipped_registry()
}

// These tests are about the blocks: a registry with no item type.
fn preimage_of(registry: &BlockRegistry) -> Vec<u8> {
    encode_preimage(
        registry,
        &ItemRegistry::default(),
        &PackBodies::default(),
        &Default::default(),
        &Default::default(),
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
}

fn hash_of(registry: &BlockRegistry) -> ContentHash {
    content_hash(
        registry,
        &ItemRegistry::default(),
        &PackBodies::default(),
        &Default::default(),
        &Default::default(),
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
}

fn snapshot_of(registry: &BlockRegistry) -> Result<BuiltSnapshot, SnapshotError> {
    build_snapshot(
        registry,
        &ItemRegistry::default(),
        &PackBodies::default(),
        &Default::default(),
        &Default::default(),
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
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
    let built = snapshot_of(&core).unwrap();
    assert_eq!(built.hash, hash_of(&core));
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    // The snapshot carries the types, never their aliases.
    assert_eq!(verified.registry(), &core.without_aliases());
    assert_eq!(verified.hash(), built.hash);
    let cached = verify_cached(built.hash, &preimage_of(&core)).unwrap();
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
                // It connects to its group; what it needs to stand is each state's
                // (B3-5a, in its shapes below).
                connects: Some("core:lamps".to_owned()),
                // Lamps stand on lamps only.
                support_on: vec!["core:lamp".to_owned()],
                // Declared shapes, a lower half when off, a cube offering only the
                // centre of its top when on.
                shapes: vec![lamp_off_shapes(), lamp_on_shapes()],
                // ADR 0042: lit, it glows.
                light: vec![
                    game_voxel::light::Emission::NONE,
                    game_voxel::light::Emission::new(15, 10, 5).unwrap(),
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
fn lamp_off_shapes() -> game_voxel::shape::StateShapes {
    let half = game_voxel::shape::Box16 {
        min: [0; 3],
        max: [16, 8, 16],
    };
    let mut support = [game_voxel::shape::FaceSupport::None; 6];
    support[game_voxel::Face::NegY as usize] = game_voxel::shape::FaceSupport::Full;
    game_voxel::shape::StateShapes {
        collision: game_voxel::shape::Shape::collision(vec![half]).unwrap(),
        selection: game_voxel::shape::Shape::selection(vec![half]).unwrap(),
        support,
        occludes: 1 << game_voxel::Face::NegY as u8,
        // Off, it needs the whole face below.
        needs: Some(game_voxel::shape::Need {
            face: game_voxel::Face::NegY,
            area: game_voxel::shape::FaceSupport::Full,
        }),
    }
}

/// A full cube whose top offers only its 2 x 2 centre.
fn lamp_on_shapes() -> game_voxel::shape::StateShapes {
    let mut rows = [0; 16];
    rows[7] = 0x0180;
    rows[8] = 0x0180;
    let mut support = [game_voxel::shape::FaceSupport::Full; 6];
    support[game_voxel::Face::PosY as usize] =
        game_voxel::shape::FaceSupport::Footprint(game_voxel::shape::Footprint(rows));
    game_voxel::shape::StateShapes {
        collision: game_voxel::shape::Shape::full(),
        selection: game_voxel::shape::Shape::full(),
        support,
        occludes: game_voxel::shape::ALL_FACES,
        // Lit, only the centre below (the same footprint as its top: one table entry).
        needs: Some(game_voxel::shape::Need {
            face: game_voxel::Face::NegY,
            area: game_voxel::shape::FaceSupport::Footprint(game_voxel::shape::Footprint(rows)),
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

/// The snapshot's payload is the hash's preimage: its layout is the wire's. This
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
        // The shape tables (B3-1a): the empty and full shapes, each ending with its ramp's byte; no footprint; air's set and the
        // stone's (a full cube, every face offered, every face hidden).
        &[2, 0, 0, 1, 0, 0, 0, 16, 16, 16, 0],
        &[0],
        // Each set ends with what it needs to stand (B3-5a): nothing here.
        &[2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[1, 1, 1, 1, 1, 1, 1, 1, 0x3f, 0, 0],
        // No block tag (ADR 0040), no item type (ADR 0023), a bare hand that strikes nobody (ADR 0101), nothing that flies
        // (ADR 0106), nothing that stacks may carry (ADR 0107), no body nor one players have (ADR 0055),
        // no screen (ADR 0071), no sky nor one worlds have (ADR 0080).
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        // No gauge (ADR 0086).
        &[0],
        // No kind of place, no recipe, no block that something works (ADR 0092), no fluid poured (ADR 0047).
        &[0, 0, 0, 0],
        // No mode nor one that worlds propose (ADR 0099).
        &[0, 0],
    ]
    .concat();
    assert_eq!(CONTENT_HASH_VERSION, 44);
    assert_eq!(preimage_of(&registry), untyped);
    // Typed (version 2): the blocks, the types (name, properties with their values,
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
        // not branching, no fluid (ADR 0047), holds no fluid (its pair rule),
        // no surface (ADR 0051).
        // Nor climbed, nor moving bodies (ADR 0051), nor pressed (ADR 0041), nor dampening light
        // (ADR 0042), nor leaving anything in its place (ADR 0033); of one cell (ADR 0056), mined
        // at once (ADR 0021), with no part in signals (ADR 0075).
        &[
            0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 9,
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
        // pressed, dampening nothing, leaving nothing, of one cell, mined at once, with no part in
        // signals.
        &[
            2, 0, 1, 0, 0, 0, 0, 0, 2, 0, 0, 0, 15, 10, 5, 1, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
        &[3, 1, 0, 0, 1, 1, 0, 1, 1, 1],
        // The shape tables: empty, full, the lower half; one footprint (rows 7 and 8 hold
        // 0x0180, a varint of two bytes); the lamp's two sets (declared first), then air's.
        &[3, 0, 0, 1, 0, 0, 0, 16, 16, 16, 0, 1, 0, 0, 0, 16, 8, 16, 0],
        &[
            1, 0, 0, 0, 0, 0, 0, 0, 0x80, 3, 0x80, 3, 0, 0, 0, 0, 0, 0, 0,
        ],
        // Each set then its need: the face below (3 = 1 + NegY) and the whole face (1), or the
        // footprint (2 = 2 + its index 0); air's nothing.
        &[3, 2, 2, 0, 0, 1, 0, 0, 0, 4, 3, 1],
        &[1, 1, 1, 1, 1, 2, 1, 1, 0x3f, 3, 2],
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        // No block tag (ADR 0040): its `on` names a block, not a tag. No item type (ADR 0023), a bare hand
        // that strikes nobody (ADR 0101), nothing that flies (ADR 0106), nothing that stacks may carry (ADR 0107),
        // no body nor one players have (ADR 0055), no screen (ADR 0071), no sky nor one
        // worlds have (ADR 0080).
        &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        // No gauge (ADR 0086).
        &[0],
        // No kind of place, no recipe, no block that something works (ADR 0092), no fluid poured (ADR 0047).
        &[0, 0, 0, 0],
        // No mode nor one that worlds propose (ADR 0099).
        &[0, 0],
    ]
    .concat();
    assert_eq!(preimage_of(&typed_lamp()), typed);
    // The same bytes as a golden `cargo xtask protocol-check` watches.
    insta::assert_snapshot!(format!("{}\n{}", hex(&untyped), hex(&typed)));
}

#[test]
fn a_typed_snapshot_round_trips_without_its_aliases() {
    let lamp = typed_lamp();
    let built = snapshot_of(&lamp).unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    let registry = verified.registry();
    assert_eq!(registry, &lamp.without_aliases());
    let lit = registry.id_of("core:lamp[lit=true]").unwrap();
    let property = registry
        .property_id(registry.block_type(lit).unwrap(), "lit")
        .unwrap();
    assert_eq!(registry.value_name(lit, property), Some("true"));
    // Aliases never reach the hash: a content that only adds one keeps its hash.
    assert_eq!(hash_of(&lamp), hash_of(&lamp.without_aliases()));
}

/// The decoder's bounds: a hostile server's lists are refused from their declared length.
#[test]
fn a_typed_snapshot_past_its_bounds_is_refused_while_decoding() {
    let canonical = preimage_of(&typed_lamp());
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
    // amendment of 2026-12-20, no sky cap: one more, not branching: one more;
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
        + 1 // mined at once (ADR 0023)
        + 1 // without a part in signals (ADR 0075)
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
    // The values of `lit`: 3 would outnumber the 3 ids once the others count; a varint of two
    // bytes is past a property's cap.
    let values_at = properties_at + 1 + 4;
    assert_eq!(canonical.get(values_at), Some(&2));
    assert!(matches!(
        refused(&with(values_at, 0xff)),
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
        let built = snapshot_of(&registry).unwrap();
        prop_assert_eq!(built.hash, hash_of(&registry));
        let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
        prop_assert_eq!(verified.registry(), &registry);
        prop_assert_eq!(verify_cached(built.hash, &preimage_of(&registry)).unwrap(), verified);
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

    /// A registry of ours with some bytes changed or its end cut, under its right hash: a hostile
    /// server hashes what it sends. Refused, or a registry with these very bytes.
    #[test]
    fn damaged_registries_are_refused_or_exact(
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..5),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        static EXACT: LazyLock<[Vec<u8>; 2]> =
            LazyLock::new(|| [typed_lamp(), core()].map(|registry| preimage_of(&registry)));
        for exact in &*EXACT {
            let mut bytes = exact.clone();
            for (at, value) in &changes {
                *at.get_mut(&mut bytes) = *value;
            }
            if let Some(cut) = cut {
                bytes.truncate(cut.index(bytes.len()));
            }
            if let Ok(verified) = verify_cached(hash_preimage(&bytes), &bytes) {
                prop_assert_eq!(preimage_of(verified.registry()), bytes);
            }
        }
    }
}

/// The hand-written encoder equals postcard's encoding on a typed registry with a support and
/// a connection group, not only on the shipped packs.
#[test]
fn the_typed_encoding_is_postcards() {
    let lamp = typed_lamp();
    let expected = [
        vec![CONTENT_HASH_VERSION],
        postcard::to_stdvec(&ContentPreimage::of(&lamp)).unwrap(),
        // No item type (ADR 0023), a bare hand that strikes nobody (ADR 0101), nothing that flies (ADR 0106), nothing that
        // stacks may carry (ADR 0107), no body nor one players have (ADR 0055), no screen (ADR
        // 0071), no sky nor one worlds have (ADR 0080), no gauge
        // (ADR 0086), no kind of place nor recipe (ADR 0092), no block worked (ADR 0041), no
        // fluid poured (ADR 0047), no mode nor one that worlds propose (ADR 0099).
        vec![0; 16],
    ]
    .concat();
    assert_eq!(preimage_of(&lamp), expected);
}

/// The bodies travel whole, and a server's are held to what a pack could say (ADR 0055).
#[test]
fn bodies_go_through_the_snapshot_and_hostile_ones_are_refused() {
    let blocks = typed_lamp();
    let items = ItemRegistry::default();
    let tall = Body {
        half_width: Some(1500),
        height: Some(9000),
        walk: crate::bodies::BodyWalk {
            speed: Some(3000),
            edge_guard: Some(crate::bodies::EdgeGuard::Sneaking),
            ..Default::default()
        },
        swim: crate::bodies::BodySwim {
            sink: Some(-250),
            ..Default::default()
        },
        can: crate::bodies::BodyCan {
            fly: Some(false),
            ..Default::default()
        },
        ..Body::default()
    };
    let list = vec![
        ("a:a".to_owned(), Body::default()),
        ("a:b".to_owned(), tall),
    ];
    let bodies = PackBodies::new(list, Some(1)).unwrap();
    let built = build_snapshot(
        &blocks,
        &items,
        &bodies,
        &Default::default(),
        &Default::default(),
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
    .unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.bodies(), &bodies);
    assert_ne!(built.hash, hash_of(&blocks));

    let canonical = encode_preimage(
        &blocks,
        &items,
        &bodies,
        &Default::default(),
        &Default::default(),
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    );
    let refused = |at: usize, byte: u8| {
        let mut bytes = canonical.clone();
        let at = bytes.len() - at;
        *bytes.get_mut(at).unwrap() = byte;
        verify_cached(hash_preimage(&bytes), &bytes)
    };
    // The players' body, before the screens' count, the two of the skies, the gauges' count, the four of the
    // recipes and the two of the modes: one that is not there.
    assert_eq!(
        refused(11, 2),
        Err(SnapshotError::InvalidBodies(PackBodiesError::Players(2)))
    );
    // Neither no body nor one: postcard's own refusal.
    assert!(matches!(refused(12, 7), Err(SnapshotError::Decode(_))));
    // More bodies than there may be, refused at their count.
    let mut many = preimage_of(&blocks);
    many.truncate(many.len() - 12);
    many.extend_from_slice(&[0xff, 0xff, 0x03]);
    assert!(matches!(
        verify_cached(hash_preimage(&many), &many),
        Err(SnapshotError::TooMany { what: "bodies", .. })
    ));
}

/// The skies travel whole, and a server's are held to what a pack could say (ADR 0080).
#[test]
fn skies_go_through_the_snapshot_and_hostile_ones_are_refused() {
    let blocks = typed_lamp();
    let shipped = crate::test_support::shipped().skies;
    let encoded = |skies: &PackSkies| {
        encode_preimage(
            &blocks,
            &ItemRegistry::default(),
            &PackBodies::default(),
            &ScreenDefs::default(),
            skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
    };
    let read = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let canonical = encoded(&shipped);
    assert_eq!(read(&canonical).unwrap().skies(), &shipped);
    assert_ne!(hash_preimage(&canonical), hash_of(&blocks));

    // The sky worlds have, before the counts of the gauges, of the recipes and of the modes: one that is not there.
    let mut other = canonical.clone();
    let at = other.len() - 8;
    *other.get_mut(at).unwrap() = 1;
    assert!(matches!(read(&other), Err(SnapshotError::InvalidSkies(_))));
    // More skies than there may be, refused at their count.
    let mut many = preimage_of(&blocks);
    many.truncate(many.len() - 9);
    many.extend_from_slice(&[0xff, 0xff, 0x03]);
    assert!(matches!(
        read(&many),
        Err(SnapshotError::TooMany { what: "skies", .. })
    ));
    // Each list of a sky, at its count: `a:s`, then what comes before it, then 65,535.
    let sky = |before: &[u8]| {
        let mut bytes = preimage_of(&blocks);
        bytes.truncate(bytes.len() - 9);
        bytes.extend_from_slice(&[1, 3, b'a', b':', b's']);
        bytes.extend_from_slice(before);
        bytes.extend_from_slice(&[0xff, 0xff, 0x03]);
        read(&bytes)
    };
    for (before, list) in [
        (&[][..], "parts of a day"),
        // No part, noon (12,000 is 0xe0 0x5d), a cycle of one day.
        (&[0, 0xe0, 0x5d, 1][..], "biomes of a sky"),
        (&[0, 0xe0, 0x5d, 1, 0, 0][..], "weathers of a sky"),
        (
            &[0, 0xe0, 0x5d, 1, 0, 0, 1, 3, b'a', b':', b'w', 60, 60, 1, 0][..],
            "weathers one comes after",
        ),
    ] {
        match sky(before) {
            Err(SnapshotError::TooMany { what, .. }) => assert_eq!(what, list),
            other => panic!("{list}: {other:?}"),
        }
    }
}

/// The gauges' names and bounds travel, never their rules, and a server's are held to what a pack
/// could say (ADR 0086).
#[test]
fn gauges_go_through_the_snapshot_and_hostile_ones_are_refused() {
    let blocks = typed_lamp();
    let shipped = crate::test_support::shipped().gauges.table();
    assert_ne!(shipped.iter().len(), 0);
    let mut canonical = preimage_of(&blocks);
    // The gauges' count, then the four of the recipes and the two of the modes.
    canonical.truncate(canonical.len() - 7);
    let empty = canonical.clone();
    crate::content_hash::encode_gauges(&shipped, &mut canonical);
    canonical.extend_from_slice(&[0; 6]);
    let read = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    assert_eq!(read(&canonical).unwrap().gauges(), &shipped);
    assert_ne!(hash_preimage(&canonical), hash_of(&blocks));

    // After the skies: a count, then each name and its bounds (zigzag varints).
    let hostile = |gauges: &[u8]| read(&[&empty[..], gauges, &[0; 6]].concat());
    assert!(hostile(&[1, 3, b'a', b':', b'g', 0, 2]).is_ok());
    // More gauges than there may be, refused at their count.
    assert!(matches!(
        hostile(&[0xff, 0xff, 0x03]),
        Err(SnapshotError::TooMany { what: "gauges", .. })
    ));
    // A least above the most; the same name twice; names out of order.
    for refused in [
        &[1, 3, b'a', b':', b'g', 2, 0][..],
        &[2, 3, b'a', b':', b'g', 0, 2, 3, b'a', b':', b'g', 0, 2][..],
        &[2, 3, b'a', b':', b'h', 0, 2, 3, b'a', b':', b'g', 0, 2][..],
    ] {
        assert!(hostile(refused).is_err(), "{refused:?}");
    }
}

/// What stacks may carry travels with its items, and a server's is held to what a pack could say (ADR 0107).
#[test]
fn improvements_go_through_the_snapshot_and_hostile_ones_are_refused() {
    let shipped = crate::test_support::shipped();
    let improvement = |name: &str, on: u16, excludes: &[u16]| Improvement {
        name: name.to_owned(),
        levels: 3,
        on: vec![ItemTypeId(on)],
        excludes: excludes.to_vec(),
    };
    let encoded = |items: &ItemRegistry| {
        encode_preimage(
            &shipped.registry,
            items,
            &PackBodies::default(),
            &ScreenDefs::default(),
            &PackSkies::default(),
            &GaugeTable::default(),
            &RecipeTable::default(),
            &crate::modes::ModeTable::default(),
        )
    };
    let read = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let mut items = shipped.items.clone();
    let count = items.len();
    let two = vec![improvement("a:a", 0, &[1]), improvement("a:b", 1, &[0])];
    items.set_improvements(ImprovementTable::new(two, count).unwrap());
    let canonical = encoded(&items);
    let verified = read(&canonical).unwrap();
    assert_eq!(verified.items().improvements(), items.improvements());

    // One for an item there is none of: sound among more items.
    let past = u16::try_from(count).unwrap();
    let past = vec![improvement("a:a", past, &[])];
    items.set_improvements(ImprovementTable::new(past, count + 1).unwrap());
    assert!(matches!(
        read(&encoded(&items)),
        Err(SnapshotError::InvalidItems(ItemError::BadImprovements(_)))
    ));
}

/// The recipes travel resolved, and a server's are held to what a pack could say (ADR 0092).
#[test]
fn recipes_go_through_the_snapshot_and_hostile_ones_are_refused() {
    let shipped = crate::test_support::shipped();
    let recipes = crate::recipes::tests::sample(&shipped.items);
    let encoded = |recipes: &RecipeTable| {
        encode_preimage(
            &shipped.registry,
            &shipped.items,
            &PackBodies::default(),
            &ScreenDefs::default(),
            &PackSkies::default(),
            &GaugeTable::default(),
            recipes,
            &crate::modes::ModeTable::default(),
        )
    };
    let read = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let canonical = encoded(&recipes);
    assert_eq!(read(&canonical).unwrap().recipes(), &recipes);
    let none = encoded(&RecipeTable::default());
    assert_ne!(hash_preimage(&canonical), hash_preimage(&none));

    // The kinds, then the recipes: each a count, then what postcard writes of them; then no block worked and no fluid
    // poured, no mode nor one that worlds propose.
    let hostile = |recipes: &[u8]| read(&[&none[..none.len() - 6], recipes, &[0; 4]].concat());
    let kind = [3, b'a', b':', b'k', 0];
    let whole = |rest: &[u8]| [&[1][..], &kind, &[1, 3, b'a', b':', b'r'], rest].concat();
    // Made at the kind 0 of one item 0, in any order, giving one item 0, in no group.
    let good = [1, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0];
    assert!(hostile(&whole(&good)).is_ok());
    let count = [0xff, 0xff, 0x03];
    for (bytes, list) in [
        (count.to_vec(), "kinds of places"),
        ([&[0][..], &count].concat(), "recipes"),
        (whole(&count), "places of a recipe"),
        (
            whole(&[&[1, 0][..], &count].concat()),
            "ingredients of a recipe",
        ),
        (
            whole(&[&[1, 0, 1][..], &[0xff, 0xff, 0x07]].concat()),
            "items of an ingredient",
        ),
        (
            whole(&[&[1, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0, 1, 1][..], &count].concat()),
            "places of a shape",
        ),
        (
            whole(&[&[1, 0, 1, 1, 0, 1, 0, 0, 0, 0, 0, 0][..], &count].concat()),
            "stacks a recipe gives",
        ),
    ] {
        match hostile(&bytes) {
            Err(SnapshotError::TooMany { what, .. }) => assert_eq!(what, list),
            other => panic!("{list}: {other:?}"),
        }
    }
    // A kind that is not there; an ingredient of no item; none of it taken; none given.
    for (at, byte) in [(1, 1), (4, 0xff), (5, 0), (14, 0)] {
        let mut bytes = good;
        *bytes.get_mut(at).unwrap() = byte;
        assert!(hostile(&whole(&bytes)).is_err(), "{at}");
    }
}

/// What things in hand make of blocks travels resolved, never what comes out of the block nor what is left of the
/// item, and a server's is held to what a pack could say (ADR 0041).
#[test]
fn worked_blocks_go_through_the_snapshot_and_hostile_ones_are_refused() {
    let shipped = crate::test_support::shipped();
    let recipes = crate::test_support::shipped_recipes();
    assert_ne!(recipes.worked().iter().len(), 0);
    let encoded = |recipes: &RecipeTable| {
        encode_preimage(
            &shipped.registry,
            &shipped.items,
            &PackBodies::default(),
            &ScreenDefs::default(),
            &PackSkies::default(),
            &GaugeTable::default(),
            recipes,
            &crate::modes::ModeTable::default(),
        )
    };
    let read = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let known = read(&encoded(&recipes)).unwrap();
    let both = |table: &RecipeTable| {
        let worked = table.worked().iter();
        worked
            .map(|(name, rules)| (name.to_owned(), rules.len()))
            .collect::<Vec<_>>()
    };
    assert_eq!(both(known.recipes()), both(&recipes));
    // The fluids too, but for what is heard.
    let poured = |table: &RecipeTable| {
        let pours = table.worked().pours().iter();
        pours
            .map(|one| {
                let vessels = one.vessels.iter().map(|vessel| (vessel.full, vessel.empty));
                (one.fluid.clone(), one.washes.clone(), vessels.collect())
            })
            .collect::<Vec<(_, _, Vec<_>)>>()
    };
    assert_eq!(poured(&recipes).len(), 2);
    assert_eq!(poured(known.recipes()), poured(&recipes));

    let none = encoded(&RecipeTable::default());
    let hostile = |worked: &[u8]| read(&[&none[..none.len() - 4], worked, &[0; 3]].concat());
    let text = |name: &str| [&[u8::try_from(name.len()).unwrap()][..], name.as_bytes()].concat();
    let (block, other) = ("mossholm_survival:coarse_dirt", "mossholm_survival:dirt");
    // One block, one rule: worked by the items `by`, none taken, on `faces`, whatever is over it, into `to`.
    let rule = |by: &[u8], faces: &[u8], to: &str| {
        [
            &[1][..],
            &text(block),
            &[1],
            by,
            &[0],
            faces,
            &[0, 0],
            &text(to),
        ]
        .concat()
    };
    assert!(hostile(&rule(&[1, 0], &[1, 0x3f], other)).is_ok());
    for (by, faces, to) in [
        // By no item, by one twice, by one there is not.
        (&[0][..], &[1, 0x3f][..], other),
        (&[2, 0, 0][..], &[1, 0x3f][..], other),
        (&[1, 0xff, 0x7f][..], &[1, 0x3f][..], other),
        // Of two states, on a seventh face.
        (&[1, 0][..], &[2, 0x3f, 0x3f][..], other),
        (&[1, 0][..], &[1, 0x40][..], other),
        // Into itself, into nothing, into no block.
        (&[1, 0][..], &[1, 0x3f][..], block),
        (&[1, 0][..], &[1, 0x3f][..], "mossholm:air"),
        (&[1, 0][..], &[1, 0x3f][..], "a:none"),
    ] {
        assert!(
            hostile(&rule(by, faces, to)).is_err(),
            "{by:?} {faces:?} {to}"
        );
    }
    let count = [0xff, 0xff, 0x03];
    let named = [&[1][..], &text(block)].concat();
    for (bytes, list) in [
        (count.to_vec(), "blocks that are worked"),
        ([&named[..], &count].concat(), "rules of a worked block"),
        (
            [&named[..], &[1, 0, 0], &count].concat(),
            "states of a worked block",
        ),
        (
            [&named[..], &[1, 0, 0, 0, 0, 1], &count].concat(),
            "properties a rule sets",
        ),
    ] {
        match hostile(&bytes) {
            Err(SnapshotError::TooMany { what, .. }) => assert_eq!(what, list),
            other => panic!("{list}: {other:?}"),
        }
    }

    // One fluid that washes `washes` away, held by one item: `full`, then what it is without it.
    let hostile = |pours: &[u8]| read(&[&none[..none.len() - 3], pours, &[0; 2]].concat());
    let item = |name: &str| {
        let id = known
            .items()
            .id_of(&format!("mossholm_survival:{name}"))
            .unwrap();
        postcard::to_stdvec(&id).unwrap()
    };
    let (full, empty) = (item("water_bucket"), item("bucket"));
    let fluid = "mossholm_survival:water";
    let poured = |fluid: &str, washes: &[u8], vessels: &[&[u8]]| {
        [&[1][..], &text(fluid), washes, &vessels.concat()].concat()
    };
    let web = [&[1][..], &text("mossholm_survival:cobweb")].concat();
    assert!(hostile(&poured(fluid, &web, &[&[1], &full, &empty])).is_ok());
    let twice = [&[2][..], &web[1..], &web[1..]].concat();
    for (what, bytes) in [
        ("no fluid", poured(other, &[0], &[&[1], &full, &empty])),
        ("no block", poured("a:none", &[0], &[&[1], &full, &empty])),
        (
            "washes twice",
            poured(fluid, &twice, &[&[1], &full, &empty]),
        ),
        ("held by nothing", poured(fluid, &[0], &[&[0]])),
        ("held by itself", poured(fluid, &[0], &[&[1], &full, &full])),
        (
            "no item",
            poured(fluid, &[0], &[&[1], &[0xff, 0x7f], &empty]),
        ),
        (
            "two for one",
            poured(
                fluid,
                &[0],
                &[&[2], &empty, &item("bowl"), &full, &item("bowl")],
            ),
        ),
        (
            "a tool",
            poured(fluid, &[0], &[&[1], &full, &item("iron_axe")]),
        ),
    ] {
        assert!(hostile(&bytes).is_err(), "{what}");
    }
    let of = [&[1][..], &text(fluid)].concat();
    for (bytes, list) in [
        (count.to_vec(), "fluids that are poured"),
        (
            [&of[..], &count].concat(),
            "blocks a poured fluid washes away",
        ),
        (
            // As many as there are item types may be there.
            [&of[..], &[0], &[0xff, 0xff, 0x07]].concat(),
            "items that hold a fluid",
        ),
    ] {
        match hostile(&bytes) {
            Err(SnapshotError::TooMany { what, .. }) => assert_eq!(what, list),
            other => panic!("{list}: {other:?}"),
        }
    }
}

/// The modes travel whole, and a server's are held to what a pack could say (ADR 0099).
#[test]
fn modes_go_through_the_snapshot_and_hostile_ones_are_refused() {
    let shipped = crate::test_support::shipped().modes;
    assert_ne!(shipped.iter().len(), 0);
    let none = preimage_of(&typed_lamp());
    let empty = &none[..none.len() - 2];
    let read = |bytes: &[u8]| verify_cached(hash_preimage(bytes), bytes);
    let mut canonical = empty.to_vec();
    crate::content_hash::encode_modes(&shipped, &mut canonical);
    assert_eq!(read(&canonical).unwrap().modes(), &shipped);
    assert_ne!(hash_preimage(&canonical), hash_preimage(&none));

    let hostile = |modes: &[u8]| read(&[empty, modes].concat());
    let mode = |name: &str, rules: &ModeRules| {
        let name = [&[u8::try_from(name.len()).unwrap()][..], name.as_bytes()].concat();
        [name, postcard::to_stdvec(rules).unwrap()].concat()
    };
    let plain = ModeRules::default();
    let one = [&[1][..], &mode("a:m", &plain)].concat();
    assert!(hostile(&[&one[..], &[1, 0]].concat()).is_ok());
    // The one worlds propose is not there.
    assert!(hostile(&[&one[..], &[1, 1]].concat()).is_err());
    // More modes than there may be, refused at their count.
    assert!(matches!(
        hostile(&[0xff, 0xff, 0x03]),
        Err(SnapshotError::TooMany { what: "modes", .. })
    ));
    let far = ModeRules {
        more_reach: Some(i32::MAX),
        ..ModeRules::default()
    };
    let fast = ModeRules {
        fly: crate::modes::Flight::May,
        max_fly_speed: i8::MAX,
        ..ModeRules::default()
    };
    // The same twice, out of order, no name, a reach and a speed no pack may give.
    for modes in [
        [&[2][..], &mode("a:m", &plain), &mode("a:m", &plain)].concat(),
        [&[2][..], &mode("a:n", &plain), &mode("a:m", &plain)].concat(),
        [&[1][..], &mode("nameless", &plain)].concat(),
        [&[1][..], &mode("a:m", &far)].concat(),
        [&[1][..], &mode("a:m", &fast)].concat(),
    ] {
        assert!(matches!(
            hostile(&[&modes[..], &[0]].concat()),
            Err(SnapshotError::InvalidModes(_))
        ));
    }
}

/// What a screen asks of players travels with it, and a server's is held to what a pack could say.
#[test]
fn a_screens_inputs_go_through_the_snapshot_and_hostile_ones_are_refused() {
    use crate::screens::{
        ConfirmDef, InputDef, InputKind, ListDef, ScreenDef, ValueDef, ValueKind,
    };

    let none = preimage_of(&typed_lamp());
    // After the screens: the two of the skies, the gauges' count, the four of the recipes and the two of the modes.
    let (before, after) = none.split_at(none.len() - 10);
    let read = |screens: &[u8]| {
        let bytes = [before, screens, &after[1..]].concat();
        verify_cached(hash_preimage(&bytes), &bytes)
    };
    let screen = ScreenDef {
        actions: vec!["go".to_owned()],
        inputs: vec![
            InputDef {
                name: "way".to_owned(),
                kind: InputKind::Choice {
                    options: vec!["a".to_owned(), "b".to_owned()],
                    start: Some("b".to_owned()),
                },
                reasons: vec!["shut".to_owned()],
            },
            InputDef {
                name: "place".to_owned(),
                kind: InputKind::Row {
                    of: "places".to_owned(),
                },
                reasons: Vec::new(),
            },
        ],
        confirms: vec![ConfirmDef {
            action: "go".to_owned(),
            of: vec!["way".to_owned(), "place".to_owned()],
        }],
        lists: vec![ListDef {
            name: "places".to_owned(),
            columns: vec![
                ValueDef {
                    name: "far".to_owned(),
                    kind: ValueKind::Number { min: 0, max: 9 },
                },
                ValueDef {
                    name: "says".to_owned(),
                    kind: ValueKind::Text { max_length: 64 },
                },
            ],
            reasons: vec!["full".to_owned()],
            search: vec!["says".to_owned()],
            orders: vec!["says".to_owned(), "far".to_owned()],
        }],
        ..ScreenDef::default()
    };
    let screens = ScreenDefs::new([("a:s".to_owned(), screen)].into());
    let mut canonical = Vec::new();
    crate::content_hash::encode_screens(&screens, &mut canonical);
    assert_eq!(read(&canonical).unwrap().screens(), &screens);

    // One screen, without slot nor value, with the action `go`.
    let with = |rest: &[u8]| {
        read(
            &[
                &[1_u8, 3, b'a', b':', b's', 0, 0, 1, 2, b'g', b'o'][..],
                rest,
            ]
            .concat(),
        )
    };
    // One input, no reason, no confirmation, no list.
    let way = |kind: &[u8]| [&[1_u8, 3, b'w', b'a', b'y'][..], kind, &[0, 0, 0]].concat();
    let two = way(&[0, 2, 1, b'a', 1, b'b', 0]);
    assert!(with(&two).is_ok(), "no confirmation");
    for refused in [
        // Another kind, one option, a start that is none of them, more options than there may be.
        way(&[2, 2, 1, b'a', 1, b'b', 0]),
        way(&[0, 1, 1, b'a', 0]),
        way(&[0, 2, 1, b'a', 1, b'b', 1, 1, b'c']),
        way(&[0, 33]),
        // More inputs than there may be.
        vec![17],
        // A row of a list there is not.
        way(&[1, 1, b'l']),
    ] {
        assert!(with(&refused).is_err(), "{refused:?}");
    }
    // Commits to nothing.
    let inputs = two.split_at(two.len() - 2).0;
    assert!(with(&[inputs, &[1, 2, b'g', b'o', 0, 0]].concat()).is_err());

    // No input nor confirmation, one list: its name, its columns, no reason, nothing searched, one order.
    let list = |columns: &[u8]| [&[0_u8, 0, 1, 1, b'l'][..], columns, &[0, 0, 0]].concat();
    assert!(
        with(&list(&[1, 1, b'c', 1])).is_ok(),
        "one column, yes or no"
    );
    for refused in [
        // No column, more of them than there may be, one that a row has already, a text too long.
        list(&[0]),
        list(&[&[9][..], &[1, b'c', 1].repeat(9)].concat()),
        list(&[1, 3, b'w', b'h', b'y', 1]),
        list(&[1, 1, b'c', 2, 65]),
        // A flag searched, a column there is not, the same order twice, more of them than there may be.
        [
            &[0_u8, 0, 1, 1, b'l', 1, 1, b'c', 1, 0][..],
            &[1, 1, b'c', 0],
        ]
        .concat(),
        [
            &[0_u8, 0, 1, 1, b'l', 1, 1, b'c', 1, 0][..],
            &[0, 1, 1, b'd'],
        ]
        .concat(),
        [
            &[0_u8, 0, 1, 1, b'l', 1, 1, b'c', 1, 0][..],
            &[0, 2, 1, b'c', 1, b'c'],
        ]
        .concat(),
        [&[0_u8, 0, 1, 1, b'l', 1, 1, b'c', 1, 0][..], &[0, 9]].concat(),
        // More lists than there may be.
        vec![0, 0, 5],
    ] {
        assert!(with(&refused).is_err(), "{refused:?}");
    }
}
