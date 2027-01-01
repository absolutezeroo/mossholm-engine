use super::*;
use crate::content_hash;
use crate::pack::pack_set;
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
    }
}

fn manifest(src: &str) -> PackManifest {
    crate::pack::parse_manifest(src).unwrap()
}

fn invalid(result: Result<LoadedPacks, LoadError>) -> Vec<ContentError> {
    match result {
        Err(LoadError::Invalid(errors)) => errors,
        other => panic!("expected content errors, got {other:?}"),
    }
}

/// The errors of a refused load without the place each is written at.
fn unplaced(errors: Vec<ContentError>) -> Vec<ContentError> {
    errors
        .into_iter()
        .map(|error| match error {
            ContentError::InFile { error, .. } => *error,
            other => other,
        })
        .collect()
}

/// ADR 0039's confirmation: the engine pack alone holds air and no gameplay block, and loads
/// as the single-pack loader loads it; the shipped game pack comes beside it.
#[test]
fn the_engine_pack_holds_only_air_and_the_game_comes_beside_it() {
    let alone =
        crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &ENGINE_BLOCK_FILES).unwrap();
    let engine = load_packs(&[source(ENGINE_DIR, ENGINE_MANIFEST, &ENGINE_BLOCK_FILES)]).unwrap();
    assert_eq!(engine.registry, alone);
    // Air makes no item.
    assert!(engine.items.is_empty());
    assert_eq!(
        content_hash(
            &engine.registry,
            &engine.items,
            &engine.bodies,
            &engine.screens,
            &engine.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        ),
        content_hash(
            &alone,
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &Default::default(),
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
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
    crate::snapshot::build_snapshot(
        &loaded.registry,
        &loaded.items,
        &loaded.bodies,
        &loaded.screens,
        &loaded.skies,
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
    .unwrap();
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

/// Every bad manifest of the folder is named at once, with its file. Failed before:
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

/// Every pack of the set is checked, not the engine's alone.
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

/// A former name belongs to one block of the whole set. Failed before: each pack was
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
        unplaced(invalid(load(
            (&a, &claims_old("p.ron")),
            (&b, &claims_old("q.ron"))
        ))),
        [shared("aaa:p", "bbb:q")]
    );
    // Claimed by a block's file and by the other pack's former id; then by two former ids.
    let was_old = former("bbb", r#""old""#);
    assert_eq!(
        unplaced(invalid(load(
            (&a, &claims_old("p.ron")),
            (&was_old, &[("x.ron", ROCK)])
        ))),
        [shared("aaa:p", "bbb:x")]
    );
    let too = former("aaa", r#""old""#);
    assert_eq!(
        unplaced(invalid(load(
            (&too, &[("x.ron", ROCK)]),
            (&was_old, &[("x.ron", ROCK)])
        ))),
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
        unplaced(invalid(load((&a, &[("x.ron", ROCK)]), (&b, &claims_a)))),
        [taken("bbb:q", "aaa:x")]
    );
    let was_b = former("aaa", r#""bbb""#);
    assert_eq!(
        unplaced(invalid(load(
            (&was_b, &[("x.ron", ROCK)]),
            (&b, &[("x.ron", ROCK)])
        ))),
        [taken("aaa:x", "bbb:x")]
    );
    // One pack claiming a name twice is told once, by its own check.
    let twice = [
        ("p.ron", r#"(color: (1, 2, 3), aliases: ["old:x"])"#),
        ("q.ron", r#"(color: (1, 2, 3), aliases: ["old:x"])"#),
    ];
    assert_eq!(
        unplaced(invalid(load((&a, &twice), (&b, &[])))),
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

/// A manifest depending on the engine pack and on `depends`, any version.
fn with(id: &str, game: bool, depends: &[&str]) -> PackManifest {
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
}

/// ADR 0039's amendment: a world loads the engine pack, its game and the game's dependencies,
/// never another game nor a pack only another game uses; a requested game must be installed.
#[test]
fn a_world_loads_its_game_and_what_the_game_needs() {
    let manifests = [
        manifest(ENGINE),
        with("survival", true, &["trees"]),
        with("trees", false, &["soil"]),
        with("soil", false, &[]),
        with("creative", true, &["paint"]),
        with("paint", false, &[]),
    ];
    let load = pack_set(&manifests, ["survival"]);
    let set: Vec<&str> = load.iter().map(String::as_str).collect();
    assert_eq!(set, ["mossholm", "soil", "survival", "trees"]);
    // The others, each with why: the server names them at its start.
    let left = packs_left_out(&manifests, "survival", &load);
    let ids: Vec<&str> = left.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["creative", "paint"]);
    assert!(left[0].1.contains("another game"), "{left:?}");
    assert!(left[1].1.contains("depends on it"), "{left:?}");
    let engine = pack_set(&manifests[..1], ["mossholm"]);
    assert!(packs_left_out(&manifests[..1], "mossholm", &engine).is_empty());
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

fn choice(game: Option<&str>, add_ons: &[&str]) -> PackChoice {
    PackChoice {
        game: game.map(str::to_owned),
        add_ons: add_ons.iter().map(|id| (*id).to_owned()).collect(),
    }
}

fn ids(set: &BTreeSet<String>) -> Vec<&str> {
    set.iter().map(String::as_str).collect()
}

/// Two games, a library, and the add-ons of one, the other or both.
fn folder_of_two_games() -> [PackManifest; 7] {
    [
        manifest(ENGINE),
        with("survival", true, &["library"]),
        with("library", false, &[]),
        with("creative", true, &[]),
        with("lamps", false, &["survival", "wires"]),
        with("wires", false, &[]),
        with("easel", false, &["creative"]),
    ]
}

/// Audit 2, MODULARITE-01: a world loads the add-on packs it chose with all they depend on.
/// Failed before: a pack only an author's own pack knew of was never loaded, in any world.
#[test]
fn a_world_loads_the_add_ons_it_chose_and_what_they_need() {
    let manifests = folder_of_two_games();
    let chosen = choose_packs(&manifests, &choice(Some("survival"), &["lamps"])).unwrap();
    assert_eq!(chosen.game, "survival");
    assert_eq!(
        ids(&chosen.load),
        ["lamps", "library", "mossholm", "survival", "wires"]
    );
    assert!(chosen.absent.is_empty());
    let plain = choose_packs(&manifests, &choice(Some("survival"), &[])).unwrap();
    assert_eq!(ids(&plain.load), ["library", "mossholm", "survival"]);
    // A pack the game loads anyway may be named too.
    let named = choose_packs(&manifests, &choice(Some("survival"), &["library"])).unwrap();
    assert_eq!(named.load, plain.load);
    // One that is not installed is said to be, and loads nothing.
    let gone = choose_packs(&manifests, &choice(Some("survival"), &["gone", "wires"])).unwrap();
    assert_eq!(ids(&gone.absent), ["gone"]);
    assert_eq!(ids(&gone.add_ons), ["gone", "wires"]);
    assert_eq!(
        ids(&gone.load),
        ["library", "mossholm", "survival", "wires"]
    );
}

/// Review of ADR 0072: a world made before a pack was renamed names it by its former id, its game
/// as an add-on. Failed before: the pack read as not installed, and the removal of its blocks was
/// offered. An installed id always wins, and one that two packs had is refused naming them, to the
/// worlds that name it alone.
#[test]
fn a_renamed_pack_is_found_by_its_former_id() {
    let renamed = |id: &str, game: bool, former: &str| {
        let mut pack = with(id, game, &[]);
        pack.former_ids.push(former.to_owned());
        pack
    };
    let mut manifests = vec![
        manifest(ENGINE),
        renamed("survival", true, "base"),
        renamed("lights", false, "lamps"),
    ];
    let old = choice(Some("base"), &["gone", "lamps"]);
    let chosen = choose_packs(&manifests, &old).unwrap();
    assert_eq!(chosen.game, "survival");
    assert_eq!(ids(&chosen.add_ons), ["gone", "lights"]);
    assert_eq!(ids(&chosen.absent), ["gone"]);
    assert_eq!(ids(&chosen.load), ["lights", "mossholm", "survival"]);
    let former = FormerIds::of(&manifests);
    assert_eq!(former.today("lamps"), "lights");
    assert_eq!(former.today("lights"), "lights");
    assert_eq!(former.today("gone"), "gone");

    // Another pack took the id over: it is the one meant.
    manifests.push(with("lamps", false, &[]));
    let chosen = choose_packs(&manifests, &old).unwrap();
    assert_eq!(ids(&chosen.add_ons), ["gone", "lamps"]);
    assert_eq!(FormerIds::of(&manifests).today("lamps"), "lamps");

    // Two packs had it.
    manifests.pop();
    manifests.push(renamed("bulbs", false, "lamps"));
    manifests.push(renamed("creative", true, "base"));
    let shared = |id: &str, packs: [&str; 2]| ContentError::SharedPackId {
        id: id.into(),
        packs: packs.map(str::to_owned).to_vec(),
    };
    assert_eq!(
        choose_game(&manifests, Some("base")),
        Err(shared("base", ["creative", "survival"]))
    );
    assert_eq!(
        choose_packs(&manifests, &choice(Some("survival"), &["lamps"])),
        Err(LoadError::Invalid(vec![shared(
            "lamps",
            ["bulbs", "lights"]
        )]))
    );
    assert_eq!(FormerIds::of(&manifests).today("lamps"), "lamps");
    assert!(choose_packs(&manifests, &choice(Some("survival"), &["lights"])).is_ok());
}

#[test]
fn an_add_on_is_no_game_and_needs_no_other_game() {
    let manifests = folder_of_two_games();
    let wanted = choice(Some("survival"), &["creative", "easel", "wires"]);
    let Err(LoadError::Invalid(errors)) = choose_packs(&manifests, &wanted) else {
        panic!("two packs of another game were accepted");
    };
    assert_eq!(
        errors,
        [
            ContentError::AddOnIsAGame("creative".into()),
            ContentError::AddOnOfAnotherGame {
                pack: "easel".into(),
                game: "creative".into(),
                world: "survival".into(),
            }
        ]
    );
}

/// What the form of a new world offers, and why the rest is not loaded.
#[test]
fn a_games_add_ons_are_the_packs_a_world_of_it_can_choose() {
    let mut manifests = folder_of_two_games().to_vec();
    manifests.push(with("broken", false, &["nowhere"]));
    let offered = |game: &str| -> Vec<String> {
        add_ons_of(&manifests, game)
            .into_iter()
            .map(|pack| pack.id.clone())
            .collect()
    };
    assert_eq!(offered("survival"), ["lamps", "wires"]);
    assert_eq!(offered("creative"), ["easel", "library", "wires"]);
    // A check of the folder leaves out the other game's packs alone, never a broken one.
    let checked = packs_made_for(&manifests, "survival");
    assert_eq!(
        ids(&checked),
        [
            "broken", "lamps", "library", "mossholm", "survival", "wires"
        ]
    );

    let load = choose_packs(&manifests, &choice(Some("survival"), &["wires"]))
        .unwrap()
        .load;
    let left = packs_left_out(&manifests, "survival", &load);
    let why = |id: &str| -> &str {
        left.iter()
            .find(|(pack, _)| pack == id)
            .map_or("", |(_, why)| why)
    };
    assert_eq!(left.len(), 4, "{left:?}");
    assert!(why("broken").contains("nowhere"), "{left:?}");
    assert!(why("creative").contains("another game"), "{left:?}");
    assert!(why("easel").contains("`creative`"), "{left:?}");
    assert!(why("lamps").contains("`packs`"), "{left:?}");
}

/// Audit 2, COMPOSANTS-11: a mistake that named the block alone is told with its file, line and
/// column; one of a whole list of components had the position 0:0.
#[test]
fn every_mistake_of_a_block_says_where_it_is_written() {
    let manifest = format!(
        r#"(id: "mods", version: "1.0.0", api_version: 1,
            depends: [{ON_ENGINE}],
            former_ids: ["old"])"#
    );
    let files: &[(&str, &str)] = &[
        (
            "alias.ron",
            "// Was \"old:gone\".\n(\n    color: (1, 2, 3),\n    aliases: [\"Not A Name\"],\n)",
        ),
        (
            "cutout.ron",
            "(\n    color: (1, 2, 3),\n    render: cutout,\n)",
        ),
        (
            "default.ron",
            "(\n    color: (1, 2, 3),\n    properties: { \"lit\": bool },\n    default: { \"lit\": \"maybe\" },\n)",
        ),
        (
            "property.ron",
            "(\n    color: (1, 2, 3),\n    properties: {\n        \"age\": int(3, 3),\n    },\n)",
        ),
        (
            "reserved.ron",
            "(\n    color: (1, 2, 3),\n    properties: { \"facing\": bool },\n)",
        ),
        (
            "states.ron",
            "(\n    color: (1, 2, 3),\n\n    properties: { \"age\": int(0, 99), \"wet\": bool, \"lit\": bool },\n)",
        ),
    ];
    let told: Vec<String> = invalid(load_packs(&[
        source("content/mossholm", ENGINE, ENGINE_FILES),
        source("content/mods", &manifest, files),
    ]))
    .iter()
    .map(ToString::to_string)
    .collect();
    for expected in [
        "alias.ron:4:15: block `mods:alias`: alias",
        "cutout.ron:3:5: block `mods:cutout` is drawn cutout",
        "default.ron:4:16: block `mods:default`: default of `lit`",
        "property.ron:4:9: block `mods:property`: property `age`",
        "reserved.ron:3:5: properties: `facing` is reserved",
        "states.ron:4:5: block `mods:states` has 400 states",
    ] {
        let expected = format!("content/mods/blocks/{expected}");
        assert!(
            told.iter().any(|told| told.starts_with(&expected)),
            "{expected} not in {told:#?}"
        );
    }

    // A former name that comes from the pack's `former_ids` is told at them.
    let first = game("aaa", ON_ENGINE);
    let claims = [("x.ron", r#"(color: (1, 2, 3), aliases: ["old:rock"])"#)];
    let told = invalid(load_packs(&[
        source("content/mossholm", ENGINE, ENGINE_FILES),
        source("content/mods", &manifest, &[("rock.ron", ROCK)]),
        source("content/aaa", &first, &claims),
    ]));
    assert!(
        told[0]
            .to_string()
            .starts_with("content/mods/pack.ron:3:13: `aaa:x` and `mods:rock` both claim"),
        "{told:?}"
    );
}

/// What is wrong is told in one order, whoever passes the packs in which: what each pack says alone, in load order, then
/// each kind of files across the packs. The client and the report show it as it comes.
#[test]
fn the_errors_of_every_kind_of_file_keep_their_order() {
    let (a, b) = (game("a", ON_ENGINE), game("b", ON_ENGINE));
    let broken: &[(&str, &str)] = &[("bad.ron", "(")];
    let pack = |dir, manifest| PackSource {
        block_files: broken,
        tag_files: broken,
        item_files: broken,
        projectile_files: broken,
        body_files: broken,
        screen_files: broken,
        sky_files: broken,
        gauge_files: broken,
        mode_files: broken,
        hand_files: &[("player/hand.ron", "(")],
        ..source(dir, manifest, &[])
    };
    let told = invalid(load_packs(&[
        pack("content/b", b.as_str()),
        pack("content/a", a.as_str()),
        source("content/mossholm", ENGINE, ENGINE_FILES),
    ]));
    let told: Vec<String> = told.iter().map(ToString::to_string).collect();

    let alone = [
        "blocks/bad.ron",
        "tags/blocks/bad.ron",
        "player/hand.ron",
        "screens/bad.ron",
    ];
    let together = [
        "items/bad.ron",
        "projectiles/bad.ron",
        "bodies/bad.ron",
        "world/skies/bad.ron",
        "rules/gauges/bad.ron",
        "rules/modes/bad.ron",
    ];
    let packs = ["content/a", "content/b"];
    let of_each = (packs.iter()).flat_map(|dir| alone.map(|file| format!("{dir}/{file}:")));
    let of_all = (together.iter()).flat_map(|file| packs.map(|dir| format!("{dir}/{file}:")));
    let expected: Vec<String> = of_each.chain(of_all).collect();
    let places: Vec<Option<usize>> = (expected.iter())
        .map(|file| told.iter().position(|told| told.starts_with(file)))
        .collect();
    assert!(places.iter().all(Option::is_some), "{places:?} {told:#?}");
    assert!(places.is_sorted(), "{places:?} {told:#?}");
}

/// What the blocks and the items of a pack show on screens: each is found in the screens of every pack, and what is not
/// is told at its file, all of it at once: containers, works, what holds stacks, then what opens.
#[test]
fn every_screen_that_is_named_wrong_is_told_in_order() {
    let manifest = game("m", ON_ENGINE);
    let chest = |screen: &str| {
        format!(
            r#"(color: (1, 1, 1), components: [interact(action: use), push(reaction: stays),
                container(screen: "{screen}")])"#
        )
    };
    let bench = |screen: &str| {
        format!(
            r#"(color: (1, 1, 1), components: [interact(action: use), opens(screen: "{screen}")])"#
        )
    };
    let oven = |input: &str| {
        format!(
            r#"(color: (1, 1, 1), components: [interact(action: use), push(reaction: stays),
                container(screen: "m:oven"), works(input: "{input}", output: "out")])"#
        )
    };
    let oven_screen = r#"(slots: [
        (name: "in", count: 2, from: Block, makes: ["m:press"]),
        (name: "out", count: 3, from: Block, accepts: Nothing),
        (name: "hotbar", count: 9),
    ])"#;
    let screens = [
        ("bare.ron", r#"(slots: [(name: "hotbar", count: 9)])"#),
        ("oven.ron", oven_screen),
    ];
    let load = |blocks: [&str; 3], items: &[(&str, &str)]| {
        let [bench, chest, oven] = blocks;
        let blocks = [
            ("bench.ron", bench),
            ("chest.ron", chest),
            ("oven.ron", oven),
        ];
        load_packs(&[
            source("content/mossholm", ENGINE, ENGINE_FILES),
            PackSource {
                item_files: items,
                item_change_files: &[],
                screen_files: &screens,
                ..source("content/m", &manifest, &blocks)
            },
        ])
    };

    let blocks = [bench("m:bare"), chest("m:oven"), oven("in")];
    let rules = load(blocks.each_ref().map(String::as_str), &[])
        .unwrap()
        .rules;
    let of_oven = |name: &str| (name.to_owned(), "m:oven".to_owned());
    assert_eq!(
        rules.containers,
        [of_oven("m:chest"), of_oven("m:oven")].into()
    );
    assert_eq!(
        rules.opens,
        [("m:bench".to_owned(), "m:bare".to_owned())].into()
    );
    assert!(rules.works.keys().eq(["m:oven"]));

    let blocks = [bench("m:oven"), chest("m:gone"), oven("none")];
    let pouch = r#"(holds: (slots: 2, per_slot: 9, screen: "m:gone"))"#;
    let told = invalid(load(
        blocks.each_ref().map(String::as_str),
        &[("pouch.ron", pouch)],
    ));
    let told: Vec<String> = told.iter().map(ToString::to_string).collect();
    let expected = [
        (
            "content/m/blocks/chest.ron",
            "`container`: `m:gone` is no screen with a `from: Block` slot group",
        ),
        (
            "content/m/blocks/oven.ron",
            "`works`: `input: \"none\"` is no group `from: Block` of the block's screen",
        ),
        (
            "m/items/pouch.ron",
            "`screen`: `m:gone` is no screen with a `from: Held` slot group",
        ),
        (
            "content/m/blocks/bench.ron",
            "`opens`: `m:oven` has a `from: Block` slot group, for a block with `container`",
        ),
    ];
    assert_eq!(told.len(), expected.len(), "{told:#?}");
    for (told, (file, message)) in told.iter().zip(expected) {
        assert!(
            told.starts_with(file) && told.ends_with(message),
            "{told:?} is not {message:?} in {file}"
        );
    }
}
