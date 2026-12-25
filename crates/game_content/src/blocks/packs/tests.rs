use super::*;
use crate::content_hash;
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, GAME_PACK_ID};
use game_voxel::BlockId;

const AIR: &str =
    "(solid: false, opaque: false, breakable: false, placeable: false, color: (0, 0, 0))";
const ROCK: &str = "(color: (1, 2, 3))";
const ENGINE: &str = r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#;
const ENGINE_FILES: &[(&str, &str)] = &[("air.ron", AIR)];

fn game(id: &str, depends: &str) -> String {
    format!(r#"(id: "{id}", version: "1.0.0", api_version: 1, depends: [{depends}])"#)
}

const ON_ENGINE: &str = r#"(id: "mossholm", version: "^0.1")"#;

fn source<'a>(
    dir: &'a str,
    manifest: &'a str,
    block_files: &'a [(&'a str, &'a str)],
) -> PackSource<'a, &'a str> {
    PackSource {
        dir,
        manifest,
        block_files,
        tag_files: &[],
        item_files: &[],
        body_files: &[],
    }
}

fn manifest(src: &str) -> PackManifest {
    crate::parse_manifest(src).unwrap()
}

fn invalid(result: Result<LoadedPacks, LoadError>) -> Vec<ContentError> {
    match result {
        Err(LoadError::Invalid(errors)) => errors,
        other => panic!("expected content errors, got {other:?}"),
    }
}

/// ADR 0039's confirmation: the engine pack alone holds air and no gameplay block, and loads
/// as the single-pack loader loads it; the shipped game pack comes beside it.
#[test]
fn the_engine_pack_holds_only_air_and_the_game_comes_beside_it() {
    let alone = crate::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, ENGINE_BLOCK_FILES).unwrap();
    let engine = load_packs(&[source(ENGINE_DIR, ENGINE_MANIFEST, ENGINE_BLOCK_FILES)]).unwrap();
    assert_eq!(engine.registry, alone);
    // Air makes no item.
    assert!(engine.items.is_empty());
    assert_eq!(
        content_hash(&engine.registry, &engine.items, &engine.bodies),
        content_hash(&alone, &Default::default(), &Default::default())
    );
    let names: Vec<&str> = engine.registry.iter().map(|(_, name, _, _)| name).collect();
    assert_eq!(names, [AIR_NAME]);

    let shipped = crate::test_support::shipped();
    let ids: Vec<&str> = shipped.manifests.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["mossholm", GAME_PACK_ID]);
    assert_eq!(shipped.game_pack().map(|m| m.id.as_str()), Ok(GAME_PACK_ID));
    assert_eq!(
        shipped
            .sources
            .get("mossholm_survival:stone")
            .map(String::as_str),
        Some("mossholm_survival/blocks/stone.ron")
    );
    assert!(
        shipped
            .registry
            .iter()
            .skip(1)
            .all(|(_, name, _, _)| name.starts_with("mossholm_survival:")),
        "every block but air is the game's"
    );
}

#[test]
fn a_game_pack_loads_after_the_engine_its_blocks_sorted_after_air() {
    let survival = game("survival", ON_ENGINE);
    let files: &[(&str, &str)] = &[("stone.ron", ROCK), ("dirt.ron", ROCK)];
    let loaded = load_packs(&[
        source("content/survival", &survival, files),
        source("content/mossholm", ENGINE, ENGINE_FILES),
    ])
    .unwrap();
    let ids: Vec<&str> = loaded.manifests.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["mossholm", "survival"]);
    let registry = &loaded.registry;
    assert_eq!(registry.id_of(AIR_NAME), Some(BlockId::AIR));
    assert_eq!(registry.id_of("survival:dirt"), Some(BlockId(1)));
    assert_eq!(registry.id_of("survival:stone"), Some(BlockId(2)));
    assert_eq!(
        loaded.sources.get("survival:dirt").map(String::as_str),
        Some("survival/blocks/dirt.ron")
    );
    assert!(loaded.manifest("survival").is_some());
}

/// A small pack of plants may name more blocks in its `on` lists than it has: the bound is the
/// snapshot's, one per block state of the whole set. Failed before: refused at the pack's own
/// count of blocks.
#[test]
fn a_small_pack_of_plants_names_its_grounds() {
    let plant = r#"(solid: false, color: (1, 1, 1), components: [requires_support(side: below, on: ["plants:clay", "plants:soil"])])"#;
    let plants = game("plants", ON_ENGINE);
    let files: &[(&str, &str)] = &[
        ("clay.ron", ROCK),
        ("soil.ron", ROCK),
        ("fern.ron", plant),
        ("reed.ron", plant),
        ("rose.ron", plant),
    ];
    // 6 names for 5 blocks: with the engine's air, 6 states.
    let loaded = load_packs(&[
        source("content/mossholm", ENGINE, ENGINE_FILES),
        source("content/plants", &plants, files),
    ])
    .unwrap();
    crate::build_snapshot(&loaded.registry, &loaded.items, &loaded.bodies).unwrap();
    let id = |name: &str| loaded.registry.id_of(name).unwrap();
    assert!(
        loaded
            .registry
            .stands_on(id("plants:rose"), id("plants:soil"))
    );
}

#[test]
fn the_ids_do_not_depend_on_the_order_the_packs_are_given_in() {
    let (a, b) = (game("aaa", ON_ENGINE), game("bbb", ON_ENGINE));
    let a_files: &[(&str, &str)] = &[("x.ron", ROCK)];
    let b_files: &[(&str, &str)] = &[("x.ron", ROCK), ("y.ron", ROCK)];
    let packs = [
        source("content/mossholm", ENGINE, ENGINE_FILES),
        source("content/aaa", &a, a_files),
        source("content/bbb", &b, b_files),
    ];
    let first = load_packs(&packs).unwrap();
    for order in [[2, 1, 0], [1, 2, 0], [2, 0, 1]] {
        let shuffled = order.map(|i| packs[i]);
        let again = load_packs(&shuffled).unwrap();
        assert_eq!(again.registry, first.registry);
        assert_eq!(again.manifests, first.manifests);
    }
    // Ties broken by pack id: `aaa` before `bbb`.
    assert_eq!(first.registry.id_of("aaa:x"), Some(BlockId(1)));
    assert_eq!(first.registry.id_of("bbb:x"), Some(BlockId(2)));
}

#[test]
fn a_dependency_loads_first_whatever_its_id() {
    let base = game("zzz_base", ON_ENGINE);
    let addon = game(
        "aaa_addon",
        &format!(r#"{ON_ENGINE}, (id: "zzz_base", version: "^1")"#),
    );
    let order = load_order(&[manifest(&addon), manifest(&base), manifest(ENGINE)]).unwrap();
    assert_eq!(order, [2, 1, 0]);
}

#[test]
fn every_ordering_error_is_reported_at_once() {
    let errors = load_order(&[
        manifest(&game("lonely", "")),
        manifest(&game(
            "needy",
            &format!(r#"{ON_ENGINE}, (id: "absent", version: "^1")"#),
        )),
        manifest(&game("picky", r#"(id: "mossholm", version: "^2")"#)),
        manifest(&game("picky", ON_ENGINE)),
    ])
    .unwrap_err();
    assert!(
        errors.contains(&ContentError::MissingEnginePack),
        "{errors:?}"
    );
    assert!(errors.contains(&ContentError::EngineDependency("lonely".into())));
    assert!(errors.contains(&ContentError::DuplicatePack("picky".into())));
    assert!(errors.contains(&ContentError::MissingDependency {
        pack: "needy".into(),
        dependency: "absent".into(),
        range: "^1".into(),
    }));
}

#[test]
fn a_dependency_outside_its_range_is_refused() {
    let errors = load_order(&[
        manifest(ENGINE),
        manifest(&game("picky", r#"(id: "mossholm", version: "^2")"#)),
    ])
    .unwrap_err();
    assert_eq!(
        errors,
        [ContentError::DependencyVersion {
            pack: "picky".into(),
            dependency: "mossholm".into(),
            range: "^2".into(),
            found: "0.1.0".into(),
        }]
    );
}

#[test]
fn a_cycle_is_refused_naming_its_packs() {
    let a = game("a", &format!(r#"{ON_ENGINE}, (id: "b", version: "^1")"#));
    let b = game("b", &format!(r#"{ON_ENGINE}, (id: "a", version: "^1")"#));
    let errors = load_order(&[manifest(ENGINE), manifest(&a), manifest(&b)]).unwrap_err();
    assert_eq!(
        errors,
        [ContentError::DependencyCycle(vec!["a".into(), "b".into()])]
    );
}

#[test]
fn the_engine_pack_must_define_air_and_every_packs_errors_are_listed() {
    let survival = game("survival", ON_ENGINE);
    let bad: &[(&str, &str)] = &[("Stone.ron", ROCK), ("dirt.ron", "(colour: (1, 2, 3))")];
    let errors = invalid(load_packs(&[
        source("content/mossholm", ENGINE, &[("stone.ron", ROCK)]),
        source("content/survival", &survival, bad),
    ]));
    assert!(errors.contains(&ContentError::MissingAir), "{errors:?}");
    assert!(
        errors.iter().any(|e| matches!(e,
            ContentError::InvalidFileName { file, .. } if file == "content/survival/blocks/Stone.ron")),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, ContentError::Parse { file, .. } if file == "content/survival/blocks/dirt.ron")),
        "{errors:?}"
    );
}

/// Audit A83: every bad manifest of the folder is named at once, with its file. Failed before:
/// loading stopped at the first one, so a folder of mods was mended one start at a time.
#[test]
fn every_bad_manifest_is_named_with_its_file() {
    let survival = game("survival", ON_ENGINE);
    let errors = invalid(load_packs(&[
        source("content/broken", "(id: 3)", &[]),
        source("content/mossholm", ENGINE, ENGINE_FILES),
        source("content/stone_age", &survival, &[]),
        source("content/empty", "", &[]),
    ]));
    let [
        ContentError::Parse { file: broken, .. },
        ContentError::PackFolder { dir, .. },
        ContentError::Parse { file: empty, .. },
    ] = errors.as_slice()
    else {
        panic!("{errors:?}");
    };
    assert_eq!(broken, "content/broken/pack.ron");
    assert_eq!(dir, "content/stone_age");
    assert_eq!(empty, "content/empty/pack.ron");
}

#[test]
fn a_game_pack_absent_from_the_set_is_named() {
    let addon = game(
        "addon",
        &format!(r#"{ON_ENGINE}, (id: "survival", version: "^1")"#),
    );
    let errors = invalid(load_packs(&[
        source("content/mossholm", ENGINE, ENGINE_FILES),
        source("content/addon", &addon, &[]),
    ]));
    assert_eq!(
        errors,
        [ContentError::MissingDependency {
            pack: "addon".into(),
            dependency: "survival".into(),
            range: "^1".into(),
        }]
    );
}

#[test]
fn a_pack_lives_in_the_folder_named_after_it() {
    let survival = game("survival", ON_ENGINE);
    let errors = invalid(load_packs(&[
        source("content/mossholm", ENGINE, ENGINE_FILES),
        source("content/stone_age", &survival, &[]),
    ]));
    assert_eq!(
        errors,
        [ContentError::PackFolder {
            dir: "content/stone_age".into(),
            id: "survival".into(),
        }]
    );
    // Either separator, a trailing one too.
    load_packs(&[
        source("D:\\games\\content\\mossholm\\", ENGINE, ENGINE_FILES),
        source("content/survival/", &survival, &[]),
    ])
    .unwrap();
}

#[test]
fn the_game_pack_is_the_one_pack_saying_so() {
    let as_game = |id: &str| {
        format!(
            r#"(id: "{id}", version: "1.0.0", api_version: 1, game: true, depends: [{ON_ENGINE}])"#
        )
    };
    let (one, other, plain) = (
        as_game("survival"),
        as_game("creative"),
        game("addon", ON_ENGINE),
    );
    let load = |packs: &[(&str, &str)]| {
        let mut sources = vec![source("content/mossholm", ENGINE, ENGINE_FILES)];
        sources.extend(
            packs
                .iter()
                .map(|(dir, manifest)| source(dir, manifest, &[])),
        );
        load_packs(&sources).unwrap()
    };
    let none = load(&[("content/addon", &plain)]);
    assert_eq!(none.game_pack(), Err(ContentError::NoGamePack));
    let single = load(&[("content/addon", &plain), ("content/survival", &one)]);
    assert_eq!(single.game_pack().map(|m| m.id.as_str()), Ok("survival"));
    let several = load(&[("content/survival", &one), ("content/creative", &other)]);
    assert_eq!(
        several.game_pack(),
        Err(ContentError::SeveralGamePacks(vec![
            "creative".into(),
            "survival".into()
        ]))
    );
}

/// Audit A81: every pack of the set is checked, not the engine's alone.
#[test]
fn a_pack_for_another_api_is_refused() {
    let later =
        format!(r#"(id: "later", version: "1.0.0", api_version: 2, depends: [{ON_ENGINE}])"#);
    assert_eq!(
        invalid(load_packs(&[
            source("content/mossholm", ENGINE, ENGINE_FILES),
            source("content/later", &later, &[("x.ron", ROCK)]),
        ])),
        [ContentError::ApiVersion {
            pack: "later".into(),
            found: 2,
        }]
    );
}

/// Audit A79: a former name belongs to one block of the whole set. Failed before: each pack was
/// checked alone, so two packs claiming one name loaded, and a world's blocks of that name became
/// the ones of the pack loaded first.
#[test]
fn a_former_name_is_claimed_by_one_block_of_all_the_packs() {
    let former = |id: &str, ids: &str| {
        format!(
            r#"(id: "{id}", version: "1.0.0", api_version: 1, depends: [{ON_ENGINE}],
                former_ids: [{ids}])"#
        )
    };
    let load = |a: (&str, &[(&str, &str)]), b: (&str, &[(&str, &str)])| {
        load_packs(&[
            source("content/bbb", b.0, b.1),
            source("content/mossholm", ENGINE, ENGINE_FILES),
            source("content/aaa", a.0, a.1),
        ])
    };
    let (a, b) = (game("aaa", ON_ENGINE), game("bbb", ON_ENGINE));
    let claims_old = |name| [(name, r#"(color: (1, 2, 3), aliases: ["old:x"])"#)];
    let shared = |first: &str, second: &str| ContentError::SharedAlias {
        alias: "old:x".into(),
        first: first.into(),
        second: second.into(),
    };

    // Written in both packs' files.
    assert_eq!(
        invalid(load((&a, &claims_old("p.ron")), (&b, &claims_old("q.ron")))),
        [shared("aaa:p", "bbb:q")]
    );
    // Claimed by a block's file and by the other pack's former id; then by two former ids.
    let was_old = former("bbb", r#""old""#);
    assert_eq!(
        invalid(load(
            (&a, &claims_old("p.ron")),
            (&was_old, &[("x.ron", ROCK)])
        )),
        [shared("aaa:p", "bbb:x")]
    );
    let too = former("aaa", r#""old""#);
    assert_eq!(
        invalid(load(
            (&too, &[("x.ron", ROCK)]),
            (&was_old, &[("x.ron", ROCK)])
        )),
        [shared("aaa:x", "bbb:x")]
    );
    // A block the other pack has today, whichever loads first.
    let taken = |block: &str, alias: &str| ContentError::InvalidAlias {
        block: block.into(),
        alias: alias.into(),
        reason: "another block has this name",
    };
    let claims_a = [("q.ron", r#"(color: (1, 2, 3), aliases: ["aaa:x"])"#)];
    assert_eq!(
        invalid(load((&a, &[("x.ron", ROCK)]), (&b, &claims_a))),
        [taken("bbb:q", "aaa:x")]
    );
    let was_b = former("aaa", r#""bbb""#);
    assert_eq!(
        invalid(load((&was_b, &[("x.ron", ROCK)]), (&b, &[("x.ron", ROCK)]))),
        [taken("aaa:x", "bbb:x")]
    );
    // One pack claiming a name twice is told once, by its own check.
    let twice = [
        ("p.ron", r#"(color: (1, 2, 3), aliases: ["old:x"])"#),
        ("q.ron", r#"(color: (1, 2, 3), aliases: ["old:x"])"#),
    ];
    assert_eq!(
        invalid(load((&a, &twice), (&b, &[]))),
        [ContentError::InvalidAlias {
            block: "aaa:q".into(),
            alias: "old:x".into(),
            reason: "another block claims it too",
        }]
    );
    // Former names of their own, and one block claiming one name both ways, load.
    let both_ways = [("x.ron", r#"(color: (1, 2, 3), aliases: ["old:x"])"#)];
    assert!(load((&too, &both_ways), (&b, &[("x.ron", ROCK)])).is_ok());
}

/// ADR 0039's amendment: a world loads the engine pack, its game and the game's dependencies,
/// never another game nor a pack only another game uses; a requested game must be installed.
#[test]
fn a_world_loads_its_game_and_what_the_game_needs() {
    let with = |id: &str, game: bool, depends: &[&str]| {
        let mut list = vec![ON_ENGINE.to_owned()];
        list.extend(
            depends
                .iter()
                .map(|dep| format!(r#"(id: "{dep}", version: "*")"#)),
        );
        manifest(&format!(
            r#"(id: "{id}", version: "1.0.0", api_version: 1, game: {game}, depends: [{}])"#,
            list.join(", ")
        ))
    };
    let manifests = [
        manifest(ENGINE),
        with("survival", true, &["trees"]),
        with("trees", false, &["soil"]),
        with("soil", false, &[]),
        with("creative", true, &["paint"]),
        with("paint", false, &[]),
    ];
    let set: Vec<String> = pack_set(&manifests, "survival").into_iter().collect();
    assert_eq!(set, ["mossholm", "soil", "survival", "trees"]);
    // The others, each with why: the server names them at its start.
    let left = packs_left_out(&manifests, "survival");
    let ids: Vec<&str> = left.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["creative", "paint"]);
    assert!(left[0].1.contains("another game"), "{left:?}");
    assert!(left[1].1.contains("depends on it"), "{left:?}");
    assert!(packs_left_out(&manifests[..1], "mossholm").is_empty());
    assert_eq!(
        choose_game(&manifests, Some("creative")).map(|m| m.id.as_str()),
        Ok("creative")
    );
    assert_eq!(
        choose_game(&manifests, Some("trees")),
        Err(ContentError::NotAGamePack("trees".into()))
    );
    assert_eq!(
        choose_game(&manifests, Some("absent")),
        Err(ContentError::GamePackAbsent("absent".into()))
    );
    assert_eq!(
        choose_game(&manifests, None),
        Err(ContentError::SeveralGamePacks(vec![
            "creative".into(),
            "survival".into()
        ]))
    );
}
