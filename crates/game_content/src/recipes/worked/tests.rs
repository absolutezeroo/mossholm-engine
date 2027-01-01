//! What things in hand make of blocks: the rule that fits, by item, face, state and what lies over, and what a
//! file may not say.

use super::*;
use crate::LoadError;
use crate::blocks::{LoadedPacks, PackSource, load_packs};
use crate::pack::parse_manifest;
use crate::pack_rules::{ItemTagSource, load_item_tags};
use crate::recipes::{RecipeSource, load_recipes};
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;
const ITEMS: [(&str, &str); 6] = [
    ("bowl.ron", "()"),
    (
        "fine_saw.ron",
        r#"(durability: (max: 9), tool: (class: "m:saw", tier: 2, speed: 200))"#,
    ),
    ("key.ron", r#"(tags: ["m:keys"])"#),
    (
        "saw.ron",
        r#"(durability: (max: 9), tool: (class: "m:saw", tier: 1, speed: 200))"#,
    ),
    ("skeleton_key.ron", r#"(tags: ["m:keys"])"#),
    ("wax.ron", "()"),
];

const LOG: &str = r##"(color: (1, 1, 1), components: [
    orientable(family: axis),
    worked(rules: [
        (by: (class: "m:saw", tier: 2), into: "m:plank"),
        (by: (class: "m:saw"), into: "m:stripped"),
    ]),
])"##;
const STRIPPED: &str = "(color: (1, 1, 2), components: [orientable(family: axis)])";
const LOCK: &str = r##"(color: (1, 1, 3), properties: { "locked": bool }, components: [
    orientable(family: horizontal),
    worked(rules: [
        (by: "#m:keys", set: {"locked": false}, when: {"locked": true}, faces: [front], above: clear),
        (by: "m:key", set: {"locked": true}),
        (by: "m:wax", set: {"locked": true}, takes: 2, leaves: "m:bowl"),
    ]),
])"##;

fn load_lock(lock: &str) -> Result<(LoadedPacks, WorkedTable), String> {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES[..],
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
    };
    let blocks = [
        ("lock.ron", lock),
        ("log.ron", LOG),
        ("plank.ron", "(color: (1, 1, 4))"),
        ("stripped.ron", STRIPPED),
    ];
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &blocks,
        item_files: &ITEMS,
        item_change_files: &[],
        ..engine
    };
    let told = |error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    };
    let loaded = load_packs(&[engine, pack]).map_err(told)?;
    let manifest = parse_manifest(MANIFEST).unwrap();
    let tags = ItemTagSource {
        dir: "content/m",
        manifest: &manifest,
        files: &[("keys.ron", "()"), ("none.ron", "()")],
    };
    let tags = load_item_tags(&[tags], &loaded).unwrap();
    let source = RecipeSource {
        dir: "content/m",
        manifest: &manifest,
        recipes: &[],
        kinds: &[],
    };
    let recipes = load_recipes::<&str>(&[source], &loaded, &tags).map_err(told)?;
    let worked = recipes.worked().clone();
    Ok((loaded, worked))
}

struct Pack(LoadedPacks, WorkedTable);

impl Pack {
    fn new() -> Self {
        let (loaded, worked) = load_lock(LOCK).unwrap();
        Self(loaded, worked)
    }

    /// What `count` of `item` make of `block`, by its key.
    fn made(
        &self,
        block: &str,
        face: Face,
        (item, count): (&str, Option<u16>),
        clear: bool,
    ) -> Option<String> {
        let registry = &self.0.registry;
        let hand = InHand {
            item: self.0.items.id_of(item).unwrap(),
            count,
        };
        let id = registry.id_of(block).unwrap();
        let (_, made) = self.1.worked(registry, id, face, hand, clear)?;
        registry.state_key(made)
    }
}

#[test]
fn the_first_rule_that_fits_what_is_in_hand_is_the_one() {
    let pack = Pack::new();
    let log = |item| pack.made("m:log[axis=x]", Face::PosY, (item, Some(1)), false);
    assert_eq!(log("m:fine_saw").as_deref(), Some("m:plank"));
    // What both have keeps its value.
    assert_eq!(log("m:saw").as_deref(), Some("m:stripped[axis=x]"));
    assert_eq!(log("m:key"), None);
    assert_eq!(
        pack.made("m:plank", Face::PosY, ("m:saw", Some(1)), true),
        None
    );
    let works = |name| {
        pack.1
            .works(&pack.0.registry, pack.0.registry.id_of(name).unwrap())
    };
    assert!(works("m:log[axis=y]") && !works("m:plank") && !works("mossholm:air"));
}

#[test]
fn a_rule_is_for_its_faces_its_states_and_what_lies_over() {
    let pack = Pack::new();
    for facing in ["north", "south", "east", "west"] {
        let (shut, open) = (
            format!("m:lock[facing={facing},locked=true]"),
            format!("m:lock[facing={facing},locked=false]"),
        );
        let front = (pack.0.registry)
            .front_face(pack.0.registry.id_of(&shut).unwrap())
            .unwrap();
        for face in Face::ALL {
            let expected = (face == front).then_some(open.as_str());
            for key in ["m:key", "m:skeleton_key"] {
                // The second rule leaves a locked one as it is: it answers nothing there.
                assert_eq!(
                    pack.made(&shut, face, (key, Some(1)), true).as_deref(),
                    expected,
                    "{shut} {face:?}"
                );
            }
            assert_eq!(pack.made(&shut, face, ("m:key", Some(1)), false), None);
            assert_eq!(
                pack.made(&open, face, ("m:key", Some(1)), false).as_deref(),
                Some(shut.as_str())
            );
            assert_eq!(
                pack.made(&open, face, ("m:skeleton_key", Some(1)), true),
                None
            );
        }
    }
}

#[test]
fn as_many_must_be_there_as_a_rule_takes() {
    let pack = Pack::new();
    let open = "m:lock[facing=north,locked=false]";
    let wax = |count| pack.made(open, Face::PosX, ("m:wax", count), false);
    assert_eq!(wax(Some(1)), None);
    assert_eq!(
        wax(Some(2)).as_deref(),
        Some("m:lock[facing=north,locked=true]")
    );
    assert_eq!(
        wax(None).as_deref(),
        Some("m:lock[facing=north,locked=true]"),
        "nothing is paid for"
    );
    let (_, rules) = pack.1.iter().next().unwrap();
    assert_eq!(rules[2].leaves, pack.0.items.id_of("m:bowl"));
}

#[test]
fn what_a_rule_may_not_say_is_told_with_its_block_and_its_number() {
    let refused = |rules: &str, expected: &str| {
        let lock = format!(
            r#"(color: (1, 1, 3), properties: {{ "locked": bool }}, components: [worked(rules: [{rules}])])"#
        );
        match load_lock(&lock) {
            Ok(_) => panic!("{rules} is taken"),
            Err(told) => assert!(told.contains(expected), "{rules}: {told}"),
        }
    };
    for (rules, expected) in [
        ("", "0 rules"),
        (r#"(by: "m:key")"#, "`into` or by `set`"),
        (
            r#"(by: "m:key", into: "m:log", set: {"locked": true})"#,
            "`into` or by `set`",
        ),
        (
            r#"(by: "m:key", into: "m:log", leaves: "m:bowl")"#,
            "how many it `takes`",
        ),
        (
            r#"(by: "m:key", into: "m:log", faces: [up, up])"#,
            "names `up` twice",
        ),
        (
            r#"(by: "m:key", set: {"locked": [true, false]})"#,
            "one value",
        ),
        (
            r#"(by: "m:none", into: "m:log")"#,
            "rule 1: no loaded pack has the item",
        ),
        (r##"(by: "#m:gone", into: "m:log")"##, "rule 1: "),
        (
            r#"(by: (class: "m:drill"), into: "m:log")"#,
            "no item is a tool `m:drill`",
        ),
        (
            r#"(by: (class: "m:saw", tier: 3), into: "m:log")"#,
            "of tier 3 or more",
        ),
        (
            r#"(by: "m:key", into: "m:none")"#,
            "no loaded pack has the block",
        ),
        (
            r#"(by: "m:key", into: "m:lock")"#,
            "becomes the block itself",
        ),
        (r#"(by: "m:key", into: "mossholm:air")"#, "becomes nothing"),
        (
            r#"(by: "m:key", set: {"open": true})"#,
            "no property `open`",
        ),
        (
            r#"(by: "m:key", set: {"locked": "half"})"#,
            "`half` is not a value",
        ),
        (
            r#"(by: "m:key", into: "m:log", when: {"locked": "half"})"#,
            "`half` is not a value",
        ),
        (
            r#"(by: "m:key", into: "m:log"), (by: "m:key", set: {"locked": true}, when: {"locked": true})"#,
            "rule 2: it would never change anything",
        ),
    ] {
        refused(rules, expected);
    }
}
