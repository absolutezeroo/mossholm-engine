//! Light a state gives, takes and caps, and blocks with holes.

use super::*;

/// ADR 0042: a block glows per state: a furnace lit through its permutation emits its light
/// tinted by its colour, unlit it emits nothing, and a plain `light` is white.
#[test]
fn a_lit_state_glows_through_its_permutation() {
    let registry = crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "furnace.ron",
                r#"(color: (1, 1, 1), properties: { "lit": bool },
                    permutations: [(when: { "lit": true },
                        components: [light(level: 13, color: (255, 170, 90))])])"#,
            ),
            (
                "lantern.ron",
                "(color: (1, 1, 1), components: [light(level: 15)])",
            ),
        ],
    )
    .unwrap();
    let emits = |key: &str| registry.emission(registry.id_of(key).unwrap()).channels();
    // 13 × 170 / 255 = 8.67 and 13 × 90 / 255 = 4.59, each rounded.
    assert_eq!(emits("mossholm:furnace[lit=true]"), [13, 9, 5]);
    assert_eq!(emits("mossholm:furnace[lit=false]"), [0, 0, 0]);
    assert_eq!(emits("mossholm:lantern"), [15, 15, 15]);
    assert_eq!(emits("mossholm:air"), [0, 0, 0]);
}

/// ADR 0042: a level past 15 is refused at the component's line, in the root list as in a
/// permutation.
#[test]
fn a_light_past_fifteen_is_refused_at_its_line() {
    for src in [
        "(color: (1, 1, 1),\n components: [light(level: 16)])",
        "(color: (1, 1, 1), properties: { \"lit\": bool },\n permutations: [(when: { \"lit\": true }, components: [light(level: 200)])])",
    ] {
        let result = crate::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("lamp.ron", src),
            ],
        );
        match result {
            Err(LoadError::Invalid(errors)) => assert!(
                errors.iter().any(|e| matches!(
                    e,
                    ContentError::Component { at, line: 2, message, .. }
                        if at.ends_with("components[0]") && message.contains("past 15")
                )),
                "{errors:?}"
            ),
            other => panic!("expected content errors, got {other:?}"),
        }
    }
}

/// ADR 0042: a permutation's `light(level: 0)` turns a root light off for its states; a type
/// all of whose states end dark keeps no light at all.
#[test]
fn a_permutation_turns_a_root_light_off() {
    let registry = crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "lantern.ron",
                r#"(color: (1, 1, 1), properties: { "lit": bool }, components: [light(level: 15)],
                    permutations: [(when: { "lit": false }, components: [light(level: 0)])])"#,
            ),
            (
                "dead_lamp.ron",
                r#"(color: (1, 1, 1), properties: { "lit": bool }, components: [light(level: 0)])"#,
            ),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    assert_eq!(
        registry
            .emission(id("mossholm:lantern[lit=true]"))
            .channels(),
        [15; 3]
    );
    assert_eq!(
        registry
            .emission(id("mossholm:lantern[lit=false]"))
            .channels(),
        [0; 3]
    );
    let dead = registry
        .block_type(id("mossholm:dead_lamp[lit=true]"))
        .unwrap();
    assert!(registry.type_light(dead).is_empty());
}

/// ADR 0042 amendment of 2026-12-23: `dampens` is each state's, its `level` for the channels
/// that name none of their own, a permutation replacing the root's whole; one that takes nothing,
/// or a level past 15, is refused at its line.
#[test]
fn a_block_dampens_each_channel_of_light() {
    let registry = load(&[
        block(
            "shade",
            r#"(color: (1, 1, 1), opaque: false, properties: { "shut": bool },
                components: [dampens(level: 2, red: 0)],
                permutations: [(when: { "shut": true }, components: [dampens(blue: 15)])])"#,
        ),
        block(
            "veil",
            "(color: (1, 1, 1), components: [dampens(level: 0)])",
        ),
    ])
    .unwrap();
    let taken = |key: &str| registry.dampening(registry.id_of(key).unwrap()).channels();
    assert_eq!(taken("mossholm:shade[shut=false]"), [0, 2, 2]);
    assert_eq!(taken("mossholm:shade[shut=true]"), [0, 0, 15]);
    assert_eq!(taken("mossholm:air"), [0; 3]);
    let veil = registry.type_of("mossholm:veil").unwrap();
    assert!(registry.type_dampening(veil).is_empty());

    for (component, message) in [
        ("dampens()", "`dampens` takes nothing"),
        ("dampens(level: 16)", "level: 16 is past 15"),
        ("dampens(level: 1, green: 200)", "green: 200 is past 15"),
    ] {
        let src = format!("(color: (1, 1, 1),\n components: [{component}])");
        let found = errors(&[block("bad", &src)]);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_has(&found, "bad.ron:2:15: ");
        assert_has(&found, message);
    }
}

/// ADR 0042 amendment of 2026-12-20: `sky_cap` caps the sky entering every state of its type;
/// a level outside 1 to 14 is refused at its line.
#[test]
fn a_sky_cap_is_read_per_type_and_bounded() {
    let registry = crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "leaves.ron",
                "(color: (1, 1, 1), opaque: false, components: [sky_cap(level: 11)])",
            ),
        ],
    )
    .unwrap();
    assert_eq!(
        registry.sky_cap(registry.id_of("mossholm:leaves").unwrap()),
        11
    );
    assert_eq!(registry.sky_cap(game_voxel::BlockId::AIR), 15);
    for level in [0, 15] {
        let src = format!("(color: (1, 1, 1),\n components: [sky_cap(level: {level})])");
        let result = crate::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("leaves.ron", &src),
            ],
        );
        match result {
            Err(LoadError::Invalid(errors)) => assert!(
                errors.iter().any(|e| matches!(
                    e,
                    ContentError::Component { line: 2, message, .. }
                        if message.contains("sky cap")
                )),
                "{errors:?}"
            ),
            other => panic!("expected content errors for {level}, got {other:?}"),
        }
    }
}

/// ADR 0022 stage D: `render: cutout` puts every state of the block in the cutout bucket
/// (`BlockFlags::CUTOUT`, through the snapshot as through the content), and a cutout block
/// declared opaque is refused.
#[test]
fn a_cutout_block_is_flagged_and_never_opaque() {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        (
            "leaves.ron",
            r#"(color: (1, 1, 1), opaque: false, render: cutout,
                properties: { "persistent": bool })"#,
        ),
    ];
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    for key in [
        "mossholm:leaves[persistent=false]",
        "mossholm:leaves[persistent=true]",
    ] {
        assert!(
            registry
                .flags(registry.id_of(key).unwrap())
                .contains(game_voxel::BlockFlags::CUTOUT),
            "{key}"
        );
    }
    assert!(
        !registry
            .flags(game_voxel::BlockId::AIR)
            .contains(game_voxel::BlockFlags::CUTOUT)
    );
    let built = crate::snapshot::build_snapshot(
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
    let verified =
        crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed)
            .unwrap();
    assert_eq!(verified.registry(), &registry.without_aliases());
    let opaque = crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("leaves.ron", "(color: (1, 1, 1), render: cutout)"),
        ],
    );
    match opaque {
        Err(LoadError::Invalid(errors)) => assert!(
            errors
                .iter()
                .any(|e| matches!(e, ContentError::InFile { error, .. }
                    if **error == ContentError::OpaqueCutout("mossholm:leaves".into()))),
            "{errors:?}"
        ),
        other => panic!("expected the opaque cutout refused, got {other:?}"),
    }
}
