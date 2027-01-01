//! What a file comes to once packs changed it, where its mistakes are told, and every way a file of changes is refused.

use serde::Deserialize;

use super::*;
use crate::pack::parse_manifest;
use crate::parse_ron_borrowed;

#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Thing {
    size: i32,
    walk: Walk,
    parts: Vec<Part>,
    tags: Vec<String>,
    blows: Vec<Walk>,
    holds: BTreeMap<String, i32>,
    places: Option<Places>,
    end: Option<End>,
    shape: Option<(i32, i32)>,
}

#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Walk {
    speed: i32,
    steps: i32,
}

#[derive(Clone, PartialEq, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    of: String,
    count: i32,
}

#[derive(Clone, PartialEq, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Places {
    block: String,
    on: Vec<String>,
}

#[derive(Clone, PartialEq, Debug, Deserialize)]
enum End {
    Gone,
    Becomes(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThingChanges<'a> {
    things: Vec<String>,
    #[serde(borrow)]
    changes: &'a RawValue,
}

fn read_things(text: &str) -> Result<Said<'_>, ParseError> {
    let ThingChanges { things, changes } = parse_ron_borrowed(text)?;
    Ok((things, changes))
}

const THINGS: Changeable = Changeable {
    what: "thing",
    folder: "thing_changes",
    whom: "things",
    read: read_things,
    most_bytes: 1024,
    named: &[("parts", "of")],
    short: &[("places", "block")],
    kept: &[("walk.steps", "they are counted elsewhere")],
    problem: |at, message| ContentError::Mode {
        at: at.to_owned(),
        message,
    },
};

/// The thing that the packs of these tests change.
const OWN: &str = r#"// What it is.
(
    size: 4, // how far
    walk: (speed: 2, steps: 9),
    parts: [(of: "game:leg", count: 2), (of: "game:arm", count: 1)],
    tags: ["game:soft", "game:old"],
    blows: [(speed: 1)],
    holds: {"game:salt": 3},
    places: "game:block",
    end: Some(Becomes("game:rest")),
)
"#;

fn manifest(id: &str, needs: &[&str]) -> PackManifest {
    let needs: Vec<String> = (needs.iter())
        .map(|id| format!(r#"(id: "{id}", version: "*")"#))
        .collect();
    let needs = needs.join(", ");
    let text = format!(r#"(id: "{id}", version: "1.0.0", api_version: 1, depends: [{needs}])"#);
    parse_manifest(&text).unwrap()
}

/// What `game:thing`, written `own`, comes to with a file of changes from each of these packs, which are their id, what
/// they need and that file; or every error, one a line.
fn made_of(own: &str, packs: &[(&str, &[&str], &str)]) -> Result<(Thing, PackManifest), String> {
    let game = manifest("game", &[]);
    let manifests: Vec<PackManifest> = (packs.iter())
        .map(|(id, needs, _)| manifest(id, needs))
        .collect();
    let files: Vec<[(&str, &str); 1]> = packs.iter().map(|(.., text)| [("c.ron", *text)]).collect();
    let mut sources = vec![ChangeSource {
        dir: "game",
        manifest: &game,
        files: &[],
    }];
    sources.extend(
        (manifests.iter().zip(&files)).map(|(manifest, files)| ChangeSource {
            dir: &manifest.id,
            manifest,
            files,
        }),
    );
    let thing = Own {
        file: "game/things/thing.ron".to_owned(),
        pack: &game,
        text: own,
    };
    let others = BTreeMap::from([
        ("game:thing".to_owned(), thing.clone()),
        (
            "game:bare".to_owned(),
            Own {
                text: "()",
                ..thing
            },
        ),
    ]);
    let mut errors = Vec::new();
    let made = changed(&THINGS, &sources, &others, &mut errors);
    if !errors.is_empty() {
        let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
        return Err(errors.join("\n"));
    }
    let made = &made["game:thing"];
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    let thing = made.parse(&options).map_err(|error| error.to_string())?;
    Ok((thing, made.pack.clone()))
}

/// The same with one pack, `mod`, that says `changes` of it.
fn made(changes: &str) -> Result<Thing, String> {
    let file = format!(r#"(things: ["game:thing"], changes: {changes})"#);
    made_of(OWN, &[("mod", &["game"], &file)]).map(|(thing, _)| thing)
}

fn own() -> Thing {
    let options =
        ron::Options::default().with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME);
    options
        .from_str(&OWN.replace(r#""game:block""#, r#"(block: "game:block")"#))
        .unwrap()
}

fn part(of: &str, count: i32) -> Part {
    Part {
        of: of.to_owned(),
        count,
    }
}

#[test]
fn what_a_change_says_is_changed_and_nothing_else() {
    let changes = r#"( // a comment
        size: -7,
        walk: (speed: 5),
        parts: [(of: "mod:tail", count: 1), (of: "game:leg", count: 4)],
        tags: ["mod:new", "game:old"],
        blows: [(speed: 1), (speed: 3)],
        holds: {"game:salt": 1, "mod:sand": 8},
        places: (on: ["mod:floor"]),
        end: Gone,
        shape: (1, 2),
    )"#;
    let expected = Thing {
        size: -7,
        walk: Walk { speed: 5, steps: 9 },
        parts: vec![
            part("game:leg", 4),
            part("game:arm", 1),
            part("mod:tail", 1),
        ],
        // One that is there already is there once.
        tags: ["game:soft", "game:old", "mod:new"]
            .map(str::to_owned)
            .into(),
        // Those have no name: each is one more.
        blows: [1, 1, 3].map(|speed| Walk { speed, steps: 0 }).into(),
        holds: [("game:salt".to_owned(), 1), ("mod:sand".to_owned(), 8)].into(),
        places: Some(Places {
            block: "game:block".to_owned(),
            on: vec!["mod:floor".to_owned()],
        }),
        end: Some(End::Gone),
        shape: Some((1, 2)),
    };
    assert_eq!(made(changes).unwrap(), expected);
    // One thing alone, however it is written.
    for changes in ["(size: 8)", "( size : Some(8) , )"] {
        let expected = Thing { size: 8, ..own() };
        assert_eq!(made(changes).unwrap(), expected, "{changes}");
    }
    let places = made(r#"(places: "mod:other")"#).unwrap().places.unwrap();
    assert_eq!(places.block, "mod:other");
}

#[test]
fn what_is_taken_away_goes_before_the_rest_is_said() {
    let changes = r#"(
        without: ["walk.speed", "parts.game:arm", "tags", "holds.game:salt", "end", "blows"],
        tags: ["mod:only"],
        blows: [(speed: 6)],
    )"#;
    let expected = Thing {
        walk: Walk { speed: 0, steps: 9 },
        parts: vec![part("game:leg", 2)],
        tags: vec!["mod:only".to_owned()],
        blows: vec![Walk { speed: 6, steps: 0 }],
        holds: BTreeMap::new(),
        end: None,
        ..own()
    };
    assert_eq!(made(changes).unwrap(), expected);
    let made = made(r#"(without: ["tags.game:old", "parts.game:leg.count"])"#);
    assert!(made.unwrap_err().contains("count"));
}

/// A mistake is told in the file that has it, at its line and column.
#[test]
fn a_mistake_is_told_where_it_is_written() {
    let wrong = |own: &str, changes: &str| {
        let file =
            format!("(\n    things: [\"game:thing\"],\n    changes: (\n{changes}\n    ),\n)");
        made_of(own, &[("mod", &["game"], &file)]).unwrap_err()
    };
    let in_change = wrong(OWN, "        size: 5,\n        walk: (sped: 3),");
    assert!(
        in_change.starts_with("mod/thing_changes/c.ron:5:"),
        "{in_change}"
    );
    assert!(
        in_change.contains("sped") && in_change.contains("changed by mod/thing_changes/c.ron"),
        "{in_change}"
    );
    let in_own = wrong("(\n    size: 4,\n    wolk: 3,\n)", "        size: 5,");
    assert!(in_own.starts_with("game/things/thing.ron:3:"), "{in_own}");
    // What a new entry lacks is told in the file that adds it.
    let lacks = wrong(OWN, r#"        parts: [(of: "mod:tail")],"#);
    assert!(lacks.starts_with("mod/thing_changes/c.ron:4:"), "{lacks}");
}

/// Two packs that know nothing of each other may change one thing, but for what both say; which is loaded first is nothing.
#[test]
fn two_files_that_disagree_are_refused_unless_one_needs_the_other() {
    let both = |one: &str, other: &str, needs: &[&str]| {
        let file = |changes: &str| format!(r#"(things: ["game:thing"], changes: {changes})"#);
        let (one, other) = (file(one), file(other));
        let a: (&str, &[&str], &str) = ("a", &["game"], &one);
        let b = ("b", needs, other.as_str());
        let made = made_of(OWN, &[a, b]);
        let turned = made_of(OWN, &[b, a]);
        assert_eq!(made.as_ref().ok(), turned.as_ref().ok());
        made.map(|(thing, _)| thing)
    };
    let apart = &["game"][..];
    for (one, other) in [
        ("(size: 5)", "(size: 6)"),
        ("(walk: (speed: 5))", "(walk: (speed: 6))"),
        (r#"(without: ["walk"])"#, "(walk: (speed: 6))"),
        (r#"(without: ["tags.game:old"])"#, r#"(tags: ["game:old"])"#),
        (
            r#"(parts: [(of: "game:leg", count: 3)])"#,
            r#"(parts: [(of: "game:leg", count: 4)])"#,
        ),
        (r#"(holds: {"x:y": 1})"#, r#"(holds: {"x:y": 2})"#),
        (r#"(places: "a:b")"#, r#"(places: (block: "b:b"))"#),
    ] {
        let wrong = both(one, other, apart).unwrap_err();
        assert!(wrong.contains("is changed by"), "{one} / {other}: {wrong}");
    }
    // The same said twice, and two things of one list, are no quarrel.
    let made = both("(size: 5)", "( size: 5 , walk: (speed: 1))", apart).unwrap();
    assert_eq!((made.size, made.walk.speed), (5, 1));
    let made = both(
        r#"(tags: ["a:one"], without: ["tags.game:old"])"#,
        r#"(tags: ["b:two"], without: ["tags.game:old"])"#,
        apart,
    );
    assert_eq!(made.unwrap().tags, ["game:soft", "a:one", "b:two"]);
    // What both add alike is there as often as one of them says it, whichever does.
    let blows = |one: &str, other: &str| {
        let (one, other) = (format!("(blows: [{one}])"), format!("(blows: [{other}])"));
        let blows = both(&one, &other, apart).unwrap().blows;
        blows.iter().map(|blow| blow.speed).collect::<Vec<_>>()
    };
    assert_eq!(blows("(speed: 4)", "( speed: 4, )"), [1, 4]);
    assert_eq!(
        blows("(speed: 4, steps: 2)", "(speed: 4, steps: 2,),"),
        [1, 4]
    );
    assert_eq!(blows("(speed: 1)", "(speed: 1)"), [1, 1]);
    assert_eq!(blows("(speed: 4), (speed: 4)", "(speed: 4)"), [1, 4, 4]);
    assert_eq!(blows("(speed: 4)", "(speed: 4), (speed: 4)"), [1, 4, 4]);
    // The one that needs the other has the last word.
    let made = both("(size: 5)", "(size: 6)", &["game", "a"]).unwrap();
    assert_eq!(made.size, 6);
}

#[test]
fn a_file_that_cannot_be_is_refused() {
    let long = format!("(size: 5, tags: [{}])", "\"game:soft\", ".repeat(100));
    for (changes, why) in [
        ("()", "it says nothing"),
        ("5", "expected `(field: value, ..)`"),
        ("(1, 2)", "expected `(field: value, ..)`"),
        (r#"(without: "size")"#, "expected a list of texts"),
        (r#"(without: ["sise"])"#, "no thing it changes has `sise`"),
        (r#"(without: ["size", "size"])"#, "`size` is there twice"),
        (r#"(without: ["walk.steps"])"#, "they are counted elsewhere"),
        ("(walk: (steps: 3))", "they are counted elsewhere"),
        ("(parts: [(count: 3)])", "each entry says its `of`"),
        (r#"(tags: ["far:one"])"#, "does not depend on `far`"),
        (r##"(tags: ["#far:one"])"##, "does not depend on `far`"),
        (r#"(holds: {"far:one": 1})"#, "does not depend on `far`"),
        (r#"(end: Becomes("far:one"))"#, "does not depend on `far`"),
        ("(size: 1, size: 2)", "mod/thing_changes/c.ron"),
        (long.as_str(), "bytes, at most 1024"),
    ] {
        let wrong = made(changes).unwrap_err();
        assert!(wrong.contains(why), "{changes}: {wrong}");
    }
    let wrong = |file: &str| made_of(OWN, &[("mod", &["game"], file)]).unwrap_err();
    for (things, why) in [
        ("[]", "0 entries, expected 1 to 64"),
        (r#"["thing"]"#, "is no name of one thing"),
        (r#"["mod:thing"]"#, "is of this pack itself"),
        (r#"["far:thing"]"#, "does not depend on `far`"),
        (
            r#"["game:gone"]"#,
            "no loaded pack has the thing `game:gone`",
        ),
        (r#"["game:thing", "game:thing"]"#, "is there twice"),
    ] {
        let wrong = wrong(&format!("(things: {things}, changes: (size: 5))"));
        assert!(wrong.contains(why), "{things}: {wrong}");
    }
    assert!(wrong("(things: [], change: ())").starts_with("mod/thing_changes/c.ron:1:"));
}

/// What one of them has is enough to be taken away: a list of things that are not alike is changed by one file.
#[test]
fn what_is_taken_away_is_had_by_one_of_them_at_least() {
    let file = r#"(things: ["game:thing", "game:bare"], changes: (without: ["tags"]))"#;
    let (thing, _) = made_of(OWN, &[("mod", &["game"], file)]).unwrap();
    assert!(thing.tags.is_empty());
}

/// Once changed, it may name what each of the packs that changed it may.
#[test]
fn what_it_comes_to_is_held_to_all_their_packs() {
    let file = r#"(things: ["game:thing"], changes: (tags: ["lib:one", "mod:two"]))"#;
    let (_, pack) = made_of(OWN, &[("mod", &["game", "lib"], file)]).unwrap();
    assert_eq!(pack.id, "game");
    for name in ["game:a", "mod:a", "lib:a"] {
        assert!(
            crate::gauges::may_name(&pack, "tag", name).is_ok(),
            "{name}"
        );
    }
    assert!(crate::gauges::may_name(&pack, "tag", "far:a").is_err());
}
