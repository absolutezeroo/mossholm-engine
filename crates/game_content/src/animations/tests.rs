use std::collections::BTreeSet;

use super::*;
use crate::{LoadError, pack::parse_manifest};

struct Files {
    manifest: PackManifest,
    files: Vec<(String, String)>,
}

/// The pack `id`, which depends on `needs`, with one animations file.
fn pack(id: &str, needs: &[&str], file: &str) -> Files {
    let depends: String = needs
        .iter()
        .map(|dep| format!(r#"(id: "{dep}", version: "*"), "#))
        .collect();
    let manifest =
        format!(r#"(id: "{id}", version: "0.1.0", api_version: 1, depends: [{depends}])"#);
    Files {
        manifest: parse_manifest(&manifest).unwrap(),
        files: vec![("player.ron".to_owned(), file.to_owned())],
    }
}

fn load(packs: &[Files]) -> Result<CharacterAnimations, LoadError> {
    let dirs: Vec<String> = (packs.iter())
        .map(|pack| format!("content/{}", pack.manifest.id))
        .collect();
    let sources: Vec<_> = packs
        .iter()
        .zip(&dirs)
        .map(|(pack, dir)| AnimationPack {
            dir,
            manifest: &pack.manifest,
            files: &pack.files,
        })
        .collect();
    let characters = BTreeSet::from(["base:player".to_owned()]);
    load_animations(&sources, &characters).map(|mut all| all.remove("base:player").unwrap())
}

const BASE: &str = r#"(
    character: "base:player",
    body: { idle: (clip: "idle"), walk: (clip: "walk", stride: 2.0) },
    mine: [(clip: "swing", contact: 0.24)],
)"#;

fn base() -> Files {
    pack("base", &[], BASE)
}

/// The one error of `packs`.
fn refusal(packs: &[Files]) -> String {
    match load(packs) {
        Err(LoadError::Invalid(errors)) => match errors.as_slice() {
            [error] => error.to_string(),
            _ => panic!("{errors:#?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// That of one file of the base pack.
fn refused(file: &str) -> String {
    refusal(&[pack("base", &[], file)])
}

#[test]
fn an_empty_slot_plays_its_neighbour() {
    let animations = load(&[base()]).unwrap();
    assert_eq!(animations.played(BodySlot::Walk), Some(BodySlot::Walk));
    assert_eq!(animations.played(BodySlot::Run), Some(BodySlot::Walk));
    assert_eq!(animations.played(BodySlot::Swim), Some(BodySlot::Idle));
    for slot in BodySlot::ALL {
        assert!(animations.played(slot).is_some(), "{slot:?}");
    }
}

/// A second pack changes one tool, and leaves everything else as it was.
#[test]
fn a_pack_adds_an_entry_for_a_tool_of_its_own() {
    let digger = r#"(
        character: "base:player",
        mine: [(clip: "dig", model: "assets/models/dig.glb", contact: 0.3, with: class("mod:digger"))],
    )"#;
    let animations = load(&[pack("mod", &["base"], digger), base()]).unwrap();
    assert_eq!(animations.body, load(&[base()]).unwrap().body);
    let with: Vec<_> = animations.mine.keys().cloned().collect();
    assert_eq!(with, [InHand::Anything, InHand::Class("mod:digger".into())]);
    let dig = &animations.mine[&InHand::Class("mod:digger".into())].clip;
    assert_eq!(dig.model.as_deref(), Some("mod/assets/models/dig.glb"));
}

/// By what is in hand and by which blow; a number no chain has is refused with its entry.
#[test]
fn a_blow_has_its_own_entries() {
    let file = r#"(
        character: "base:player",
        strike: [
            (clip: "cut", contact: 0.2, blow: 1, with: item("base:blade")),
            (clip: "back", contact: 0.2, blow: 2),
            (clip: "hit", model: "assets/models/hit.glb", contact: 0.1),
        ],
    )"#;
    let mut one = base();
    one.files.push(("blows.ron".into(), file.into()));
    let animations = load(&[one]).unwrap();
    let clip = |with, blow| animations.strike[&(with, blow)].clip.clip.as_str();
    assert_eq!(clip(InHand::Item("base:blade".into()), Some(1)), "cut");
    assert_eq!(clip(InHand::Anything, Some(2)), "back");
    assert_eq!(clip(InHand::Anything, None), "hit");
    let models: Vec<_> = animations.models().into_keys().collect();
    assert_eq!(models, ["base/assets/models/hit.glb"]);
    let told = animations.about_nothing(&crate::items::ItemRegistry::default());
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("strike with item"), "{told:?}");
    for (entry, said) in [
        ("contact: 0.2, blow: 0", "blow 0: a chain has 1 to 8 blows"),
        ("contact: 0.2, blow: 9", "blow 9: a chain has 1 to 8 blows"),
        ("contact: 0.0", "a `contact` of 0"),
    ] {
        let file = BASE.replace(
            "mine:",
            &format!(r#"strike: [(clip: "a", {entry})], mine:"#),
        );
        let told = refused(&file);
        assert!(told.contains(said), "{entry}: {told}");
    }
}

/// Mining, using, holding and consuming one item are four entries.
#[test]
fn the_hand_has_an_entry_for_each_thing_it_does() {
    let file = r#"(
        character: "base:player",
        mine: [(clip: "dig", contact: 0.3, with: item("base:digger"))],
        use: [(clip: "put", contact: 0.1, with: item("base:digger"))],
        hold: [(clip: "carry", model: "assets/models/carry.glb", with: item("base:digger"))],
        consume: [(clip: "sip", with: item("base:digger")), (clip: "bite")],
    )"#;
    let mut one = base();
    one.files.push(("tools.ron".into(), file.into()));
    let animations = load(&[one]).unwrap();
    let digger = InHand::Item("base:digger".into());
    assert_eq!(animations.mine[&digger].clip.clip, "dig");
    assert_eq!(animations.uses[&digger].clip.clip, "put");
    assert_eq!(animations.hold[&digger].clip.clip, "carry");
    assert_eq!(animations.consume[&digger].clip.clip, "sip");
    let item = |name: &str| ItemType {
        name: name.to_owned(),
        max_stack: 1,
        durability: None,
        places: None,
        tool: None,
        consumed: None,
        cooldown: None,
        holds: None,
        spares_blocks: false,
        strikes: None,
    };
    for (name, clip) in [("base:digger", "sip"), ("base:other", "bite")] {
        assert_eq!(animations.consumes(&item(name)).unwrap().clip, clip);
    }
    let models: Vec<_> = animations.models().into_keys().collect();
    assert_eq!(models, ["base/assets/models/carry.glb"]);
    // No item is that: each is told, with its file.
    let told = animations.about_nothing(&crate::items::ItemRegistry::default());
    assert_eq!(told.len(), 4, "{told:?}");
    for what in ["mine with", "use with", "hold with", "consume with"] {
        assert!(told.iter().any(|line| line.contains(what)), "{told:?}");
    }
}

/// A pack gives an emote of its own its look, and another look to one of a pack it depends on; what
/// goes with nothing is told.
#[test]
fn an_emote_looks_as_its_pack_or_one_that_depends_on_it_says() {
    let mut one = base();
    let looks = r#"(
        character: "base:player",
        emote: { "base:bow": (clip: "bow", once: true), "base:sit": (clip: "sit", fade_ms: 300) },
    )"#;
    one.files.push(("emotes.ron".into(), looks.into()));
    let mine = r#"(
        character: "base:player",
        emote: {
            "base:bow": (clip: "low_bow", model: "assets/models/bows.glb"),
            "mod:hop": (clip: "hop"),
        },
    )"#;
    let animations = load(&[one, pack("mod", &["base"], mine)]).unwrap();
    let bow = &animations.emote["base:bow"];
    assert_eq!((bow.clip.clip.as_str(), bow.clip.once), ("low_bow", false));
    assert_eq!(bow.replaced, ["content/base/assets/animations/emotes.ron"]);
    assert_eq!(animations.emote["base:sit"].clip.fade_ms, Some(300));
    assert!(
        animations
            .models()
            .contains_key("mod/assets/models/bows.glb")
    );
    let report = animations.report();
    assert!(
        report
            .iter()
            .any(|line| line.starts_with("emote mod:hop: `hop`")),
        "{report:?}"
    );

    let emotes = ["base:bow", "base:sit", "base:unseen"]
        .map(|name| (name.to_owned(), crate::emotes::EmoteRule::default()));
    let told = animations.unmatched_emotes(&emotes.into_iter().collect());
    assert_eq!(told.len(), 2, "{told:?}");
    assert!(told[0].contains("`mod:hop`: no pack has it"), "{told:?}");
    assert!(told[1].contains("`base:unseen`"), "{told:?}");
}

/// Whatever the order the packs are given in.
#[test]
fn a_pack_replaces_an_entry_of_one_it_depends_on() {
    let stroll = r#"(character: "base:player", body: { walk: (clip: "stroll", stride: 1.5) })"#;
    for reversed in [false, true] {
        let mut packs = [base(), pack("a_mod", &["base"], stroll)];
        if reversed {
            packs.reverse();
        }
        let animations = load(&packs).unwrap();
        let walk = &animations.body[&BodySlot::Walk];
        assert_eq!(walk.clip.clip, "stroll");
        assert_eq!(walk.replaced, ["content/base/assets/animations/player.ron"]);
        let line = animations
            .report()
            .into_iter()
            .find(|line| line.starts_with("walk"));
        assert_eq!(
            line.as_deref(),
            Some(
                "walk: `stroll` (content/a_mod/assets/animations/player.ron, over \
                 content/base/assets/animations/player.ron)"
            )
        );
    }
}

#[test]
fn two_packs_that_fill_one_slot_alike_are_refused_both_named() {
    let file = r#"(character: "base:player", body: { run: (clip: "run", stride: 3.0) })"#;
    let error = refusal(&[
        base(),
        pack("one", &["base"], file),
        pack("two", &["base"], file),
    ]);
    assert!(error.contains("content/one/"), "{error}");
    assert!(error.contains("content/two/"), "{error}");
}

/// How a status is borne: a pack that depends on another says it otherwise.
#[test]
fn a_status_has_an_entry_that_another_pack_replaces() {
    let entry = |clip: &str| {
        format!(
            r#"(character: "base:player", status: {{ "base:weak": (clip: "{clip}", fade_ms: 300,
                sounds: [(sound: "base:sigh", every_s: 2)]) }})"#
        )
    };
    let mut first = base();
    first.files.push(("weak.ron".into(), entry("stoop")));
    let over = pack("mod", &["base"], &entry("limp"));
    let animations = load(&[first, over]).unwrap();
    let weak = &animations.status["base:weak"];
    assert_eq!((weak.clip.clip.as_str(), weak.replaced.len()), ("limp", 1));
    assert_eq!(weak.clip.sounds.len(), 1);
    let report = animations.report();
    assert!(
        report
            .iter()
            .any(|line| line.starts_with("status base:weak: `limp`"))
    );
}

#[test]
fn two_files_of_one_pack_that_fill_one_slot_are_refused() {
    let mut twice = base();
    let file = r#"(character: "base:player", mine: [(clip: "other", contact: 0.1)])"#;
    twice.files.push(("tools.ron".into(), file.into()));
    let error = refusal(&[twice]);
    assert!(error.contains("mine with anything"), "{error}");
    for (what, entry) in [
        ("use", r#"clip: "a", contact: 0.1"#),
        ("hold", r#"clip: "a""#),
        ("consume", r#"clip: "a""#),
    ] {
        let mut one = base();
        let file = format!(r#"(character: "base:player", {what}: [({entry}), ({entry})])"#);
        one.files.push(("tools.ron".into(), file));
        let error = refusal(&[one]);
        assert!(error.contains(&format!("{what} with anything")), "{error}");
    }
}

#[test]
fn what_a_pack_does_not_depend_on_is_out_of_reach() {
    let error = refusal(&[base(), pack("mod", &[], r#"(character: "base:player")"#)]);
    assert!(error.contains("does not depend on"), "{error}");
    let error = refused(
        r#"(character: "base:player", body: { idle: (clip: "idle") },
            mine: [(clip: "dig", contact: 0.3, with: item("other:pick"))])"#,
    );
    assert!(error.contains("`other:pick`"), "{error}");
}

#[test]
fn each_rule_of_a_file_is_told() {
    let idle = r#"idle: (clip: "idle")"#;
    let body = |entry: &str| {
        refused(&format!(
            r#"(character: "base:player", body: {{ {idle}, {entry} }})"#
        ))
    };
    let mine = |entry: &str| {
        refused(&format!(
            r#"(character: "base:player", body: {{ {idle} }}, mine: [({entry})])"#
        ))
    };
    let hand = |entry: &str| {
        refused(&format!(
            r#"(character: "base:player", body: {{ {idle} }}, {entry})"#
        ))
    };
    for (error, said) in [
        (
            hand(r#"use: [(clip: "a", contact: -1.0)]"#),
            "a `contact` of -1",
        ),
        (hand(r#"use: [(clip: "a")]"#), "contact"),
        (hand(r#"hold: [(clip: "a", contact: 0.1)]"#), "contact"),
        (hand(r#"hold: [(clip: "")]"#), "a clip's name"),
        (
            hand(r#"hold: [(clip: "a", with: item("other:x"))]"#),
            "does not depend on",
        ),
        (
            hand(r#"consume: [(clip: "a", fade_ms: 2001)]"#),
            "`fade_ms`",
        ),
        (
            hand(r#"consume: [(clip: "a", end_sounds: [(sound: "base:a", at_s: 1.0)])]"#),
            "has no `at_s`",
        ),
        (
            hand(r#"consume: [(clip: "a", end_particles: [(effect: "base:a", every_s: 1.0)])]"#),
            "has no `at_s`",
        ),
        (
            hand(r#"status: { "base:weak": (clip: "a", fade_ms: 2001) }"#),
            "`fade_ms`",
        ),
        (
            hand(r#"status: { "weak": (clip: "a") }"#),
            "expected `namespace:name`",
        ),
        (
            hand(r#"status: { "other:weak": (clip: "a") }"#),
            "does not depend on",
        ),
        (refused(r#"(character: "base:player")"#), "`idle` slot"),
        (body(r#"walk: (clip: "walk")"#), "expected a `stride`"),
        (
            body(r#"fall: (clip: "fall", stride: 1.0)"#),
            "a `stride` is for",
        ),
        (
            body(r#"walk: (clip: "walk", stride: 0.0)"#),
            "a `stride` of 0",
        ),
        (
            body(r#"walk: (clip: "walk", stride: NaN)"#),
            "a `stride` of NaN",
        ),
        (body(r#"fall: (clip: "fall", fade_ms: 2001)"#), "`fade_ms`"),
        (body(r#"fall: (clip: "")"#), "a clip's name"),
        (
            body(r#"fall: (clip: "a", model: "../a.glb")"#),
            "expected a path",
        ),
        (
            body(r#"fall: (clip: "a", model: "/a.glb")"#),
            "expected a path",
        ),
        (
            body(r#"fall: (clip: "a", model: "a.png")"#),
            "expected a path",
        ),
        (body(r#"dance: (clip: "a")"#), "dance"),
        (hand(r#"emote: { "base:a": (clip: "") }"#), "a clip's name"),
        (hand(r#"emote: { "a": (clip: "a") }"#), "`namespace:name`"),
        (
            hand(r#"emote: { "other:a": (clip: "a") }"#),
            "does not depend on",
        ),
        (
            hand(r#"emote: { "base:a": (clip: "a", fade_ms: 2001) }"#),
            "`fade_ms`",
        ),
        (
            hand(r#"emote: { "base:a": (clip: "a", model: "a.png") }"#),
            "expected a path",
        ),
        (mine(r#"clip: "a", contact: 0.0"#), "a `contact` of 0"),
        (mine(r#"clip: "a", contact: inf"#), "a `contact` of inf"),
        (
            mine(r#"clip: "a", contact: 0.1, with: class("x")"#),
            "`namespace:name`",
        ),
    ] {
        assert!(error.contains(said), "{error}: expected {said}");
        assert!(
            error.contains("content/base/") || error.contains("base:player"),
            "no place in {error}"
        );
    }
    let long = format!("{BASE}{}", " ".repeat(MAX_ANIMATIONS_FILE_BYTES));
    let errors = load(&[pack("base", &[], &long)]).unwrap_err().to_string();
    assert!(errors.contains("at most 65536"), "{errors}");
}

#[test]
fn an_unknown_character_is_refused() {
    let file = r#"(character: "base:nobody")"#;
    let error = refusal(&[base(), pack("mod", &["base"], file)]);
    assert!(error.contains("unknown character `base:nobody`"), "{error}");
}

/// What its own player sees of an arm: named beside the clip, in its model, and refused as it is.
#[test]
fn an_arm_may_have_a_clip_for_its_own_player() {
    let with = |seen: &str| {
        let file = BASE.replace(
            r#"contact: 0.24)]"#,
            &format!(
                r#"contact: 0.24, first_person: "{seen}")], hold: [(clip: "carry", first_person: "{seen}")]"#
            ),
        );
        pack("base", &[], &file)
    };
    let said = load(&[with("swing_seen")]).unwrap();
    let seen = Some("swing_seen".to_owned());
    assert_eq!(said.mine[&InHand::Anything].clip.first_person, seen);
    assert_eq!(said.hold[&InHand::Anything].clip.first_person, seen);
    assert_eq!(
        load(&[base()]).unwrap().mine[&InHand::Anything]
            .clip
            .first_person,
        None
    );
    let Err(LoadError::Invalid(errors)) = load(&[with(&"a".repeat(MAX_CLIP_NAME_BYTES + 1))])
    else {
        panic!("a name too long is taken");
    };
    assert_eq!(errors.len(), 2, "{errors:#?}");
}

/// The numbers of a pack that depends on another replace its own one by one; the rest is the usual.
#[test]
fn each_number_of_the_poise_is_replaced_alone() {
    let mut one = base();
    let stiff = r#"(character: "base:player", poise: { head_most: 20, lean: 0, lean_most: 3 })"#;
    one.files.push(("poise.ron".into(), stiff.into()));
    let mine = r#"(character: "base:player", poise: { head_most: 80.5 })"#;
    let animations = load(&[pack("mod", &["base"], mine), one]).unwrap();
    assert_eq!(animations.holds(Poise::HeadMost), 80.5);
    assert_eq!(animations.holds(Poise::Lean), 0.0);
    assert_eq!(animations.holds(Poise::LeanMost), 3.0);
    assert_eq!(animations.holds(Poise::HeadUpMost), 75.0);
    let line = "poise head_most: 80.5 (content/mod/assets/animations/player.ron, over \
                content/base/assets/animations/poise.ron)";
    let report = animations.report();
    assert!(report.iter().any(|told| told == line), "{report:?}");
}

#[test]
fn a_poise_that_cannot_be_is_refused() {
    let with =
        |poise: &str| refused(&BASE.replace("mine:", &format!("poise: {{ {poise} }},\n    mine:")));
    for (poise, name) in [
        ("head_most: 91", "head_most"),
        ("lean: -1", "lean"),
        ("torso_share: 1.5", "torso_share"),
        ("eyes_ahead: NaN", "eyes_ahead"),
        ("hurry_most: 0.5", "hurry_most"),
        ("land_calm: 30", "land_calm"),
        ("land_hard: 9.5", "land_hard"),
    ] {
        let error = with(poise);
        assert!(
            error.contains(name) && error.contains("expected"),
            "{error}"
        );
    }
    let unknown = with("neck_most: 10");
    assert!(unknown.contains("neck_most"), "{unknown}");
    let two = |id| {
        let file = r#"(character: "base:player", poise: { lean: 1 })"#;
        pack(id, &["base"], file)
    };
    let error = refusal(&[base(), two("one"), two("two")]);
    assert!(
        error.contains("lean") && error.contains("content/one"),
        "{error}"
    );
}

/// The names the files use are those the messages do, and what is without an entry could be one.
#[test]
fn every_number_of_the_poise_is_named_and_allowed() {
    let all: String = Poise::ALL
        .map(|poise| format!("{}: {}, ", poise.name(), poise.usual()))
        .concat();
    let file = BASE.replace("mine:", &format!("poise: {{ {all} }},\n    mine:"));
    let animations = load(&[pack("base", &[], &file)]).unwrap();
    assert_eq!(animations.poise.len(), Poise::ALL.len());
    for poise in Poise::ALL {
        assert_eq!(animations.holds(poise), poise.usual(), "{poise:?}");
    }
}
