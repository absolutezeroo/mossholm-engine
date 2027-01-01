//! What is printed, and what is written.

use super::super::compare::{Level, Signal};
use super::*;

fn measured(id: &str, test: bool) -> Measured {
    Measured {
        id: id.to_owned(),
        within: id.to_owned(),
        file: "crates/one/src/a.rs".to_owned(),
        line: 3,
        view: if test { View::Tests } else { View::Shipped },
        test,
        lines: 210,
        branches: 4,
        depth: 2,
    }
}

fn report() -> Report {
    let members = ["a", "b", "c"].map(str::to_owned);
    let way = ["c", "a", "b", "c"].map(str::to_owned);
    Report {
        base: "main".to_owned(),
        from: "0123456789abcdef".to_owned(),
        head: "the working tree".to_owned(),
        comparison: Comparison {
            functions: vec![
                Changed {
                    before: None,
                    after: Some(measured("one::a::f", false)),
                    known: Known::ByName,
                    same_code: false,
                },
                Changed {
                    before: Some(measured("one::a::tests::case", true)),
                    after: None,
                    known: Known::ByName,
                    same_code: false,
                },
            ],
            signals: vec![Signal {
                kind: "long function",
                level: Level::Review,
                of: "one::a::f".to_owned(),
                at: "crates/one/src/a.rs:3".to_owned(),
                what: "`one::a::f` is new, and 210 lines".to_owned(),
                sure: true,
            }],
            links: Vec::new(),
            unknown: vec!["crates/one/src/a.rs:9: something".to_owned()],
        },
        cycles: vec![Cycle {
            group: Group {
                krate: "one".to_owned(),
                members: members.into(),
            },
            change: Change::New,
            new_links: vec![("c".to_owned(), "a".to_owned())],
            way: way.into(),
            maybe_renamed: None,
        }],
        opened: Vec::new(),
        new_dependencies: Vec::new(),
        gone_dependencies: Vec::new(),
        packages: vec!["one".to_owned(), "two".to_owned()],
        others: Others::default(),
    }
}

#[test]
fn what_is_found_is_printed_and_what_is_not_is_left_out() {
    let told = report().to_string();
    for line in [
        "the working tree against main, from 0123456789ab",
        "  shipped functions: 1 new, 0 gone",
        "  tests and tools:   0 new, 1 gone",
        "  REVIEW    crates/one/src/a.rs:3: long function: `one::a::f` is new, and 210 lines\n",
        "  one: new: a, b, c; c -> a -> b -> c\n",
        "Tests gone (1)\n  one::a::tests::case\n",
        "Unknown, not counted as nothing (1)\n",
        "-E 'package(one) + package(two)'",
        "judged apart",
    ] {
        assert!(told.contains(line), "no {line:?} in:\n{told}");
    }
    assert!(!told.contains("New dependencies"), "{told}");
}

#[test]
fn a_long_list_is_cut_and_says_so() {
    let mut report = report();
    report.comparison.unknown = (0..PRINTED + 3).map(|n| format!("unknown {n}")).collect();
    let told = report.to_string();
    assert!(told.contains("... and 3 more in the file"), "{told}");
    let json = Json::parse(&report.to_json()).unwrap();
    let unknown = json.get("unknown").and_then(Json::as_array).unwrap();
    assert_eq!(unknown.len(), PRINTED + 3);
}

#[test]
fn the_file_reads_back() {
    let json = Json::parse(&report().to_json()).unwrap();
    assert_eq!(json.get("complete").and_then(Json::as_bool), Some(true));
    let functions = json.get("functions").and_then(Json::as_array).unwrap();
    assert_eq!(
        functions[0].get("before"),
        Some(&Json::Null),
        "unknown, not 0"
    );
    let lines = functions[0].path(&["after", "lines"]);
    assert_eq!(lines.and_then(Json::as_f64), Some(210.0));
    let cycle = &json.get("cycles").and_then(Json::as_array).unwrap()[0];
    assert_eq!(cycle.get("change").and_then(Json::as_str), Some("new"));
}

/// A domain that comes brings links, all of them new: one line for it, and the others apart.
#[test]
fn the_links_of_a_new_domain_are_one_line() {
    let link = |from: &str, to: &str, grown: usize| NewLink {
        krate: "one".to_owned(),
        from: from.to_owned(),
        to: to.to_owned(),
        from_new: from == "new",
        to_new: to == "new",
        modules: vec![format!("one::{from} -> one::{to}")],
        grown: (0..grown).map(|n| format!("f{n}")).collect(),
    };
    let mut report = report();
    report.comparison.links = vec![
        link("a", "b", 5),
        link("a", "new", 0),
        link("new", "b", 0),
        link("new", "c", 0),
    ];
    let told = report.to_string();
    for line in [
        "New domains (1)\n  one: new; names b, c; is named by a\n",
        "New links between domains (1)\n  one: a -> b, by one::a -> one::b; ",
        "f0; f1; f2; and 2 more\n",
    ] {
        assert!(told.contains(line), "no {line:?} in:\n{told}");
    }
}

/// The large groups that were there are the same at every change: their size is enough.
#[test]
fn a_large_group_that_was_there_is_counted() {
    let mut report = report();
    report.cycles[0].change = Change::Same;
    report.cycles[0].way.clear();
    let told = report.to_string();
    assert!(told.contains("  one: a, b, c, 1 more links inside\n"));
    let many = (0..30).map(|n| format!("d{n:02}"));
    report.cycles[0].group.members = many.collect();
    let told = report.to_string();
    assert!(told.contains("  one: 30 domains, 1 more links inside\n"));
}
