//! What a pack's wardrobes add to a character, and what they may not.

use std::collections::{BTreeMap, BTreeSet};

use super::fixture;
use crate::LoadError;
use crate::pack::{PackManifest, parse_manifest};
use crate::skins::*;

const LONG: &str = r#"(
    character: "game:player",
    layers: {"hair/long": (category: "hair", shape: "slim", image: "assets/skins/long.png")},
)"#;

const WINGS: &str = r#"(
    character: "game:player",
    parts: {"wings": (
        slot: "back",
        model: "assets/models/wings.glb",
        attach: "head_slot",
        hides: ["hair_overlay"],
        plays: { idle: (clip: "fold"), walk: (clip: "sway", stride: 2), fly: (clip: "flap", fade_ms: 300) },
    )},
)"#;

const RAMP: &str =
    r##"["#000000", "#111111", "#222222", "#333333", "#444444", "#555555", "#666666", "#777777"]"##;

/// Gloves in a category and a colour of their own, and one more colour of hair.
fn gloves() -> String {
    format!(
        r#"(
    character: "game:player",
    categories: {{"gloves": (over: "face")}},
    channels: {{"glow": [{RAMP}, {RAMP}]}},
    palettes: {{"hair": [{RAMP}, {RAMP}, {RAMP}]}},
    layers: {{"neon": (
        category: "mod_a:gloves",
        shape: "slim",
        image: "assets/skins/neon.png",
        codes: ["mod_a:glow", "eye_white", "hair"],
    )}},
)"#
    )
}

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
        ("assets/models/wings.glb", "../wings.glb", "../wings.glb"),
        (
            "assets/models/wings.glb",
            "assets/models/wings.gltf",
            "wings.gltf",
        ),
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
            error.contains("content/mod_a/player/wardrobes/player.ron"),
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
            with("assets/skins/long.png", "../game/long.png"),
            "../game/long.png",
        ),
    ] {
        let errors = dressed(&[(pack, file, text.as_str())]).unwrap_err();
        let [error] = errors.as_slice() else {
            panic!("{said}: {errors:#?}");
        };
        assert!(error.contains(said), "{said}: {error}");
        let folder = format!("content/{pack}/player/wardrobes/");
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

/// The categories of packs are drawn where they say, in the order the packs load, and the character's own
/// layers are the last to go when a look has too many.
#[test]
fn a_pack_adds_a_category_where_it_says() {
    let file = |name: &str, over: &str| {
        format!(r#"(character: "game:player", categories: {{"{name}": ({over})}})"#)
    };
    let (gloves, scarf) = (file("gloves", r#"over: "face""#), file("scarf", ""));
    let def = dressed(&[
        ("mod_a", "one.ron", gloves.as_str()),
        ("mod_a", "two.ron", scarf.as_str()),
        ("mod_b", "one.ron", gloves.as_str()),
    ])
    .unwrap();
    assert_eq!(
        def.categories,
        [
            "base",
            "face",
            "mod_a:gloves",
            "mod_b:gloves",
            "hair",
            "mod_a:scarf"
        ]
    );

    let mut def = fixture();
    let mut look = def.defaults.clone();
    for i in 0..MAX_SKIN_LAYERS {
        let (category, id) = (format!("mod_a:c{i}"), format!("mod_a:l{i}"));
        def.categories.insert(1, category.clone());
        let layer = SkinLayer {
            category: category.clone(),
            shape: "slim".to_owned(),
            image: "l.png".to_owned(),
            codes: Vec::new(),
        };
        def.layers.insert(id.clone(), layer);
        look.layers.insert(category, id);
    }
    let resolved = resolve_look(&def, &look);
    assert_eq!(resolved.layers.len(), MAX_SKIN_LAYERS);
    assert_eq!(resolved.layers["hair"], "hair/short");
    assert_eq!(validate_look(&def, &resolved), Ok(()));
}

/// The colours of a pack: a channel of its own, and more ramps for one of the character's. Without the
/// pack, the character's own colour is there.
#[test]
fn a_pack_adds_colours() {
    let text = gloves();
    let def = dressed(&[
        ("mod_a", "player.ron", text.as_str()),
        (
            "mod_b",
            "player.ron",
            text.replace("mod_a", "mod_b").as_str(),
        ),
    ])
    .unwrap();
    assert_eq!(def.recolored_by("mod_a:hair"), Some("hair"));
    assert_eq!(def.recolored_by("mod_a:glow"), None);
    let own = fixture().defaults;
    let with = |colors: &[(&str, u8)]| {
        let mut look = own.clone();
        look.colors
            .extend(colors.iter().map(|&(id, entry)| (id.to_owned(), entry)));
        look
    };
    let look = with(&[("mod_a:glow", 1), ("mod_a:hair", 2)]);
    assert_eq!(validate_look(&def, &look), Ok(()));
    assert_eq!(resolve_look(&def, &look), look);
    assert_eq!(resolve_look(&fixture(), &look), own);
    assert_eq!(def.color_of(&look, "hair"), Some(("mod_a:hair", 2)));
    assert_eq!(def.color_of(&look, "mod_a:glow"), Some(("mod_a:glow", 1)));
    // Left out, a pack's channel has its first colour; the character's own are all there.
    assert_eq!(def.color_of(&look, "mod_b:glow"), Some(("mod_b:glow", 0)));
    assert_eq!(def.color_of(&own, "hair"), Some(("hair", 0)));
    assert_eq!(def.look_ramps(&look).unwrap().len(), def.ramp_count());
    // Past its palette, or a second palette for one channel.
    assert_eq!(resolve_look(&def, &with(&[("mod_a:glow", 2)])), own);
    let twice = with(&[("mod_a:hair", 0), ("mod_b:hair", 0)]);
    assert!(matches!(
        validate_look(&def, &twice),
        Err(LookError::SameChannel { .. })
    ));
    assert_eq!(resolve_look(&def, &twice), with(&[("mod_a:hair", 0)]));
    let many: Vec<_> = (0..MAX_TINT_CHANNELS)
        .map(|i| format!("mod_a:c{i}"))
        .collect();
    let many: Vec<_> = many.iter().map(|id| (id.as_str(), 0)).collect();
    let mut crowded = def.clone();
    for (id, _) in &many {
        crowded.channels.push((*id).to_owned());
        let ramps = def.palettes["mod_a:glow"].clone();
        crowded.palettes.insert((*id).to_owned(), ramps);
    }
    let resolved = resolve_look(&crowded, &with(&many));
    assert_eq!(resolved.colors.len(), MAX_TINT_CHANNELS);
    assert!(resolved.colors.contains_key("hair") && resolved.colors.contains_key("skin"));
    assert_eq!(validate_look(&crowded, &resolved), Ok(()));
}

/// The codes of an image keep their meaning whatever other packs add: by the names its layer gives them,
/// or by the character's own file.
#[test]
fn the_codes_of_a_layer_are_those_of_its_file() {
    let text = gloves();
    let def = dressed(&[("mod_a", "player.ron", text.as_str())]).unwrap();
    // Channels: skin, hair, mod_a:glow; then the fixed eye_white.
    assert_eq!(
        def.layer_codes(&def.layers["mod_a:neon"]),
        Some(vec![2, 3, 1])
    );
    assert_eq!(
        def.layer_codes(&def.layers["hair/short"]),
        Some(vec![0, 1, 3])
    );
    let mut image = [9, 0, 0, 255, 9, 1, 0, 255, 9, 2, 0, 255, 9, 7, 0, 0];
    let pixels = |rgba| LayerPixels {
        width: 4,
        height: 1,
        rgba,
    };
    let told = validate_layer_pixels(&def, "mod_a:neon", &pixels(&image));
    assert_eq!(told.len(), 1, "the size alone: {told:?}");
    recode(&[2, 3, 1], &mut image);
    assert_eq!(
        image,
        [9, 2, 0, 255, 9, 3, 0, 255, 9, 1, 0, 255, 9, 7, 0, 0]
    );
}

#[test]
fn each_rule_of_a_category_and_a_colour_is_told_with_its_file() {
    for (from, to, said) in [
        (
            "over: \"face\"",
            "over: \"cape\"",
            "no category `cape` of its own",
        ),
        (
            "\"glow\":",
            "\"hair\":",
            "more ramps for it go in `palettes`",
        ),
        (
            "\"glow\":",
            "\"eye_white\":",
            "more ramps for it go in `palettes`",
        ),
        ("{\"hair\":", "{\"beard\":", "a new one goes in `channels`"),
        ("mod_a:gloves\"", "gloves\"", "no category `gloves`"),
        ("mod_a:gloves\"", "mod_b:gloves\"", "does not depend on"),
        (
            "\"mod_a:glow\"",
            "\"glow\"",
            "unknown channel or fixed ramp `glow`",
        ),
        ("\"mod_a:glow\"", "\"mod_b:glow\"", "does not depend on"),
        ("#111111", "#11111", "#11111"),
    ] {
        let text = gloves().replace(from, to);
        assert_ne!(text, gloves(), "{from}");
        let errors = dressed(&[("mod_a", "player.ron", text.as_str())]).unwrap_err();
        assert!(
            errors.iter().any(|error| error.contains(said)),
            "{said}: {errors:#?}"
        );
        let folder = "content/mod_a/player/wardrobes/player.ron";
        assert!(
            errors.iter().all(|error| error.contains(folder)),
            "{errors:#?}"
        );
    }
    let many: String = (0..MAX_CHARACTER_CHANNELS)
        .map(|i| format!(r#""c{i}": [{RAMP}],"#))
        .collect();
    let many = format!(r#"(character: "game:player", channels: {{{many}}})"#);
    let errors = dressed(&[("mod_a", "player.ron", many.as_str())]).unwrap_err();
    assert!(errors[0].contains("50 channels"), "{errors:?}");
}

const BROAD: &str = r#"(
    character: "game:player",
    shapes: {"broad": (model: "assets/models/broad.glb", layout: (8, 4), overlays: ["mane"], body: {"base": "mod_a:body"})},
    layers: {
        "body": (category: "base", shape: "mod_a:broad", image: "assets/skins/body.png"),
        "hair": (category: "hair", shape: "mod_a:broad", image: "assets/skins/hair.png"),
    },
)"#;

/// Another body, with its own layers: a look has those of its shape alone, and the character's own shape
/// without the pack.
#[test]
fn a_pack_adds_a_body_shape() {
    let def = dressed(&[("mod_a", "player.ron", BROAD)]).unwrap();
    let mut look = fixture().defaults;
    look.shape = "mod_a:broad".to_owned();
    let worn = resolve_look(&def, &look);
    // The default hair is not laid out for it.
    let body = ("base".to_owned(), "mod_a:body".to_owned());
    assert_eq!(worn.layers, BTreeMap::from([body.clone()]));
    assert_eq!(validate_look(&def, &worn), Ok(()));
    look.layers
        .insert("hair".to_owned(), "mod_a:hair".to_owned());
    let hair = ("hair".to_owned(), "mod_a:hair".to_owned());
    assert_eq!(
        resolve_look(&def, &look).layers,
        BTreeMap::from([body, hair])
    );
    assert_eq!(resolve_look(&fixture(), &look), fixture().defaults);
}

/// A shape whose body is of a category another pack's part hides goes with it: its body stays drawn.
#[test]
fn no_part_hides_the_body_of_a_shape() {
    let furry = BROAD.replace(
        r#"{"base": "mod_a:body"}"#,
        r#"{"base": "mod_a:body", "hair": "mod_a:hair"}"#,
    );
    let hood = WINGS.replace("hair_overlay", "hair");
    let def = dressed(&[
        ("mod_a", "player.ron", furry.as_str()),
        ("mod_b", "player.ron", hood.as_str()),
    ])
    .unwrap();
    let mut look = fixture().defaults;
    look.parts.insert("mod_b:wings".to_owned());
    assert!(!def.drawn(&look).layers.contains_key("hair"));
    look.shape = "mod_a:broad".to_owned();
    let look = resolve_look(&def, &look);
    assert!(def.drawn(&look).layers.contains_key("hair"));
}

#[test]
fn each_rule_of_a_shape_is_told_with_its_file() {
    for (from, to, said) in [
        ("broad.glb", "broad.gltf", "broad.gltf"),
        ("(8, 4)", "(8, 257)", "sides from 1 to 256"),
        (r#"["mane"]"#, r#"["mane", "mane"]"#, "mane"),
        (r#"{"base": "mod_a:body"}"#, "{}", "body"),
        (
            r#""base": "mod_a:body""#,
            r#""base": "mod_a:hair""#,
            "not of category `base`",
        ),
        (
            r#""base": "mod_a:body""#,
            r#""base": "base/default""#,
            "not drawn on body shape",
        ),
        (
            r#""base": "mod_a:body""#,
            r#""tail": "mod_a:body""#,
            "unknown category `tail`",
        ),
        (
            r#"shape: "mod_a:broad""#,
            r#"shape: "broad""#,
            "no body shape `broad`",
        ),
    ] {
        let text = BROAD.replace(from, to);
        assert_ne!(text, BROAD, "{from}");
        let errors = dressed(&[("mod_a", "player.ron", text.as_str())]).unwrap_err();
        assert!(
            errors.iter().any(|error| error.contains(said)),
            "{said}: {errors:#?}"
        );
    }
}

/// A name of a pack this one does not depend on is told as such, even while that pack is there: without
/// it the file would not load.
#[test]
fn a_file_names_only_packs_its_own_depends_on() {
    let gloves = r#"(character: "game:player", categories: {"gloves": ()})"#;
    let hides = WINGS.replace("hair_overlay", "mod_b:gloves");
    let body = BROAD.replace(
        r#"{"base": "mod_a:body"}"#,
        r#"{"base": "mod_a:body", "mod_b:gloves": "mod_a:hair"}"#,
    );
    for text in [hides, body] {
        let files = [
            ("mod_a", "player.ron", text.as_str()),
            ("mod_b", "player.ron", gloves),
        ];
        let errors = dressed(&files).unwrap_err();
        let told = |error: &String| error.contains("`mod_b:gloves` is of a pack");
        assert!(errors.iter().any(told), "{errors:#?}");
    }
}
