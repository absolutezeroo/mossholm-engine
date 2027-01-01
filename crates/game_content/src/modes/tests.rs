use std::collections::BTreeMap;

use super::*;
use crate::screens::ScreenDef;
use crate::{LoadError, pack::parse_manifest};

const MOD: &str = r#"(id: "mymod", version: "0.1.0", api_version: 1)"#;

/// Every error of a pack's modes, one a line. It has one screen, `mymod:bag`.
fn load_as(manifest: &str, files: &[(&str, &str)]) -> Result<ModeTable, String> {
    let manifest = parse_manifest(manifest).unwrap();
    let source = ModeSource {
        dir: "content/mymod",
        manifest: &manifest,
        files,
        changes: &[],
    };
    let bag = crate::test_support::shipped().screens;
    let bag: ScreenDef = bag.iter().next().unwrap().1.clone();
    let screens = BTreeMap::from([("mymod:bag".to_owned(), bag)]);
    load_modes(&[source], &screens).map_err(|error| match error {
        LoadError::Invalid(errors) => errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
        other => panic!("{other:?}"),
    })
}

fn load(files: &[(&str, &str)]) -> Result<ModeTable, String> {
    load_as(MOD, files)
}

#[test]
fn an_empty_file_is_how_a_player_lives_without_any_mode() {
    let modes = load(&[("plain.ron", "()")]).unwrap();
    assert_eq!(modes.iter().len(), 1);
    let (name, rules) = modes.get(0).unwrap();
    assert_eq!((name, rules), ("mymod:plain", &ModeRules::default()));
    assert!(rules.harmed && rules.drained && rules.drops && rules.sensed);
    assert!(rules.builds && rules.interacts && rules.picks_up && rules.throws);
    assert!(!rules.free_blocks && !rules.free_items && !rules.breaks_at_once && !rules.catalogue);
    assert_eq!((rules.fly, rules.reach()), (Flight::No, 0));
}

/// A mode that mixes what the shipped ones never do: no rule brings another with it.
#[test]
fn each_rule_is_apart_from_the_others() {
    let files = [
        (
            "free_blocks: true",
            ModeRules {
                free_blocks: true,
                ..ModeRules::default()
            },
        ),
        (
            "free_items: true",
            ModeRules {
                free_items: true,
                ..ModeRules::default()
            },
        ),
        (
            "breaks_at_once: true",
            ModeRules {
                breaks_at_once: true,
                ..ModeRules::default()
            },
        ),
        (
            "drops: false",
            ModeRules {
                drops: false,
                ..ModeRules::default()
            },
        ),
        (
            "harmed: false",
            ModeRules {
                harmed: false,
                ..ModeRules::default()
            },
        ),
        (
            "drained: false",
            ModeRules {
                drained: false,
                ..ModeRules::default()
            },
        ),
        (
            "sensed: false",
            ModeRules {
                sensed: false,
                ..ModeRules::default()
            },
        ),
        (
            "builds: false",
            ModeRules {
                builds: false,
                ..ModeRules::default()
            },
        ),
        (
            "interacts: false",
            ModeRules {
                interacts: false,
                ..ModeRules::default()
            },
        ),
        (
            "picks_up: false",
            ModeRules {
                picks_up: false,
                ..ModeRules::default()
            },
        ),
        (
            "throws: false",
            ModeRules {
                throws: false,
                ..ModeRules::default()
            },
        ),
        (
            "catalogue: true",
            ModeRules {
                catalogue: true,
                ..ModeRules::default()
            },
        ),
        (
            "fly: always",
            ModeRules {
                fly: Flight::Always,
                ..ModeRules::default()
            },
        ),
        (
            "more_reach: 0.5",
            ModeRules {
                more_reach: Some(2048),
                ..ModeRules::default()
            },
        ),
        (
            r#"inventory: "mymod:own", inventory_screen: "mymod:bag""#,
            ModeRules {
                inventory: Some("mymod:own".to_owned()),
                inventory_screen: Some("mymod:bag".to_owned()),
                ..ModeRules::default()
            },
        ),
    ];
    for (text, expected) in files {
        let modes = load(&[("a.ron", &format!("({text})"))]).unwrap();
        assert_eq!(modes.get(0).unwrap().1, &expected, "{text}");
    }
}

#[test]
fn each_problem_of_a_file_is_told() {
    let long = " ".repeat(MAX_MODE_FILE_BYTES) + "()";
    let long_name = format!("{}.ron", "a".repeat(MAX_MODE_NAME_BYTES));
    for (name, text, said) in [
        ("a.ron", "(fly: may, max_fly_speed: 7)", "from -4 to 6"),
        ("a.ron", "(max_fly_speed: 1)", "a mode that flies"),
        ("a.ron", "(noclip: true)", "a mode that flies"),
        ("a.ron", "(more_reach: -1)", "from 0 to 8"),
        ("a.ron", "(more_reach: 9)", "from 0 to 8"),
        ("a.ron", "(more_reach: inf)", "far out"),
        ("a.ron", "(free_block: true)", "free_block"),
        ("a.ron", r#"(inventory: "own")"#, "pack:name"),
        ("a.ron", r#"(inventory: "other:own")"#, "does not depend"),
        (
            "a.ron",
            r#"(inventory_screen: "mymod:none")"#,
            "no loaded pack has",
        ),
        (
            "a.ron",
            r#"(inventory_screen: "other:bag")"#,
            "does not depend",
        ),
        ("A.ron", "()", "invalid file name"),
        (long_name.as_str(), "()", "too long a name"),
        ("a.ron", long.as_str(), "bytes, at most"),
    ] {
        let errors = load(&[(name, text)]).unwrap_err();
        assert!(errors.contains(said), "{name}: {errors}");
    }
    let names: Vec<String> = (0..=MAX_MODES).map(|n| format!("m{n}.ron")).collect();
    let many: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), "()")).collect();
    assert!(load(&many).unwrap_err().contains("65 modes"));
}

#[test]
fn a_game_names_the_mode_its_worlds_propose() {
    let game = |first: &str| {
        format!(
            r#"(id: "mymod", version: "0.1.0", api_version: 1, game: true, first_mode: "{first}")"#
        )
    };
    let files = [("b.ron", "()"), ("a.ron", "(free_blocks: true)")];
    let modes = load_as(&game("b"), &files).unwrap();
    assert_eq!(modes.first(), Some(1));
    // A world older than the modes: where cheats were allowed, blocks were free.
    assert_eq!(modes.of_unnamed_world(true), Some(0));
    assert_eq!(modes.of_unnamed_world(false), Some(1));
    assert!(
        load_as(&game("c"), &files)
            .unwrap_err()
            .contains("first_mode")
    );
    // Without one, and where no mode has free blocks.
    let modes = load(&[("b.ron", "()")]).unwrap();
    assert_eq!((modes.first(), modes.of_unnamed_world(true)), (None, None));
}

#[test]
fn a_mode_is_named_by_its_short_name_when_it_alone_has_it() {
    let rules = ModeRules::default;
    let modes = ["a:both", "a:one", "b:both"].map(|name| (name.to_owned(), rules()));
    let modes = ModeTable::new(modes.to_vec(), None).unwrap();
    assert_eq!(modes.named("one"), Some(1));
    assert_eq!(modes.named("b:both"), Some(2));
    assert_eq!(modes.named("both"), None);
    assert_eq!(modes.named("none"), None);
    assert_eq!(modes.get(3), None);
}

/// The two modes of the game: one leaves everything as it is, the other spares its player.
#[test]
fn the_shipped_modes_are_what_they_say() {
    let modes = crate::test_support::shipped().modes;
    let of = |name: &str| modes.get(modes.named(name).unwrap()).unwrap().1.clone();
    assert_eq!(of("survival"), ModeRules::default());
    assert_eq!(modes.first(), modes.named("survival"));
    let creative = of("creative");
    assert!(creative.catalogue && creative.free_blocks && creative.free_items);
    assert!(creative.breaks_at_once && !creative.harmed && !creative.drained);
    assert_ne!(creative.inventory, of("survival").inventory);
}

/// Each rule that holds or not is read by the name of its field, and by no other.
#[test]
fn a_rule_is_asked_by_the_name_of_its_field() {
    let plain = ModeRules::default();
    for rule in ModeRule::all() {
        let turned = !rule.holds(&plain);
        let text = format!("({}: {turned})", rule.name());
        let read: ModeRules = ron::from_str(&text).unwrap();
        for other in ModeRule::all() {
            let changed = other.holds(&read) != other.holds(&plain);
            assert_eq!(changed, other == rule, "{text}: {}", other.name());
        }
        assert_eq!(ModeRule::named(rule.name()), Some(rule));
    }
    assert_eq!(ModeRule::named("fly"), None);
    assert_eq!(ModeRule::named(""), None);
}

/// A pack changes the mode of another, a rule at a time, but for what is read before any pack is chosen.
#[test]
fn a_pack_changes_the_modes_of_another() {
    const CHANGER: &str = r#"(id: "changer", version: "0.1.0", api_version: 1,
        depends: [(id: "mymod", version: "*")])"#;
    let (own, changer) = (
        parse_manifest(MOD).unwrap(),
        parse_manifest(CHANGER).unwrap(),
    );
    let change = |says: &str| {
        let text = format!(r#"(modes: ["mymod:build"], changes: ({says}))"#);
        let sources = [
            ModeSource {
                dir: "content/mymod",
                manifest: &own,
                files: &[
                    ("build.ron", "(fly: may, max_fly_speed: 2, drops: false)"),
                    ("plain.ron", "()"),
                ],
                changes: &[],
            },
            ModeSource {
                dir: "content/changer",
                manifest: &changer,
                files: &[],
                changes: &[("build.ron", &*text)],
            },
        ];
        load_modes(&sources, &BTreeMap::<String, ScreenDef>::new()).map_err(|e| e.to_string())
    };
    let modes = change(r#"more_reach: 2, drops: true, inventory: "changer:own""#).unwrap();
    let build = modes.get(modes.named("build").unwrap()).unwrap().1;
    let expected = ModeRules {
        fly: Flight::May,
        max_fly_speed: 2,
        more_reach: Some(2 * game_voxel::SUB_BLOCK_UNITS),
        inventory: Some("changer:own".to_owned()),
        ..ModeRules::default()
    };
    assert_eq!(build, &expected);
    let plain = modes.get(modes.named("plain").unwrap()).unwrap().1;
    assert_eq!(plain, &ModeRules::default());

    for (says, why) in [
        (r#"without: ["fly"]"#, "for a mode that flies"),
        (r#"inventory_screen: "changer:gone""#, "has the screen"),
        ("proposes_cheats: true", "before any pack is chosen"),
    ] {
        let wrong = change(says).unwrap_err();
        assert!(
            wrong.contains("changer/rules/mode_changes/build.ron") && wrong.contains(why),
            "{says}: {wrong}"
        );
    }
}
