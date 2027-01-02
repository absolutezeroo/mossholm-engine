//! Appearance files that are refused, or blocks left without one: each error names its file, line
//! and field.

use super::*;

#[test]
fn bad_overlays_are_reported_with_their_line() {
    let errors = errors(&[
        (
            "a.ron",
            "(
    textures: all(\"dirt\"),
    overlay: (texture: \"moss\", faces: []),
)",
        ),
        (
            "b.ron",
            "(
    textures: all(\"dirt\"),
    tint: (faces: [up], color: \"#8cb950\"),
                     overlay: (texture: \"grass_top\", faces: [north, up]),
)",
        ),
    ]);
    let messages: Vec<String> = errors.iter().map(ToString::to_string).collect();
    assert_eq!(messages.len(), 3, "{messages:#?}");
    assert!(
        messages[0].contains("a.ron:3: overlay.texture") && messages[0].contains("moss"),
        "{messages:#?}"
    );
    assert!(
        messages[1].contains("a.ron:3: overlay.faces"),
        "{messages:#?}"
    );
    assert!(
        messages[2].contains("b.ron:4: overlay.faces")
            && messages[2].contains("not also in tint.faces"),
        "{messages:#?}"
    );
}

#[test]
fn bad_random_rotations_are_reported_with_their_line() {
    let found = errors(&[
        (
            "a.ron",
            "(
    textures: all(\"stone\"),
    random_rotation: [],
)",
        ),
        (
            "b.ron",
            "(
    textures: all(\"stone\"),
    random_rotation: [up, top],
)",
        ),
    ]);
    let shown: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert_eq!(shown.len(), 2, "{shown:#?}");
    assert_eq!(
        shown[0],
        "content/mossholm/assets/blocks/a.ron:3: random_rotation: must not be empty"
    );
    assert!(
        shown[1].starts_with("content/mossholm/assets/blocks/b.ron:3:") && shown[1].contains("top"),
        "{}",
        shown[1]
    );
}

#[test]
fn unknown_textures_name_their_file_line_and_field() {
    let found = errors(&[
        (
            "a.ron",
            "(\n    textures: top_bottom_side(\n        top: \"stone\",\n        bottom: \"dirt\",\n        side: \"cobble\",\n    ),\n)",
        ),
        // The comment line naming it is skipped.
        ("b.ron", "// \"granite\" soon\n(textures: all(\"granite\"))"),
    ]);
    assert_eq!(
        found,
        [
            ContentError::UnknownTexture {
                at: "content/mossholm/assets/blocks/a.ron:5: textures.side".into(),
                block: "mossholm:a".into(),
                texture: "cobble".into(),
                expected: "content/mossholm/assets/textures/blocks/cobble.png".into(),
            },
            ContentError::UnknownTexture {
                at: "content/mossholm/assets/blocks/b.ron:2: textures".into(),
                block: "mossholm:b".into(),
                texture: "granite".into(),
                expected: "content/mossholm/assets/textures/blocks/granite.png".into(),
            },
        ]
    );
    assert_eq!(
        found[0].to_string(),
        "content/mossholm/assets/blocks/a.ron:5: textures.side: block `mossholm:a`: unknown \
             texture `cobble`, expected the file `content/mossholm/assets/textures/blocks/cobble.png`"
    );
}

/// The shipped packs with one texture file gone; each error
/// names the appearance file and line, the block it draws, and the PNG expected.
#[test]
fn a_missing_texture_names_its_file_block_and_resource() {
    let textures: Vec<&str> = GAME_TEXTURE_FILES
        .iter()
        .copied()
        .filter(|&name| name != "cobblestone.png")
        .collect();
    assert_eq!(textures.len() + 1, GAME_TEXTURE_FILES.len());
    let looks = PackLooks {
        texture_files: &textures[..],
        ..game_looks()
    };
    let found = match load_appearances(&[looks], &shipped_registry()) {
        Err(LoadError::Invalid(errors)) => errors,
        other => panic!("expected content errors, got {other:?}"),
    };
    let unknown = |file: &str, line: usize| ContentError::UnknownTexture {
        at: format!("content/mossholm_survival/assets/blocks/{file}.ron:{line}: textures"),
        block: format!("mossholm_survival:{file}"),
        texture: "cobblestone".into(),
        expected: "content/mossholm_survival/assets/textures/blocks/cobblestone.png".into(),
    };
    // Six files draw with it; a block with states (the slab) is named by its type.
    assert_eq!(
        found,
        [
            unknown("cobblestone", 4),
            // Generated files: two header lines before the appearance's own.
            unknown("cobblestone_slab", 7),
            unknown("cobblestone_slope", 7),
            unknown("cobblestone_stairs", 7),
            unknown("cobblestone_wall", 7),
            unknown("lever", 10),
        ]
    );
    assert_eq!(
        found[1].to_string(),
        "content/mossholm_survival/assets/blocks/cobblestone_slab.ron:7: textures: block \
             `mossholm_survival:cobblestone_slab`: unknown texture `cobblestone`, expected the file \
             `content/mossholm_survival/assets/textures/blocks/cobblestone.png`"
    );
}

/// A type of several states without its file is reported once, in the strict check and in
/// the client's tolerant resolution (each state drawn with the missing texture).
#[test]
fn a_missing_appearance_is_reported_once_per_type() {
    let registry = crate::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "furnace.ron",
                "(color: (1, 2, 3), components: [orientable(family: horizontal)])",
            ),
        ],
    )
    .unwrap();
    let found = match load_engine_appearances(ENGINE_DIR, &registry, &[], TEXTURES) {
        Err(LoadError::Invalid(errors)) => errors,
        other => panic!("expected content errors, got {other:?}"),
    };
    let missing = found
        .iter()
        .filter(|error| matches!(error, ContentError::MissingEntry { .. }))
        .count();
    assert_eq!(missing, 1, "{found:?}");
    let pack = parse_engine_appearances::<&str>(ENGINE_DIR, &[], TEXTURES).unwrap();
    assert_eq!(pack.resolve(&registry).missing, ["mossholm:furnace"]);
}

#[test]
fn every_block_but_air_needs_an_appearance_and_air_has_none() {
    let found = errors(&[("air.ron", r#"(textures: all("stone"))"#), B_STONE]);
    assert_eq!(
        found,
        [
            ContentError::OutOfRange {
                at: "content/mossholm/assets/blocks/air.ron".into(),
                expected: "no appearance for `mossholm:air`, which is never drawn",
            },
            ContentError::MissingEntry {
                at: "content/mossholm/assets/blocks".into(),
                name: "mossholm:a".into(),
            },
        ]
    );
}

#[test]
fn appearance_of_an_unknown_block_is_reported() {
    let found = errors(&[
        ("a.ron", r#"(textures: all("stone"))"#),
        B_STONE,
        ("c.ron", r#"(textures: all("stone"))"#),
    ]);
    assert_eq!(
        found,
        [ContentError::UnknownBlock {
            at: "content/mossholm/assets/blocks/c.ron".into(),
            name: "mossholm:c".into(),
        }]
    );
}

#[test]
fn bad_tints_parse_errors_and_file_names_are_all_reported() {
    let found = errors(&[
        (
            "a.ron",
            "(\n    textures: all(\"stone\"),\n    tint: (faces: [], color: \"#9AA82E\"),\n)",
        ),
        ("b.ron", r#"(textures: all("stone"), color: (1, 2, 3))"#),
        ("B.ron", r#"(textures: all("stone"))"#),
    ]);
    let shown: Vec<String> = found.iter().map(ToString::to_string).collect();
    assert_eq!(shown.len(), 4, "{shown:#?}");
    assert_eq!(
        shown[0],
        "content/mossholm/assets/blocks/a.ron:3: tint.faces: must not be empty"
    );
    assert_eq!(
        shown[1],
        "content/mossholm/assets/blocks/a.ron:3: tint.color: invalid colour `#9AA82E`, expected \
             `#rrggbb` (lowercase)"
    );
    assert!(
        shown[2].starts_with("content/mossholm/assets/blocks/b.ron:1:")
            && shown[2].contains("Unexpected field named `color`"),
        "{}",
        shown[2]
    );
    assert_eq!(
        shown[3],
        "content/mossholm/assets/blocks/B.ron: invalid file name, expected `[a-z0-9_]+.ron` \
             directly in the folder"
    );
}

#[test]
fn bad_texture_file_names_are_reported() {
    let found = match load_engine_appearances(
        ENGINE_DIR,
        &small_registry(),
        &[("a.ron", r#"(textures: all("stone"))"#), B_STONE],
        &[
            "stone.png",
            "Stone.png",
            "stone.png.bak",
            "stone.jpg",
            "old/",
        ],
    ) {
        Err(LoadError::Invalid(errors)) => errors,
        other => panic!("{other:?}"),
    };
    let files: Vec<_> = found
        .iter()
        .map(|e| match e {
            ContentError::InvalidFileName { file, extension } => {
                assert_eq!(*extension, "png");
                file.as_str()
            }
            other => panic!("{other}"),
        })
        .collect();
    assert_eq!(
        files,
        [
            "content/mossholm/assets/textures/blocks/Stone.png",
            "content/mossholm/assets/textures/blocks/stone.png.bak",
            "content/mossholm/assets/textures/blocks/stone.jpg",
            "content/mossholm/assets/textures/blocks/old/",
        ]
    );
}

#[test]
fn more_textures_than_array_layers_are_refused() {
    // As many as there are layers, less the missing one's: accepted; one more is not.
    let names: Vec<String> = (0..MAX_TEXTURE_LAYERS).map(|i| format!("t{i}")).collect();
    let pngs: Vec<String> = names.iter().map(|n| format!("{n}.png")).collect();
    let faces = |n: &[String]| {
        format!(
            r#"(textures: faces(north: "{}", south: "{}", east: "{}", west: "{}", up: "{}", down: "{}"))"#,
            n[0], n[1], n[2], n[3], n[4], n[5]
        )
    };
    let mut blocks = vec![(
        "air.ron".to_owned(),
        "(solid: false, color: (0, 0, 0))".to_owned(),
    )];
    let mut appearances = Vec::new();
    for (i, chunk) in names.chunks(6).enumerate() {
        let mut six = chunk.to_vec();
        six.resize(6, chunk[0].clone());
        blocks.push((format!("b{i:03}.ron"), "(color: (1, 2, 3))".to_owned()));
        appearances.push((format!("b{i:03}.ron"), faces(&six)));
    }
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &blocks).unwrap();
    let too_many = load_engine_appearances(ENGINE_DIR, &registry, &appearances, &pngs);
    assert!(
        matches!(&too_many, Err(LoadError::Invalid(e)) if matches!(e[..], [ContentError::OutOfRange { .. }])),
        "{too_many:?}"
    );
    // Drop the last texture for a `t0` face: the others fit.
    if let (Some(block), Some(texture)) = (appearances.last_mut(), names.last()) {
        block.1 = block.1.replace(texture, "t0");
    }
    let fits = load_engine_appearances(ENGINE_DIR, &registry, &appearances, &pngs).unwrap();
    assert_eq!(fits.textures.len() + 1, MAX_TEXTURE_LAYERS);
    // An overlaid layer is a layer too: the same textures plus one overlay do not fit.
    if let Some(last) = appearances.last_mut() {
        last.1 = last
            .1
            .replacen('(', "(overlay: (texture: \"t1\", faces: [up]), ", 1);
    }
    let overlaid = load_engine_appearances(ENGINE_DIR, &registry, &appearances, &pngs);
    assert!(
        matches!(&overlaid, Err(LoadError::Invalid(e)) if matches!(e[..], [ContentError::OutOfRange { .. }])),
        "{overlaid:?}"
    );
}

/// More tints than a vertex can number were drawn white, and nothing said so.
#[test]
fn too_many_tints_are_refused() {
    let files = |tints: u32| -> Vec<(String, String)> {
        (0..tints)
            .map(|i| {
                (
                    format!("b{i}.ron"),
                    format!(
                        r##"(textures: all("stone"), tint: (faces: [up], color: "#{i:06x}"))"##
                    ),
                )
            })
            .collect()
    };
    let parse = |files: &[(String, String)]| {
        parse_engine_appearances(ENGINE_DIR, files, &["stone.png".to_owned()])
    };
    let mut most = files(4095);
    // White is always there: a block tinted white takes no other place.
    most.push((
        "white.ron".to_owned(),
        r##"(textures: all("stone"), tint: (faces: [up], color: "#ffffff"))"##.to_owned(),
    ));
    assert!(parse(&most).is_ok());
    let too_many = parse(&files(4096));
    assert!(
        matches!(&too_many, Err(LoadError::Invalid(e)) if matches!(e[..], [ContentError::OutOfRange { .. }])),
        "{too_many:?}"
    );
}
