use super::composite::shade_index;
use super::*;
use crate::ContentError;

/// Eight colours of one grey ramp, dark to light: enough for every ramp of the fixture.
const RAMP: &str =
    r##"["#101010", "#202020", "#303030", "#404040", "#505050", "#606060", "#707070", "#808080"]"##;

fn fixture_src() -> String {
    format!(
        r#"(
    bones: ["root", "body", "head"],
    secondary_bones: ["hair_tail"],
    attach_points: ["head_slot", "item_r"],
    shapes: {{"slim": (model: "models/player/slim.glb", layout: (4, 2), overlays: ["hair_overlay"])}},
    channels: ["skin", "hair"],
    fixed: {{"eye_white": {RAMP}}},
    palettes: {{"skin": [{RAMP}, {RAMP}], "hair": [{RAMP}]}},
    categories: ["base", "face", "hair"],
    layers: {{
        "base/default": (category: "base", shape: "slim", image: "skins/slim/base/default.png"),
        "face/default": (category: "face", shape: "slim", image: "skins/slim/face/default.png"),
        "hair/short": (category: "hair", shape: "slim", image: "skins/slim/hair/short.png"),
    }},
    parts: {{"hat/straw": (model: "models/player/hat/straw.glb", attach: "head_slot", hides: ["hair_overlay", "hair"])}},
    defaults: (shape: "slim", layers: {{"base": "base/default", "hair": "hair/short"}}, colors: {{"skin": 1, "hair": 0}}),
)"#
    )
}

fn fixture() -> SkinsDef {
    load_skins("player.ron", &fixture_src()).unwrap()
}

/// The errors of the fixture after `edit`.
fn errors_after(edit: impl FnOnce(&mut SkinsDef)) -> Vec<ContentError> {
    let mut def = fixture();
    edit(&mut def);
    validate_skins(&def)
}

fn ramp(colors: &[&str]) -> Vec<String> {
    colors.iter().map(|c| (*c).to_owned()).collect()
}

fn grey_ramp() -> Vec<String> {
    fixture().fixed["eye_white"].clone()
}

#[test]
fn the_fixture_loads_and_names_its_parts() {
    let def = fixture();
    assert_eq!(def.shapes["slim"].layout, (4, 2));
    assert_eq!(def.ramp_count(), 3);
    assert_eq!(def.channel_code("skin"), Some(0));
    assert_eq!(def.channel_code("hair"), Some(1));
    assert_eq!(
        def.channel_code("eye_white"),
        Some(2),
        "fixed ramps follow the channels"
    );
    assert_eq!(def.channel_code("cloth_a"), None);
    let layers: Vec<_> = def.look_layers(&def.defaults).collect();
    assert_eq!(
        layers,
        ["base/default", "hair/short"],
        "draw order is category order"
    );
}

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
        [ContentError::OutOfRange {
            at: "channels".into(),
            expected: "at most 16 channels"
        }]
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
        face.image = "skins/face.glb".into();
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
                path: "skins/face.glb".into()
            },
        ]
    );
}

#[test]
fn parts_attach_to_known_nodes_and_hide_known_overlays_or_categories() {
    let errors = errors_after(|d| {
        let hat = d.parts.get_mut("hat/straw").unwrap();
        hat.model = "core://hat.glb".into();
        hat.attach = "hat_slot".into();
        hat.hides.push("cape".into());
    });
    assert_eq!(
        errors,
        [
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

#[test]
fn a_look_is_refused_for_each_broken_rule() {
    let def = fixture();
    let ok = def.defaults.clone();
    assert_eq!(validate_look(&def, &ok), Ok(()));
    let check = |edit: &dyn Fn(&mut Look), expected: LookError| {
        let mut look = ok.clone();
        edit(&mut look);
        assert_eq!(validate_look(&def, &look), Err(expected));
    };
    check(
        &|l| l.shape = "broad".into(),
        LookError::UnknownShape("broad".into()),
    );
    check(
        &|l| {
            l.layers.insert("cape".into(), "hair/short".into());
        },
        LookError::UnknownCategory("cape".into()),
    );
    check(
        &|l| {
            l.layers.insert("face".into(), "face/sad".into());
        },
        LookError::UnknownLayer("face/sad".into()),
    );
    check(
        &|l| {
            l.layers.insert("face".into(), "hair/short".into());
        },
        LookError::WrongCategory {
            layer: "hair/short".into(),
            category: "face".into(),
        },
    );
    check(
        &|l| {
            l.colors.insert("cloth".into(), 0);
        },
        LookError::UnknownChannel("cloth".into()),
    );
    check(
        &|l| {
            l.colors.remove("hair");
        },
        LookError::MissingColor("hair".into()),
    );
    check(
        &|l| {
            l.colors.insert("hair".into(), 1);
        },
        LookError::ColorOutOfRange {
            channel: "hair".into(),
            index: 1,
        },
    );

    let mut wide = def.clone();
    wide.shapes
        .insert("broad".into(), wide.shapes["slim"].clone());
    wide.layers.get_mut("hair/short").unwrap().shape = "broad".into();
    assert_eq!(
        validate_look(&wide, &ok),
        Err(LookError::WrongShape {
            layer: "hair/short".into(),
            shape: "slim".into()
        })
    );
}

#[test]
fn a_look_holds_at_most_eight_layers() {
    let mut def = fixture();
    let mut look = def.defaults.clone();
    for i in 0..9 {
        let category = format!("extra{i}");
        let id = format!("extra{i}/x");
        def.categories.push(category.clone());
        def.layers.insert(
            id.clone(),
            SkinLayer {
                category: category.clone(),
                shape: "slim".into(),
                image: "skins/x.png".into(),
            },
        );
        look.layers.insert(category, id);
    }
    look.layers
        .retain(|category, _| category.starts_with("extra"));
    assert_eq!(validate_look(&def, &look), Err(LookError::TooManyLayers(9)));
    look.layers.remove("extra8");
    assert_eq!(
        validate_look(&def, &look),
        Ok(()),
        "eight layers are allowed"
    );
}

/// RGBA8 texels of a 4 x 2 layer from (shade, channel, covered) triples.
fn image(texels: [(u8, u8, bool); 8]) -> Vec<u8> {
    texels
        .iter()
        .flat_map(|&(shade, channel, covered)| [shade, channel, 0, if covered { 255 } else { 0 }])
        .collect()
}

#[test]
fn layer_pixels_must_fit_the_layout_and_the_encoding() {
    let def = fixture();
    let good = image([
        (0, 0, true),
        (255, 2, true),
        (0, 0, false),
        (0, 9, false),
        (9, 1, true),
        (0, 0, false),
        (0, 0, false),
        (0, 0, false),
    ]);
    let px = |rgba: &[u8], w: u16, h: u16| {
        validate_layer_pixels(
            &def,
            "face/default",
            &LayerPixels {
                width: w,
                height: h,
                rgba,
            },
        )
    };
    assert!(
        px(&good, 4, 2).is_empty(),
        "an uncovered texel's channel is not checked"
    );

    assert_eq!(
        px(&good, 2, 4),
        [ContentError::OutOfRange {
            at: "layers.face/default.image".into(),
            expected: "the size of its shape's layout",
        }]
    );
    assert_eq!(
        px(&good[..28], 4, 2),
        [ContentError::OutOfRange {
            at: "layers.face/default.image".into(),
            expected: "4 bytes (RGBA8) per texel of the image",
        }]
    );

    let mut bad = good.clone();
    bad[4 * 5 + 3] = 128; // texel (1, 1): half covered
    bad[4 * 6 + 2] = 7; // texel (2, 1): blue used
    bad[4 * 7 + 3] = 128; // a second texel of the same rule is not reported again
    bad[4 + 1] = 3; // texel (1, 0): channel code past the 3 ramps
    assert_eq!(
        px(&bad, 4, 2),
        [
            ContentError::OutOfRange {
                at: "layers.face/default.image (1, 0)".into(),
                expected: "a channel code below the count of channels and fixed ramps"
            },
            ContentError::OutOfRange {
                at: "layers.face/default.image (1, 1)".into(),
                expected: "alpha 0 or 255"
            },
            ContentError::OutOfRange {
                at: "layers.face/default.image (2, 1)".into(),
                expected: "blue 0 (reserved)"
            },
        ]
    );

    assert_eq!(
        validate_layer_pixels(
            &def,
            "face/sad",
            &LayerPixels {
                width: 4,
                height: 2,
                rgba: &good
            }
        ),
        [ContentError::UnknownName {
            at: "layers".into(),
            kind: "layer",
            name: "face/sad".into()
        },]
    );
}

#[test]
fn a_shade_byte_rounds_to_the_nearest_ramp_entry() {
    let picks: Vec<usize> = [0, 18, 19, 127, 128, 236, 237, 255].map(shade_index).into();
    assert_eq!(picks, [0, 0, 1, 3, 4, 6, 7, 7]);
}

#[test]
fn compositing_takes_the_top_covered_texel_on_its_ramp() {
    let def = fixture();
    let ramps = def.look_ramps(&def.defaults).unwrap();
    // skin palette entry 1, hair entry 0, then the fixed eye white: all the grey ramp here,
    // so give the skin a ramp of its own to see which one is read.
    let mut def2 = def.clone();
    def2.palettes.get_mut("skin").unwrap()[1] = ramp(&[
        "#ff0000", "#ff1010", "#ff2020", "#ff3030", "#ff4040", "#ff5050", "#ff6060", "#ff7070",
    ]);
    let ramps2 = def2.look_ramps(&def2.defaults).unwrap();
    assert_eq!(ramps.len(), 3);
    assert_eq!(
        ramps2[0][7],
        [0xff, 0x70, 0x70],
        "the look's palette entry 1 of skin"
    );

    let base = image([
        (255, 0, true),
        (0, 0, true),
        (128, 0, true),
        (0, 0, true),
        (0, 0, true),
        (0, 0, true),
        (0, 0, true),
        (0, 0, false),
    ]);
    let hair = image([
        (0, 1, false),
        (255, 1, true),
        (0, 1, false),
        (128, 2, true),
        (0, 0, false),
        (0, 0, false),
        (0, 0, false),
        (0, 0, false),
    ]);
    let layers = [
        LayerPixels {
            width: 4,
            height: 2,
            rgba: &base,
        },
        LayerPixels {
            width: 4,
            height: 2,
            rgba: &hair,
        },
    ];
    let at = |x, y| composite_texel(&layers, &ramps2, x, y);
    assert_eq!(
        at(0, 0),
        Some([0xff, 0x70, 0x70]),
        "hair uncovered: the base's skin, lightest"
    );
    assert_eq!(
        at(1, 0),
        Some([0x80, 0x80, 0x80]),
        "hair covers: its lightest grey"
    );
    assert_eq!(at(2, 0), Some([0xff, 0x40, 0x40]), "shade 128 is entry 4");
    assert_eq!(
        at(3, 0),
        Some([0x50, 0x50, 0x50]),
        "a fixed ramp drawn on top"
    );
    assert_eq!(at(3, 1), None, "no layer covers it: cut out");
    assert_eq!(at(4, 0), None, "outside the layout");
    assert_eq!(
        composite_texel(&layers, &ramps2[..1], 3, 0),
        Some([0xff, 0x00, 0x00]),
        "a channel without a ramp is skipped"
    );
}

#[test]
fn look_ramps_need_every_colour() {
    let def = fixture();
    let mut look = def.defaults.clone();
    look.colors.remove("hair");
    assert_eq!(def.look_ramps(&look), None);
    look.colors.insert("hair".into(), 5);
    assert_eq!(def.look_ramps(&look), None, "an entry past the palette");
}

const PLAYER: &str = include_str!("../../../../content/mossholm_survival/characters/player.ron");

/// The shipped character (written by `tools/character_models/blocky.py`) loads, and every layer
/// image it names decodes to its shape's layout and passes `validate_layer_pixels`.
#[test]
fn the_shipped_player_and_its_layers_validate() {
    let def = load_skins("player.ron", PLAYER).unwrap();
    assert!(def.look_ramps(&def.defaults).is_some());
    let pack =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/mossholm_survival");
    for (id, layer) in &def.layers {
        let img = image::open(pack.join(&layer.image))
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .into_rgba8();
        let (w, h) = img.dimensions();
        let pixels = LayerPixels {
            width: u16::try_from(w).unwrap(),
            height: u16::try_from(h).unwrap(),
            rgba: img.as_raw(),
        };
        assert_eq!(validate_layer_pixels(&def, id, &pixels), [], "{id}");
        assert!(img.pixels().any(|p| p[3] == 255), "{id} covers nothing");
    }
}

fn look(shape: &str, layers: &[(&str, &str)], colors: &[(&str, u8)]) -> Look {
    Look {
        shape: shape.into(),
        layers: layers
            .iter()
            .map(|(c, l)| ((*c).into(), (*l).into()))
            .collect(),
        colors: colors.iter().map(|(c, i)| ((*c).into(), *i)).collect(),
    }
}

/// The fixture plus a second shape with a hair layer of its own.
fn two_shapes() -> SkinsDef {
    let mut def = fixture();
    let slim = def.shapes["slim"].clone();
    def.shapes.insert("broad".into(), slim);
    def.layers.insert(
        "hair/broad".into(),
        SkinLayer {
            category: "hair".into(),
            shape: "broad".into(),
            image: "skins/broad/hair/broad.png".into(),
        },
    );
    assert_eq!(validate_skins(&def), []);
    def
}

#[test]
fn a_valid_look_resolves_to_itself() {
    let def = fixture();
    assert_eq!(resolve_look(&def, &def.defaults), def.defaults);
    let with_face = look(
        "slim",
        &[
            ("base", "base/default"),
            ("face", "face/default"),
            ("hair", "hair/short"),
        ],
        &[("skin", 0), ("hair", 0)],
    );
    assert_eq!(resolve_look(&def, &with_face), with_face);
}

#[test]
fn an_unknown_or_misplaced_name_falls_back_to_the_default_of_its_place() {
    let def = two_shapes();
    // Unknown layer, a layer of another category: the default's layer of that category.
    let declared = look(
        "slim",
        &[("base", "base/glowing"), ("hair", "face/default")],
        &[("skin", 0), ("hair", 0)],
    );
    assert_eq!(resolve_look(&def, &declared).layers, def.defaults.layers);
    // A layer of another shape: the default's, which fits slim.
    let declared = look("slim", &[("hair", "hair/broad")], &[]);
    assert_eq!(resolve_look(&def, &declared).layers["hair"], "hair/short");
    // On broad, the slim default does not fit: the category stays bare.
    let declared = look("broad", &[("hair", "hair/long")], &[]);
    assert_eq!(resolve_look(&def, &declared).layers.get("hair"), None);
    let declared = look("broad", &[("hair", "hair/broad")], &[]);
    assert_eq!(resolve_look(&def, &declared).layers["hair"], "hair/broad");
    // An unknown shape: the default shape.
    let declared = look("giant", &[("hair", "hair/short")], &[]);
    let resolved = resolve_look(&def, &declared);
    assert_eq!(resolved.shape, "slim");
    assert_eq!(resolved.layers["hair"], "hair/short");
}

#[test]
fn a_category_left_out_stays_bare_and_an_unknown_one_is_dropped() {
    let def = fixture();
    let declared = look(
        "slim",
        &[("base", "base/default"), ("cape", "base/default")],
        &[],
    );
    let resolved = resolve_look(&def, &declared);
    assert_eq!(
        resolved.layers,
        [("base".to_owned(), "base/default".to_owned())].into(),
        "no hair: the player left it out; the unknown category is dropped"
    );
}

#[test]
fn colours_out_of_range_missing_or_unknown_take_the_defaults() {
    let def = fixture();
    let declared = look("slim", &[], &[("skin", 1), ("hair", 9), ("cloth", 3)]);
    let resolved = resolve_look(&def, &declared);
    assert_eq!(
        resolved.colors,
        [("hair".to_owned(), 0), ("skin".to_owned(), 1)].into(),
        "skin kept, hair past its palette reset, cloth unknown dropped"
    );
    let resolved = resolve_look(&def, &look("slim", &[], &[]));
    assert_eq!(
        resolved.colors, def.defaults.colors,
        "missing colours take the defaults"
    );
}

#[test]
fn layers_past_the_cap_are_dropped_in_draw_order() {
    let mut def = fixture();
    let mut declared = look("slim", &[], &[]);
    for i in 0..10 {
        let category = format!("extra{i}");
        let id = format!("{category}/x");
        def.categories.push(category.clone());
        def.layers.insert(
            id.clone(),
            SkinLayer {
                category: category.clone(),
                shape: "slim".into(),
                image: "skins/x.png".into(),
            },
        );
        declared.layers.insert(category, id);
    }
    let resolved = resolve_look(&def, &declared);
    assert_eq!(resolved.layers.len(), MAX_SKIN_LAYERS);
    assert!(!resolved.layers.contains_key("extra8") && !resolved.layers.contains_key("extra9"));
    assert_eq!(validate_look(&def, &resolved), Ok(()));
}

proptest::proptest! {
    /// Whatever a client or another server declares, the resolved look is valid here.
    #[test]
    fn any_declared_look_resolves_to_a_valid_one(
        shape in "slim|broad|giant|",
        layers in proptest::collection::btree_map(
            "base|face|hair|cape|",
            "base/default|face/default|hair/short|hair/broad|hair/long|x",
            0..6,
        ),
        colors in proptest::collection::btree_map("skin|hair|cloth|", proptest::num::u8::ANY, 0..4),
    ) {
        let def = two_shapes();
        let declared = Look { shape, layers, colors };
        let resolved = resolve_look(&def, &declared);
        proptest::prop_assert_eq!(validate_look(&def, &resolved), Ok(()));
        proptest::prop_assert_eq!(resolve_look(&def, &resolved), resolved, "resolving twice changes nothing");
    }
}

/// Looks travel by names: a name the wire cannot carry is refused where it is declared.
#[test]
fn names_a_look_carries_fit_the_wire() {
    let long = "a".repeat(MAX_LOOK_NAME_BYTES + 1);
    let errors = errors_after(|d| {
        d.categories.push("Cape".into());
        d.channels.push(long.clone());
        d.palettes.insert(long.clone(), vec![grey_ramp()]);
        d.defaults.colors.insert(long.clone(), 0);
    });
    assert_eq!(
        errors,
        [
            ContentError::InvalidLookName {
                at: "categories".into(),
                name: "Cape".into()
            },
            ContentError::InvalidLookName {
                at: "channels".into(),
                name: long.clone()
            },
        ]
    );
    let at_cap = "a".repeat(MAX_LOOK_NAME_BYTES);
    let errors = errors_after(|d| {
        d.categories.push(at_cap.clone());
        d.layers
            .insert("hair/x-y".into(), d.layers["hair/short"].clone());
    });
    assert_eq!(
        errors,
        [ContentError::InvalidLookName {
            at: "layers".into(),
            name: "hair/x-y".into()
        }]
    );
}
