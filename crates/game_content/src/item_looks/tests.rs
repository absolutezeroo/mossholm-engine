use super::*;
use crate::pack::parse_manifest;

fn load(files: &[(&str, &str)]) -> Result<BTreeMap<String, ItemLook>, LoadError> {
    let manifest = parse_manifest(r#"(id: "mod", version: "0.1.0", api_version: 1)"#).unwrap();
    load_item_looks(&[ItemLookPack {
        dir: "content/mod",
        manifest: &manifest,
        files,
    }])
}

fn refusal(name: &str, src: &str) -> String {
    match load(&[(name, src)]) {
        Err(LoadError::Invalid(errors)) => match errors.as_slice() {
            [error] => error.to_string(),
            _ => panic!("{errors:#?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_look_is_a_model_a_picture_or_the_block_placed() {
    let looks = load(&[
        ("a.ron", r#"(model: "assets/models/items/a.glb")"#),
        (
            "b.ron",
            r#"(picture: "assets/b.png", hand: (turn: (0, 90, 0), size: 1.5))"#,
        ),
        ("c.ron", "(hand: (offset: (0, 0.1, 0)))"),
    ])
    .unwrap();
    let drawn: Vec<_> = looks.values().map(|look| look.drawn.clone()).collect();
    assert_eq!(
        drawn,
        [
            ItemDrawn::Model("mod/assets/models/items/a.glb".into()),
            ItemDrawn::Picture("mod/assets/b.png".into()),
            ItemDrawn::Block
        ]
    );
    let hand = looks["mod:b"].hand;
    assert_eq!((hand.turn, hand.size), (Some([0.0, 90.0, 0.0]), Some(1.5)));
    assert_eq!(hand.offset, None);
}

#[test]
fn a_look_says_what_is_seen_of_it_when_worn() {
    let looks = load(&[
        ("a.ron", "()"),
        (
            "b.ron",
            r#"(worn: (layers: ["mod:gloves", "hands/iron"], parts: ["mod:crest"], hides: ["hair"]))"#,
        ),
    ])
    .unwrap();
    assert!(looks["mod:a"].worn.is_empty());
    let worn = &looks["mod:b"].worn;
    assert_eq!(worn.layers, ["mod:gloves", "hands/iron"]);
    assert_eq!(worn.parts, ["mod:crest"]);
    assert_eq!(worn.hides, ["hair"]);
}

/// What is said of one view is not said of the other: the reader falls back by itself.
#[test]
fn the_first_person_has_a_place_of_its_own() {
    let looks = load(&[("a.ron", "(first_person: (turn: (1, 2, 3)))")]).unwrap();
    let look = &looks["mod:a"];
    assert_eq!(look.first_person.turn, Some([1.0, 2.0, 3.0]));
    assert_eq!(look.first_person.size, None);
    assert_eq!(look.hand, HandPlace::default());
    assert_eq!(look.icon, IconPlace::default());
}

#[test]
fn each_rule_refuses_and_names_the_file() {
    for (name, src, expected) in [
        ("Digger.ron", "()", "Digger.ron"),
        ("a.ron", r#"(model: "a.glb", picture: "a.png")"#, "not both"),
        ("a.ron", r#"(model: "a.gltf")"#, "a.gltf"),
        ("a.ron", r#"(model: "../a.glb")"#, "../a.glb"),
        ("a.ron", r#"(picture: "/a.png")"#, "/a.png"),
        ("a.ron", r#"(picture: "a.glb")"#, "a.glb"),
        ("a.ron", "(hand: (turn: (0, 361, 0)))", "`turn`"),
        ("a.ron", "(hand: (turn: (0, NaN, 0)))", "`turn`"),
        ("a.ron", "(hand: (offset: (0, 0, -3)))", "`offset`"),
        ("a.ron", "(hand: (size: 0))", "`size`"),
        ("a.ron", "(hand: (size: inf))", "`size`"),
        (
            "a.ron",
            "(first_person: (size: 9))",
            "`first_person`: a `size`",
        ),
        ("a.ron", "(icon: (turn: (0, 400, 0)))", "`icon`: a `turn`"),
        ("a.ron", "(icon: (size: 0))", "`icon`: a `size`"),
        ("a.ron", "(icon: (offset: (0, 0, 0)))", "offset"),
        (
            "a.ron",
            r#"(picture: "a.png", icon: (flat: true))"#,
            "of a block",
        ),
        (
            "a.ron",
            r#"(model: "a.glb", icon: (flat: true))"#,
            "a `model` has a `turn`",
        ),
        ("a.ron", "(colour: 3)", "colour"),
        (
            "a.ron",
            r#"(worn: (parts: ["Big Hat"]))"#,
            "`worn`: `parts`: `Big Hat`",
        ),
        ("a.ron", r#"(worn: (hides: [""]))"#, "`worn`: `hides`"),
        (
            "a.ron",
            r#"(worn_improved: (hides: [""]))"#,
            "`worn_improved`: `hides`",
        ),
        ("a.ron", r#"(worn: (colors: {}))"#, "colors"),
    ] {
        let said = refusal(name, src);
        assert!(said.contains(expected), "{src}: {said}");
        assert!(said.contains("content/mod/assets/items/"), "{src}: {said}");
    }
    let many = "\"hair\",".repeat(crate::skins::MAX_WORN_NAMES + 1);
    let said = refusal("a.ron", &format!("(worn: (hides: [{many}]))"));
    assert!(said.contains("17 `hides`, at most 16"), "{said}");
    let long = " ".repeat(MAX_ITEM_LOOK_FILE_BYTES + 1);
    assert!(refusal("a.ron", &long).contains("at most"));
}

/// The last picture whose power is reached; under the first, the item as it is.
#[test]
fn an_item_goes_through_its_pictures_as_it_is_drawn() {
    let file = r#"(picture: "a.png", drawn: [(from: 10, picture: "b.png"), (from: 60, picture: "c.png")])"#;
    let looks = load(&[("a.ron", file)]).unwrap();
    let look = &looks["mod:a"];
    let shown = [0, 9, 10, 59, 60, 100].map(|power| look.at_power(power));
    assert_eq!(shown, [None, None, Some(0), Some(0), Some(1), Some(1)]);
    let pictures: Vec<_> = look.pictures().collect();
    assert_eq!(pictures, ["mod/a.png", "mod/b.png", "mod/c.png"]);
    for wrong in [
        r#"[(from: 10, picture: "b.png"), (from: 10, picture: "c.png")]"#,
        r#"[(from: 101, picture: "b.png")]"#,
        r#"[(from: 1, picture: "../b.png")]"#,
    ] {
        refusal("a.ron", &format!("(picture: \"a.png\", drawn: {wrong})"));
    }
}

#[test]
fn what_is_never_seen_is_told() {
    let items = crate::test_support::shipped().items;
    let (_, block) = (items.iter().find(|(_, item)| item.places.is_some())).unwrap();
    let (_, tool) = (items.iter().find(|(_, item)| item.places.is_none())).unwrap();
    let look = |drawn: ItemDrawn| ItemLook {
        drawn,
        by_power: Vec::new(),
        improved: None,
        hand: HandPlace::default(),
        first_person: HandPlace::default(),
        icon: IconPlace::default(),
        ground: LyingLook::default(),
        words: None,
        name_color: None,
        breaks: None,
        light: None,
        worn: crate::skins::WornLook::default(),
        worn_improved: None,
        file: "f.ron".to_owned(),
    };
    let told = |looks: &[(&str, ItemDrawn)]| {
        let looks = looks
            .iter()
            .map(|(name, drawn)| ((*name).to_owned(), look(drawn.clone())));
        let mut told = check_item_looks(&looks.collect(), &items);
        // The whole of a name: that of another item may begin with it.
        let asked =
            [tool.name.as_str(), block.name.as_str(), "mod:gone"].map(|name| format!("`{name}`"));
        told.retain(|line| {
            let (Ok(line) | Err(line)) = line;
            asked.iter().any(|name| line.contains(name))
        });
        told
    };
    let picture = || ItemDrawn::Picture("mod/a.png".to_owned());
    assert!(matches!(told(&[]).as_slice(), [Ok(line)] if line.contains(&tool.name)));
    assert_eq!(
        told(&[(&tool.name, picture()), (&block.name, ItemDrawn::Block)]),
        []
    );
    assert!(matches!(
        told(&[(&tool.name, ItemDrawn::Block)]).as_slice(),
        [Err(_)]
    ));
    assert!(matches!(
        told(&[(&tool.name, picture()), ("mod:gone", picture())]).as_slice(),
        [Err(line)] if line.contains("mod:gone")
    ));
}

#[test]
fn an_item_says_its_words_and_the_colour_of_its_name() {
    let looks = load(&[
        (
            "a.ron",
            r#"(words: "mod.item.a.words", name_color: "ffcc00")"#,
        ),
        ("b.ron", "()"),
    ])
    .unwrap();
    let said = |name: &str| {
        let look = &looks[name];
        (look.words.as_deref(), look.name_color.as_deref())
    };
    assert_eq!(said("mod:a"), (Some("mod.item.a.words"), Some("ffcc00")));
    assert_eq!(said("mod:b"), (None, None));
    for (file, expected) in [
        (r#"(words: "A fine thing")"#, "no key of the language files"),
        (r#"(name_color: "gold")"#, "expected `RRGGBB`"),
    ] {
        let told = refusal("a.ron", file);
        assert!(told.contains("a.ron") && told.contains(expected), "{told}");
    }
}

#[test]
fn an_item_says_how_it_breaks_and_the_light_it_gives() {
    let looks = load(&[
        (
            "a.ron",
            r#"(breaks: (sounds: ["snap", "other:ring"]), light: (15, 12, 7))"#,
        ),
        ("b.ron", "(breaks: ())"),
        ("c.ron", "()"),
    ])
    .unwrap();
    let breaks = |name| looks[name].breaks.clone();
    assert_eq!(breaks("mod:a").unwrap().sounds, ["mod:snap", "other:ring"]);
    // Nothing at all is not the same as nothing said.
    assert_eq!(breaks("mod:b"), Some(LyingMoment::default()));
    assert_eq!(breaks("mod:c"), None);
    assert_eq!(looks["mod:a"].light, Emission::new(15, 12, 7));
    assert_eq!(looks["mod:b"].light, None);
    for (src, expected) in [
        ("(light: (16, 0, 0))", "0 to 15"),
        (r#"(breaks: (sounds: ["No Name"]))"#, "`breaks.sounds`"),
    ] {
        let told = refusal("a.ron", src);
        assert!(told.contains(expected), "{src}: {told}");
    }
}

#[test]
fn a_pack_read_after_says_how_every_item_breaks() {
    let manifest = |id: &str| {
        let text = format!(r#"(id: "{id}", version: "0.1.0", api_version: 1)"#);
        parse_manifest(&text).unwrap()
    };
    let (one, other) = (manifest("one"), manifest("other"));
    let every = |second| {
        let first = ("one", &one, r#"(breaks: (sounds: ["snap"]))"#);
        load_every_item([first, ("other", &other, second)])
    };
    let sounds = |second| every(second).unwrap().breaks.unwrap().sounds;
    assert_eq!(sounds("()"), ["one:snap"]);
    assert_eq!(sounds(r#"(breaks: (sounds: ["ring"]))"#), ["other:ring"]);
    assert!(every("(breaks: (loud: true))").is_err());
    assert!(every("(comes: ())").is_err());
}

/// The engine's own pack says it, so that no item breaks in silence for want of a file.
#[test]
fn the_engines_own_file_says_how_an_item_breaks() {
    use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
    let manifest = parse_manifest(ENGINE_MANIFEST).unwrap();
    let text = include_str!("../../../../content/mossholm/assets/ui/items.ron");
    let every = load_every_item([(ENGINE_DIR, &manifest, text)]).unwrap();
    let breaks = every.breaks.unwrap();
    assert!(!breaks.sounds.is_empty() && !breaks.particles.is_empty());
}

#[test]
fn a_model_is_turned_in_its_slot() {
    let file = r#"(model: "a.glb", icon: (turn: (0, 90, 0), size: 0.8))"#;
    let looks = load(&[("a.ron", file)]).unwrap();
    let icon = IconPlace {
        turn: Some([0.0, 90.0, 0.0]),
        size: Some(0.8),
        flat: false,
    };
    assert_eq!(looks["mod:a"].icon, icon);
}
