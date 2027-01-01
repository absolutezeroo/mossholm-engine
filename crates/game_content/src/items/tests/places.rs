//! The `places` of an item, in its two forms, and the `tool` of several classes.

use super::*;

/// The item `name` of a pack `mymod` whose block `floor` is in the tag `ground`, with one more, `wall`.
fn read(section: &str) -> Result<ItemType, String> {
    let pack = PackSource {
        dir: MOD_DIR,
        manifest: MOD_MANIFEST,
        block_files: &[
            ("floor.ron", r#"(color: (1, 1, 1), tags: ["mymod:ground"])"#),
            ("wall.ron", PLAIN),
        ],
        tag_files: &[("ground.ron", r#"(description: "What is under one's feet")"#)],
        item_files: &[("thing.ron", section)],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    };
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        ..pack
    };
    match crate::blocks::load_packs(&[engine, pack]) {
        Ok(loaded) => {
            let id = loaded.items.id_of("mymod:thing").unwrap();
            Ok(loaded.items.get(id).unwrap().clone())
        }
        Err(LoadError::Invalid(errors)) => {
            let lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
            Err(lines.join("\n"))
        }
        Err(other) => panic!("{other}"),
    }
}

#[test]
fn a_block_alone_asks_for_nothing() {
    let item = read(r#"(places: "mymod:wall")"#).unwrap();
    assert_eq!(item.places.as_deref(), Some("mymod:wall"));
    assert!(item.placing.is_plain());
}

#[test]
fn an_item_says_how_many_how_far_and_on_what() {
    let item = read(
        r##"(places: (block: "mymod:wall", consumes: 3, range: 2.5, on: ["#mymod:ground", "mymod:wall"]))"##,
    )
    .unwrap();
    assert_eq!(item.places.as_deref(), Some("mymod:wall"));
    let asks = Placing {
        consumes: 3,
        range: Some(10_240),
        on: vec!["mymod:floor".to_owned(), "mymod:wall".to_owned()],
    };
    assert_eq!(item.placing, asks);
}

#[test]
fn what_no_placement_may_ask_is_told_with_its_file() {
    for (asks, expected) in [
        ("consumes: 0", "`consumes: 0`, expected 1 to 999"),
        ("consumes: 1000", "`consumes: 1000`, expected 1 to 999"),
        ("range: 0.5", "`range: 0.5`, expected 1 to 8"),
        ("range: 9", "`range: 9`, expected 1 to 8"),
        ("on: []", "`on` takes 1 to 64 names"),
        (r#"on: ["mymod:gone"]"#, "`mymod:gone` is no block"),
        (
            r##"on: ["#mymod:gone"]"##,
            "`#mymod:gone` is no tag of blocks",
        ),
        (r#"on: ["other:floor"]"#, "does not depend on `other`"),
        ("most: 2", "most"),
    ] {
        let told = read(&format!(r#"(places: (block: "mymod:wall", {asks}))"#)).unwrap_err();
        assert!(told.contains(expected), "{asks}: {told}");
        assert!(told.contains("items/thing.ron"), "{asks}: {told}");
    }
}

#[test]
fn an_item_is_a_tool_of_one_class_or_of_several() {
    let one = read(r#"(durability: (max: 9), tool: (class: "mymod:saw", tier: 2, speed: 300))"#);
    let one = one.unwrap();
    assert!(one.is_tool("mymod:saw", 2) && !one.is_tool("mymod:saw", 3));
    let both = read(
        r#"(tool: [(class: "mymod:saw", tier: 3, speed: 600), (class: "mymod:awl", speed: 400)])"#,
    )
    .unwrap();
    let classes: Vec<_> = (both.tools.iter())
        .map(|tool| (tool.class.as_str(), tool.tier, tool.speed))
        .collect();
    assert_eq!(classes, [("mymod:saw", 3, 600), ("mymod:awl", 0, 400)]);

    let saw = r#"(class: "mymod:saw", speed: 200)"#;
    let nine: Vec<String> = (0..9)
        .map(|n| format!(r#"(class: "mymod:c{n}", speed: 200)"#))
        .collect();
    for (tools, expected) in [
        ("[]".to_owned(), "leave `tool` out"),
        (format!("[{saw}, {saw}]"), "each once"),
        (format!("[{}]", nine.join(", ")), "more classes"),
        (r#""mymod:saw""#.to_owned(), "or a list of them"),
    ] {
        let told = read(&format!("(tool: {tools})")).unwrap_err();
        assert!(told.contains(expected), "{tools}: {told}");
    }
}
