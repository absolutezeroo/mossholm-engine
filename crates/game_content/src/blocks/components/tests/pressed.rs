//! Blocks a player changes: `swing` and `interact`.

use super::*;

const GATE: &str = r#"(
    color: (1, 2, 3),
    properties: { "open": enum(["closed", "front", "back"]) },
    components: [orientable(family: horizontal), swing(property: "open")],
)"#;

/// ADR 0041: `swing` names an enum of three values; an interact opens a closed gate away from
/// the player and closes an open one, the facing untouched; the swing goes through the
/// snapshot.
#[test]
fn a_swing_opens_away_from_the_player_and_closes() {
    let registry = crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            ("gate.ron", GATE),
        ],
    )
    .unwrap();
    let id = |key: &str| registry.id_of(key).unwrap();
    let closed = id("mossholm:gate[facing=east,open=closed]");
    assert_eq!(registry.front_face(closed), Some(game_voxel::Face::PosX));
    assert_eq!(
        registry.swung(closed, true),
        Some(id("mossholm:gate[facing=east,open=back]")),
        "a player in front opens it toward the back"
    );
    assert_eq!(
        registry.swung(closed, false),
        Some(id("mossholm:gate[facing=east,open=front]"))
    );
    for open in ["front", "back"] {
        let state = id(&format!("mossholm:gate[facing=east,open={open}]"));
        assert_eq!(registry.swung(state, true), Some(closed));
        assert_eq!(registry.swung(state, false), Some(closed));
    }
    assert_eq!(registry.swung(game_voxel::BlockId::AIR, true), None);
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
}

/// A `swing` without a horizontal facing, naming an undeclared property, or a property that is
/// not three values, is refused at its line.
#[test]
fn a_swing_is_refused_where_it_cannot_work() {
    let refused = |src: &str| {
        let result = crate::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("gate.ron", src),
            ],
        );
        match result {
            Err(crate::LoadError::Invalid(errors)) => errors.iter().any(|e| {
                matches!(e, ContentError::Component { at, message, .. }
                    if at == "swing" || message.starts_with("`swing` needs"))
            }),
            other => panic!("expected content errors, got {other:?}"),
        }
    };
    assert!(refused(
        &GATE.replace("orientable(family: horizontal), ", "")
    ));
    assert!(refused(&GATE.replace(
        r#"swing(property: "open")"#,
        r#"swing(property: "shut")"#
    )));
    assert!(refused(
        &GATE.replace(r#"enum(["closed", "front", "back"])"#, "bool")
    ));
}

/// A block of two properties, a lamp and a dial, pressed as `interact` says.
fn pressed_block(interact: &str) -> Result<game_voxel::BlockRegistry, String> {
    let source = format!(
        r#"(color: (1, 2, 3), properties: {{ "lit": bool, "mode": enum(["low", "mid", "high"]) }},
            components: [orientable(family: horizontal), {interact}])"#
    );
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("dial.ron", source.as_str()),
    ];
    crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files)
        .map_err(|error| error.to_string())
}

/// ADR 0041's amendment: each action writes one property and keeps the others, from the values
/// it answers and on the faces it names, turned with the block; all of it reaches a client.
#[test]
fn a_press_changes_one_property() {
    use game_voxel::{Face, interact::SneakPress};
    // From each mode, unlit and facing east, what a press on the top makes of the block.
    let after = |interact: &str| {
        let registry = pressed_block(interact).unwrap();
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
        let client =
            crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed)
                .unwrap();
        assert_eq!(client.registry(), &registry.without_aliases());
        ["low", "mid", "high"].map(|mode| {
            let key = format!("mossholm:dial[facing=east,lit=false,mode={mode}]");
            let id = registry.id_of(&key).unwrap();
            registry.pressed(id, Face::PosY).map(|new| {
                registry
                    .state_key(new)
                    .unwrap()
                    .replace("mossholm:dial", "")
            })
        })
    };
    let state = |lit: bool, mode: &str| Some(format!("[facing=east,lit={lit},mode={mode}]"));
    assert_eq!(
        after(r#"interact(property: "lit", action: toggle)"#),
        [state(true, "low"), state(true, "mid"), state(true, "high")]
    );
    let mode = |action: &str| after(&format!(r#"interact(property: "mode", action: {action})"#));
    let to = |mode: &str| state(false, mode);
    assert_eq!(mode("cycle()"), [to("mid"), to("high"), to("low")]);
    assert_eq!(mode("cycle(wraps: false)"), [to("mid"), to("high"), None]);
    assert_eq!(
        mode(r#"cycle(values: ["high", "low"])"#),
        [to("high"), None, to("low")]
    );
    assert_eq!(mode(r#"set(value: "mid")"#), [to("mid"), None, to("mid")]);
    assert_eq!(
        mode(r#"set(value: "mid", from: ["high"])"#),
        [None, None, to("mid")]
    );

    let registry = pressed_block(
        r#"interact(property: "lit", action: toggle, faces: [front, up], sneaking: required)"#,
    )
    .unwrap();
    let east = registry
        .id_of("mossholm:dial[facing=east,lit=false,mode=low]")
        .unwrap();
    let answering = Face::ALL.map(|face| registry.pressed(east, face).is_some());
    let expected = Face::ALL.map(|face| matches!(face, Face::PosX | Face::PosY));
    assert_eq!(answering, expected, "its front is east");
    let interact = registry.interact_on(east, Face::PosY).unwrap();
    assert_eq!(interact.sneaking, SneakPress::Required);
}

/// A press that goes back by itself: a `toggle` then answers at rest only, the other actions as
/// they did; the client's table says so, and the time is the server's alone, in neither the
/// registry nor its hash.
#[test]
fn a_press_that_goes_back_answers_at_rest_only() {
    use game_voxel::Face;
    let answers = |interact: &str, property: &str, values: &[&str]| -> Vec<bool> {
        let registry = pressed_block(interact).unwrap();
        let default = registry.default_state(registry.type_of("mossholm:dial").unwrap());
        let property = registry
            .property_id(registry.type_of("mossholm:dial").unwrap(), property)
            .unwrap();
        (0..values.len())
            .map(|value| {
                let id = registry
                    .with_property(default.unwrap(), property, u16::try_from(value).unwrap())
                    .unwrap();
                registry.pressed(id, Face::PosY).is_some()
            })
            .collect()
    };
    let lit = |revert: &str| {
        let interact = format!(r#"interact(property: "lit", action: toggle, revert: {revert})"#);
        answers(&interact, "lit", &["false", "true"])
    };
    assert_eq!(lit("(after_ms: 500)"), [true, false]);
    assert_eq!(lit(r#"(after_ms: 500, to: "true")"#), [false, true]);
    let mode = |action: &str| {
        let interact = format!(
            r#"interact(property: "mode", action: {action}, revert: (after_ms: 500, to: "low"))"#
        );
        answers(&interact, "mode", &["low", "mid", "high"])
    };
    assert_eq!(mode("cycle()"), [true, true, true]);
    assert_eq!(mode(r#"set(value: "high")"#), [true, true, false]);

    let hash = |after: u32| {
        let interact =
            format!(r#"interact(property: "lit", action: toggle, revert: (after_ms: {after}))"#);
        crate::content_hash(
            &pressed_block(&interact).unwrap(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
    };
    assert_eq!(hash(500), hash(5000));
}

/// An `interact` that could not work is refused at its line, saying why.
#[test]
fn a_press_is_refused_where_it_cannot_work() {
    for (interact, why) in [
        (
            r#"property: "open", action: toggle"#,
            "no property declared",
        ),
        (
            r#"property: "facing", action: cycle()"#,
            "no property declared",
        ),
        (r#"property: "mode", action: toggle"#, "to be a `bool`"),
        (
            r#"property: "mode", action: set(value: "off")"#,
            "no value of `mode`",
        ),
        (
            r#"property: "mode", action: cycle(values: ["low"])"#,
            "two values",
        ),
        (
            r#"property: "mode", action: cycle(values: ["low", "low"])"#,
            "twice",
        ),
        (
            r#"property: "mode", action: set(value: "low", from: ["low"])"#,
            "from itself",
        ),
        (r#"property: "lit", action: toggle, faces: []"#, "no face"),
        (
            r#"property: "lit", action: toggle, revert: (after_ms: 99)"#,
            "out of 100 to 86400000",
        ),
        (
            r#"property: "lit", action: toggle, revert: (after_ms: 86400001)"#,
            "out of 100 to 86400000",
        ),
        (
            r#"property: "lit", action: toggle, revert: (after_ms: 500, to: "on")"#,
            "no value of `lit`",
        ),
        (
            r#"property: "mode", action: set(value: "low"), revert: (after_ms: 500)"#,
            "goes back to `low`, which is what `set` writes",
        ),
        (
            r#"property: "mode", action: set(value: "mid", from: ["low"]), revert: (after_ms: 500, to: "high")"#,
            "goes back to `high`, from which a press does nothing",
        ),
        (
            r#"property: "mode", action: cycle(values: ["mid", "high"]), revert: (after_ms: 500)"#,
            "goes back to `low`, from which a press does nothing",
        ),
        (
            r#"property: "lit", action: toggle, faces: [up, up]"#,
            "twice",
        ),
    ] {
        let error = pressed_block(&format!("interact({interact})")).unwrap_err();
        assert!(error.contains(why), "{interact}: {error}");
    }
    let both = r#"interact(property: "lit", action: toggle), swing(property: "mode")"#;
    let error = pressed_block(both).unwrap_err();
    assert!(error.contains("one press makes one transition"), "{error}");
}

/// `use` answers to a press and changes nothing: it goes through the snapshot, and names no
/// property and no revert.
#[test]
fn a_use_is_a_press_that_changes_nothing() {
    let load = |component: &str| {
        let block = format!(
            r#"(color: (1, 2, 3), properties: {{ "on": bool }}, components: [{component}])"#
        );
        crate::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, color: (0, 0, 0))"),
                ("shop.ron", &block),
            ],
        )
    };
    let registry = load("interact(action: use)").unwrap();
    let id = registry.id_of("mossholm:shop[on=false]").unwrap();
    assert_eq!(registry.pressed(id, game_voxel::Face::PosY), Some(id));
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
    assert!(load(r#"interact(action: use, property: "on")"#).is_err());
    assert!(load("interact(action: use, revert: (after_ms: 500))").is_err());
}
