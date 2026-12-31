//! What living creatures give, what they become and what is seen of them: what a file becomes, and what is refused.

use std::collections::BTreeMap;

use super::*;
use crate::loot::{LootTable, PackLoot};

const EWE: &str = r##"(
    body: "walker",
    gauges: { "coat": (max: 100, start: 100, changes: [(each_s: 0.1)]), "egg": (max: 100) },
    does: [
        (name: "lay", when: gauge(name: "egg", at_least: 100),
            do: adds(gauge: "egg", amount: -100), then: [gives("nest")]),
        (name: "wait", do: stand(s: 1)),
    ],
    takes: [
        (name: "clipped", of: ["comb"], when: gauge(name: "coat", at_least: 100),
            gauges: [(gauge: "coat", by: -100)], gives: "fleece"),
        (name: "filled", of: ["root"], takes: 1, leaves: "leaf", becomes: "ram", ages_s: 0),
    ],
    shows: [
        (name: "bare", when: gauge(name: "coat", under: 20)),
        (name: "thin", when: gauge(name: "coat", under: 60)),
    ],
)"##;

/// Every name of a pack's own is whole once read, in a deed as in a rule.
#[test]
fn what_one_gives_and_becomes_is_read_whole() {
    let ram = r#"(body: "walker")"#;
    let creatures = load(&[("ewe.ron", EWE), ("ram.ron", ram)]).unwrap();
    let ewe = creatures.get("mymod:ewe").unwrap();
    let [clipped, filled] = &ewe.takes[..] else {
        panic!("{:?}", ewe.takes);
    };
    assert_eq!(clipped.gives.as_deref(), Some("mymod:fleece"));
    assert_eq!((&clipped.leaves, &clipped.becomes), (&None, &None));
    let left = (filled.leaves.as_deref(), filled.becomes.as_deref());
    assert_eq!(left, (Some("mymod:leaf"), Some("mymod:ram")));
    let given = ewe.does[0].steps().last().unwrap();
    assert_eq!(*given, Step::Gives("mymod:nest".to_owned()));
    let names: Vec<&str> = ewe.shows.iter().map(|shows| &*shows.name).collect();
    assert_eq!(names, ["bare", "thin"]);

    // The tables are read after them: each that is in no pack is told, with the field that names it.
    let told = |tables: &[&str]| -> Vec<String> {
        let tables: BTreeMap<String, LootTable> = (tables.iter())
            .map(|name| {
                let table = LootTable {
                    entries: Vec::new(),
                };
                ((*name).to_owned(), table)
            })
            .collect();
        let loot = PackLoot {
            tables,
            ..PackLoot::default()
        };
        let unknown = unknown_tables(&creatures, &loot);
        unknown.iter().map(ToString::to_string).collect()
    };
    let said = told(&[]);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(said[0].contains("`takes.clipped.gives`") && said[0].contains("mymod:fleece"));
    assert!(said[1].contains("`does.lay`") && said[1].contains("mymod:nest"));
    assert_eq!(told(&["mymod:fleece", "mymod:nest"]), [""; 0]);
}

/// One based on another has what it shows, but for what it leaves out or says otherwise.
#[test]
fn what_is_shown_goes_by_name() {
    let lamb = r#"(based_on: "ewe", without: ["shows.bare"],
        shows: [(name: "thin", when: gauge(name: "coat", under: 5)), (name: "wet", when: in_fluid)])"#;
    let ram = r#"(body: "walker")"#;
    let creatures = load(&[("ewe.ron", EWE), ("lamb.ron", lamb), ("ram.ron", ram)]).unwrap();
    let shows = &creatures.get("mymod:lamb").unwrap().shows;
    let names: Vec<&str> = shows.iter().map(|shows| &*shows.name).collect();
    assert_eq!(names, ["thin", "wet"]);
    assert!(matches!(
        shows[0].when,
        CreatureTest::Gauge {
            under: Some(5000),
            ..
        }
    ));
}

#[test]
fn what_cannot_be_given_nor_shown_is_refused() {
    let takes = |rule: &str| {
        format!(
            r#"(body: "walker", does: [(name: "a", do: stand(s: 1)), (name: "b", asked: true, do: stand(s: 1))],
                takes: [(name: "z", does: "b"), (name: "x", {rule})])"#
        )
    };
    let shows = |rows: &str| format!(r#"(body: "walker", shows: [{rows}])"#);
    let many: String = (0..=MAX_SHOWS)
        .map(|n| format!(r#"(name: "n{n}", when: in_fluid),"#))
        .collect();
    for (text, said) in [
        (takes(r#"gives: "A b""#), "`takes.x.gives`"),
        (takes(r#"gives: "far:table""#), "`takes.x.gives`"),
        (takes(r#"leaves: "leaf""#), "nothing goes"),
        (
            takes(r#"of: ["root"], takes: 1, leaves: "ghost""#),
            "no pack has the item `mymod:ghost`",
        ),
        (takes(r#"becomes: "ghost""#), "no pack has the creature"),
        (takes(r#"becomes: "a""#), "it is that one already"),
        (takes(r#"becomes: "other", does: "b""#), "either `does`"),
        (takes("ages_s: 60"), "it does not grow"),
        (takes("ages_s: -1"), "`takes.x.ages_s` is -1"),
        (takes("ages_s: 700000"), "`takes.x.ages_s` is 700000"),
        (shows(r#"(name: "A", when: in_fluid)"#), "`shows`"),
        (
            shows(r#"(name: "a", when: in_fluid), (name: "a", when: holds_on)"#),
            "two are named `a`",
        ),
        (shows(&many), "`shows`"),
        (
            shows(r#"(name: "a", when: gauge(name: "none", under: 1))"#),
            "`shows.a.when`",
        ),
        (
            r#"(body: "walker", does: [(name: "a", do: gives("A b"))])"#.to_owned(),
            "`does.a",
        ),
    ] {
        let other = r#"(body: "walker")"#;
        let error = load(&[("a.ron", &text), ("other.ron", other)]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}
