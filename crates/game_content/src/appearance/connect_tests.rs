//! Textures with tiles and the blocks that join (ADR 0022 stage C): the `tiles` of the
//! `.mossmeta` files, their layer numbers, and a block's `connect`.

use super::*;
use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::Face;
use game_voxel::tiles::TileMethod;

const TEXTURES: &[&str] = &["edge.png", "pane.png", "plain.png"];
const PANE: (&str, &str) = ("pane.mossmeta", "(tiles: full)");
const EDGE: (&str, &str) = ("edge.mossmeta", "(tiles: horizontal)");

/// Air, then `mossholm:other`, `mossholm:pane` with a state `lit`, and `mossholm:third`.
fn registry() -> BlockRegistry {
    let files = [
        ("air.ron", "(solid: false, color: (0, 0, 0))"),
        ("other.ron", "(color: (1, 2, 3))"),
        (
            "pane.ron",
            r#"(color: (1, 2, 3), properties: {"lit": bool}, default: {"lit": "true"})"#,
        ),
        ("third.ron", "(color: (1, 2, 3))"),
    ];
    crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
}

/// `look` for `mossholm:pane`, a plain texture for the two others.
fn load(look: &str, meta: &[(&str, &str)]) -> Result<ResolvedAppearances, Vec<String>> {
    let plain = r#"(textures: all("plain"))"#;
    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &[
            ("other.ron", plain),
            ("pane.ron", look),
            ("third.ron", plain),
        ],
        texture_files: TEXTURES,
        texture_meta_files: meta,
        tags: &BTreeMap::new(),
    };
    load_appearances(&[looks], &registry()).map_err(|error| match error {
        LoadError::Invalid(errors) => errors.iter().map(ToString::to_string).collect(),
        other => panic!("expected content errors, got {other:?}"),
    })
}

/// Who `mossholm:pane[lit=true]` joins, by name.
fn joined(resolved: &ResolvedAppearances) -> Vec<String> {
    let registry = registry();
    let id = registry.id_of("mossholm:pane[lit=true]").unwrap();
    let joins = resolved.blocks.joins(id);
    registry
        .ids()
        .filter(|&other| joins.is_some_and(|joins| joins.joins(other)))
        .map(|other| registry.name(other).unwrap().to_owned())
        .collect()
}

const BOTH_PANES: [&str; 2] = ["mossholm:pane[lit=false]", "mossholm:pane[lit=true]"];

/// The tiles' numbers follow the textures', one run a texture; a block whose texture has some
/// joins its own kind without saying so, and no other block joins anything.
#[test]
fn tiles_are_numbered_after_the_layers() {
    let look = r#"(textures: top_bottom_side(top: "edge", bottom: "plain", side: "pane"))"#;
    let resolved = load(look, &[EDGE, PANE]).unwrap();
    let numbers: Vec<_> = resolved
        .tiled
        .iter()
        .map(|tiled| (tiled.layer, tiled.first))
        .collect();
    // Layers 1 to 3 are edge, pane, plain.
    assert_eq!(numbers, [(1, Some(4)), (2, Some(8))]);
    assert_eq!(resolved.tiled[1].numbers().count(), 47);
    assert_eq!(resolved.tiled[1].numbers().last(), Some(54));
    let tiled = resolved.blocks.tiled(2).unwrap();
    assert_eq!((tiled.first, tiled.method), (8, TileMethod::Full));
    assert_eq!(resolved.blocks.tiled(3), None);
    assert_eq!(joined(&resolved), BOTH_PANES);
    let other = registry().id_of("mossholm:other").unwrap();
    assert!(resolved.blocks.joins(other).is_none());
    // A block's own look stays its texture's layer.
    let pane = registry().id_of("mossholm:pane[lit=true]").unwrap();
    assert_eq!(resolved.blocks.get(pane).face(Face::NegX).layer, 2);
}

/// Tiles chosen by the position alone take no number, and join nobody.
#[test]
fn tiles_by_position_take_no_number() {
    for tiles in ["repeat(width: 2, height: 2)", "random(weights: [3, 1])"] {
        let meta = format!("(tiles: {tiles})");
        let resolved = load(r#"(textures: all("pane"))"#, &[("pane.mossmeta", &meta)]).unwrap();
        assert_eq!(resolved.tiled.len(), 1);
        assert_eq!(resolved.tiled[0].first, None);
        assert_eq!(resolved.tiled[0].numbers().count(), 0);
        assert!(joined(&resolved).is_empty());
    }
}

#[test]
fn a_block_chooses_who_it_joins() {
    let with = |with: &str| {
        let look = format!(r#"(textures: all("pane"), connect: (with: {with}))"#);
        joined(&load(&look, &[PANE]).unwrap())
    };
    assert_eq!(with("same_block"), BOTH_PANES);
    assert_eq!(with("same_state"), ["mossholm:pane[lit=true]"]);
    assert_eq!(
        with(r#"blocks(["mossholm:other", "mossholm:third"])"#),
        ["mossholm:other", "mossholm:third"]
    );
    let look = r#"(textures: all("plain"), connect: (inner_faces: false, under_covers: false))"#;
    let resolved = load(look, &[]).unwrap();
    let id = registry().id_of("mossholm:pane[lit=true]").unwrap();
    let joins = resolved.blocks.joins(id).unwrap();
    assert!(
        !joins.inner_faces && !joins.under_covers,
        "without tiles too"
    );
}

/// The shipped panes join, and a networked client reads the same from the server's registry.
#[test]
fn a_servers_registry_joins_the_same_blocks() {
    let look = r#"(textures: all("pane"), connect: (with: blocks(["mossholm:other", "ns:gone"])))"#;
    let looks = PackLooks {
        dir: ENGINE_DIR,
        id: ENGINE_PACK_ID,
        appearance_files: &[("pane.ron", look)],
        texture_files: TEXTURES,
        texture_meta_files: &[PANE],
        tags: &BTreeMap::new(),
    };
    let resolved = parse_appearances(&[looks]).unwrap().resolve(&registry());
    let registry = registry();
    let pane = registry.id_of("mossholm:pane[lit=true]").unwrap();
    let other = registry.id_of("mossholm:other").unwrap();
    let joins = resolved.blocks.joins(pane).unwrap();
    assert!(
        joins.joins(other) && !joins.joins(pane),
        "a block it lacks joins nobody"
    );
    assert!(resolved.blocks.tiled(1).is_some());
}

/// A tag joins its members, for a networked client too: the server's registry holds only the tags
/// its rules read, so nobody was ever joined.
#[test]
fn a_tag_joins_its_members_for_a_client_too() {
    let sources = [crate::blocks::PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &[
            ("air.ron", "(solid: false, color: (0, 0, 0))"),
            (
                "other.ron",
                r#"(color: (1, 2, 3), tags: ["mossholm:clear"])"#,
            ),
            (
                "pane.ron",
                r#"(color: (1, 2, 3), tags: ["mossholm:clear"])"#,
            ),
            ("third.ron", "(color: (1, 2, 3))"),
        ],
        tag_files: &[("clear.ron", "()"), ("empty.ron", "()")],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    }];
    let loaded = crate::blocks::load_packs(&sources).unwrap();
    let registry = &loaded.registry;
    assert!(registry.tag_defs().is_empty(), "no rule reads this tag");
    let tags = crate::blocks::block_tags(&sources).unwrap();
    assert_eq!(tags, loaded.tags);
    let resolved = |tag: &str| {
        let look = format!(r#"(textures: all("pane"), connect: (with: tag("{tag}")))"#);
        let plain = r#"(textures: all("plain"))"#;
        let looks = [PackLooks {
            dir: ENGINE_DIR,
            id: ENGINE_PACK_ID,
            appearance_files: &[
                ("other.ron", plain),
                ("pane.ron", &look),
                ("third.ron", plain),
            ],
            texture_files: TEXTURES,
            texture_meta_files: &[PANE],
            tags: &tags,
        }];
        let strict = load_appearances(&looks, registry).map(|resolved| resolved.blocks);
        let client = parse_appearances(&looks).map(|pack| pack.resolve(registry).blocks);
        (strict, client)
    };
    let id = |name: &str| registry.id_of(name).unwrap();
    let pane = id("mossholm:pane");
    let (strict, client) = resolved("mossholm:clear");
    for looks in [strict.unwrap(), client.unwrap()] {
        let joins = looks.joins(pane).unwrap();
        assert!(joins.joins(id("mossholm:other")) && joins.joins(pane));
        assert!(!joins.joins(id("mossholm:third")));
    }
    let (strict, client) = resolved("mossholm:empty");
    for looks in [strict.unwrap(), client.unwrap()] {
        assert!(!looks.joins(pane).unwrap().joins(pane));
    }
    // A tag no pack declares is told, to a client as to the tools.
    let (strict, client) = resolved("mossholm:gone");
    for error in [strict.unwrap_err(), client.unwrap_err()] {
        let error = error.to_string();
        assert!(
            error.contains("pane.ron:1") && error.contains("mossholm:gone"),
            "{error}"
        );
    }
}

#[test]
fn what_cannot_join_is_refused() {
    let refused = |look: &str, meta: &[(&str, &str)], part: &str| {
        let errors = load(look, meta).unwrap_err();
        assert!(
            errors.iter().any(|error| error.contains(part)),
            "{part}: {errors:?}"
        );
    };
    let pane = r#"(textures: all("pane"))"#;
    for (meta, part) in [
        ("(tiles: full, animation: ())", "not both"),
        ("(tiles: repeat(width: 0, height: 1))", "1 to 256 tiles"),
        ("(tiles: random(weights: [0]))", "1 to 1024"),
    ] {
        refused(pane, &[("pane.mossmeta", meta)], part);
    }
    refused(
        r#"(textures: all("pane"), random_rotation: [up])"#,
        &[PANE],
        "no face whose texture has tiles",
    );
    refused(
        r#"(textures: all("pane"), overlay: (texture: "plain", faces: [up]))"#,
        &[PANE],
        "no texture with tiles under or in an overlay",
    );
    refused(
        r#"(textures: all("pane"), connect: (with: blocks([])))"#,
        &[PANE],
        "must not be empty",
    );
    refused(
        r#"(textures: all("pane"), connect: (with: blocks(["mossholm:gone"])))"#,
        &[PANE],
        "no loaded pack defines block `mossholm:gone`",
    );
    refused(
        r#"(textures: all("pane"), connect: (with: tag("mossholm:gone")))"#,
        &[PANE],
        "tag `mossholm:gone` is not declared",
    );
}
