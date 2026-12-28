//! Block files on their own: names, positions of errors, duplicates, and the order of the ids.

mod shipped;

use super::*;
use crate::pack::parse_manifest;
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, GAME_BLOCK_FILES};
use game_voxel::BlockId;
use game_voxel::registry::MAX_BLOCK_NAME_LEN;

fn core() -> PackManifest {
    // As the shipped manifest: the base pack was `core` once.
    parse_manifest(r#"(id: "mossholm", former_ids: ["core"], version: "0.1.0", api_version: 1)"#)
        .unwrap()
}

fn entry(name: &str) -> BlockEntry {
    BlockEntry {
        name: name.to_owned(),
        solid: true,
        opaque: true,
        breakable: true,
        placeable: true,
        item: crate::blocks::BlockItem::Made,
        mining: None,
        drops: None,
        render: crate::blocks::Render::Opaque,
        color: [1, 2, 3],
        file: format!("{ENGINE_DIR}/blocks/test.ron"),
        properties: BTreeMap::new(),
        default: BTreeMap::new(),
        aliases: Vec::new(),
        property_aliases: BTreeMap::new(),
        value_aliases: BTreeMap::new(),
        tags: Vec::new(),
        components: Vec::new(),
        permutations: Vec::new(),
    }
}

/// `load_engine_pack` on the engine manifest and `files`.
fn load(files: &[(&str, &str)]) -> Result<BlockRegistry, LoadError> {
    load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, files)
}

const AIR: (&str, &str) = ("air.ron", "(solid: false, color: (0, 0, 0))");

/// A block file with properties loads as one id per state, its states
/// together in state index order, typed; a bad property fails with the others' errors.
#[test]
fn a_block_with_properties_loads_one_id_per_state() {
    let furnace = (
        "furnace.ron",
        r#"(color: (90, 90, 90), properties: { "aspect": enum(["north", "east"]), "lit": bool }, default: { "lit": "true" })"#,
    );
    let r = load(&[AIR, furnace, ("stone.ron", "(color: (1, 1, 1))")]).unwrap();
    let names: Vec<_> = r.iter().map(|(_, name, _, _)| name).collect();
    assert_eq!(
        names,
        [
            "mossholm:air",
            "mossholm:furnace[aspect=north,lit=false]",
            "mossholm:furnace[aspect=north,lit=true]",
            "mossholm:furnace[aspect=east,lit=false]",
            "mossholm:furnace[aspect=east,lit=true]",
            "mossholm:stone"
        ]
    );
    let block = r.type_of("mossholm:furnace").unwrap();
    assert_eq!(
        r.default_state(block).and_then(|id| r.name(id)),
        Some("mossholm:furnace[aspect=north,lit=true]")
    );
    let lit = r.property_id(block, "lit").unwrap();
    let first = r.id_of("mossholm:furnace[aspect=north,lit=false]").unwrap();
    assert_eq!(
        r.with_property(first, lit, 1),
        r.id_of("mossholm:furnace[aspect=north,lit=true]")
    );

    let bad = (
        "lamp.ron",
        r#"(color: (1, 1, 1), properties: { "lit": enum([]) })"#,
    );
    let Err(LoadError::Invalid(errors)) = load(&[AIR, bad, ("x.ron", "(colour: (1, 1, 1))")])
    else {
        panic!("expected errors");
    };
    assert_eq!(errors.len(), 2, "{errors:?}");
}

/// The move from the single `blocks.ron` list to one file per block (ADR 0011 amendment) changes no
/// id, flag or colour: the registry equals the one built from the
/// last `blocks.ron`, whose entries are copied here in their file order. Blocks added
/// since are left out, and the tags the files name since: the tags are the game pack's, and
/// the registry holds none.
#[test]
fn one_file_per_block_keeps_the_blocks_ron_registry() {
    let full = |name: &str, color| BlockEntry {
        color,
        ..entry(name)
    };
    let old_blocks_ron = [
        BlockEntry {
            solid: false,
            opaque: false,
            breakable: false,
            placeable: false,
            item: crate::blocks::BlockItem::Made,
            mining: None,
            ..full("mossholm:air", [0, 0, 0])
        },
        full("mossholm:stone", [140, 145, 158]),
        full("mossholm:dirt", [148, 107, 69]),
        full("mossholm:grass_block", [115, 199, 84]),
        full("mossholm:sand", [237, 217, 153]),
        BlockEntry {
            breakable: false,
            placeable: false,
            item: crate::blocks::BlockItem::Made,
            mining: None,
            ..full("mossholm:bedrock", [48, 48, 52])
        },
    ];
    let before = build_engine_registry(&core(), &old_blocks_ron).unwrap();
    // The game's files loaded under the engine pack's namespace, as the one pack of B0, which
    // had no mining time.
    let game = crate::test_support::without_mining(&GAME_BLOCK_FILES);
    let b0_files: Vec<(&str, String)> = (ENGINE_BLOCK_FILES.iter().copied())
        .chain(game.iter().map(|(file, src)| (file.as_str(), src.as_str())))
        .filter(|(file, _)| {
            let name = format!("mossholm:{}", file.trim_end_matches(".ron"));
            old_blocks_ron.iter().any(|b| b.name == name)
        })
        .map(|(file, src)| {
            let untagged = match src.split_once("tags: [") {
                Some((before, tagged)) => {
                    let (_, after) = tagged.split_once(']').unwrap();
                    let after = after.strip_prefix(',').unwrap_or(after);
                    format!("{before}{after}")
                }
                None => src.to_owned(),
            };
            (file, untagged)
        })
        .collect();
    let b0_files: Vec<(&str, &str)> = b0_files.iter().map(|(f, src)| (*f, &**src)).collect();
    assert_eq!(b0_files.len(), old_blocks_ron.len());
    assert_eq!(load(&b0_files).unwrap(), before);
    // Nor does the order of the listing matter.
    let mut reversed = b0_files;
    reversed.reverse();
    assert_eq!(load(&reversed).unwrap(), before);
}

#[test]
fn id_comes_from_the_file_name() {
    let r = load(&[AIR, ("my_block_2.ron", "(color: (1, 2, 3))")]).unwrap();
    assert_eq!(r.id_of("mossholm:my_block_2"), Some(BlockId(1)));
    assert_eq!(r.color(BlockId(1)), Some([1, 2, 3]));
}

/// The block file `test.ron` of the engine pack holding `src`, parsed.
fn parse_one(src: &str) -> Result<BlockEntry, Vec<ContentError>> {
    let (mut blocks, errors) = parse_block_files(&core(), ENGINE_DIR, &[("test.ron", src)]);
    if errors.is_empty() {
        Ok(blocks.remove(0))
    } else {
        Err(errors)
    }
}

#[test]
fn flags_default_to_a_full_cube() {
    let block = parse_one("(color: (1, 2, 3))").unwrap();
    assert_eq!(block, entry("mossholm:test"));
}

#[test]
fn a_name_field_is_rejected() {
    let err = load(&[AIR, ("x.ron", r#"(name: "mossholm:y", color: (1, 2, 3))"#)]).unwrap_err();
    assert!(
        err.to_string().contains("Unexpected field named `name`"),
        "{err}"
    );
}

#[test]
fn parse_errors_name_their_file_and_position() {
    let err = load(&[
        AIR,
        ("dirt.ron", "(color: (1, 2, 3), sold: false)"),
        (
            "stone.ron",
            "// stone\n\n(\n    sold: false,\n    color: (1, 2, 3),\n)",
        ),
    ])
    .unwrap_err();
    let shown = err.to_string();
    assert!(
        shown.contains("\n  - content/mossholm/blocks/dirt.ron:1:"),
        "{shown}"
    );
    assert!(
        shown
            .contains("\n  - content/mossholm/blocks/stone.ron:4:5: Unexpected field named `sold`"),
        "{shown}"
    );
    assert!(shown.starts_with("2 content error(s)"), "{shown}");
}

#[test]
fn missing_color_is_rejected() {
    let errors = parse_one("()").unwrap_err();
    assert!(errors[0].to_string().contains("color"), "{errors:?}");
}

#[test]
fn bad_file_names_are_all_reported() {
    let bad = [
        "Stone.ron",
        "stone.RON",
        "stone.json",
        "stone.ron.bak",
        "st-one.ron",
        ".ron",
        ".hidden.ron",
        "wood/",
        "wood/oak.ron",
        "README",
    ];
    let mut files = vec![AIR];
    files.extend(bad.iter().map(|&name| (name, "(color: (1, 2, 3))")));
    let expected: Vec<_> = bad
        .iter()
        .map(|name| ContentError::InvalidFileName {
            file: format!("content/mossholm/blocks/{name}"),
            extension: "ron",
        })
        .collect();
    assert_eq!(load(&files), Err(LoadError::Invalid(expected)));
}

#[test]
fn manifest_errors_name_their_file() {
    let err = load_engine_pack(ENGINE_DIR, "(id: \"core\")", &[AIR]).unwrap_err();
    assert!(
        err.to_string().starts_with("content/mossholm/pack.ron:1:"),
        "{err}"
    );
}

#[test]
fn duplicate_is_reported() {
    let errors = validate(&core(), &[entry("mossholm:x"), entry("mossholm:x")]);
    assert_eq!(errors, [ContentError::Duplicate("mossholm:x".into())]);
}

#[test]
fn wrong_namespace_is_reported() {
    let errors = validate(&core(), &[entry("other:x")]);
    assert_eq!(
        errors,
        [ContentError::WrongNamespace {
            name: "other:x".into(),
            pack: "mossholm".into()
        }]
    );
}

#[test]
fn invalid_names_are_reported() {
    for bad in [
        "stone",
        "core:Stone",
        "core:",
        "mossholm:st-one",
        "mossholm:a:b",
    ] {
        assert_eq!(
            validate(&core(), &[entry(bad)]),
            [ContentError::InvalidName(bad.into())],
            "{bad}"
        );
    }
}

#[test]
fn a_name_past_the_cap_is_reported() {
    let long = format!("mossholm:{}", "a".repeat(MAX_BLOCK_NAME_LEN));
    assert_eq!(
        validate(&core(), &[entry(&long)]),
        [ContentError::NameTooLong {
            name: long.clone(),
            len: MAX_BLOCK_NAME_LEN + "mossholm:".len(),
        }]
    );
}

#[test]
fn reports_every_error_at_once() {
    let pack = parse_manifest(
        r#"(id: "Bad-Id", version: "1.0.0", api_version: 1, depends: [(id: "no way", version: "*")])"#,
    )
    .unwrap();
    let errors = validate(
        &pack,
        &[entry("bad"), entry("mossholm:x"), entry("mossholm:x")],
    );
    assert_eq!(
        errors,
        [
            ContentError::InvalidPackId("Bad-Id".into()),
            ContentError::InvalidDependencyId("no way".into()),
            ContentError::InvalidName("bad".into()),
            ContentError::WrongNamespace {
                name: "mossholm:x".into(),
                pack: "Bad-Id".into()
            },
            ContentError::WrongNamespace {
                name: "mossholm:x".into(),
                pack: "Bad-Id".into()
            },
            ContentError::Duplicate("mossholm:x".into()),
        ]
    );
    let shown = LoadError::Invalid(errors).to_string();
    assert!(
        shown.starts_with("6 content error(s):\n  - invalid pack id"),
        "{shown}"
    );
}

#[test]
fn engine_registry_needs_the_engine_pack_and_air() {
    assert_eq!(
        build_engine_registry(&core(), &[entry("mossholm:x")]),
        Err(LoadError::Invalid(vec![ContentError::MissingAir]))
    );
    let mut other = core();
    other.id = "other".into();
    assert_eq!(
        build_engine_registry(&other, &[entry("other:x")]),
        Err(LoadError::Invalid(vec![ContentError::NotEngine(
            "other".into()
        )]))
    );
}

#[test]
fn ids_do_not_depend_on_file_order() {
    let mut blocks = vec![
        entry("mossholm:b"),
        entry("mossholm:a"),
        entry(AIR_NAME),
        entry("mossholm:c"),
    ];
    let first = build_engine_registry(&core(), &blocks).unwrap();
    blocks.reverse();
    assert_eq!(build_engine_registry(&core(), &blocks).unwrap(), first);
    assert_eq!(first.id_of(AIR_NAME), Some(BlockId::AIR));
    assert_eq!(first.id_of("mossholm:a"), Some(BlockId(1)));
    assert_eq!(first.id_of("mossholm:c"), Some(BlockId(3)));
}
