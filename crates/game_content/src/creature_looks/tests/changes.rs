//! What packs change of the looks of others' creatures: what each comes to, and every way it is refused.

use super::*;
use crate::creatures::MAX_CREATURE_CHANGES;

/// A pack of a test: what it depends on beside the engine's, and its files.
#[derive(Clone, Copy, Default)]
struct Mod<'a> {
    id: &'a str,
    needs: &'a [&'a str],
    looks: Files<'a>,
    changes: Files<'a>,
}

/// The pack whose looks the others change.
const FARM: Mod<'static> = Mod {
    id: "farm",
    needs: &[],
    looks: &[
        (
            "ewe.ron",
            r#"(model: "ewe.glb",
                plays: { idle: (clip: "stand"), run: (clip: "run", stride: 2) },
                acts: { "graze": (clip: "graze"), "stomp": (clip: "stomp") },
                gives: { run: (sounds: [(sound: "farm:pants")]) },
                calls: { "here": [(sound: "farm:bleats")] },
                steps: (pitch: 0.9), coats: [(weight: 5), (weight: 3, skin: "ewe_brown.png")])"#,
        ),
        // Of the same model, with a blow of its own.
        (
            "ram.ron",
            r#"(based_on: "ewe", without: ["gives.run"], acts: { "stomp": (clip: "butt") })"#,
        ),
        (
            "lamb.ron",
            r#"(based_on: "ewe", model: "lamb.glb", steps: (pitch: 1.4))"#,
        ),
        ("post.ron", r#"(model: "post.glb")"#),
    ],
    changes: &[],
};

/// A pack `id` that depends on the first and changes its looks as `changes` says.
fn changing<'a>(id: &'a str, changes: Files<'a>) -> Mod<'a> {
    Mod {
        id,
        needs: &["farm"],
        changes,
        ..Mod::default()
    }
}

fn load_mods(mods: &[Mod<'_>]) -> Result<CreatureLooks, String> {
    let manifests: Vec<PackManifest> = (mods.iter())
        .map(|one| {
            let needs: String = (one.needs.iter())
                .map(|id| format!(r#"(id: "{id}", version: "*"), "#))
                .collect();
            let text = format!(
                r#"(id: "{}", version: "0.1.0", api_version: 1, depends: [{needs}])"#,
                one.id
            );
            parse_manifest(&text).unwrap()
        })
        .collect();
    let packs: Vec<_> = (mods.iter().zip(&manifests))
        .map(|(one, manifest)| CreatureLookPack {
            dir: one.id,
            manifest,
            files: one.looks,
            changes: one.changes,
        })
        .collect();
    load_creature_looks(&packs).map_err(|error| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    })
}

/// A file that changes the look of `farm:ewe`.
fn of_ewe(changes: &str) -> String {
    format!(r#"(creatures: ["farm:ewe"], changes: ({changes}))"#)
}

fn heard<'a>(look: &'a CreatureLook, call: &str) -> Vec<&'a str> {
    let sounds = look.calls.get(call).into_iter().flatten();
    sounds.map(|sound| sound.sound.as_str()).collect()
}

/// An act, a call, a coat and what goes with a movement, each beside those there; the files it names are of its own pack, and what it does
/// not name stays.
#[test]
fn a_pack_changes_the_look_of_a_creature_of_another() {
    let more = of_ewe(
        r#"without: ["acts.stomp"],
        plays: { swim: (clip: "swim", model: "ewe_more.glb") },
        acts: { "sniff": (clip: "sniff", model: "ewe_more.glb", sounds: [(sound: "calm:sniffs")]), "rest": (clip: "graze") },
        calls: { "hum": [(sound: "calm:hums")] },
        gives: { walk: (particles: [(effect: "calm:dust")]) },
        coats: [(tint: (9, 9, 9)), (skin: "ewe_black.png"), (weight: 5)]"#,
    );
    let before = load_mods(&[FARM]).unwrap();
    let after = load_mods(&[FARM, changing("calm", &[("ewe.ron", &more)])]).unwrap();
    let (was, is) = (&before["farm:ewe"], &after["farm:ewe"]);
    let acts: Vec<&str> = is.acts.keys().map(String::as_str).collect();
    assert_eq!(acts, ["graze", "rest", "sniff"]);
    assert_eq!(is.model, "farm/ewe.glb");
    assert_eq!(is.acts["sniff"].model.as_deref(), Some("calm/ewe_more.glb"));
    // Without a model of its own, a clip is of the look's.
    assert_eq!(is.acts["rest"].model, None);
    let models: Vec<&str> = is.clip_models().into_iter().collect();
    assert_eq!(models, ["calm/ewe_more.glb"]);
    assert_eq!(
        (heard(is, "here"), heard(is, "hum")),
        (vec!["farm:bleats"], vec!["calm:hums"])
    );
    let gives: Vec<_> = is.gives.keys().copied().collect();
    assert_eq!(gives, [BodySlot::Walk, BodySlot::Run]);
    // The last was there already.
    let skins: Vec<_> = is.coats.iter().map(|coat| coat.skin.as_deref()).collect();
    assert_eq!(
        skins,
        [
            None,
            Some("farm/ewe_brown.png"),
            None,
            Some("calm/ewe_black.png")
        ]
    );
    assert_eq!((was.steps, &was.head), (is.steps, &is.head));
    assert_eq!(before["farm:post"], after["farm:post"]);
}

/// What is based on the changed one has the change, but for what its own file says otherwise; the coats go with the
/// model they are painted on.
#[test]
fn a_change_goes_down_to_those_based_on_the_changed_one() {
    let more = of_ewe(
        r#"without: ["gives.run"], acts: { "sniff": (clip: "sniff", model: "more.glb"), "stomp": (clip: "kick") },
        steps: (pitch: 0.5), coats: [(skin: "black.png")]"#,
    );
    // The one with a blow of its own leaves out what is gone already: neither file is at fault.
    let looks = load_mods(&[FARM, changing("calm", &[("ewe.ron", &more)])]).unwrap();
    let (ewe, ram, lamb) = (&looks["farm:ewe"], &looks["farm:ram"], &looks["farm:lamb"]);
    for look in [ewe, ram, lamb] {
        assert_eq!(look.acts["sniff"].model.as_deref(), Some("calm/more.glb"));
        assert!(look.gives.is_empty());
    }
    assert_eq!(
        (&*ewe.acts["stomp"].clip, &*ram.acts["stomp"].clip),
        ("kick", "butt")
    );
    assert_eq!((ewe.coats.len(), ram.coats.len()), (3, 3));
    assert!(lamb.coats.is_empty());
    assert_eq!((ewe.steps.pitch, lamb.steps.pitch), (0.5, 1.4));
}

/// `without` first: only what the change says is left. Another model leaves none of the coats there were.
#[test]
fn a_change_may_leave_only_what_it_says() {
    let own = of_ewe(r#"without: ["coats", "calls"], coats: [(weight: 2)]"#);
    let looks = load_mods(&[FARM, changing("calm", &[("a.ron", &own)])]).unwrap();
    let ewe = &looks["farm:ewe"];
    assert_eq!((ewe.coats.len(), ewe.calls.len()), (1, 0));
    let model = of_ewe(r#"model: "other.glb", coats: [(skin: "other_dark.png")]"#);
    let looks = load_mods(&[FARM, changing("calm", &[("a.ron", &model)])]).unwrap();
    let files: Vec<&str> = looks["farm:ewe"].files().collect();
    assert_eq!(files, ["calm/other.glb", "calm/other_dark.png"]);
}

/// The two files that say one thing otherwise, whose packs know nothing of each other, are both named; whatever else two
/// packs change holds, in any order of the packs.
#[test]
fn two_packs_change_one_look_unless_they_disagree() {
    let both = |one: &str, two: &str| {
        let (one, two) = (of_ewe(one), of_ewe(two));
        let (one, two) = ([("a.ron", one.as_str())], [("b.ron", two.as_str())]);
        let (one, two) = (changing("one", &one), changing("two", &two));
        let loaded = load_mods(&[FARM, one, two]);
        assert_eq!(loaded, load_mods(&[two, FARM, one]), "the order decides");
        loaded
    };
    let act = |clip: &str| format!(r#"acts: {{ "sniff": (clip: "{clip}") }}"#);
    for (one, two) in [
        (act("a"), r#"acts: { "nap": (clip: "nap") }"#),
        // They agree.
        (act("a"), &*act("a")),
        // Each adds a coat.
        ("coats: [(weight: 1)]".to_owned(), "coats: [(weight: 2)]"),
        // Both only take away.
        (
            r#"without: ["acts"]"#.to_owned(),
            r#"without: ["acts.stomp"]"#,
        ),
        ("sizes: (0.9, 1)".to_owned(), "leans: 9"),
    ] {
        let loaded = both(&one, two);
        assert!(loaded.is_ok(), "{one} and {two}: {loaded:?}");
    }
    for (one, two, part) in [
        (act("a"), act("b"), "acts.sniff"),
        // One clip, but each of its own pack's model.
        (
            r#"acts: { "sniff": (clip: "a", model: "m.glb") }"#.to_owned(),
            r#"acts: { "sniff": (clip: "a", model: "m.glb") }"#.to_owned(),
            "acts.sniff",
        ),
        (
            r#"calls: { "here": [(sound: "farm:pants")] }"#.to_owned(),
            r#"without: ["calls"]"#.to_owned(),
            "calls",
        ),
        (
            "steps: (loud: 1)".to_owned(),
            "steps: (loud: 2)".to_owned(),
            "steps",
        ),
        // The coat is drawn for the model that the other takes away.
        (
            r#"coats: [(skin: "a.png")]"#.to_owned(),
            r#"model: "m.glb""#.to_owned(),
            "coats",
        ),
    ] {
        let error = both(&one, &two).unwrap_err();
        for said in [
            &*format!("`{part}` of `farm:ewe` is changed by"),
            "one/assets/creature_changes/a.ron",
            "two/assets/creature_changes/b.ron",
        ] {
            assert!(error.contains(said), "{one} and {two}: {error}");
        }
    }
    // Two of one pack are no better.
    let (one, two) = (of_ewe(&act("a")), of_ewe(&act("b")));
    let files = [("a.ron", one.as_str()), ("b.ron", two.as_str())];
    let error = load_mods(&[FARM, changing("one", &files)]).unwrap_err();
    assert!(error.contains("`acts.sniff`"), "{error}");
}

/// The pack that depends on the other has the last word, in whatever order they are loaded.
#[test]
fn a_pack_that_depends_on_the_other_has_the_last_word() {
    let act = |clip: &str| of_ewe(&format!(r#"acts: {{ "sniff": (clip: "{clip}") }}"#));
    let (first, last) = (act("first"), act("last"));
    // Its name comes before the other's: the names decide nothing either.
    let (first, last) = ([("a.ron", first.as_str())], [("a.ron", last.as_str())]);
    let zeal = changing("zeal", &first);
    let able = Mod {
        needs: &["farm", "zeal"],
        ..changing("able", &last)
    };
    for mods in [[FARM, zeal, able], [able, zeal, FARM]] {
        let looks = load_mods(&mods).unwrap();
        assert_eq!(looks["farm:ewe"].acts["sniff"].clip, "last");
    }
}

/// A look that a third pack puts in the place of the creature's own is changed too, but for the pictures drawn for the
/// model it has no more; one whose pack knows of the change says all there is.
#[test]
fn a_change_holds_on_a_look_that_another_pack_gives() {
    let more = of_ewe(
        r#"acts: { "sniff": (clip: "sniff", model: "more.glb") }, calls: { "hum": [(sound: "calm:hums")] },
        coats: [(skin: "black.png"), (tint: (9, 9, 9))]"#,
    );
    let more = [("ewe.ron", more.as_str())];
    let calm = changing("calm", &more);
    let wool = Mod {
        id: "wool",
        needs: &["farm"],
        looks: &[
            (
                "mine.ron",
                r#"(replaces: "farm:ewe", model: "wool.glb", acts: { "graze": (clip: "eats") })"#,
            ),
            ("kid.ron", r#"(based_on: "mine", leans: 5)"#),
        ],
        changes: &[],
    };
    let looks = load_mods(&[FARM, calm, wool]).unwrap();
    assert_eq!(Ok(&looks), load_mods(&[wool, calm, FARM]).as_ref());
    for name in ["farm:ewe", "wool:kid"] {
        let look = &looks[name];
        assert_eq!(look.model, "wool/wool.glb");
        assert_eq!(look.acts.len(), 2, "{name}");
        assert_eq!(look.acts["sniff"].model.as_deref(), Some("calm/more.glb"));
        assert_eq!(heard(look, "hum"), ["calm:hums"]);
        let tints: Vec<_> = look.coats.iter().map(|coat| coat.tint).collect();
        assert_eq!(tints, [(9, 9, 9)], "{name}");
    }
    // What is based on the creature's own file has nothing of the one in its place.
    let ram = &looks["farm:ram"];
    assert_eq!((&*ram.model, ram.coats.len()), ("farm/ewe.glb", 4));

    let knows = Mod {
        needs: &["farm", "calm"],
        ..wool
    };
    let looks = load_mods(&[FARM, calm, knows]).unwrap();
    let ewe = &looks["farm:ewe"];
    assert_eq!(
        (ewe.acts.len(), ewe.calls.len(), ewe.coats.len()),
        (1, 0, 0)
    );
    assert!(looks["farm:ram"].acts.contains_key("sniff"));

    // The change that knows of the look in its place may paint it.
    let paints = Mod {
        needs: &["farm", "wool"],
        ..calm
    };
    let looks = load_mods(&[FARM, paints, wool]).unwrap();
    assert_eq!(looks["farm:ewe"].coats.len(), 2);
}

#[test]
fn a_change_that_cannot_be_is_refused() {
    let of = |creatures: &str, changes: &str| {
        format!(r#"(creatures: [{creatures}], changes: ({changes}))"#)
    };
    let leans = "leans: 9";
    let ewe = r#""farm:ewe""#;
    let long = " ".repeat(MAX_CREATURE_LOOK_BYTES + 1);
    let acts: String = (0..MAX_CREATURE_ACTS)
        .map(|at| format!(r#""act_{at}": (clip: "a"), "#))
        .collect();
    for (text, said) in [
        (of("", leans), "`creatures`: 0 entries"),
        (
            of(r#""farm:cow""#, leans),
            "no pack has a look for `farm:cow`",
        ),
        (of(r#""calm:own""#, leans), "of this pack itself"),
        (of(r##""#farm:quiet""##, leans), "looks know of no groups"),
        (
            of(r#""wild:yak""#, leans),
            "pack `calm` does not depend on `wild`",
        ),
        (of(ewe, ""), "it says nothing"),
        (of(ewe, r#"based_on: "ram""#), "`changes.based_on`"),
        (of(ewe, r#"replaces: "farm:ram""#), "`changes.replaces`"),
        (
            of(ewe, r#"without: ["acts.sing"]"#),
            "no look it changes has `acts.sing`",
        ),
        (
            of(ewe, r#"without: ["model"]"#),
            "no look it changes has `model`",
        ),
        (
            of(ewe, r#"acts: { "nap": (clip: "nap", model: "../m.glb") }"#),
            "`acts.nap.model` is `../m.glb`",
        ),
        (
            of(ewe, r#"coats: [(skin: "farm/ewe.jpg")]"#),
            "`coats[0].skin`",
        ),
        (
            of(ewe, r#"calls: { "hum": [(sound: "wild:hums")] }"#),
            "pack `calm` does not depend on `wild`",
        ),
        (
            of(
                ewe,
                r#"gives: { run: (particles: [(effect: "wild:dust")]) }"#,
            ),
            "pack `calm` does not depend on `wild`",
        ),
        // What is wrong once they are together names both files.
        (
            of(ewe, &format!("acts: {{ {acts} }}")),
            "farm/assets/creatures/ewe.ron, changed by calm/assets/creature_changes/a.ron: `acts`: 34 entries",
        ),
        (of(ewe, "tall: 2"), "tall"),
        (long, "bytes"),
    ] {
        let files = [("a.ron", text.as_str())];
        let calm = Mod {
            looks: &[("own.ron", PLAIN)],
            ..changing("calm", &files)
        };
        let wild = Mod {
            id: "wild",
            looks: &[("yak.ron", PLAIN)],
            ..Mod::default()
        };
        let error = load_mods(&[FARM, calm, wild]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
        assert!(
            error.contains("calm/assets/creature_changes/a.ron"),
            "{said}: {error}"
        );
    }
    let named = [("A.ron", "()")];
    let error = load_mods(&[FARM, changing("calm", &named)]).unwrap_err();
    assert!(error.contains("creature_changes/A.ron"), "{error}");
}

/// A look whose own file cannot be read is there all the same: the file that changes it is not at fault.
#[test]
fn a_change_of_a_look_that_cannot_be_read_is_not_at_fault() {
    let farm = Mod {
        looks: &[("ewe.ron", "(model: 3)")],
        ..FARM
    };
    let more = of_ewe("leans: 9");
    let error = load_mods(&[farm, changing("calm", &[("a.ron", &more)])]).unwrap_err();
    assert!(error.contains("farm/assets/creatures/ewe.ron"), "{error}");
    assert!(!error.contains("creature_changes"), "{error}");
}

#[test]
fn files_of_changes_are_counted() {
    let names: Vec<String> = (0..=MAX_CREATURE_CHANGES)
        .map(|at| format!("c_{at}.ron"))
        .collect();
    let more = of_ewe("leans: 9");
    let files: Vec<(&str, &str)> = names.iter().map(|name| (&**name, &*more)).collect();
    let error = load_mods(&[FARM, changing("calm", &files)]).unwrap_err();
    assert!(error.contains("257 files, at most 256"), "{error}");
}
