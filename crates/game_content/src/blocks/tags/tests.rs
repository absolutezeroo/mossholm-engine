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
    }];
    for (pack, (blocks, tags)) in packs.iter().zip(&files[1..]) {
        sources.push(PackSource {
            dir: &pack.dir,
            manifest: &pack.manifest,
            block_files: blocks,
            tag_files: tags,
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
    let result = crate::load_core_pack("content/mossholm", ENGINE, &files);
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
