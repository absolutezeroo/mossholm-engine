use super::*;
use crate::{LoadError, pack::parse_manifest};

mod changes;

/// Every error of a pack's gauges, one a line.
fn load(files: &[(&str, &str)]) -> Result<PackGauges, String> {
    let manifest = parse_manifest(r#"(id: "mymod", version: "0.1.0", api_version: 1)"#).unwrap();
    let source = GaugeSource {
        dir: "content/mymod",
        manifest: &manifest,
        files,
        changes: &[],
    };
    let loaded = load_gauges(&[source]).map(|loaded| loaded.gauges);
    loaded.map_err(|error| match error {
        LoadError::Invalid(errors) => errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
        other => panic!("{other:?}"),
    })
}

#[test]
fn a_file_is_a_gauge_counted_in_thousandths() {
    let gauges = load(&[(
        "breath.ron",
        "(max: 15, start: 7.5, shown_to: nobody, changes: [
            (each_s: -1, when: breathless),
            (each_s: 0.25, when: all([not(breathless), any([still, walking])])),
            (each_s: 0.001),
        ])",
    )])
    .unwrap();
    let (name, rules) = gauges.iter().next().unwrap();
    assert_eq!(name, "mymod:breath");
    assert_eq!((rules.min, rules.max, rules.first()), (0, 15_000, 7_500));
    assert_eq!(rules.shown_to, ShownTo::Nobody);
    assert!(!rules.in_every_mode);
    let rates: Vec<i32> = rules.changes.iter().map(|change| change.each_s).collect();
    assert_eq!(rates, [-1_000, 250, 1]);
    assert_eq!(rules.changes[0].when, Some(GaugeTest::Breathless));
    assert_eq!(rules.changes[2].when, None);
}

#[test]
fn a_gauge_that_says_nothing_of_it_starts_full_and_is_its_owners() {
    let gauges = load(&[("life.ron", "(max: 20)")]).unwrap();
    let (_, rules) = gauges.iter().next().unwrap();
    assert_eq!((rules.first(), rules.shown_to), (20_000, ShownTo::Owner));
    assert_eq!(rules.when_max_moves, MaxMoves::Stay);
    let gauges = load(&[("life.ron", "(max: 20, when_max_moves: share)")]).unwrap();
    let (_, rules) = gauges.iter().next().unwrap();
    assert_eq!(rules.when_max_moves, MaxMoves::Share);
}

#[test]
fn each_rule_of_a_file_is_told() {
    let long = " ".repeat(MAX_GAUGE_FILE_BYTES) + "(max: 1)";
    let long_name = format!("{}.ron", "a".repeat(MAX_GAUGE_NAME_BYTES));
    let many = format!(
        "(max: 1, changes: [{}])",
        "(each_s: 1),".repeat(MAX_GAUGE_CHANGES + 1)
    );
    let deep = format!(
        "(max: 1, changes: [(each_s: 1, when: {}still{})])",
        "not(".repeat(MAX_TEST_DEPTH),
        ")".repeat(MAX_TEST_DEPTH)
    );
    let wide = format!(
        "(max: 1, changes: [(each_s: 1, when: any([{}]))])",
        "still,".repeat(MAX_GAUGE_TESTS)
    );
    for (name, text, said) in [
        ("a.ron", "()", "max"),
        ("a.ron", "(max: 0)", "must be under"),
        ("a.ron", "(min: 5, max: 5)", "must be under"),
        ("a.ron", "(max: 5, start: 6)", "`start` (6)"),
        ("a.ron", "(max: 1000001)", "far out"),
        ("a.ron", "(max: inf)", "far out"),
        ("a.ron", "(max: NaN)", "far out"),
        ("a.ron", "(max: 5, speed: 2)", "speed"),
        ("a.ron", "(max: 5, changes: [(each_s: 0.0001)])", "0.001"),
        (
            "a.ron",
            r#"(max: 5, changes: [(each_s: 1, when: gauge(name: "mymod:a"))])"#,
            "asks nothing",
        ),
        (
            "a.ron",
            r#"(max: 5, changes: [(each_s: 1, when: gauge(name: "mymod:b", under: 1))])"#,
            "no loaded pack has",
        ),
        (
            "a.ron",
            r#"(max: 5, changes: [(each_s: 1, when: gauge(name: "other:b", under: 1))])"#,
            "does not depend on",
        ),
        (
            "a.ron",
            r#"(max: 5, changes: [(each_s: 1, when: gauge(name: "b", under: 1))])"#,
            "is no name",
        ),
        (
            "a.ron",
            "(max: 5, changes: [(each_s: 1, when: all([]))])",
            "of nothing",
        ),
        (
            "a.ron",
            r#"(max: 5, changes: [(each_s: 1, harm: "mymod:cold")])"#,
            "under 0",
        ),
        (
            "a.ron",
            r#"(max: 5, gives: [(status: "weak", when: still)])"#,
            "is no name of a status",
        ),
        (
            "a.ron",
            r#"(max: 5, gives: [(status: "other:weak", when: still)])"#,
            "does not depend on",
        ),
        (
            "a.ron",
            r#"(max: 5, gives: [(status: "mymod:weak", when: gauge(name: "mymod:b", under: 1))])"#,
            "no loaded pack has",
        ),
        (
            "a.ron",
            r#"(max: 5, gives: [(status: "mymod:weak", when: still),
                (status: "mymod:weak", when: sneaking)])"#,
            "which content/mymod/rules/gauges/a.ron gives",
        ),
        ("a.ron", "(max: 5, start: 0, at_min: die)", "lowest value"),
        (
            "a.ron",
            "(max: 5, at_min: die, after_death: keep)",
            "kills again",
        ),
        ("a.ron", &many, "at most 32"),
        ("a.ron", &deep, "inside one another"),
        ("a.ron", &wide, "at most 128"),
        ("a.ron", &long, "at most 16384"),
        (&long_name, "(max: 1)", "at most 64"),
        ("A.ron", "(max: 1)", "A.ron"),
    ] {
        let error = load(&[(name, text)]).unwrap_err();
        assert!(error.contains(said), "{text}: {error}");
        assert!(error.contains("content/mymod/rules/gauges/"), "{error}");
    }
}

#[test]
fn a_gauge_that_is_not_read_is_not_said_to_be_missing() {
    let error = load(&[
        (
            "a.ron",
            r#"(max: 5, changes: [(each_s: 1, when: gauge(name: "mymod:b", under: 1))])"#,
        ),
        ("b.ron", "(max: )"),
    ])
    .unwrap_err();
    assert!(!error.contains("no loaded pack"), "{error}");
}

#[test]
fn more_gauges_than_the_most_are_refused() {
    let names: Vec<String> = (0..=MAX_GAUGES).map(|n| format!("g{n}.ron")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "(max: 1)")).collect();
    assert!(load(&files).unwrap_err().contains("at most 64"));
}

#[test]
fn a_table_numbers_the_gauges_by_name_and_refuses_what_cannot_be() {
    let table = load(&[("b.ron", "(max: 2)"), ("a.ron", "(min: -1, max: 1)")])
        .unwrap()
        .table();
    assert_eq!(table.number("mymod:a"), Some(0));
    assert_eq!(table.number("mymod:b"), Some(1));
    assert_eq!(table.number("mymod:c"), None);
    let bounds = GaugeBounds { min: 0, max: 2_000 };
    assert_eq!(table.get(1), Some(("mymod:b", bounds)));
    assert_eq!(table.get(2), None);

    let one = |name: &str, min, max| (name.to_owned(), GaugeBounds { min, max });
    let refused = |gauges| GaugeTable::new(gauges).unwrap_err();
    assert!(matches!(
        refused(vec![one("m:a", 1, 1)]),
        GaugeTableError::Bounds(_)
    ));
    assert!(matches!(
        refused(vec![one("m:a", 0, i32::MAX)]),
        GaugeTableError::Bounds(_)
    ));
    assert!(matches!(
        refused(vec![one("A", 0, 1)]),
        GaugeTableError::Name(_)
    ));
    assert!(matches!(
        refused(vec![one("m:a", 0, 1), one("m:a", 0, 1)]),
        GaugeTableError::Order(_)
    ));
    let many = (0..=MAX_GAUGES).map(|n| one(&format!("m:g{n:03}"), 0, 1));
    assert!(matches!(
        refused(many.collect()),
        GaugeTableError::TooMany(_)
    ));
}
