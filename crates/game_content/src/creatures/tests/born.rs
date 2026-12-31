//! How creatures have young and what differs from one to another: what a file becomes, and what is refused.

use super::*;

const EWE: &str = r#"(
    body: "walker", senses: (smells: 9),
    gauges: { "ease": (max: 100, changes: [(each_s: -0.1)]), "still": (max: 9) },
    does: [(name: "court", when: knows(who: mate), do: approach(who: mate, stops: 1), then: [breed])],
    breeds: (with: ["ram"], when: gauge(name: "ease", at_least: 60), gauges: [(gauge: "ease", by: -100)], young: "lamb"),
    traits: { "timid": (from: 0.7, to: 1.4, moves: feels("ease")), "fleecy": (from: 0.5, to: 2, strays: 0.4, moves: gives) },
)"#;
const RAM: &str = r#"(based_on: "ewe", without: ["does.court"],
    breeds: (with: ["ewe"], gauges: [(gauge: "ease", by: -40)], count: (1, 2)),
    traits: { "timid": (from: 0.2, to: 0.4, moves: needs("ease")) })"#;
const LAMB: &str = r#"(based_on: "ewe", without: ["breeds", "does.court", "traits.fleecy"])"#;

#[test]
fn whom_one_breeds_with_and_what_is_born_are_read_whole() {
    let files = [("ewe.ron", EWE), ("ram.ron", RAM), ("lamb.ron", LAMB)];
    let creatures = load(&files).unwrap();
    let of = |name: &str| creatures.get(name).unwrap();
    let breeds = of("mymod:ewe").breeds.as_ref().unwrap();
    assert_eq!(breeds.with, ["mymod:ram"]);
    assert_eq!(breeds.young.as_deref(), Some("mymod:lamb"));
    assert_eq!(
        (breeds.count, breeds.most, breeds.within),
        ((1, 1), 12, 12.0)
    );
    assert_eq!(breeds.gauges[0].gauge, "mymod:ease");
    // The whole of it is another's, and nothing is left of the one it is based on: its young is of its own kind.
    let ram = of("mymod:ram").breeds.as_ref().unwrap();
    assert_eq!((ram.count, ram.when.as_ref()), ((1, 2), None));
    assert_eq!(ram.young.as_deref(), Some("mymod:ram"));
    assert!(of("mymod:lamb").breeds.is_none());

    // The traits go by name.
    let timid = &of("mymod:ewe").traits["timid"];
    assert_eq!((timid.from, timid.to), (700, 1400));
    // A tenth of the way without a word.
    assert_eq!((timid.strays, timid.may_stray()), (100, 70));
    assert_eq!(timid.moves, TraitMoves::Feels("mymod:ease".to_owned()));
    assert_eq!(of("mymod:ewe").traits["fleecy"].may_stray(), 600);
    let other = &of("mymod:ram").traits;
    assert_eq!(
        other["timid"].moves,
        TraitMoves::Needs("mymod:ease".to_owned())
    );
    assert_eq!(other["fleecy"].moves, TraitMoves::Gives);
    assert_eq!(
        of("mymod:lamb").traits.keys().collect::<Vec<_>>(),
        ["timid"]
    );
}

/// Without a word, one breeds with its own kind, and has one more of it.
#[test]
fn one_breeds_with_its_own_kind_by_default() {
    let hare = r#"(body: "walker", senses: (smells: 9), gauges: { "ease": (max: 9) },
        breeds: (gauges: [(gauge: "ease", by: -9)]))"#;
    let creatures = load(&[("hare.ron", hare)]).unwrap();
    let breeds = creatures.get("mymod:hare").unwrap().breeds.clone().unwrap();
    assert_eq!(breeds.with, ["mymod:hare"]);
    assert_eq!(breeds.young.as_deref(), Some("mymod:hare"));
}

/// One based on another that breeds with one that knows nothing of it is no mistake: it has no young.
#[test]
fn what_is_based_on_one_that_breeds_loads() {
    let mine = r#"(based_on: "ewe", body: "stayer")"#;
    let files = [
        ("ewe.ron", EWE),
        ("ram.ron", RAM),
        ("lamb.ron", LAMB),
        ("mine.ron", mine),
    ];
    let creatures = load(&files).unwrap();
    let breeds = creatures.get("mymod:mine").unwrap().breeds.as_ref();
    assert_eq!(breeds.unwrap().with, ["mymod:ram"]);
}

#[test]
fn what_cannot_be_born_is_refused() {
    let with = |says: &str| {
        format!(
            r#"(body: "walker", senses: (smells: 9), gauges: {{ "ease": (max: 9), "warm": (max: 9, changes: [(each_s: 1)]) }}, {says})"#
        )
    };
    let breeds = |says: &str| {
        with(&format!(
            r#"breeds: (gauges: [(gauge: "ease", by: -9)], {says})"#
        ))
    };
    let does = |step: &str| with(&format!(r#"does: [(name: "x", do: {step})]"#));
    let traits = |says: &str| with(&format!("traits: {{ {says} }}"));
    let many: String = (0..=MAX_TRAITS)
        .map(|n| format!(r#""t{n}": (from: 0.5, to: 2, moves: gives),"#))
        .collect();
    let blind = r#"(body: "walker", gauges: { "ease": (max: 9) }, breeds: (gauges: [(gauge: "ease", by: -9)]))"#;
    for (text, said) in [
        (blind.to_owned(), "`breeds`: it knows nobody"),
        (breeds(r#"with: ["ghost"]"#), "no pack has the creature"),
        // It has none, or one that names another.
        (breeds(r#"with: ["post"]"#), "names it back"),
        (breeds(r#"with: ["loner"]"#), "names it back"),
        (breeds(r#"young: "ghost""#), "`breeds.young`"),
        (breeds("count: (0, 1)"), "`breeds.count`"),
        (breeds("count: (3, 2)"), "`breeds.count`"),
        (breeds("count: (1, 9)"), "`breeds.count`"),
        (breeds("most: 1"), "`breeds.most`"),
        (breeds("within: 49"), "`breeds.within`"),
        (
            breeds(r#"when: gauge(name: "none", under: 1)"#),
            "`breeds.when`",
        ),
        (with("breeds: (gauges: [])"), "`breeds.gauges`"),
        (
            with(r#"breeds: (gauges: [(gauge: "ease", by: 0)])"#),
            "changes nothing",
        ),
        (does("breed"), "it has no `breeds`"),
        (does("approach(who: mate, stops: 1)"), "it has no `breeds`"),
        (
            with(r#"feels: [(of: mate, gauge: "ease", within: 4, each_s: 1)]"#),
            "`feels[0].of`",
        ),
        (
            traits(r#""A": (from: 0.5, to: 2, moves: gives)"#),
            "`traits`: `A`",
        ),
        (
            traits(r#""a": (from: 2, to: 2, moves: gives)"#),
            "`traits.a`",
        ),
        (
            traits(r#""a": (from: 0, to: 2, moves: gives)"#),
            "`traits.a`",
        ),
        (
            traits(r#""a": (from: 1, to: 5, moves: gives)"#),
            "`traits.a`",
        ),
        (
            traits(r#""a": (from: 1, to: 2, moves: feels("none"))"#),
            "it has no gauge",
        ),
        (
            traits(r#""a": (from: 1, to: 2, moves: needs("ease"))"#),
            "has no `changes`",
        ),
        (
            traits(r#""a": (from: 1, to: 2, strays: 1.5, moves: gives)"#),
            "`traits.a.strays` is 1.5",
        ),
        (traits(&many), "`traits`"),
    ] {
        let post = r#"(body: "walker")"#;
        let loner = r#"(body: "walker", senses: (smells: 9), gauges: { "ease": (max: 9) },
            breeds: (gauges: [(gauge: "ease", by: -9)]))"#;
        let files = [("a.ron", &*text), ("post.ron", post), ("loner.ron", loner)];
        let error = load(&files).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}
