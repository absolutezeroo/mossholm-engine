//! The tabs: what each line names, the order, what is left, and the files that cannot be.

use super::*;
use crate::pack::{PackManifest, parse_manifest};
use crate::test_support::shipped;

const GAME: &str = "mossholm_survival";

fn manifest(id: &str, needs: &[&str]) -> PackManifest {
    let needs: String = (needs.iter())
        .map(|id| format!(r#"(id: "{id}", version: "*"),"#))
        .collect();
    let text = format!(r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{needs}])"#);
    parse_manifest(&text).unwrap()
}

/// The tabs of a pack `a` with `own`, and of `b`, which needs it, with `theirs`; both need the survival game's.
fn load(own: &[(&str, &str)], theirs: &[(&str, &str)]) -> Result<Catalogue, String> {
    let (game, a, b) = (
        manifest(GAME, &[]),
        manifest("a", &[GAME]),
        manifest("b", &["a", GAME]),
    );
    let pack = |dir, manifest, files| CataloguePack {
        dir,
        manifest,
        files,
    };
    let packs = [
        pack("game", &game, &[][..]),
        pack("a", &a, own),
        pack("b", &b, theirs),
    ];
    load_catalogue(&packs).map_err(|error| error.to_string())
}

/// The tabs of `catalogue` by name, each with the paths of what it shows.
fn shown(catalogue: &Catalogue) -> Vec<(String, Vec<String>)> {
    let items = shipped().items;
    let path = |id: &ItemTypeId| {
        let name = &items.get(*id).unwrap().name;
        name.split_once(':').unwrap().1.to_owned()
    };
    (catalogue.shown(&items).iter())
        .map(|tab| {
            let name = tab.name.clone().unwrap_or_default();
            (name, tab.items.iter().map(path).collect())
        })
        .collect()
}

#[test]
fn a_star_stands_for_any_letters() {
    for (pattern, name, fit) in [
        ("p:a", "p:a", true),
        ("p:a", "p:ab", false),
        ("p:*", "p:ab", true),
        ("p:*", "q:ab", false),
        ("p:*_lamp", "p:red_lamp", true),
        ("p:*_lamp", "p:lamp", false),
        ("p:a*a", "p:a", false),
        ("p:a*a", "p:aa", true),
        ("p:*a*b*", "p:xaxbx", true),
        ("p:*a*b*", "p:xbxax", false),
        ("p:*ab*ab", "p:abxab", true),
        ("p:*ab*ab", "p:ab", false),
    ] {
        assert_eq!(fits(pattern, name), fit, "{pattern} of {name}");
    }
}

/// By `order` then name, each as its lines say, what is hidden nowhere, and what no tab names in the last.
#[test]
fn every_item_is_somewhere() {
    let swords =
        r#"(order: 2, items: ["mossholm_survival:iron_sword", "mossholm_survival:*_sword"])"#;
    let logs = r#"(items: ["mossholm_survival:oak_log"], hides: ["mossholm_survival:*_planks"])"#;
    let empty = r#"(order: 1, items: ["mossholm_survival:oak_planks", "nowhere"])"#;
    let more = r#"(adds_to: "a:logs", items: ["mossholm_survival:birch_log"])"#;
    let catalogue = load(
        &[
            ("empty.ron", empty),
            ("logs.ron", logs),
            ("swords.ron", swords),
        ],
        &[("more.ron", more)],
    )
    .unwrap();
    let tabs = shown(&catalogue);
    let names: Vec<&str> = tabs.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["a:logs", "a:swords", ""]);
    assert_eq!(tabs[0].1, ["oak_log", "birch_log"]);
    let (first, swords) = tabs[1].1.split_first().unwrap();
    assert_eq!(first, "iron_sword");
    assert!(swords.len() > 1 && swords.is_sorted() && !swords.contains(first));
    let rest = &tabs[2].1;
    let of = |path: &str| rest.iter().filter(|there| *there == path).count();
    assert_eq!((of("stick"), of("oak_log"), of("oak_planks")), (1, 0, 0));
    assert_eq!(catalogue.idle(&shipped().items), ["a:nowhere"]);
    // Without any file, all of them are in it.
    let all = shown(&Catalogue::default());
    assert_eq!((all.len(), all[0].1.len()), (1, shipped().items.len()));
}

#[test]
fn a_file_that_cannot_be_says_why() {
    for (text, why) in [
        (r#"(items: ["*:lamp"])"#, "a `*` goes after the `:`"),
        (r#"(items: ["Lamp"])"#, "expected `name` or `pack:name`"),
        (r#"(items: ["c:lamp"])"#, "does not depend on `c`"),
        (r#"(items: ["lamp", "a:lamp"])"#, "is there twice"),
        (r#"(adds_to: "a:none")"#, "has the tab `a:none`"),
        (r#"(adds_to: "a:tab", order: 3)"#, "not with `adds_to`"),
        ("(tab: 3)", "tab"),
    ] {
        let error = load(&[("tab.ron", "()"), ("wrong.ron", text)], &[]).unwrap_err();
        assert!(error.contains(why), "{text}: {error}");
    }
    let long = " ".repeat(MAX_CATALOGUE_FILE_BYTES + 1);
    assert!(load(&[("tab.ron", &long)], &[]).is_err());
}
