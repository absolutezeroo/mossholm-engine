//! What a pack's wardrobes add to a character, and what they may not.

use std::collections::BTreeSet;

use super::fixture;
use crate::LoadError;
use crate::pack::{PackManifest, parse_manifest};
use crate::skins::*;

const LONG: &str = r#"(
    character: "game:player",
    layers: {"hair/long": (category: "hair", shape: "slim", image: "skins/long.png")},
)"#;

const WINGS: &str = r#"(
    character: "game:player",
    parts: {"wings": (
        slot: "back",
        model: "models/wings.glb",
        attach: "head_slot",
        hides: ["hair_overlay"],
        plays: { idle: (clip: "fold"), walk: (clip: "sway", stride: 2), fly: (clip: "flap", fade_ms: 300) },
    )},
)"#;

fn manifest(id: &str, depends: &str) -> PackManifest {
    let text = format!(r#"(id: "{id}", version: "1.0.0", api_version: 1, depends: [{depends}])"#);
    parse_manifest(&text).unwrap()
}

/// The character `game:player` with the wardrobes `files`, each `(pack, file name, text)`. The packs
/// `mod_a` and `mod_b` depend on `game`; `stranger` does not. `base:player` is a character too.
fn dressed(files: &[(&str, &str, &str)]) -> Result<SkinsDef, Vec<String>> {
    let on_game = r#"(id: "game", version: "*")"#;
    let manifests = [
        manifest("game", ""),
        manifest("base", ""),
        manifest("mod_a", on_game),
        manifest("mod_b", on_game),
        manifest("stranger", ""),
    ];
    let packs: Vec<_> = manifests
        .iter()
        .map(|manifest| {
            let files: Vec<_> = files
                .iter()
                .filter(|(pack, ..)| *pack == manifest.id)
                .map(|&(_, name, text)| (name, text))
                .collect();
            (format!("content/{}", manifest.id), manifest, files)
        })
        .collect();
    let packs: Vec<_> = packs
        .iter()
        .map(|(dir, manifest, files)| WardrobePack {
            dir,
            manifest,
            files,
        })
        .collect();
    let characters = BTreeSet::from(["game:player".to_owned(), "base:player".to_owned()]);
    let mut def = fixture();
    let before = def.clone();
    match add_wardrobes(&mut def, "game:player", &characters, &packs) {
        Ok(()) => Ok(def),
        Err(LoadError::Invalid(errors)) => {
            assert_eq!(def, before, "nothing is added when something is wrong");
            Err(errors.iter().map(ToString::to_string).collect())
        }
        Err(other) => panic!("{other:?}"),
    }
}

fn wearing(layer: &str) -> Look {
    let mut look = fixture().defaults;
    look.layers.insert("hair".to_owned(), layer.to_owned());
    look
}

/// Two packs may give the same name: each has its own. Without the pack, a look falls back on the
/// character's own.
#[test]
fn a_look_wears_what_a_pack_adds_while_it_is_there() {
    let def = dressed(&[("mod_a", "player.ron", LONG), ("mod_b", "more.ron", LONG)]).unwrap();
    for id in ["mod_a:hair/long", "mod_b:hair/long"] {
        assert_eq!(validate_look(&def, &wearing(id)), Ok(()));
        assert_eq!(resolve_look(&def, &wearing(id)), wearing(id));
        let without = resolve_look(&fixture(), &wearing(id));
        assert_eq!(without, wearing("hair/short"));
    }
    assert_eq!(added_by("mod_a:hair/long"), Some("mod_a"));
    assert_eq!(added_by("hair/short"), None);
    assert_eq!(def.layers.len(), fixture().layers.len() + 2);
}

/// A part goes with the pack that brings it: without it, nothing is worn in its place.
#[test]
fn a_look_wears_the_parts_a_pack_adds_while_it_is_there() {
    let def = dressed(&[
        ("mod_a", "player.ron", WINGS),
        ("mod_b", "player.ron", WINGS),
    ])
    .unwrap();
    let mut look = fixture().defaults;
    look.parts.insert("mod_b:wings".to_owned());
    assert_eq!(resolve_look(&def, &look), look);
    assert_eq!(resolve_look(&fixture(), &look), fixture().defaults);
    // Both packs' are of one slot.
    look.parts.insert("mod_a:wings".to_owned());
    let one = resolve_look(&def, &look).parts;
    assert_eq!(one, BTreeSet::from(["mod_a:wings".to_owned()]));
}

#[test]
fn each_rule_of_a_part_is_told_with_its_file() {
    for (from, to, said) in [
        ("wings\":", "Wings\":", "a part's name"),
        ("back", "Back", "`Back` must be"),
        ("models/wings.glb", "../wings.glb", "../wings.glb"),
        ("models/wings.glb", "models/wings.gltf", "wings.gltf"),
        ("head_slot", "tail_slot", "`tail_slot`"),
        ("hair_overlay", "base", "nothing hides the body"),
        ("hair_overlay", "cape", "`cape`"),
        ("fold", "", "plays.idle: expected a clip's name"),
        ("stride: 2", "stride: 0", "plays.walk: expected a `stride`"),
        (
            r#""fold""#,
            r#""fold", stride: 2"#,
            "plays.idle: expected a `stride`",
        ),
        (
            "fade_ms: 300",
            "fade_ms: 2001",
            "plays.fly: expected a `fade_ms`",
        ),
        ("fly:", "soar:", "soar"),
    ] {
        let text = WINGS.replace(from, to);
        assert_ne!(text, WINGS, "{from}");
        let errors = dressed(&[("mod_a", "player.ron", text.as_str())]).unwrap_err();
        let [error] = errors.as_slice() else {
            panic!("{said}: {errors:#?}");
        };
        assert!(error.contains(said), "{said}: {error}");
        assert!(
            error.contains("content/mod_a/wardrobes/player.ron"),
            "{error}"
        );
    }
    let twice = [("mod_a", "one.ron", WINGS), ("mod_a", "two.ron", WINGS)];
    let errors = dressed(&twice).unwrap_err();
    assert!(errors[0].contains("two.ron") && errors[0].contains("a part of that name"));
    let many: String = (0..=MAX_CHARACTER_PARTS)
        .map(|i| format!(r#""p{i}": (slot: "back", model: "p.glb", attach: "body"),"#))
        .collect();
    let many = format!(r#"(character: "game:player", parts: {{{many}}})"#);
    let errors = dressed(&[("mod_a", "player.ron", many.as_str())]).unwrap_err();
    assert!(errors[0].contains("258 parts"), "{errors:?}");
}

#[test]
fn a_file_about_another_character_adds_nothing_to_this_one() {
    // Even under a name this one has.
    let other = LONG.replace("game:player", "base:player");
    let files = [("base", "player.ron", &*other), ("base", "more.ron", "(")];
    assert_eq!(dressed(&files[..1]).unwrap(), fixture());
    // Its file is read all the same.
    assert!(dressed(&files).is_err());
}

#[test]
fn each_rule_of_a_wardrobe_is_told_with_its_file() {
    let with = |from: &str, to: &str| LONG.replace(from, to);
    let long_name = "a".repeat(27);
    let too_long = " ".repeat(MAX_WARDROBE_FILE_BYTES) + LONG;
    for (pack, file, text, said) in [
        ("mod_a", "Player.ron", LONG.to_owned(), "Player.ron"),
        ("mod_a", "player.ron", too_long, "at most 65536"),
        ("mod_a", "player.ron", with("layers", "layer"), "layer"),
        (
            "mod_a",
            "player.ron",
            with("game:player", "game:npc"),
            "unknown character `game:npc`",
        ),
        ("stranger", "player.ron", LONG.to_owned(), "does not depend"),
        (
            "mod_a",
            "player.ron",
            with("hair/long", "Long"),
            "a layer's name",
        ),
        (
            "mod_a",
            "player.ron",
            with("hair/long", "game:hair/long"),
            "a layer's name",
        ),
        // 5 bytes of pack, the colon, and 27: one too many.
        (
            "mod_a",
            "player.ron",
            with("hair/long", &long_name),
            "33 bytes, at most 32",
        ),
        (
            "mod_a",
            "player.ron",
            with(r#"category: "hair""#, r#"category: "tail""#),
            "no category `tail`",
        ),
        (
            "mod_a",
            "player.ron",
            with("slim", "wide"),
            "no body shape `wide`",
        ),
        (
            "mod_a",
            "player.ron",
            with(r#"category: "hair""#, r#"category: "base""#),
            "no look changes it",
        ),
        (
            "mod_a",
            "player.ron",
            with("skins/long.png", "../game/long.png"),
            "../game/long.png",
        ),
    ] {
        let errors = dressed(&[(pack, file, text.as_str())]).unwrap_err();
        let [error] = errors.as_slice() else {
            panic!("{said}: {errors:#?}");
        };
        assert!(error.contains(said), "{said}: {error}");
        let folder = format!("content/{pack}/wardrobes/");
        assert!(error.contains(&folder), "{error}");
    }
}

/// Every error at once, the same name twice in a pack included.
#[test]
fn every_error_is_told_at_once() {
    let bad = LONG.replace("slim", "wide");
    let errors = dressed(&[
        ("mod_a", "one.ron", LONG),
        ("mod_a", "two.ron", LONG),
        ("mod_b", "one.ron", bad.as_str()),
    ])
    .unwrap_err();
    assert_eq!(errors.len(), 2, "{errors:#?}");
    assert!(errors[0].contains("two.ron") && errors[0].contains("already gives"));
    assert!(errors[1].contains("mod_b"));
}

#[test]
fn a_character_has_only_so_many_layers() {
    let room = MAX_CHARACTER_LAYERS - fixture().layers.len();
    let file = |count: usize| {
        let layers: String = (0..count)
            .map(|i| format!(r#""l{i}": (category: "hair", shape: "slim", image: "l.png"),"#))
            .collect();
        format!(r#"(character: "game:player", layers: {{{layers}}})"#)
    };
    let full = dressed(&[("mod_a", "player.ron", file(room).as_str())]).unwrap();
    assert_eq!(full.layers.len(), MAX_CHARACTER_LAYERS);
    let errors = dressed(&[("mod_a", "player.ron", file(room + 1).as_str())]).unwrap_err();
    assert!(errors[0].contains("257 layers"), "{errors:?}");
}
