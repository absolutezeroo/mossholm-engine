//! The rest of a type's data and the block tags: through the snapshot, bounded and checked.

use super::*;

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
    // The game's own plants name others.
    let mut tags = server.tag_defs().iter();
    let tag = tags.find(|tag| tag.name == "mossholm_survival:stone");
    // The game's blocks whose file joins it, sorted, whichever walls the game has.
    let mut joined: Vec<String> = (crate::test_support::GAME_BLOCK_FILES.iter())
        .filter(|(_, src)| src.contains(r#"tags: ["mossholm_survival:stone""#))
        .filter_map(|(file, _)| Some(format!("mossholm_survival:{}", file.strip_suffix(".ron")?)))
        .collect();
    assert!(joined.contains(&"mossholm_survival:stone_wall".to_owned()));
    joined.push("mossholm_survival:boulder".to_owned());
    joined.sort();
    assert_eq!(tag.unwrap().members, joined);
    let flower = server.id_of("mossholm_survival:flower").unwrap();
    let boulder = server.id_of("mossholm_survival:boulder").unwrap();
    let stone = server.id_of("mossholm_survival:stone").unwrap();
    assert!(server.stands_on(flower, boulder));
    assert!(!server.stands_on(flower, stone), "stone is not in the tag");
    let built = snapshot_of(server).unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.registry(), &server.without_aliases());
    assert_eq!(verified.registry().tag_defs(), server.tag_defs());
}

/// The tag table's bounds: a member past the types and more memberships than ids are refused
/// while decoding, before anything is allocated from them.
#[test]
fn a_tag_table_past_its_bounds_is_refused() {
    let canonical = preimage_of(&typed_lamp());
    // No block tag, no item type, a bare hand that strikes nobody, nothing that flies, nothing that stacks may carry, no body nor one players have, no screen, no sky nor one
    // worlds have, no gauge, no kind of place, no recipe, no block worked, no fluid poured, no mode nor one worlds propose: a table takes the
    // first one's place.
    let ends_without_tags = canonical.ends_with(&[0; 17]);
    assert!(ends_without_tags);
    let with = |table: &[u8]| {
        let mut bytes = canonical[..canonical.len() - 17].to_vec();
        bytes.extend_from_slice(table);
        bytes.extend_from_slice(&[0; 16]);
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

/// A branching type goes through the snapshot (an option, `solid_from`,
/// then one radius per state, pinned here), and a hostile one is refused: a radius out of 1 to
/// 8, a count other than its states', a `solid_from` out of 1 to 9 (by the registry), more
/// radii than states (by the decoder), a bad option tag.
#[test]
fn a_branching_type_goes_through_the_snapshot_and_a_hostile_one_is_refused() {
    let registry = crate::blocks::load_engine_pack(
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
    let built = snapshot_of(&registry).unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.registry(), &registry.without_aliases());
    let thin = verified
        .registry()
        .id_of("mossholm:vine[radius=2]")
        .unwrap();
    assert_eq!(verified.registry().branch(thin), Some((2, 3)));
    let preimage = preimage_of(&registry);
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
                game_voxel::registry::RegistryError::Type(
                    game_voxel::registry::TypeError::BadBranching(_)
                )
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
    let sliding = game_voxel::surface::Surface {
        slip: 980,
        ..game_voxel::surface::Surface::DEFAULT
    };
    let moving = game_voxel::motion::Motion {
        drag: Some(game_voxel::motion::Drag {
            speed: 200,
            fall: 1000,
            jump: 0,
            sprint: false,
            ..game_voxel::motion::Drag::NONE
        }),
        carry: Some(game_voxel::motion::Carry {
            toward: game_voxel::Face::NegZ,
            speed: 2000,
            walking: true,
            sneaking: false,
        }),
        lift: Some(game_voxel::motion::Lift {
            toward: game_voxel::Face::PosY,
            speed: 5000,
            time_ms: 500,
            reach: 3,
            fades: true,
            floats: false,
            sneaking: true,
        }),
        field: Some(game_voxel::motion::Field {
            repels: false,
            reach: 6,
            strength: 8000,
            fades: true,
            max_speed: 4000,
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
                surface: vec![game_voxel::surface::Surface::DEFAULT, sliding],
                climb: vec![None, Some(game_voxel::surface::Climb::DEFAULT)],
                motion: vec![game_voxel::motion::Motion::NONE, moving],
                ..BlockTypeDef::default()
            },
        ],
    )
    .unwrap();
    let wet = registry.id_of("core:floor[wet=true]").unwrap();
    assert_eq!(registry.surface(wet), sliding);
    let built = snapshot_of(&registry).unwrap();
    let verified = verify_snapshot(built.hash, built.preimage_len, &built.compressed).unwrap();
    assert_eq!(verified.registry().surface(wet), sliding);
    assert_eq!(verified.registry(), &registry.without_aliases());

    assert_eq!(verified.registry().motion(wet), moving);
    assert_eq!(
        verified.registry().climb(wet),
        Some(game_voxel::surface::Climb::DEFAULT)
    );

    // The list: a count of 2, then (600, 1000, 1000, 0) and (980, 1000, 1000, 0) as varints
    // and a byte, each with no sneaking bounce, no cap and sprinting.
    let preimage = preimage_of(&registry);
    let list = [
        2, 0xD8, 0x04, 0xE8, 0x07, 0xE8, 0x07, 0, 0, 0xFF, 0xFF, 0x03, 1, 0xD4, 0x07, 0xE8, 0x07,
        0xE8, 0x07, 0, 0, 0xFF, 0xFF, 0x03, 1,
        // Then the climbs: a count of 2, none, then 2350, 3000, 3000, 0, by pushing, by jumping.
        2, 0, 1, 0xAE, 0x12, 0xB8, 0x17, 0xB8, 0x17, 0, 1, 1,
        // Then the motions: a count of 2, no part, then a drag (200, 1000, 60000, 0, no sprint,
        // sneaking), a carry (-Z, 2000, walking, not sneaking), a lift (+Y, 5000, 500 ms, 3
        // cells, fading, not floating, sneaking) and a field (drawing, 6 blocks, 8000, fading, 4000).
        2, 0, 0, 0, 0, 1, 0xC8, 0x01, 0xE8, 0x07, 0xE0, 0xD4, 0x03, 0, 0, 1, 1, 4, 0xD0, 0x0F, 1, 0,
        1, 3, 0x88, 0x27, 0xF4, 0x03, 3, 1, 0, 1, 1, 0, 6, 0xC0, 0x3E, 1, 0xA0, 0x1F,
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
            game_voxel::registry::TypeError::BadSurface(_)
        )))
    ));
    // One surface for two states, the rest of the bytes in place: the registry's count rule.
    let mut short = preimage.clone();
    short[at] = 1;
    short.drain(at + 13..at + 25);
    assert!(matches!(
        refused(&short),
        Err(SnapshotError::InvalidRegistry(RegistryError::Type(
            game_voxel::registry::TypeError::BadSurface(_)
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
            game_voxel::registry::TypeError::BadClimb(_)
        )))
    ));
    // A carry upwards: the registry's rule. A direction that is no face: not readable.
    for (face, readable) in [(3, true), (6, false)] {
        let mut turned = preimage.clone();
        let carry = at + 54;
        assert_eq!(turned[carry], 4);
        turned[carry] = face;
        let error = refused(&turned).unwrap_err();
        assert_eq!(
            matches!(
                error,
                SnapshotError::InvalidRegistry(RegistryError::Type(
                    game_voxel::registry::TypeError::BadMotion(_)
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
    let registry = crate::blocks::load_engine_pack(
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
    let preimage = preimage_of(&registry);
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
    // The count is a varint: 127, and 127 times 128 more.
    let mut many = preimage.clone();
    many[at + 2..at + 4].copy_from_slice(&[0xff, 0x7f]);
    assert!(matches!(
        verify_cached(hash_preimage(&many), &many).unwrap_err(),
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
                    game_voxel::registry::TypeError::BadInteract(_)
                ))
            ),
            "{offset}: {byte}"
        );
    }
}

/// ADR 0033's amendment of 2026-12-23: what a type leaves in its place crosses the snapshot; a
/// hostile server's is refused at its byte, or by the registry when it names no other block.
#[test]
fn what_a_type_leaves_is_bounded_and_checked() {
    let registry = crate::blocks::load_engine_pack(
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
    let preimage = preimage_of(&registry);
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
            .left_by(id("mossholm:whole"), game_voxel::registry::Loss::Broken),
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
    let registry = crate::blocks::load_engine_pack(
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
    let preimage = preimage_of(&registry);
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
                    game_voxel::registry::TypeError::BadMultiCell(_)
                ))
            ),
            "{offset} {byte}"
        );
    }
}

/// Where wires go is sent for each state; a side that is none, one state too few and a tag that is none
/// are refused.
#[test]
fn a_part_in_signals_is_bounded_and_checked() {
    let wire = r#"(color: (1, 1, 1), opaque: false, properties: { "power": int(0, 15) }, components: [
        signal(carries: (shows: "power", climbs: true, points: true))])"#;
    let registry = crate::blocks::load_engine_pack(
        crate::test_support::ENGINE_DIR,
        crate::test_support::ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("wire.ron", wire),
        ],
    )
    .unwrap();
    let canonical = preimage_of(&registry);
    let verified = verify_cached(hash_preimage(&canonical), &canonical).unwrap();
    let signal = |registry: &BlockRegistry| {
        let wire = registry.type_of("mossholm:wire").unwrap();
        registry.type_signal(wire).cloned()
    };
    assert_eq!(signal(verified.registry()), signal(&registry));
    // There, sixteen states joined by all six sides, conducting nothing, pointing and climbing, on the
    // ground in each.
    let mut part = vec![1, 16];
    part.extend([0x3f; 16]);
    part.extend([0, 1, 1, 0]);
    let at = canonical
        .windows(part.len())
        .position(|window| window == part)
        .unwrap();
    let with = |at: usize, byte: u8| {
        let mut bytes = canonical.clone();
        *bytes.get_mut(at).unwrap() = byte;
        verify_cached(hash_preimage(&bytes), &bytes)
    };
    assert_eq!(with(at, 2).unwrap_err(), SnapshotError::BadOption(2));
    assert!(matches!(
        with(at + 1, 0xff),
        Err(SnapshotError::TooMany {
            what: "states of a signal",
            ..
        })
    ));
    let bad_signal = |refused| {
        matches!(
            refused,
            Err(SnapshotError::InvalidRegistry(RegistryError::Type(
                game_voxel::registry::TypeError::BadSignal(_)
            )))
        )
    };
    assert!(bad_signal(with(at + 2, 0x40)));
    let mut fewer = canonical.clone();
    *fewer.get_mut(at + 1).unwrap() = 15;
    fewer.remove(at + 2);
    assert!(bad_signal(verify_cached(hash_preimage(&fewer), &fewer)));
}
