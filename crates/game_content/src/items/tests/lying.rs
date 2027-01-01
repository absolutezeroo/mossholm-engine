//! The `lies` section: what it says, and every wrong name or number.

use super::consumed::{problems, with_items};
use super::*;
use crate::pack_rules::{HarmSource, load_harms};

#[test]
fn an_item_says_how_long_it_lies_and_what_it_survives() {
    let anchor = r#"(lies: (lasts: Forever, survives: ["mymod:burn"]))"#;
    let loaded = with_items(&[
        ("anchor.ron", anchor),
        ("leaf.ron", "(lies: (lasts: S(20)))"),
        ("plain.ron", "()"),
    ])
    .unwrap();
    let rules: Vec<_> = loaded.rules.lying.iter().collect();
    let [("mymod:anchor", anchor), ("mymod:leaf", leaf)] = rules[..] else {
        panic!("{rules:?}");
    };
    assert_eq!(anchor.lasts, Some(LiesFor::Forever));
    assert!(anchor.survives.contains("mymod:burn"));
    assert_eq!(leaf.lasts, Some(LiesFor::S(20)));
    assert!(leaf.survives.is_empty());

    // The harm is looked for once the harms are read.
    let manifest = crate::pack::parse_manifest(MOD_MANIFEST).unwrap();
    let harms = |files: &[(&str, &str)]| {
        let source = HarmSource {
            dir: MOD_DIR,
            manifest: &manifest,
            files,
        };
        load_harms(&[source], &loaded).map_err(|error| error.to_string())
    };
    let error = harms(&[]).unwrap_err();
    assert!(error.contains("item `mymod:anchor`"), "{error}");
    harms(&[("burn.ron", r#"(takes_from: "mymod:life")"#)]).unwrap();
}

/// The times in milliseconds, the distance in 1/4096 of a block; what is left out is the reader's to decide.
#[test]
fn an_item_says_when_and_from_how_far_it_is_picked_up() {
    let loaded = with_items(&[
        (
            "spark.ron",
            "(lies: (taken_after_s: 0, thrower_waits_s: 5, taken_within: 2.5))",
        ),
        (
            "far.ron",
            "(lies: (taken_after_s: 60, thrower_waits_s: 60, taken_within: 4))",
        ),
        ("leaf.ron", "(lies: ())"),
    ])
    .unwrap();
    let says: Vec<_> = (loaded.rules.lying.iter())
        .map(|(name, rules)| {
            let times = (rules.taken_after_s, rules.thrower_waits_s);
            (name, times, rules.taken_within)
        })
        .collect();
    assert_eq!(
        says,
        [
            (
                "mymod:far",
                (Some(60_000), Some(60_000)),
                Some(MAX_TAKEN_WITHIN)
            ),
            ("mymod:leaf", (None, None), None),
            ("mymod:spark", (Some(0), Some(5000)), Some(10_240)),
        ]
    );
}

/// What blocks that gather do of it: nothing said leaves it to the reader, which has them pick it up.
#[test]
fn an_item_says_whether_blocks_gather_it() {
    let loaded = with_items(&[
        ("leaf.ron", "(lies: ())"),
        ("seal.ron", "(lies: (gathered: false))"),
    ])
    .unwrap();
    let says: Vec<_> = (loaded.rules.lying.iter())
        .map(|(name, rules)| (name, rules.gathered))
        .collect();
    assert_eq!(says, [("mymod:leaf", None), ("mymod:seal", Some(false))]);
}

/// The clients draw its way: they are told how it moves, and nothing else of the section.
#[test]
fn an_item_says_how_its_stacks_move_and_near_what_they_join() {
    let loaded = with_items(&[
        (
            "down.ron",
            "(lies: (motion: (gravity: 15, floats: 80, bounce: 20, slides: 0), joins_within: 1.5))",
        ),
        ("lead.ron", "(lies: (motion: (sinks: true)))"),
        ("plain.ron", "(lies: (taken_within: 2))"),
    ])
    .unwrap();
    let moves = |name: &str| {
        loaded
            .items
            .get(loaded.items.id_of(name).unwrap())
            .unwrap()
            .lies
    };
    let down = LyingMotion {
        gravity: 15,
        floats: Some(80),
        bounce: 20,
        slides: 0,
    };
    assert_eq!(moves("mymod:down"), down);
    let lead = LyingMotion {
        floats: None,
        ..LyingMotion::DEFAULT
    };
    assert_eq!(moves("mymod:lead"), lead);
    assert_eq!(moves("mymod:plain"), LyingMotion::DEFAULT);
    let joins: Vec<_> = (loaded.rules.lying.iter())
        .map(|(_, rules)| rules.joins_within)
        .collect();
    assert_eq!(joins, [Some(6144), None, None]);
}

#[test]
fn what_cannot_be_is_told_with_its_file() {
    for (section, expected) in [
        ("lasts: S(0)", "expected 1 to 86400"),
        ("lasts: S(86401)", "expected 1 to 86400"),
        (r#"survives: ["burn"]"#, "`burn` is no name of a harm"),
        ("for_ever: true", "for_ever"),
        ("taken_after_s: 60.1", "60.1 is not from 0 to 60 seconds"),
        ("taken_after_s: -1", "-1 is not from 0 to 60 seconds"),
        ("thrower_waits_s: 61", "61 is not from 0 to 60 seconds"),
        ("joins_within: 2.5", "`joins_within: 2.5`, expected 0 to 2"),
        (
            "motion: (gravity: 401)",
            "`gravity` and `slides` are 0 to 400",
        ),
        ("motion: (floats: 81)", "`floats` 0 to 80"),
        ("motion: (bounce: 91)", "`bounce` 0 to 90"),
        ("motion: (floats: 5, sinks: true)", "not both"),
        ("taken_within: 4.5", "`taken_within: 4.5`, expected 0 to 4"),
        (
            "taken_within: -0.5",
            "`taken_within: -0.5`, expected 0 to 4",
        ),
    ] {
        let file = format!("(lies: ({section}))");
        let told = problems(&[("thing.ron", &file)]);
        assert!(told.contains(expected), "{section}: {told}");
        assert!(told.contains("items/thing.ron"), "{section}: {told}");
    }
}
