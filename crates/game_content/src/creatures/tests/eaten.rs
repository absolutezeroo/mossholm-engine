//! What creatures eat of what lies on the ground: what a file becomes, and what is refused.

use super::*;

#[test]
fn what_one_eats_is_read_whole() {
    let ewe = r##"(body: "walker", gauges: { "hunger": (max: 100) },
        does: [
            (name: "eats", do: eat_item(items: ["comb", "#fodder"], within: 8), then: [adds(gauge: "hunger", amount: 30)]),
            (name: "runs", do: eat_item(items: ["comb"], within: 32, pace: run)),
        ])"##;
    let creatures = load(&[("ewe.ron", ewe)]).unwrap();
    let does = &creatures.get("mymod:ewe").unwrap().does;
    let Step::EatItem {
        items,
        within,
        pace,
    } = &does[0].step
    else {
        panic!("{:?}", does[0]);
    };
    // A tag is all that has it.
    assert_eq!(items[..], ["mymod:comb", "mymod:leaf", "mymod:root"]);
    assert_eq!((*within, *pace), (8.0, Pace::Walk));
    assert_eq!(does[1].step.pace(), Some(Pace::Run));
}

/// The items of a file in another pack's words are whole for those that are based on it.
#[test]
fn what_is_based_on_one_that_eats_eats_the_same() {
    let ewe = r##"(body: "walker", does: [(name: "eats", do: eat_item(items: ["#fodder"], within: 8))])"##;
    let lamb = r#"(based_on: "ewe", body: "stayer")"#;
    let creatures = load(&[("ewe.ron", ewe), ("lamb.ron", lamb)]).unwrap();
    let step = |name: &str| creatures.get(name).unwrap().does[0].step.clone();
    assert_eq!(step("mymod:ewe"), step("mymod:lamb"));
}

#[test]
fn what_cannot_be_eaten_is_refused() {
    for (step, said) in [
        (r#"items: [], within: 8"#, "`eats.do.items`"),
        (
            r#"items: ["ghost"], within: 8"#,
            "no pack has the item `mymod:ghost`",
        ),
        (r#"items: ["comb"], within: 0.5"#, "`eats.do.within` is 0.5"),
        (r#"items: ["comb"], within: 33"#, "`eats.do.within` is 33"),
        (r#"items: ["comb"], within: nan"#, "`eats.do.within`"),
    ] {
        let text = format!(r#"(body: "walker", does: [(name: "eats", do: eat_item({step}))])"#);
        let error = load(&[("a.ron", &text)]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}
