//! The `consumed` section: what it says, what is told to clients, and every wrong name or number.

use super::*;
use crate::harms::PackHarms;
use crate::pack_rules::{StatusSource, load_statuses};
use crate::statuses::PackStatuses;

const LIFE: (&str, &str) = ("life.ron", "(max: 20)");

/// The pack `mymod` with the gauge `mymod:life` and these items.
pub(super) fn with_items(items: &[(&str, &str)]) -> Result<LoadedPacks, LoadError> {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
        tag_files: &[],
        item_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        hand_files: &[],
    };
    let pack = PackSource {
        dir: MOD_DIR,
        manifest: MOD_MANIFEST,
        block_files: &[],
        item_files: items,
        gauge_files: &[LIFE],
        ..engine
    };
    crate::blocks::load_packs(&[engine, pack])
}

pub(super) fn problems(items: &[(&str, &str)]) -> String {
    match with_items(items) {
        Ok(_) => String::new(),
        Err(LoadError::Invalid(errors)) => {
            let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
            lines.join("\n")
        }
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn a_client_knows_how_long_it_takes_and_when_it_may_begin() {
    let broth = r#"(stack: (max: 16), consumed: (takes_s: 1.6,
        while_under: [(gauge: "mymod:life", value: 19.5)],
        gauges: [(gauge: "mymod:life", by: 5)],
        gives: [(status: "mymod:warm", lasts_s: 3, chance: 30)],
        leaves: "mymod:bowl"))"#;
    let loaded = with_items(&[("broth.ron", broth), ("bowl.ron", "()")]).unwrap();
    let get = |name: &str| loaded.items.get(loaded.items.id_of(name).unwrap()).unwrap();
    assert_eq!(get("mymod:bowl").consumed, None);
    let told = Consumed {
        takes_ms: 1600,
        while_under: vec![("mymod:life".to_owned(), 19_500)],
    };
    assert_eq!(get("mymod:broth").consumed, Some(told));
    let rules: Vec<_> = loaded.rules.consumed.iter().collect();
    let [("mymod:broth", rules)] = rules[..] else {
        panic!("{rules:?}");
    };
    assert_eq!(rules.gauges[0].by, 5000);
    assert_eq!(
        (rules.gives[0].lasts_s, rules.gives[0].chance),
        (Some(3000), 30)
    );
    assert_eq!(rules.leaves.as_deref(), Some("mymod:bowl"));

    // The snapshot carries what a client knows.
    let gauges = loaded.gauges.table();
    let built = crate::snapshot::build_snapshot(
        &loaded.registry,
        &loaded.items,
        &loaded.bodies,
        &loaded.screens,
        &loaded.skies,
        &gauges,
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
    .unwrap();
    let read = crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed)
        .unwrap();
    assert_eq!(read.items(), &loaded.items);
}

#[test]
fn what_cannot_be_is_told_with_its_file() {
    for (section, expected) in [
        ("takes_s: 0", "`takes_s` is from 0.1 to 60"),
        ("takes_s: -2", "`takes_s` is from 0.1 to 60"),
        ("takes_s: 61", "`takes_s` is from 0.1 to 60"),
        (
            r#"takes_s: 1, gauges: [(gauge: "mymod:life", by: 0)]"#,
            "a `by` of 0 does nothing",
        ),
        (
            r#"takes_s: 1, gauges: [(gauge: "mymod:life", by: 1, harm: "mymod:cold")]"#,
            "a `harm` is for what goes down",
        ),
        (
            r#"takes_s: 1, gauges: [(gauge: "other:life", by: 1)]"#,
            "pack `mymod` does not depend on `other`",
        ),
        (
            r#"takes_s: 1, gives: [(status: "warm")]"#,
            "`warm` is no name of a status",
        ),
        (
            r#"takes_s: 1, gives: [(status: "mymod:warm", chance: 0)]"#,
            "a `chance` of 0, expected 1 to 100",
        ),
        (
            r#"takes_s: 1, gives: [(status: "mymod:warm", lasts_s: 0)]"#,
            "`lasts_s` is from 0.001",
        ),
        (
            r#"takes_s: 1, while_under: [(gauge: "mymod:life", value: 1), (gauge: "mymod:life", value: 2)]"#,
            "names `mymod:life` twice",
        ),
        (
            r#"takes_s: 1, leaves: "mymod:absent""#,
            "leaves `mymod:absent`, which is no item",
        ),
        ("takes_s: 1, tastes: good", "tastes"),
    ] {
        let file = format!("(consumed: ({section}))");
        let told = problems(&[("thing.ron", &file)]);
        assert!(told.contains(expected), "{section}: {told}");
        assert!(told.contains("items/thing.ron"), "{section}: {told}");
    }
}

/// Gauges, harms and statuses are only all known once the server read them.
#[test]
fn a_name_no_pack_has_is_told_with_the_statuses() {
    let thing = r#"(consumed: (takes_s: 1,
        while_under: [(gauge: "mymod:calm", value: 1)],
        gauges: [(gauge: "mymod:life", by: -1, harm: "mymod:cold")],
        gives: [(status: "mymod:warm")], ends: ["mymod:numb"]))"#;
    let loaded = with_items(&[("thing.ron", thing)]).unwrap();
    let read = |files: &[(&str, &str)]| -> Result<PackStatuses, LoadError> {
        let manifest = crate::pack::parse_manifest(MOD_MANIFEST).unwrap();
        let source = StatusSource {
            dir: MOD_DIR,
            manifest: &manifest,
            files,
        };
        load_statuses(&[source], &loaded, &PackHarms::default())
    };
    let Err(LoadError::Invalid(errors)) = read(&[("warm.ron", "()")]) else {
        panic!("names no pack has are refused");
    };
    let told: Vec<String> = errors.iter().map(ToString::to_string).collect();
    let told = told.join("\n");
    for expected in [
        "gauge `mymod:calm`",
        "harm `mymod:cold`",
        "status `mymod:numb`",
    ] {
        assert!(told.contains(expected), "{expected}: {told}");
    }
    assert!(!told.contains("mymod:warm"), "{told}");
    assert_eq!(errors.len(), 3, "{told}");
}

/// A server that may be hostile is held to the same rules.
#[test]
fn a_registry_refuses_what_no_file_may_say() {
    let blocks = load(&[], &[]).unwrap().registry;
    let item = |takes_ms, while_under: Vec<(String, i32)>| ItemType {
        name: "a:a".to_owned(),
        max_stack: 1,
        durability: None,
        places: None,
        tool: None,
        consumed: Some(Consumed {
            takes_ms,
            while_under,
        }),
        cooldown: None,
        holds: None,
        spares_blocks: false,
        strikes: None,
    };
    let under = |name: &str| (name.to_owned(), 1);
    for refused in [
        item(0, Vec::new()),
        item(60_001, Vec::new()),
        item(u32::MAX, Vec::new()),
        item(1000, vec![under("b:b"), under("b:a")]),
        item(1000, vec![under("nameless")]),
        item(1000, vec![("b:b".to_owned(), i32::MIN)]),
    ] {
        let read = ItemRegistry::new(vec![refused.clone()], &blocks);
        assert!(
            matches!(read, Err(ItemError::BadConsumed { .. })),
            "{refused:?}"
        );
    }
    assert!(ItemRegistry::new(vec![item(60_000, vec![under("b:a")])], &blocks).is_ok());
}
