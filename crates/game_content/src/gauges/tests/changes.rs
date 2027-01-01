//! What packs change of the gauges of others: what it comes to, and every way it is refused.

use super::*;
use crate::pack::PackManifest;

/// A pack of a test: what it depends on, and its files.
#[derive(Clone, Copy, Default)]
struct Mod<'a> {
    id: &'a str,
    needs: &'a [&'a str],
    gauges: &'a [(&'a str, &'a str)],
    changes: &'a [(&'a str, &'a str)],
}

/// The pack whose gauges the others change.
const GAME: Mod<'static> = Mod {
    id: "game",
    needs: &[],
    gauges: &[
        (
            "breath.ron",
            r#"(max: 15, start: 10, changes: [
                (name: "under", each_s: -1, when: breathless),
                (name: "back", each_s: 4, when: not(breathless)),
                (each_s: 0.5, when: still),
            ], gives: [(status: "game:choking", when: gauge(name: "game:breath", under: 5))])"#,
        ),
        ("life.ron", "(max: 20, at_min: die)"),
    ],
    changes: &[],
};

/// A pack `id` that depends on the game and changes its gauges as `changes` says.
fn changing<'a>(id: &'a str, changes: &'a [(&'a str, &'a str)]) -> Mod<'a> {
    Mod {
        id,
        needs: &["game"],
        changes,
        ..Mod::default()
    }
}

/// The gauges of `mods`, or every error, one a line.
fn load_mods(mods: &[Mod<'_>]) -> Result<LoadedGauges, String> {
    let manifests: Vec<PackManifest> = (mods.iter())
        .map(|one| {
            let needs: Vec<String> = (one.needs.iter())
                .map(|id| format!(r#"(id: "{id}", version: "*")"#))
                .collect();
            let text = format!(
                r#"(id: "{}", version: "0.1.0", api_version: 1, depends: [{}])"#,
                one.id,
                needs.join(", ")
            );
            parse_manifest(&text).unwrap()
        })
        .collect();
    let sources: Vec<GaugeSource<'_, &str>> = (manifests.iter().zip(mods))
        .map(|(manifest, one)| GaugeSource {
            dir: one.id,
            manifest,
            files: one.gauges,
            changes: one.changes,
        })
        .collect();
    load_gauges(&sources).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

/// What a file that changes the breath of the game says.
fn of_breath(changes: &str) -> String {
    format!(r#"(gauges: ["game:breath"], changes: ({changes}))"#)
}

fn gauge(loaded: &LoadedGauges, name: &str) -> GaugeRules {
    let mut all = loaded.gauges.iter();
    all.find(|(other, _)| *other == name).unwrap().1.clone()
}

/// Its changes by their names, with their rates.
fn rates(rules: &GaugeRules) -> Vec<(Option<&str>, i32)> {
    let changes = rules.changes.iter();
    let mut rates: Vec<_> = changes
        .map(|one| (one.name.as_deref(), one.each_s))
        .collect();
    rates.sort_unstable();
    rates
}

/// What two packs that know nothing of each other say of the breath of the game, whichever is loaded first.
fn both(one: &str, other: &str) -> Result<LoadedGauges, String> {
    let texts = [of_breath(one), of_breath(other)];
    let ones = [("one.ron", texts[0].as_str())];
    let others = [("other.ron", texts[1].as_str())];
    let packs = [changing("a", &ones), changing("b", &others)];
    let [a, b] = packs;
    let loaded = load_mods(&[GAME, a, b]);
    // `load_packs` gives them in an order of its own: what they come to does not hang on it.
    let turned = load_mods(&[b, GAME, a]);
    assert_eq!(loaded.is_ok(), turned.is_ok(), "{one} / {other}");
    if let (Ok(loaded), Ok(turned)) = (&loaded, &turned) {
        assert_eq!(loaded, turned, "{one} / {other}");
    }
    loaded
}

/// Only what a change says is changed: a field, a change of a name, one more, a status; and who changed it is kept.
#[test]
fn a_change_says_some_things_and_leaves_the_others() {
    let plain = load_mods(&[GAME]).unwrap();
    assert!(plain.changed_by.is_empty());
    let text = of_breath(
        r#"max: 30, shown_to: nobody,
        changes: [(name: "asleep", each_s: 1, when: sneaking)],
        instead: [(name: "back", each_s: 8, when: not(breathless))],
        gives: [
            (status: "game:choking", when: breathless),
            (status: "fast:light", when: flying),
        ]"#,
    );
    let files = [("breath.ron", text.as_str())];
    let loaded = load_mods(&[GAME, changing("fast", &files)]).unwrap();
    let (was, is) = (gauge(&plain, "game:breath"), gauge(&loaded, "game:breath"));
    assert_eq!((is.min, is.max, is.start), (was.min, 30_000, was.start));
    assert_eq!(is.shown_to, ShownTo::Nobody);
    assert_eq!(is.after_death, was.after_death);
    assert_eq!(
        rates(&is),
        [
            (None, 500),
            (Some("asleep"), 1_000),
            (Some("back"), 8_000),
            (Some("under"), -1_000),
        ]
    );
    let gives: Vec<_> = (is.gives.iter())
        .map(|one| (one.status.as_str(), &one.when))
        .collect();
    assert_eq!(
        gives,
        [
            ("game:choking", &GaugeTest::Breathless),
            ("fast:light", &GaugeTest::Flying),
        ]
    );
    assert_eq!(gauge(&loaded, "game:life"), gauge(&plain, "game:life"));
    let file = "fast/rules/gauge_changes/breath.ron".to_owned();
    let changed_by = BTreeMap::from([("game:breath".to_owned(), vec![file])]);
    assert_eq!(loaded.changed_by, changed_by);
    // The clients are told the bounds as they are now, at the same number.
    let (was, is) = (plain.gauges.table(), loaded.gauges.table());
    assert_eq!(was.number("game:breath"), is.number("game:breath"));
    let bounds = GaugeBounds {
        min: 0,
        max: 30_000,
    };
    assert_eq!(is.get(0), Some(("game:breath", bounds)));
}

/// What is taken away goes: a field, a change by its name, a status, or all of a list, those without a name too, before
/// what the same file adds.
#[test]
fn a_change_takes_away() {
    let text = of_breath(r#"without: ["start", "changes.under", "gives.game:choking"]"#);
    let of_life = r#"(gauges: ["game:life"], changes: (without: ["at_min"]))"#;
    let files = [("breath.ron", text.as_str()), ("life.ron", of_life)];
    let loaded = load_mods(&[GAME, changing("fast", &files)]).unwrap();
    let breath = gauge(&loaded, "game:breath");
    assert_eq!((breath.start, breath.first()), (None, 15_000));
    assert_eq!(rates(&breath), [(None, 500), (Some("back"), 4_000)]);
    assert!(breath.gives.is_empty());
    assert_eq!(gauge(&loaded, "game:life").at_min, None);

    let text = of_breath(r#"without: ["changes"], changes: [(name: "back", each_s: 1)]"#);
    let files = [("breath.ron", text.as_str())];
    let loaded = load_mods(&[GAME, changing("fast", &files)]).unwrap();
    let breath = gauge(&loaded, "game:breath");
    assert_eq!(rates(&breath), [(Some("back"), 1_000)]);
}

/// Two packs that say different things both hold, and so do two that say the same.
#[test]
fn two_packs_that_do_not_disagree_both_hold() {
    let loaded = both("max: 30", "start: 5").unwrap();
    let breath = gauge(&loaded, "game:breath");
    assert_eq!((breath.max, breath.start), (30_000, Some(5_000)));

    let more = r#"changes: [(name: "asleep", each_s: 1)], max: 30"#;
    let loaded = both(more, more).unwrap();
    let breath = gauge(&loaded, "game:breath");
    // Named, it is there once.
    let asleep = (rates(&breath).into_iter()).filter(|(name, _)| *name == Some("asleep"));
    assert_eq!(asleep.count(), 1);

    let nameless = "changes: [(each_s: 1)]";
    let loaded = both(nameless, nameless).unwrap();
    assert_eq!(gauge(&loaded, "game:breath").changes.len(), 5);

    let gone = r#"without: ["changes.back"]"#;
    let loaded = both(gone, gone).unwrap();
    assert_eq!(gauge(&loaded, "game:breath").changes.len(), 2);
}

/// Two that disagree are refused, both files named, however the packs are loaded.
#[test]
fn two_packs_that_disagree_are_refused() {
    let light = r#"(status: "game:light", when: still)"#;
    let dark = r#"(status: "game:light", when: sneaking)"#;
    // The same but for what ends it.
    let long = r#"(status: "game:light", when: still, until: sneaking)"#;
    let (light, dark) = (format!("gives: [{light}]"), format!("gives: [{dark}]"));
    let long = format!("gives: [{long}]");
    for (one, other, part) in [
        ("max: 30", "max: 40", "max"),
        ("start: 5", r#"without: ["start"]"#, "start"),
        (
            r#"instead: [(name: "back", each_s: 8)]"#,
            r#"instead: [(name: "back", each_s: 9)]"#,
            "changes.back",
        ),
        (
            r#"instead: [(name: "back", each_s: 8)]"#,
            r#"without: ["changes.back"]"#,
            "changes.back",
        ),
        (
            r#"changes: [(name: "asleep", each_s: 8)]"#,
            r#"changes: [(name: "asleep", each_s: 9)]"#,
            "changes.asleep",
        ),
        (
            "changes: [(each_s: 8)]",
            r#"without: ["changes"]"#,
            "changes",
        ),
        (&light, &dark, "gives.game:light"),
        (&light, &long, "gives.game:light"),
    ] {
        let error = both(one, other).unwrap_err();
        assert!(error.contains("is changed by"), "{one} / {other}: {error}");
        assert!(error.contains(part), "{one} / {other}: {error}");
        for file in [
            "a/rules/gauge_changes/one.ron",
            "b/rules/gauge_changes/other.ron",
        ] {
            assert!(error.contains(file), "{one} / {other}: {error}");
        }
        // Told once, and nothing that follows from it.
        assert_eq!(error.lines().count(), 1, "{error}");
    }
}

/// A pack that depends on another that changes the same gauge has the last word, over what that one added too.
#[test]
fn the_pack_that_depends_on_the_other_has_the_last_word() {
    let first = of_breath(r#"max: 30, changes: [(name: "asleep", each_s: 1)]"#);
    let last = of_breath(r#"max: 40, instead: [(name: "asleep", each_s: 2)]"#);
    let firsts = [("breath.ron", first.as_str())];
    let lasts = [("breath.ron", last.as_str())];
    let after = Mod {
        needs: &["game", "zoo"],
        ..changing("alps", &lasts)
    };
    let before = changing("zoo", &firsts);
    for mods in [[GAME, before, after], [after, before, GAME]] {
        let loaded = load_mods(&mods).unwrap();
        let breath = gauge(&loaded, "game:breath");
        assert_eq!(breath.max, 40_000);
        assert!(rates(&breath).contains(&(Some("asleep"), 2_000)));
        let files = loaded.changed_by.get("game:breath").unwrap();
        assert!(files[0].starts_with("zoo") && files[1].starts_with("alps"));
    }
}

/// Every way one file is wrong is told, and names the file.
#[test]
fn each_mistake_of_a_change_is_told() {
    let many_names = r#""game:breath","#.repeat(MAX_GAUGES_CHANGED + 1);
    let many_names = format!("(gauges: [{many_names}], changes: (max: 30))");
    let whole = |text: &str| text.to_owned();
    for (text, said) in [
        (of_breath(""), "it says nothing"),
        (of_breath("speed: 2"), "speed"),
        (of_breath("max: inf"), "far out"),
        (whole("(gauges: [], changes: (max: 30))"), "0 entries"),
        (many_names, "65 entries"),
        (
            whole(r#"(gauges: ["game:sleep"], changes: (max: 30))"#),
            "no loaded pack has the gauge `game:sleep`",
        ),
        (
            whole(r#"(gauges: ["other:sleep"], changes: (max: 30))"#),
            "does not depend on",
        ),
        (
            whole(r#"(gauges: ["fast:own"], changes: (max: 30))"#),
            "of this pack itself",
        ),
        (of_breath(r#"without: ["max"]"#), "`max` is not `start`"),
        (of_breath(r#"without: ["changes."]"#), "`changes.` is not"),
        (
            of_breath(r#"without: ["start", "start"]"#),
            "`start` is there twice",
        ),
        (
            of_breath(r#"without: ["start"], start: 3"#),
            "takes `start` away and says it too",
        ),
        (
            of_breath(r#"without: ["changes.bakc"]"#),
            "no gauge it changes has `changes.bakc`",
        ),
        (
            of_breath(r#"without: ["at_min"]"#),
            "no gauge it changes has `at_min`",
        ),
        (
            of_breath(r#"instead: [(name: "bakc", each_s: 1)]"#),
            "has a change named `bakc`",
        ),
        (of_breath("instead: [(each_s: 1)]"), "each has a `name`"),
        (
            of_breath(r#"changes: [(name: "back", each_s: 1)]"#),
            "goes in `instead`",
        ),
        (
            of_breath(r#"changes: [(name: "x", each_s: 1), (name: "x", each_s: 2)]"#),
            "two are named `x`",
        ),
        (
            of_breath(r#"changes: [(name: "No", each_s: 1)]"#),
            "the name `No`",
        ),
        (of_breath("changes: [(each_s: 0)]"), "0.001"),
        (
            of_breath(r#"changes: [(each_s: -1, harm: "other:cold")]"#),
            "does not depend on",
        ),
        (
            of_breath(r#"changes: [(each_s: -1, when: gauge(name: "game:sleep", under: 1))]"#),
            "no loaded pack has the gauge `game:sleep`",
        ),
        (
            of_breath(r#"gives: [(status: "other:x", when: still)]"#),
            "does not depend on",
        ),
        (
            of_breath(
                r#"gives: [(status: "fast:x", when: still), (status: "fast:x", when: flying)]"#,
            ),
            "`fast:x` is there twice",
        ),
    ] {
        let files = [("wrong.ron", text.as_str())];
        let own = Mod {
            gauges: &[("own.ron", "(max: 1)")],
            ..changing("fast", &files)
        };
        let error = load_mods(&[GAME, own]).unwrap_err();
        assert!(error.contains(said), "{text}: {error}");
        assert!(
            error.contains("fast/rules/gauge_changes/wrong.ron"),
            "{text}: {error}"
        );
        assert_eq!(error.lines().count(), 1, "{text}: {error}");
    }
}

/// What the gauge comes to is judged as any other, and the message names its own file and those that changed it.
#[test]
fn what_a_gauge_comes_to_is_judged_with_every_file_named() {
    // Each is right alone: the start is of the game, or of the other pack.
    let error = {
        let text = of_breath("max: 8");
        let files = [("breath.ron", text.as_str())];
        load_mods(&[GAME, changing("fast", &files)]).unwrap_err()
    };
    let at = "game/rules/gauges/breath.ron, changed by fast/rules/gauge_changes/breath.ron: ";
    assert!(
        error.contains(at) && error.contains("`start` (10)"),
        "{error}"
    );

    let error = both("max: 12", "start: 14").unwrap_err();
    assert!(error.contains("a/rules/gauge_changes/one.ron"), "{error}");
    assert!(error.contains("b/rules/gauge_changes/other.ron"), "{error}");

    let many: String = (0..=MAX_GAUGE_CHANGES / 2)
        .map(|_| "(each_s: 1),")
        .collect();
    let many = format!("changes: [{many}]");
    let error = both(&many, &many).unwrap_err();
    assert!(error.contains("at most 32"), "{error}");
}

/// One gauge alone gives a status, whichever files say so: the message names the change, not the gauge's own file.
#[test]
fn a_status_that_another_gauge_gives_is_refused_at_the_change() {
    let text =
        r#"(gauges: ["game:life"], changes: (gives: [(status: "game:choking", when: still)]))"#;
    let files = [("life.ron", text)];
    let error = load_mods(&[GAME, changing("fast", &files)]).unwrap_err();
    let said = "fast/rules/gauge_changes/life.ron: `gives` the status `game:choking`, which game/rules/gauges/breath.ron gives";
    assert_eq!(error, said);

    // Taken from the one, it goes to the other.
    let from = of_breath(r#"without: ["gives"]"#);
    let files = [("breath.ron", from.as_str()), ("life.ron", text)];
    let loaded = load_mods(&[GAME, changing("fast", &files)]).unwrap();
    assert!(gauge(&loaded, "game:breath").gives.is_empty());
    assert_eq!(gauge(&loaded, "game:life").gives.len(), 1);
}

/// A file at fault is told alone: what builds on what it would have made is not.
#[test]
fn what_builds_on_a_change_at_fault_is_not_told_too() {
    let last = of_breath(r#"instead: [(name: "asleep", each_s: 2)]"#);
    let lasts = [("breath.ron", last.as_str())];
    let after = Mod {
        needs: &["game", "zoo"],
        ..changing("alps", &lasts)
    };
    let unread = of_breath(r#"changes: [(name: "asleep", each_s: )]"#);
    let astray = r#"(gauges: ["game:breaht"], changes: (changes: [(name: "asleep", each_s: 1)]))"#;
    for first in [unread.as_str(), astray] {
        let firsts = [("breath.ron", first)];
        let error = load_mods(&[GAME, changing("zoo", &firsts), after]).unwrap_err();
        assert!(!error.contains("alps"), "{error}");
    }

    // Nor a status that it would have taken from one gauge for another.
    let from = of_breath(r#"without: ["gives.game:chokin"]"#);
    let to =
        r#"(gauges: ["game:life"], changes: (gives: [(status: "game:choking", when: still)]))"#;
    let files = [("breath.ron", from.as_str()), ("life.ron", to)];
    let error = load_mods(&[GAME, changing("fast", &files)]).unwrap_err();
    assert!(error.contains("game:chokin`"), "{error}");
    assert_eq!(error.lines().count(), 1, "{error}");
}

/// A file that says more than any gauge may come to is refused before it is held against the others.
#[test]
fn a_file_that_says_too_much_is_refused() {
    let changes = "(each_s: 1),".repeat(MAX_GAUGE_CHANGES + 1);
    let gives = r#"(status: "fast:x", when: still),"#.repeat(MAX_GAUGE_STATUSES + 1);
    let without = r#""start","#.repeat(MAX_GAUGE_CHANGES + MAX_GAUGE_STATUSES + 1);
    for text in [
        format!("changes: [{changes}]"),
        format!("gives: [{gives}]"),
        format!("without: [{without}]"),
    ] {
        let text = of_breath(&text);
        let files = [("breath.ron", text.as_str())];
        let error = load_mods(&[GAME, changing("fast", &files)]).unwrap_err();
        assert!(error.contains("entries, at most"), "{error}");
        assert_eq!(error.lines().count(), 1, "{error}");
    }
}

/// A gauge whose own file is not read is told alone: whoever changes it is not at fault.
#[test]
fn a_change_of_a_gauge_that_is_not_read_is_not_at_fault() {
    let broken = Mod {
        gauges: &[("breath.ron", "(max: )")],
        ..GAME
    };
    let text = of_breath(r#"without: ["changes.back"]"#);
    let files = [("breath.ron", text.as_str())];
    let error = load_mods(&[broken, changing("fast", &files)]).unwrap_err();
    assert!(!error.contains("gauge_changes"), "{error}");
}

#[test]
fn a_file_too_large_too_many_or_badly_named_is_refused() {
    let large = " ".repeat(MAX_GAUGE_FILE_BYTES) + &of_breath("max: 30");
    let files = [("breath.ron", large.as_str())];
    let error = load_mods(&[GAME, changing("fast", &files)]).unwrap_err();
    assert!(error.contains("at most 16384"), "{error}");

    let text = of_breath("max: 30");
    let files = [("Breath.ron", text.as_str())];
    let error = load_mods(&[GAME, changing("fast", &files)]).unwrap_err();
    assert!(error.contains("Breath.ron"), "{error}");

    let names: Vec<String> = (0..=MAX_GAUGE_CHANGE_FILES)
        .map(|n| format!("n{n}.ron"))
        .collect();
    let files: Vec<(&str, &str)> = (names.iter())
        .map(|name| (name.as_str(), text.as_str()))
        .collect();
    let error = load_mods(&[GAME, changing("fast", &files)]).unwrap_err();
    assert!(error.contains("at most 256"), "{error}");
}
