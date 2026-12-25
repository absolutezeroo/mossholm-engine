use super::*;
use crate::{LoadError, LoadedPacks, PackSource, load_packs};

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
        body_files: &[],
    }];
    for (pack, (blocks, tags)) in packs.iter().zip(&files[1..]) {
        sources.push(PackSource {
            dir: &pack.dir,
            manifest: &pack.manifest,
            block_files: blocks,
            tag_files: tags,
            item_files: &[],
            body_files: &[],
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
    assert_eq!(soil.declared_in, "game/block_tags/soil.ron");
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
            file: "content/mods/blocks/typo.ron".into(),
            tag: "game:sol".into(),
        }),
        "{found:?}"
    );
    assert!(found.contains(&ContentError::DuplicateTag {
        file: "content/mods/blocks/twice.ron".into(),
        tag: "game:soil".into(),
    }));
    assert!(found.contains(&ContentError::TagOutOfReach {
        file: "content/stranger/blocks/moss.ron".into(),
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
        file: "content/bad/block_tags/Soil.ron".into(),
        extension: "ron",
    }));
    assert!(
        found
            .iter()
            .any(|e| matches!(e, ContentError::Parse { file, .. } if file == "content/bad/block_tags/wet.ron")),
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
    let result = crate::load_engine_pack("content/mossholm", ENGINE, &files);
    let Err(LoadError::Invalid(found)) = result else {
        panic!("expected content errors, got {result:?}");
    };
    assert_eq!(
        found,
        [ContentError::UnknownTag {
            file: "content/mossholm/blocks/dirt.ron".into(),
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
    let rows: Vec<game_voxel::BlockNameRow> = content
        .iter()
        .map(|(id, name, _, _)| game_voxel::BlockNameRow {
            id,
            name: name.to_owned(),
        })
        .collect();
    let world = crate::assign_block_ids(&content, &rows).unwrap().registry;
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
        ("content/game/blocks/flower.ron", "game:soill"),
        ("content/game/blocks/fence.ron", "game:woood"),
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
        file: "content/stranger/blocks/weed.ron".into(),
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
            .any(|e| matches!(e, ContentError::OutOfRange { at, .. } if at == "block_tags")),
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
    use game_voxel::{CONNECTION_FACES, Cell, Face};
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
