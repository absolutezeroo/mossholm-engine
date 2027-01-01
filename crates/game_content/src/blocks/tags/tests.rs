use super::*;
use crate::{
    LoadError,
    blocks::{LoadedPacks, PackSource, load_packs},
};

const ENGINE: &str = r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#;
const AIR: (&str, &str) = ("air.ron", "(solid: false, color: (0, 0, 0))");
const SOIL: (&str, &str) = ("soil.ron", r#"(description: "Blocks plants grow on.")"#);

/// A pack `id` depending on the engine and on `depends`, `game` saying whether it is a game.
fn manifest(id: &str, depends: &[&str]) -> String {
    let mut list = vec![r#"(id: "mossholm", version: "^0.1")"#.to_owned()];
    list.extend(
        depends
            .iter()
            .map(|dep| format!(r#"(id: "{dep}", version: "*")"#)),
    );
    format!(
        r#"(id: "{id}", version: "1.0.0", api_version: 1, depends: [{}])"#,
        list.join(", ")
    )
}

struct Pack {
    dir: String,
    manifest: String,
    blocks: Vec<(&'static str, String)>,
    tags: Vec<(&'static str, &'static str)>,
}

fn pack(id: &str, depends: &[&str], blocks: &[(&'static str, &str)]) -> Pack {
    Pack {
        dir: format!("content/{id}"),
        manifest: manifest(id, depends),
        blocks: blocks
            .iter()
            .map(|&(name, src)| (name, src.to_owned()))
            .collect(),
        tags: Vec::new(),
    }
}

fn load(packs: &[Pack]) -> Result<LoadedPacks, LoadError> {
    let engine_blocks = [AIR];
    let mut files: Vec<(Vec<(&str, &str)>, Vec<(&str, &str)>)> =
        vec![(engine_blocks.to_vec(), Vec::new())];
    for pack in packs {
        files.push((
            pack.blocks
                .iter()
                .map(|(name, src)| (*name, src.as_str()))
                .collect(),
            pack.tags.clone(),
        ));
    }
    let mut sources = vec![PackSource {
        dir: "content/mossholm",
        manifest: ENGINE,
        block_files: &files[0].0,
        tag_files: &files[0].1,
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
    for (pack, (blocks, tags)) in packs.iter().zip(&files[1..]) {
        sources.push(PackSource {
            dir: &pack.dir,
            manifest: &pack.manifest,
            block_files: blocks,
            tag_files: tags,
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
        });
    }
    load_packs(&sources)
}

fn errors(result: Result<LoadedPacks, LoadError>) -> Vec<ContentError> {
    match result {
        Err(LoadError::Invalid(errors)) => errors,
        other => panic!("expected content errors, got {other:?}"),
    }
}

/// The game declaring `game:soil` with its dirt in it.
fn game() -> Pack {
    let mut game = pack(
        "game",
        &[],
        &[("dirt.ron", r#"(color: (1, 2, 3), tags: ["game:soil"])"#)],
    );
    game.tags.push(SOIL);
    game
}

/// ADR 0040's witness: two packs independent of each other each put a block of their own in the
/// game's tag; the tag is the union, whatever the order the packs are given in.
#[test]
fn independent_packs_join_a_tag_as_a_union_in_any_order() {
    let peat = pack(
        "bog",
        &["game"],
        &[("peat.ron", r#"(color: (1, 2, 3), tags: ["game:soil"])"#)],
    );
    let loam = pack(
        "farm",
        &["game"],
        &[("loam.ron", r#"(color: (1, 2, 3), tags: ["game:soil"])"#)],
    );
    let first = load(&[game(), peat, loam]).unwrap();
    let soil = first.tags.get("game:soil").unwrap();
    let members: Vec<&str> = soil.members.iter().map(String::as_str).collect();
    assert_eq!(members, ["bog:peat", "farm:loam", "game:dirt"]);
    assert_eq!(soil.declared_in, "game/tags/blocks/soil.ron");
    assert_eq!(soil.description, "Blocks plants grow on.");
    let peat = pack(
        "bog",
        &["game"],
        &[("peat.ron", r#"(color: (1, 2, 3), tags: ["game:soil"])"#)],
    );
    let loam = pack(
        "farm",
        &["game"],
        &[("loam.ron", r#"(color: (1, 2, 3), tags: ["game:soil"])"#)],
    );
    let again = load(&[loam, peat, game()]).unwrap();
    assert_eq!(again.tags, first.tags);
}

/// A misspelled tag, a tag of a pack not depended on, a tag listed twice: positioned errors,
/// all reported, never a silently empty or widened set.
#[test]
fn a_tag_mistake_is_a_positioned_error() {
    let mods = pack(
        "mods",
        &["game"],
        &[
            ("typo.ron", r#"(color: (1, 2, 3), tags: ["game:sol"])"#),
            (
                "twice.ron",
                r#"(color: (1, 2, 3), tags: ["game:soil", "game:soil"])"#,
            ),
        ],
    );
    let stranger = pack(
        "stranger",
        &[],
        &[("moss.ron", r#"(color: (1, 2, 3), tags: ["game:soil"])"#)],
    );
    let found = errors(load(&[game(), mods, stranger]));
    assert!(
        found.contains(&ContentError::UnknownTag {
            file: "content/mods/blocks/typo.ron:1".into(),
            tag: "game:sol".into(),
        }),
        "{found:?}"
    );
    assert!(found.contains(&ContentError::DuplicateTag {
        file: "content/mods/blocks/twice.ron:1".into(),
        tag: "game:soil".into(),
    }));
    assert!(found.contains(&ContentError::TagOutOfReach {
        file: "content/stranger/blocks/moss.ron:1".into(),
        tag: "game:soil".into(),
        pack: "stranger".into(),
    }));
    assert_eq!(found.len(), 3, "{found:?}");
}

/// A declared tag no block joins is there, empty (the content report warns about it); a bad
/// tag file is an error naming it.
#[test]
fn tag_files_are_checked_and_an_unused_tag_stays_empty() {
    let mut lonely = pack("lonely", &[], &[]);
    lonely.tags.push(("unused.ron", "()"));
    let loaded = load(&[lonely]).unwrap();
    assert!(loaded.tags.get("lonely:unused").unwrap().members.is_empty());

    let mut bad = pack("bad", &[], &[]);
    bad.tags.push(("Soil.ron", "()"));
    bad.tags.push(("wet.ron", r#"(descripton: "typo")"#));
    let found = errors(load(&[bad]));
    assert!(found.contains(&ContentError::InvalidFileName {
        file: "content/bad/tags/blocks/Soil.ron".into(),
        extension: "ron",
    }));
    assert!(
        found
            .iter()
            .any(|e| matches!(e, ContentError::Parse { file, .. } if file == "content/bad/tags/blocks/wet.ron")),
        "{found:?}"
    );
}

/// The single-pack loader has no tag files: a block joining a tag needs the pack set's loader.
#[test]
fn the_single_pack_loader_refuses_tags() {
    let files = [
        AIR,
        ("dirt.ron", r#"(color: (1, 2, 3), tags: ["mossholm:soil"])"#),
    ];
    let result = crate::blocks::load_engine_pack("content/mossholm", ENGINE, &files);
    let Err(LoadError::Invalid(found)) = result else {
        panic!("expected content errors, got {result:?}");
    };
    assert_eq!(
        found,
        [ContentError::UnknownTag {
            file: "content/mossholm/blocks/dirt.ron:1".into(),
            tag: "mossholm:soil".into(),
        }]
    );
}

const PLANT: &str = r##"(solid: false, opaque: false, color: (1, 2, 3),
    components: [requires_support(side: below, on: ["#game:soil"])])"##;

/// ADR 0040's witness: two packs independent of each other each put a soil block of their own
/// in the game's tag; the game's plant, naming the tag, stands on both and on the game's dirt,
/// exactly as it would on the three names written out, and on nothing else. A world's
/// registry, rebuilt from the content's, keeps the tag (`assign_block_ids`).
#[test]
fn a_plant_naming_a_tag_stands_on_every_packs_soil() {
    let mut game = game();
    game.blocks.push(("flower.ron", PLANT.to_owned()));
    game.blocks
        .push(("stone.ron", "(color: (1, 2, 3))".to_owned()));
    let peat = pack(
        "bog",
        &["game"],
        &[("peat.ron", r#"(color: (1, 2, 3), tags: ["game:soil"])"#)],
    );
    let loam = pack(
        "farm",
        &["game"],
        &[("loam.ron", r#"(color: (1, 2, 3), tags: ["game:soil"])"#)],
    );
    let content = load(&[game, peat, loam]).unwrap().registry;
    let rows: Vec<game_voxel::registry::BlockNameRow> = content
        .iter()
        .map(|(id, name, _, _)| game_voxel::registry::BlockNameRow {
            id,
            name: name.to_owned(),
        })
        .collect();
    let world = crate::blocks::assign_block_ids(&content, &rows)
        .unwrap()
        .registry;
    for registry in [&content, &world] {
        let id = |name: &str| registry.id_of(name).unwrap();
        let flower = id("game:flower");
        for soil in ["game:dirt", "bog:peat", "farm:loam"] {
            assert!(registry.stands_on(flower, id(soil)), "{soil}");
        }
        assert!(!registry.stands_on(flower, id("game:stone")));
    }
    assert_eq!(world.tag_defs(), content.tag_defs());
}

/// A reader naming a tag no pack declares (a typo in `on` or in a `connects` group), or a tag
/// of a pack it does not depend on, fails at load with its file; a `connects` group is a tag.
#[test]
fn a_reader_naming_an_undeclared_tag_is_refused() {
    let mut game = game();
    game.blocks
        .push(("flower.ron", PLANT.replace("#game:soil", "#game:soill")));
    game.blocks.push((
        "fence.ron",
        r#"(color: (1, 2, 3), components: [connects(group: "game:woood")])"#.to_owned(),
    ));
    let stranger = pack("stranger", &[], &[("weed.ron", PLANT)]);
    let found = errors(load(&[game, stranger]));
    for (file, tag) in [
        ("content/game/blocks/flower.ron:2", "game:soill"),
        ("content/game/blocks/fence.ron:1", "game:woood"),
    ] {
        assert!(
            found.contains(&ContentError::UnknownTag {
                file: file.into(),
                tag: tag.into(),
            }),
            "{found:?}"
        );
    }
    assert!(found.contains(&ContentError::TagOutOfReach {
        file: "content/stranger/blocks/weed.ron:2".into(),
        tag: "game:soil".into(),
        pack: "stranger".into(),
    }));
}

/// A plant whose only support is a tag no block joins may stand nowhere, never everywhere.
#[test]
fn a_plant_on_an_empty_tag_stands_nowhere() {
    let mut game = pack(
        "game",
        &[],
        &[("flower.ron", PLANT), ("dirt.ron", "(color: (1, 2, 3))")],
    );
    game.tags.push(SOIL);
    let registry = load(&[game]).unwrap().registry;
    let flower = registry.id_of("game:flower").unwrap();
    let dirt = registry.id_of("game:dirt").unwrap();
    assert!(!registry.stands_on(flower, dirt));
}

/// The loader keeps the snapshot's bound: the tags `on` lists name hold at most one member per
/// block id in all, so what loads always makes a snapshot clients accept.
#[test]
fn more_tag_memberships_than_ids_are_refused() {
    let mut game = pack(
        "game",
        &[],
        &[
            (
                "dirt.ron",
                r#"(color: (1, 2, 3), tags: ["game:a", "game:b", "game:c"])"#,
            ),
            (
                "peat.ron",
                r#"(color: (1, 2, 3), tags: ["game:a", "game:b", "game:c"])"#,
            ),
            (
                "flower.ron",
                r##"(solid: false, opaque: false, color: (1, 2, 3),
                    components: [requires_support(side: below, on: ["#game:a", "#game:b", "#game:c"])])"##,
            ),
        ],
    );
    game.tags = vec![("a.ron", "()"), ("b.ron", "()"), ("c.ron", "()")];
    // Air, dirt, peat, the flower: four ids, six memberships.
    let found = errors(load(&[game]));
    assert!(
        found
            .iter()
            .any(|e| matches!(e, ContentError::OutOfRange { at, .. } if at == "tags/blocks")),
        "{found:?}"
    );
}

/// ADR 0034's witness T4 with ADR 0040: a fence of another pack naming the game's wood tag as
/// its group joins the game's fence (both depend on the tag's pack); a fence of another group
/// does not.
#[test]
fn fences_of_two_packs_sharing_a_group_tag_join() {
    let fence =
        |group: &str| format!(r#"(color: (1, 2, 3), components: [connects(group: "{group}")])"#);
    let mut game = pack("game", &[], &[]);
    game.blocks.push(("oak_fence.ron", fence("game:wood")));
    game.blocks.push(("stone_fence.ron", fence("game:stone")));
    game.tags = vec![("wood.ron", "()"), ("stone.ron", "()")];
    let mut mods = pack("mods", &["game"], &[]);
    mods.blocks.push(("birch_fence.ron", fence("game:wood")));
    let registry = load(&[game, mods]).unwrap().registry;
    let id = |name: &str| registry.id_of(name).unwrap();
    assert!(registry.connects(id("mods:birch_fence"), id("game:oak_fence")));
    assert!(registry.connects(id("game:oak_fence"), id("mods:birch_fence")));
    assert!(!registry.connects(id("mods:birch_fence"), id("game:stone_fence")));
}

/// ADR 0041: the shipped oak gate's sides (across its facing) join the wooden fences and the
/// walls of any material, open or closed; its front and back join nothing.
#[test]
fn a_gates_sides_join_fences_and_walls_whatever_its_opening() {
    use game_voxel::{Cell, Face, shape::CONNECTION_FACES};
    let registry = crate::test_support::shipped_registry();
    let id = |key: &str| registry.id_of(key).unwrap();
    let bit = |face: Face| 1 << CONNECTION_FACES.iter().position(|f| *f == face).unwrap();
    for open in ["closed", "front", "back"] {
        let gate = id(&format!(
            "mossholm_survival:oak_planks_gate[facing=east,open={open}]"
        ));
        for neighbour in [
            "mossholm_survival:oak_planks_fence",
            "mossholm_survival:stone_wall",
            "mossholm_survival:cobblestone_wall",
        ] {
            let fence = id(neighbour);
            // The gate south of the fence: its north face, a side of an east-facing gate.
            let south = registry.connection_mask(fence, |face| {
                (face == Face::PosZ).then(|| Cell::single(gate))
            });
            assert_eq!(
                south & bit(Face::PosZ),
                bit(Face::PosZ),
                "{neighbour} {open}"
            );
            // The gate east of the fence: its west face, its back.
            let east = registry.connection_mask(fence, |face| {
                (face == Face::PosX).then(|| Cell::single(gate))
            });
            assert_eq!(east & bit(Face::PosX), 0, "{neighbour} {open}");
        }
    }
}

/// Audit 2, COMPOSANTS-06: a pack made for the shipped game aims at a kind of ground by the game's
/// tag, and extends it with a block of its own. Failed before: no such tag, and a block of the game
/// cannot be named in `on` from another pack.
#[test]
fn a_pack_aims_at_the_shipped_games_materials_and_extends_them() {
    use crate::test_support::{
        ENGINE_BLOCK_FILES, GAME_BLOCK_FILES, GAME_MANIFEST, GAME_TAG_FILES,
    };

    let plant = r##"(solid: false, opaque: false, color: (1, 1, 1), components: [
        requires_support(side: below, on: ["#mossholm_survival:soil"]),
    ])"##;
    let peat = r#"(color: (1, 2, 3), tags: ["mossholm_survival:soil"])"#;
    let bog = manifest("bog", &["mossholm_survival"]);
    let registry = load_packs(&[
        PackSource {
            dir: "content/mossholm",
            manifest: crate::test_support::ENGINE_MANIFEST,
            block_files: &ENGINE_BLOCK_FILES,
            tag_files: &[],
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
        },
        PackSource {
            dir: "content/mossholm_survival",
            manifest: GAME_MANIFEST,
            block_files: &GAME_BLOCK_FILES,
            tag_files: &GAME_TAG_FILES,
            item_files: &crate::test_support::GAME_ITEM_FILES,
            item_change_files: &[],
            projectile_files: &crate::test_support::GAME_PROJECTILE_FILES,
            body_files: &crate::test_support::GAME_BODY_FILES,
            body_change_files: &[],
            screen_files: &crate::test_support::GAME_SCREEN_FILES,
            sky_files: &crate::test_support::GAME_SKY_FILES,
            gauge_files: &crate::test_support::GAME_GAUGE_FILES,
            gauge_change_files: &[],
            mode_files: &crate::test_support::GAME_MODE_FILES,
            mode_change_files: &[],
            hand_files: &crate::test_support::GAME_HAND_FILES,
        },
        PackSource {
            dir: "content/bog",
            manifest: &bog,
            block_files: &[("fern.ron", plant), ("peat.ron", peat)],
            tag_files: &[],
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
        },
    ])
    .unwrap()
    .registry;
    let id = |name: &str| registry.id_of(name).unwrap();
    for ground in [
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "bog:peat",
    ] {
        assert!(registry.stands_on(id("bog:fern"), id(ground)), "{ground}");
    }
    assert!(!registry.stands_on(id("bog:fern"), id("mossholm_survival:stone")));
}

/// Every tag the shipped game declares says what it means and has members; and the tags no block of
/// the game reads change nothing of its content: same ids, same hash as without them.
#[test]
fn the_shipped_games_tags_are_filled_and_change_no_content() {
    let shipped = crate::test_support::shipped();
    for (id, tag) in &shipped.tags {
        assert!(
            !tag.description.is_empty() && !tag.members.is_empty(),
            "{id}"
        );
    }
    let read = ["sand", "signals", "soil", "speleothems", "stone", "wood"]
        .map(|t| format!("mossholm_survival:{t}"));
    let without: Vec<(&str, String)> = crate::test_support::GAME_BLOCK_FILES
        .iter()
        .map(|&(file, src)| {
            let unread = shipped.tags.keys().filter(|id| !read.contains(id));
            let src = unread.fold(src.to_owned(), |src, id| {
                // Beside others in its list, then alone in it.
                src.replace(&format!(r#"["{id}", "#), "[")
                    .replace(&format!(r#", "{id}"]"#), "]")
                    .replace(&format!(r#"tags: ["{id}"],"#), "")
                    .replace(&format!(r#", tags: ["{id}"])"#), ")")
            });
            (file, src)
        })
        .collect();
    let files: Vec<(&str, &str)> = without.iter().map(|(f, src)| (*f, src.as_str())).collect();
    let bare = crate::test_support::shipped_with(&files).unwrap();
    for (id, tag) in bare.tags.iter().filter(|(id, _)| !read.contains(id)) {
        assert!(tag.members.is_empty(), "{id} was not taken out");
    }
    assert_eq!(bare.registry, shipped.registry);
    assert_eq!(
        crate::snapshot::build_snapshot(
            &bare.registry,
            &bare.items,
            &bare.bodies,
            &bare.screens,
            &bare.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
        .unwrap()
        .hash,
        crate::snapshot::build_snapshot(
            &shipped.registry,
            &shipped.items,
            &shipped.bodies,
            &shipped.screens,
            &shipped.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
        .unwrap()
        .hash
    );
}
