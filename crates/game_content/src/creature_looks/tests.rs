//! What the looks of creatures say, and every way they are refused.

use super::*;
use crate::pack::parse_manifest;
use crate::test_support::{
    GAME_CREATURE_FILES, GAME_CREATURE_LOOK_FILES, GAME_CRITTER_FILES, GAME_DIR, GAME_MANIFEST,
};

mod changes;

type Files<'a> = &'a [(&'a str, &'a str)];

/// The looks of a pack `a`, then of a pack `b` that depends on it.
fn load(a: Files<'_>, b: Files<'_>) -> Result<CreatureLooks, String> {
    let manifest = |id: &str, depends: &str| {
        let text =
            format!(r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#);
        parse_manifest(&text).unwrap()
    };
    let first = manifest("a", "");
    let second = manifest("b", r#"(id: "a", version: "*")"#);
    load_creature_looks(&[
        CreatureLookPack {
            dir: "a",
            manifest: &first,
            files: a,
            changes: &[],
        },
        CreatureLookPack {
            dir: "b",
            manifest: &second,
            files: b,
            changes: &[],
        },
    ])
    .map_err(|error| error.to_string())
}

const PLAIN: &str = r#"(model: "assets/models/walker.glb")"#;

#[test]
fn a_look_is_that_of_the_creature_of_its_name() {
    let text = r#"(model: "assets/models/walker.glb", plays: {
        idle: (clip: "stand"), walk: (clip: "walk", stride: 1.2, fade_ms: 100),
    }, acts: { "graze": (clip: "eats"), "nap": (clip: "nap", fade_ms: 900) }, head: (bone: "skull", side: 30))"#;
    let looks = load(&[("walker.ron", text)], &[]).unwrap();
    let look = &looks["a:walker"];
    assert_eq!(look.model, "a/assets/models/walker.glb");
    assert_eq!(look.plays[&BodySlot::Walk].stride, Some(1.2));
    assert_eq!(look.plays.len(), 2);
    let fades = ["graze", "nap"].map(|act| look.acts[act].fade_ms);
    assert_eq!(fades, [400, 900]);
    let head = look.head.as_ref().unwrap();
    assert_eq!((&*head.bone, head.side, head.up), ("skull", 30.0, 40.0));
    assert_eq!(look.steps, CreatureSteps::default());
    assert_eq!((look.coat(9), look.size(9)), (None, 1.0));
}

#[test]
fn a_look_says_how_it_glides_and_how_many_it_is() {
    let of = |more: &str| format!(r#"(model: "m.glb", {more})"#);
    let text =
        of("glides: (for_s: (2, 5), beats_s: 1), swarm: (count: (3, 6), within: 1.5), leans: 30");
    let looks = load(&[("many.ron", &text)], &[]).unwrap();
    let look = &looks["a:many"];
    let glides = look.glides.unwrap();
    assert_eq!((glides.for_s.least, glides.beats_s.most), (2.0, 1.0));
    assert_eq!(look.leans, 30.0);
    let counts: BTreeSet<u8> = (0..=255)
        .map(|own| look.swarm.unwrap().count_of(own))
        .collect();
    assert_eq!(counts, BTreeSet::from([3, 4, 5, 6]));
    for (more, at) in [
        ("glides: (for_s: 0, beats_s: 1)", "glides.for_s"),
        ("swarm: (count: (0, 3), within: 1)", "swarm.count"),
        ("swarm: (count: (4, 3), within: 1)", "swarm.count"),
        ("swarm: (count: (1, 25), within: 1)", "swarm.count"),
        ("swarm: (count: (1, 3), within: 9)", "swarm.within"),
        ("leans: 90", "leans"),
    ] {
        let error = load(&[("many.ron", &of(more))], &[]).unwrap_err();
        assert!(error.contains(at), "{more}: {error}");
    }
}

#[test]
fn a_look_says_what_is_heard_and_how_one_differs_from_another() {
    let text = r#"(model: "m.glb",
        gives: { run: (particles: [(effect: "a:dust", every_s: 0.4)], sounds: [(sound: "a:pants")]) },
        acts: { "graze": (clip: "g", sounds: [(sound: "a:chews", every_s: 1)]) },
        calls: { "alarm": [(sound: "a:barks", from: "head")] }, steps: (pitch: 0.5),
        coats: [(weight: 3), (tint: (150, 110, 80))], sizes: (0.9, 1.1))"#;
    let looks = load(&[("walker.ron", text)], &[]).unwrap();
    let look = &looks["a:walker"];
    assert_eq!(look.gives[&BodySlot::Run].particles[0].effect, "a:dust");
    assert_eq!(look.acts["graze"].sounds.len(), 1);
    assert_eq!(look.calls["alarm"][0].sound, "a:barks");
    assert_eq!((look.steps.loud, look.steps.pitch), (1.0, 0.5));
    // Three in four, and the same for the same one.
    let first = (0..=255).filter(|&own| look.coat(own) == Some(0)).count();
    assert_eq!(first, 192);
    assert_eq!(look.coat(255), Some(1));
    let sizes: Vec<f32> = (0..=255).map(|own| look.size(own)).collect();
    assert!(sizes.iter().all(|size| (0.899..=1.101).contains(size)));
    // Those of one coat are of every size.
    let small = (0..192).filter(|&own| look.size(own) < 1.0).count();
    assert!((80..112).contains(&small), "{small}");
}

/// A young one, or one of the other sex, says only what differs.
#[test]
fn a_look_says_only_what_differs_from_the_one_it_is_based_on() {
    let base = r#"(model: "m.glb", plays: { idle: (clip: "stand"), walk: (clip: "walk", stride: 1.2) },
        acts: { "nap": (clip: "nap") }, steps: (pitch: 0.5), coats: [(weight: 1), (weight: 2)], sizes: (0.9, 1.1))"#;
    let young = r#"(based_on: "walker", model: "young.glb", plays: { walk: (clip: "walk", stride: 0.6) }, sizes: (0.8, 0.9))"#;
    let other = r#"(based_on: "young", acts: { "nap": (clip: "sprawl") }, coats: [(weight: 4)])"#;
    let same = r#"(based_on: "walker")"#;
    let files = [
        ("other.ron", other),
        ("same.ron", same),
        ("walker.ron", base),
        ("young.ron", young),
    ];
    let looks = load(&files, &[]).unwrap();
    let young = &looks["a:young"];
    assert_eq!((&*young.model, young.sizes), ("a/young.glb", (0.8, 0.9)));
    assert_eq!(young.plays[&BodySlot::Walk].stride, Some(0.6));
    assert_eq!(young.plays[&BodySlot::Idle].clip, "stand");
    assert_eq!((young.steps.pitch, young.coats.len()), (0.5, 0));
    let other = &looks["a:other"];
    assert_eq!((&*other.model, other.coats.len()), ("a/young.glb", 1));
    assert_eq!(other.acts["nap"].clip, "sprawl");
    assert_eq!(looks["a:same"], looks["a:walker"]);

    for (files, said) in [
        (&[("a.ron", r#"(based_on: "b")"#)][..], "no look `b`"),
        (
            &[("a.ron", r#"(based_on: "a")"#)][..],
            "comes round to `a` again",
        ),
        (
            &[
                ("a.ron", r#"(based_on: "b")"#),
                ("b.ron", r#"(steps: (loud: 1))"#),
            ][..],
            "`model`: it has none",
        ),
    ] {
        let error = load(files, &[]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}

/// What it does not want of the one it is based on, it leaves out by its name.
#[test]
fn a_look_leaves_out_what_it_does_not_take() {
    let base = r#"(model: "m.glb", plays: { idle: (clip: "stand"), run: (clip: "run") }, acts: { "nap": (clip: "nap") },
        head: (bone: "skull"), coats: [(weight: 1), (weight: 2)])"#;
    let young = |without: &str| format!(r#"(based_on: "walker", without: [{without}])"#);
    let text = young(r#""plays.run", "acts", "head", "coats""#);
    let looks = load(&[("walker.ron", base), ("young.ron", &text)], &[]).unwrap();
    let look = &looks["a:young"];
    let slots: Vec<_> = look.plays.keys().copied().collect();
    assert_eq!(slots, [BodySlot::Idle]);
    assert!(look.acts.is_empty() && look.head.is_none() && look.coats.is_empty());
    for part in [
        "plays.walk",
        "acts.graze",
        "swarm",
        "model",
        "sound",
        "head.bone",
    ] {
        let text = young(&format!(r#""{part}""#));
        let error = load(&[("walker.ron", base), ("young.ron", &text)], &[]).unwrap_err();
        let said =
            format!("a/assets/creatures/young.ron: `without`: what it is based on has no `{part}`");
        assert!(error.contains(&said), "{part}: {error}");
    }
}

/// A clip may be of another model of the pack, a few at most.
#[test]
fn a_clip_may_be_of_another_model() {
    let text = r#"(model: "m.glb", plays: { idle: (clip: "stand"), swim: (clip: "swim", model: "more.glb") },
        acts: { "nap": (clip: "nap", model: "more.glb"), "sit": (clip: "sit", model: "sits.glb") },
        coats: [(skin: "dark.png")])"#;
    let looks = load(&[("walker.ron", text)], &[]).unwrap();
    let look = &looks["a:walker"];
    let models: Vec<&str> = look.clip_models().into_iter().collect();
    assert_eq!(models, ["a/more.glb", "a/sits.glb"]);
    let files: Vec<&str> = look.files().collect();
    assert_eq!(files, ["a/m.glb", "a/more.glb", "a/sits.glb", "a/dark.png"]);

    let acts: String = (0..=MAX_CREATURE_CLIP_MODELS)
        .map(|at| format!(r#""act_{at}": (clip: "a", model: "m_{at}.glb"), "#))
        .collect();
    let text = format!(r#"(model: "m.glb", acts: {{ {acts} }})"#);
    let error = load(&[("walker.ron", &text)], &[]).unwrap_err();
    assert!(error.contains("9 entries, expected 0 to 8"), "{error}");
}

#[test]
fn a_pack_gives_the_creature_of_another_its_look() {
    let other = r#"(replaces: "a:walker", model: "assets/models/other.glb")"#;
    let looks = load(&[("walker.ron", PLAIN)], &[("mine.ron", other)]).unwrap();
    assert_eq!(looks.len(), 1);
    let look = &looks["a:walker"];
    assert_eq!(look.model, "b/assets/models/other.glb");
    let twice = load(&[], &[("mine.ron", other), ("too.ron", other)]).unwrap_err();
    assert!(twice.contains("only one may"), "{twice}");
    let own = load(&[("x.ron", r#"(replaces: "a:y", model: "m.glb")"#)], &[]).unwrap_err();
    assert!(own.contains("one of this pack itself"), "{own}");
}

/// The look of what is seen of one is another of the set, of no creature maybe; one based on it has it too.
#[test]
fn a_look_names_the_one_it_has_while_something_is_seen() {
    let a = [
        (
            "ewe.ron",
            r#"(model: "m.glb", shown: {"bare": "ewe_bare", "wet": "a:ewe_bare"})"#,
        ),
        ("ewe_bare.ron", r#"(based_on: "ewe", model: "n.glb")"#),
        ("lamb.ron", r#"(based_on: "ewe", without: ["shown.wet"])"#),
    ];
    let b = [(
        "ram.ron",
        r#"(model: "m.glb", shown: {"bare": "ram", "wet": "a:ewe_bare"})"#,
    )];
    let looks = load(&a, &b).unwrap();
    let of = |name: &str| -> Vec<(&str, &str)> {
        let shown = looks[name].shown.iter();
        shown.map(|(what, look)| (&**what, &**look)).collect()
    };
    assert_eq!(of("a:ewe"), [("bare", "a:ewe_bare"), ("wet", "a:ewe_bare")]);
    assert_eq!(of("a:lamb"), [("bare", "a:ewe_bare")]);
    assert_eq!(of("b:ram"), [("bare", "b:ram"), ("wet", "a:ewe_bare")]);
    for (text, said) in [
        (
            r#"(model: "m.glb", shown: {"bare": "ghost"})"#,
            "`shown.bare`: there is no look `a:ghost`",
        ),
        (r#"(model: "m.glb", shown: {"A": "x"})"#, "`shown`: `A`"),
        (r#"(model: "m.glb", shown: {"a": "b:ram"})"#, "`shown.a`"),
    ] {
        let error = load(&[("x.ron", text)], &[("ram.ron", PLAIN)]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}

#[test]
fn what_cannot_be_is_refused() {
    let long = " ".repeat(MAX_CREATURE_LOOK_BYTES + 1);
    for (name, text, said) in [
        ("a.ron", "()", "model"),
        ("a.ron", r#"(model: "../up.glb")"#, "`../up.glb`"),
        ("a.ron", r#"(model: "m.gltf")"#, "`m.gltf`"),
        ("a.ron", r#"(model: "m.glb", size: 2)"#, "size"),
        (
            "a.ron",
            r#"(model: "m.glb", plays: {idle: (clip: "")})"#,
            "`plays.idle`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", plays: {fall: (clip: "f", stride: 1)})"#,
            "`stride`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", acts: {"Nap": (clip: "n")})"#,
            "`Nap`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", acts: {"nap": (clip: "")})"#,
            "`acts.nap.clip`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", acts: {"nap": (clip: "n", fade_ms: 5001)})"#,
            "`acts.nap.fade_ms` is 5001",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", head: (bone: ""))"#,
            "`head.bone`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", head: (bone: "h", side: 181))"#,
            "head.side",
        ),
        ("a.ron", r#"(model: "m.glb", calls: {"Moo": []})"#, "`Moo`"),
        (
            "a.ron",
            r#"(model: "m.glb", calls: {"moo": [(sound: "a:moo", every_s: 1)]})"#,
            "a call is made once",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", calls: {"moo": [(sound: "moo")]})"#,
            "`calls.moo`: sounds: `moo`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", gives: {run: (particles: [(effect: "dust")])})"#,
            "`gives.run`: particles: `dust`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", acts: {"nap": (clip: "n", sounds: [(sound: "a:b", at_s: -1)])})"#,
            "`acts.nap`: sounds: `at_s`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", steps: (loud: 5))"#,
            "steps.loud",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", coats: [(weight: 0)])"#,
            "`coats[0].weight` is 0",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", coats: [(skin: "../a.png")])"#,
            "`coats[0].skin`",
        ),
        ("a.ron", r#"(model: "m.glb", sizes: (0.5, 1))"#, "sizes.0"),
        (
            "a.ron",
            r#"(model: "m.glb", sizes: (1.1, 0.9))"#,
            "the least first",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", acts: {"nap": (clip: "n", model: "/up.glb")})"#,
            "`acts.nap.model` is `/up.glb`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", plays: {idle: (clip: "n", model: "n.png")})"#,
            "`plays.idle.model` is `n.png`",
        ),
        (
            "a.ron",
            r#"(model: "m.glb", without: ["coats"])"#,
            "`based_on` nothing",
        ),
        ("a.ron", &long, "bytes"),
        ("A.ron", PLAIN, "A.ron"),
    ] {
        let error = load(&[(name, text)], &[]).unwrap_err();
        assert!(error.contains(said), "{said}: {error}");
    }
}

/// Each shipped creature has its look, and each look its model, and its creature or its critter, or a look that names it.
#[test]
fn the_shipped_looks_are_those_of_the_shipped_creatures() {
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let looks = load_creature_looks(&[CreatureLookPack {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_CREATURE_LOOK_FILES[..],
        changes: &[],
    }])
    .unwrap();
    let names = |files: &[(&'static str, &'static str)]| -> Vec<&'static str> {
        files.iter().map(|(name, _)| *name).collect()
    };
    let mut worn = names(&GAME_CREATURE_FILES[..]);
    let critters = names(&GAME_CRITTER_FILES[..]);
    assert!(critters.iter().all(|name| !worn.contains(name)));
    worn.extend(critters);
    let shown = (looks.values()).flat_map(|look| look.shown.values());
    let shown: Vec<String> = shown
        .filter_map(|name| Some(format!("{}.ron", name.split_once(':')?.1)))
        .collect();
    worn.extend(shown.iter().map(String::as_str));
    worn.sort_unstable();
    worn.dedup();
    assert_eq!(worn, names(&GAME_CREATURE_LOOK_FILES[..]));
    let content = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content");
    for (name, look) in &looks {
        for file in look.files() {
            assert!(content.join(file).is_file(), "{name}: {file}");
        }
        assert!(look.plays.contains_key(&BodySlot::Idle), "{name}");
    }
}

#[test]
fn a_look_says_what_it_does_by_itself() {
    let of = |more: &str| format!(r#"(model: "m.glb", fidgets: {{ {more} }})"#);
    let text = of(
        r#""lids": (clip: "blink", every_s: (2, 7), moving: true, fade_ms: 0), "itch": (clip: "itch", model: "more.glb", every_s: 30)"#,
    );
    let based = r#"(based_on: "one", without: ["fidgets.lids"], fidgets: { "nod": (clip: "nod", every_s: 9) })"#;
    let looks = load(&[("one.ron", &text), ("two.ron", based)], &[]).unwrap();
    let look = &looks["a:one"];
    let (lids, itch) = (&look.fidgets["lids"], &look.fidgets["itch"]);
    assert_eq!((lids.every_s, lids.fade_ms), (Between::new(2.0, 7.0), 0));
    assert!(lids.moving && !itch.moving);
    assert_eq!((itch.every_s, itch.fade_ms), (Between::one(30.0), 200));
    // A file that only gives a clip is loaded with the look.
    assert_eq!(look.clip_models(), BTreeSet::from(["a/more.glb"]));
    let names: Vec<&str> = looks["a:two"].fidgets.keys().map(String::as_str).collect();
    assert_eq!(names, ["itch", "nod"]);

    for (more, at) in [
        (r#""lids": (clip: "", every_s: 2)"#, "fidgets.lids.clip"),
        (r#""lids": (clip: "a", every_s: 0)"#, "fidgets.lids.every_s"),
        (
            r#""lids": (clip: "a", every_s: (7, 2))"#,
            "fidgets.lids.every_s",
        ),
        (
            r#""lids": (clip: "a", every_s: 2, fade_ms: 9000)"#,
            "fidgets.lids.fade_ms",
        ),
        (r#""Lids": (clip: "a", every_s: 2)"#, "`fidgets`: `Lids`"),
        (
            r#""lids": (clip: "a", every_s: 2, model: "../m.glb")"#,
            "fidgets.lids.model",
        ),
    ] {
        let error = load(&[("one.ron", &of(more))], &[]).unwrap_err();
        assert!(error.contains(at), "{more}: {error}");
    }
    let many: String = (0..=MAX_CREATURE_FIDGETS)
        .map(|at| format!(r#""f{at}": (clip: "a", every_s: 2), "#))
        .collect();
    let error = load(&[("one.ron", &of(&many))], &[]).unwrap_err();
    assert!(error.contains("`fidgets`"), "{error}");
}
