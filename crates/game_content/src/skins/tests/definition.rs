//! The definition's own rules: nodes, shapes, channels, ramps, palettes, categories, parts and the
//! default look.

use super::{errors_after, fixture_src, grey_ramp, ramp};
use crate::ContentError;
use crate::skins::*;

#[test]
fn a_syntax_error_or_an_unknown_field_names_its_line() {
    let src = fixture_src().replace("overlays:", "overlay:");
    let Err(LoadError::Character { file, error }) = load_skins("player.ron", &src) else {
        panic!("an unknown field must be refused");
    };
    assert_eq!(file, "player.ron");
    assert_eq!(error.line, 5);
}

#[test]
fn nodes_must_exist_and_be_unique() {
    let errors = errors_after(|d| d.bones.clear());
    assert_eq!(errors, [ContentError::EmptyTable("bones".into())]);
    let errors = errors_after(|d| d.attach_points.push("head".into()));
    assert_eq!(
        errors,
        [ContentError::DuplicateId {
            at: "attach_points".into(),
            name: "head".into()
        }]
    );
}

/// A character says what its bones are for, whatever it calls them, and only what it has.
#[test]
fn the_anatomy_names_listed_bones() {
    assert_eq!(super::fixture().anatomy, Anatomy::default());
    let said = |anatomy: &str| {
        let anatomy = format!("anatomy: {anatomy},\n    shapes:");
        load_skins(
            "player.ron",
            &fixture_src().replacen("shapes:", &anatomy, 1),
        )
    };
    let def = said(r#"(core: ["root"], head: "head", right_arm: ["body"], hand: "item_r")"#);
    let anatomy = def.unwrap().anatomy;
    assert_eq!(anatomy.head.as_deref(), Some("head"));
    assert_eq!((anatomy.torso, anatomy.left_arm), (None, Vec::new()));
    for (wrong, field, name) in [
        (r#"(core: ["root", "tail"])"#, "core", "tail"),
        (r#"(torso: "hair_tail")"#, "torso", "hair_tail"),
        (r#"(head: "head_slot")"#, "head", "head_slot"),
        (r#"(right_arm: ["wing"])"#, "right_arm", "wing"),
        (
            r#"(right_arm: ["body"], left_arm: ["body"])"#,
            "left_arm",
            "body",
        ),
        (r#"(hand: "item_l")"#, "hand", "item_l"),
    ] {
        let error = said(wrong).unwrap_err().to_string();
        let at = format!("anatomy.{field}");
        assert!(
            error.contains(&at) && error.contains(name),
            "{wrong}: {error}"
        );
    }
}

#[test]
fn shapes_need_a_confined_model_a_bounded_layout_and_unique_overlays() {
    let errors = errors_after(|d| {
        let slim = d.shapes.get_mut("slim").unwrap();
        slim.model = "../secret.glb".into();
        slim.layout = (0, 257);
        slim.overlays.push("hair_overlay".into());
    });
    assert_eq!(
        errors,
        [
            ContentError::InvalidPath {
                at: "shapes.slim.model".into(),
                path: "../secret.glb".into()
            },
            ContentError::OutOfRange {
                at: "shapes.slim.layout".into(),
                expected: "sides from 1 to 256 texels"
            },
            ContentError::DuplicateId {
                at: "shapes.slim.overlays".into(),
                name: "hair_overlay".into()
            },
        ]
    );
    for (w, h) in [(1, 1), (256, 256)] {
        assert!(
            errors_after(|d| d.shapes.get_mut("slim").unwrap().layout = (w, h)).is_empty(),
            "{w}x{h} is in range"
        );
    }
    let errors = errors_after(|d| d.shapes.clear());
    assert!(errors.contains(&ContentError::EmptyTable("shapes".into())));
}

#[test]
fn channels_are_bounded_unique_and_distinct_from_fixed_ramps() {
    let errors = errors_after(|d| d.channels.push("skin".into()));
    assert!(errors.contains(&ContentError::DuplicateId {
        at: "channels".into(),
        name: "skin".into()
    }));

    let errors = errors_after(|d| {
        for i in 0..15 {
            let name = format!("c{i}");
            d.palettes.insert(name.clone(), vec![grey_ramp()]);
            d.defaults.colors.insert(name.clone(), 0);
            d.channels.push(name);
        }
    });
    assert_eq!(
        errors,
        [
            ContentError::OutOfRange {
                at: "channels".into(),
                expected: "at most 16 channels"
            },
            ContentError::InvalidLook {
                at: "defaults".into(),
                error: LookError::TooManyColors(17)
            }
        ]
    );
    let at_cap = errors_after(|d| {
        for i in 0..14 {
            let name = format!("c{i}");
            d.palettes.insert(name.clone(), vec![grey_ramp()]);
            d.defaults.colors.insert(name.clone(), 0);
            d.channels.push(name);
        }
    });
    assert!(at_cap.is_empty(), "16 channels are allowed: {at_cap:?}");

    let errors = errors_after(|d| {
        d.fixed.insert("hair".into(), grey_ramp());
    });
    assert_eq!(
        errors,
        [ContentError::DuplicateId {
            at: "fixed".into(),
            name: "hair".into()
        }]
    );

    let errors = errors_after(|d| {
        for i in 0..254 {
            d.fixed.insert(format!("f{i:03}"), grey_ramp());
        }
    });
    assert_eq!(
        errors,
        [ContentError::OutOfRange {
            at: "fixed".into(),
            expected: "at most 256 channels and fixed ramps together"
        }]
    );

    let errors = errors_after(|d| d.channels.clear());
    assert!(errors.contains(&ContentError::EmptyTable("channels".into())));
}

#[test]
fn ramps_hold_eight_hex_colours() {
    let errors = errors_after(|d| {
        d.fixed.insert("short".into(), ramp(&["#000000"]));
        d.palettes.get_mut("hair").unwrap()[0][3] = "#ABCDEF".into();
    });
    assert_eq!(
        errors,
        [
            ContentError::OutOfRange {
                at: "fixed.short".into(),
                expected: "exactly 8 colours, dark to light"
            },
            ContentError::InvalidColor {
                at: "palettes.hair[0][3]".into(),
                value: "#ABCDEF".into()
            },
        ]
    );
}

#[test]
fn every_channel_has_a_bounded_palette_and_no_palette_is_stray() {
    let errors = errors_after(|d| {
        d.palettes.remove("hair");
    });
    assert!(errors.contains(&ContentError::MissingEntry {
        at: "palettes".into(),
        name: "hair".into()
    }));

    let errors = errors_after(|d| {
        d.palettes.insert("cloth".into(), vec![grey_ramp()]);
    });
    assert_eq!(
        errors,
        [ContentError::UnknownName {
            at: "palettes.cloth".into(),
            kind: "channel",
            name: "cloth".into()
        }]
    );

    let errors = errors_after(|d| d.palettes.get_mut("hair").unwrap().clear());
    assert!(errors.contains(&ContentError::EmptyTable("palettes.hair".into())));

    let errors = errors_after(|d| *d.palettes.get_mut("hair").unwrap() = vec![grey_ramp(); 257]);
    assert_eq!(
        errors,
        [ContentError::OutOfRange {
            at: "palettes.hair".into(),
            expected: "at most 256 ramps"
        }]
    );
    assert!(
        errors_after(|d| *d.palettes.get_mut("hair").unwrap() = vec![grey_ramp(); 256]).is_empty()
    );
}

#[test]
fn categories_are_unique_and_layers_name_known_ones() {
    let errors = errors_after(|d| d.categories.push("face".into()));
    assert_eq!(
        errors,
        [ContentError::DuplicateId {
            at: "categories".into(),
            name: "face".into()
        }]
    );

    let errors = errors_after(|d| {
        let face = d.layers.get_mut("face/default").unwrap();
        face.category = "eyes".into();
        face.shape = "broad".into();
        face.image = "assets/skins/face.glb".into();
    });
    assert_eq!(
        errors,
        [
            ContentError::UnknownName {
                at: "layers.face/default.category".into(),
                kind: "category",
                name: "eyes".into()
            },
            ContentError::UnknownName {
                at: "layers.face/default.shape".into(),
                kind: "body shape",
                name: "broad".into()
            },
            ContentError::InvalidPath {
                at: "layers.face/default.image".into(),
                path: "assets/skins/face.glb".into()
            },
        ]
    );
}

#[test]
fn a_part_names_its_slot_a_known_node_and_what_it_hides() {
    let errors = errors_after(|d| {
        let hat = d.parts.get_mut("hat/straw").unwrap();
        hat.slot = "Head".into();
        hat.model = "core://hat.glb".into();
        hat.attach = "hat_slot".into();
        hat.hides.push("cape".into());
    });
    assert_eq!(
        errors,
        [
            ContentError::InvalidLookName {
                at: "parts.hat/straw.slot".into(),
                name: "Head".into()
            },
            ContentError::InvalidPath {
                at: "parts.hat/straw.model".into(),
                path: "core://hat.glb".into()
            },
            ContentError::UnknownName {
                at: "parts.hat/straw.attach".into(),
                kind: "bone or attach point",
                name: "hat_slot".into()
            },
            ContentError::UnknownName {
                at: "parts.hat/straw.hides".into(),
                kind: "overlay or category",
                name: "cape".into()
            },
        ]
    );
}

#[test]
fn the_default_look_must_hold() {
    let errors = errors_after(|d| {
        d.defaults.colors.insert("skin".into(), 2);
    });
    assert_eq!(
        errors,
        [ContentError::InvalidLook {
            at: "defaults".into(),
            error: LookError::ColorOutOfRange {
                channel: "skin".into(),
                index: 2
            },
        }]
    );
}
