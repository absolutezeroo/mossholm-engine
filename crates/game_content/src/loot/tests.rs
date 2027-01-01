use super::*;
use crate::blocks::{LootCount, PackSource, ToolOfClass, Way, load_packs};
use crate::pack::parse_manifest;
use crate::pack_rules::{ItemTagSource, load_item_tags};
use crate::test_support::{
    ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, GAME_DIR, GAME_ITEM_TAG_FILES,
    GAME_LOOT_FILES, GAME_LOOT_TAG_FILES, GAME_MANIFEST, shipped,
};

mod changes;

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;

/// The files of the pack `m`, folder by folder.
#[derive(Clone, Copy, Default)]
struct Files<'a> {
    blocks: &'a [(&'a str, &'a str)],
    block_tags: &'a [(&'a str, &'a str)],
    items: &'a [(&'a str, &'a str)],
    item_tags: &'a [(&'a str, &'a str)],
    loot: &'a [(&'a str, &'a str)],
}

/// Every error of the pack, one a line.
fn load(files: Files<'_>) -> Result<PackLoot, String> {
    let told = |error: LoadError| match error {
        LoadError::Invalid(errors) => {
            let errors: Vec<String> = errors.iter().map(ToString::to_string).collect();
            errors.join("\n")
        }
        other => panic!("{other:?}"),
    };
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
        tag_files: &[],
        item_files: &[],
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
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: files.blocks,
        tag_files: files.block_tags,
        item_files: files.items,
        item_change_files: &[],
        ..engine
    };
    let loaded = load_packs(&[engine, pack]).map_err(told)?;
    let manifest = parse_manifest(MANIFEST).unwrap();
    let tags = ItemTagSource {
        dir: "content/m",
        manifest: &manifest,
        files: files.item_tags,
    };
    let tags = load_item_tags(&[tags], &loaded).map_err(told)?;
    let tables = LootSource {
        dir: "content/m",
        manifest: &manifest,
        files: files.loot,
        tags: &[],
    };
    load_loot(&[tables], &loaded, tags).map_err(told)
}

/// What the block `m:one`, of this `drops`, gives.
fn drops(text: &str) -> Result<Drops, String> {
    let block =
        format!("(color: (1, 1, 1), properties: {{ \"age\": int(0, 7) }},\n  drops: {text}\n)");
    let loot = load(Files {
        blocks: &[("one.ron", &block)],
        items: &[
            ("gem.ron", "()"),
            (
                "cutter.ron",
                r#"(tool: (class: "m:cutter", tier: 1, speed: 200))"#,
            ),
        ],
        item_tags: &[("cutters.ron", "()")],
        loot: &[("shared.ron", r#"(entries: [(item: "m:gem")])"#)],
        ..Files::default()
    })?;
    Ok(loot.blocks.get("m:one").cloned().unwrap_or_default())
}

#[test]
fn drops_are_a_word_or_a_list() {
    assert_eq!(drops("itself"), Ok(Drops::Itself));
    assert_eq!(drops("nothing"), Ok(Drops::Nothing));
    let table = Drops::Table("m:shared".to_owned());
    assert_eq!(drops(r#"table("m:shared")"#), Ok(table));
    let gem = LootEntry {
        item: Some("m:gem".to_owned()),
        chance: 1_000,
        ..LootEntry::default()
    };
    let one = Drops::Entries(vec![gem.clone()]);
    assert_eq!(drops(r#"[(item: "m:gem")]"#), Ok(one.clone()));
    // Comments before the list do not hide it.
    let commented = "// why\n  /* and */ [(item: \"m:gem\")]";
    assert_eq!(drops(commented), Ok(one));
    let long = r##"[
        (item: "m:gem", count: (0, 3), chance: 5, last: true, when: (
            tool: (class: "m:cutter", tier: 1), state: { "age": "7" }, by: [broken, washed],
            not: (tool: "#m:cutters"),
        )),
        (itself: true, count: 2, when: (tool: "m:cutter", state: { "age": ["0", "1"] })),
    ]"##;
    let Ok(Drops::Entries(entries)) = drops(long) else {
        panic!("{:?}", drops(long));
    };
    let [first, second] = &entries[..] else {
        panic!("{entries:?}");
    };
    assert_eq!(first.count, LootCount { least: 0, most: 3 });
    assert_eq!((first.chance, first.last), (5, true));
    let when = first.when.as_ref().unwrap();
    let class = ToolOfClass {
        class: "m:cutter".to_owned(),
        tier: 1,
    };
    assert_eq!(when.tool, Some(LootTool::Class(class)));
    assert_eq!(when.by, [Way::Broken, Way::Washed]);
    let not = when.not.as_ref().unwrap();
    assert_eq!(not.tool, Some(LootTool::Tag("m:cutters".to_owned())));
    assert_eq!(second.count, LootCount { least: 2, most: 2 });
    assert!(second.itself);
    let when = second.when.as_ref().unwrap();
    assert_eq!(when.tool, Some(LootTool::Item("m:cutter".to_owned())));
    assert_eq!(when.state["age"].0, ["0", "1"]);
}

#[test]
fn an_entry_may_give_one_of_several() {
    let text = r#"[(one_of: [
        (item: "m:gem", weight: 3, count: (1, 2)),
        (table: "m:shared", when: (by: [broken])),
        (itself: true),
    ], count: 2, chance: 500)]"#;
    let Ok(Drops::Entries(entries)) = drops(text) else {
        panic!("{:?}", drops(text));
    };
    let [entry] = &entries[..] else {
        panic!("{entries:?}");
    };
    assert_eq!((entry.count.most, entry.chance), (2, 500));
    let weights: Vec<u16> = entry.one_of.iter().map(|choice| choice.weight).collect();
    assert_eq!(weights, [3, 1, 1]);
    assert_eq!(entry.one_of[0].count, LootCount { least: 1, most: 2 });
    assert_eq!(entry.one_of[1].table.as_deref(), Some("m:shared"));
    assert!(entry.one_of[2].itself);
    // The most it gives is the most of one choice, twice, not the sum of them: 800 twice is too many, 512 and
    // 500 twice are not.
    let of = |first: u32, second: u32| {
        drops(&format!(
            r#"[(one_of: [(item: "m:gem", count: {first}), (item: "m:gem", count: {second})], count: 2)]"#
        ))
    };
    assert!(of(512, 500).is_ok());
    let error = of(500, 800).unwrap_err();
    assert!(error.contains("it may give 1600"), "{error}");
}

/// Each mistake of a block's `drops` is told, and where its file writes it.
#[test]
fn each_rule_of_drops_is_told() {
    let many = format!("[{}]", r#"(item: "m:gem"),"#.repeat(65));
    let choices = format!("[(one_of: [{}])]", r#"(item: "m:gem"),"#.repeat(65));
    let long = format!(
        "[{} (item: \"m:gem\")]",
        "/* */".repeat(MAX_LOOT_FILE_BYTES)
    );
    for (text, said) in [
        ("everything", "everything"),
        ("[]", "write `nothing`"),
        (&*many, "at most 64"),
        (&*long, "bytes, at most"),
        ("[()]", "one of them"),
        (&*choices, "`one_of` 65, at most 64"),
        ("[(one_of: [])]", "one of them"),
        (
            r#"[(item: "m:gem", one_of: [(item: "m:gem")])]"#,
            "one of them",
        ),
        ("[(one_of: [()])]", "entry 1: choice 1: it gives"),
        (
            r#"[(one_of: [(item: "m:gem", weight: 0)])]"#,
            "`weight: 0` is not from 1 to 1000",
        ),
        (
            r#"[(one_of: [(item: "m:gem", count: 0)])]"#,
            "choice 1: `count` goes from 0 to 0",
        ),
        // A choice is drawn or not: it has neither a chance nor a `last` of its own.
        (r#"[(one_of: [(item: "m:gem", chance: 5)])]"#, "chance"),
        (
            r#"[(one_of: [(item: "m:gem"), (item: "m:none")])]"#,
            "entry 1: choice 2: no loaded pack has the item `m:none`",
        ),
        (
            r#"[(one_of: [(item: "m:gem", when: (state: { "age": "8" }))])]"#,
            "`8` is not a value of `age`",
        ),
        (r#"[(item: "m:gem", itself: true)]"#, "one of them"),
        (r#"[(item: "m:gem", count: 0)]"#, "`count` goes from 0 to 0"),
        (
            r#"[(item: "m:gem", count: (3, 1))]"#,
            "`count` goes from 3 to 1",
        ),
        (r#"[(item: "m:gem", count: -1)]"#, "fewer items than none"),
        (r#"[(item: "m:gem", count: 1025)]"#, "1 to 1024"),
        (
            r#"[(item: "m:gem", count: 1000), (item: "m:gem", count: 25)]"#,
            "it may give 1025",
        ),
        (r#"[(item: "m:gem", chance: 0)]"#, "`chance: 0`"),
        (r#"[(item: "m:gem", chance: 1001)]"#, "`chance: 1001`"),
        (r#"[(item: "m:gem", when: ())]"#, "asks for nothing"),
        (r#"[(item: "m:gem", when: (not: ()))]"#, "asks for nothing"),
        (r#"[(item: "m:gem", when: (by: [eaten]))]"#, "eaten"),
        (r#"[(item: "m:gem", luck: 2)]"#, "luck"),
        (r#"[(item: "m:none")]"#, "has the item `m:none`"),
        (r#"[(item: "other:gem")]"#, "does not depend on"),
        (r#"[(table: "m:none")]"#, "has the table `m:none`"),
        (r#"table("m:none")"#, "has the table `m:none`"),
        (
            r##"[(item: "m:gem", when: (tool: "#m:none"))]"##,
            "the tag `m:none`",
        ),
        (
            r#"[(item: "m:gem", when: (tool: "m:none"))]"#,
            "has the item `m:none`",
        ),
        (
            r#"[(item: "m:gem", when: (tool: (class: "m:cutter", tier: 2)))]"#,
            "of tier 2 or more",
        ),
        (
            r#"[(item: "m:gem", when: (state: { "size": "1" }))]"#,
            "no property `size`",
        ),
        (
            r#"[(item: "m:gem", when: (state: { "age": "8" }))]"#,
            "`8` is not a value of `age`",
        ),
    ] {
        let error = drops(text).unwrap_err();
        assert!(error.contains(said), "{text}: {error}");
        assert!(error.contains("content/m/blocks/one.ron:"), "{error}");
    }
    // Where the fault is, past the first line of the list.
    let error = drops("[\n    (item: \"m:gem\", luck: 2)]").unwrap_err();
    assert!(error.contains("one.ron:3:"), "{error}");
}

#[test]
fn what_no_item_places_does_not_give_itself() {
    let load = |block: &str| {
        load(Files {
            blocks: &[("one.ron", block)],
            ..Files::default()
        })
    };
    let error = load("(color: (1, 1, 1), item: none, drops: itself)").unwrap_err();
    assert!(error.contains("no item places this block"), "{error}");
    // Without a word it gives nothing, and that is no mistake.
    load("(color: (1, 1, 1), item: none)").unwrap();
}

/// A table names tables, a few deep, and never itself.
#[test]
fn tables_name_tables_a_few_deep() {
    let to = |name: &str| format!(r#"(entries: [(table: "m:{name}", count: 2)])"#);
    let (a, b, c, d) = (to("b"), to("c"), to("d"), to("e"));
    let gem = [("gem.ron", "()")];
    let last = ("e.ron", r#"(entries: [(item: "m:gem")])"#);
    let deep = [("b.ron", &*b), ("c.ron", &*c), ("d.ron", &*d), last];
    let of = |loot: &[(&str, &str)]| {
        load(Files {
            items: &gem,
            loot,
            ..Files::default()
        })
    };
    assert_eq!(of(&deep).unwrap().tables.len(), 4);
    let mut deeper = vec![("a.ron", &*a)];
    deeper.extend(deep);
    let error = of(&deeper).unwrap_err();
    assert!(error.contains("content/m/crafting/loot/a.ron"), "{error}");
    assert!(error.contains("more than 4 deep"), "{error}");
    assert_eq!(error.lines().count(), 1, "{error}");
    let circle = to("a");
    let error = of(&[("a.ron", &circle)]).unwrap_err();
    assert!(error.contains("leads back to it"), "{error}");
    // What tables give is counted through those they name.
    let error = of(&[
        ("a.ron", r#"(entries: [(table: "m:b", count: 40)])"#),
        ("b.ron", r#"(entries: [(item: "m:gem", count: 40)])"#),
    ])
    .unwrap_err();
    assert!(error.contains("a.ron: it may give 1600"), "{error}");
    // One that leads back through a choice does too.
    let circle = r#"(entries: [(one_of: [(item: "m:gem"), (table: "m:a")])])"#;
    let error = of(&[("a.ron", circle)]).unwrap_err();
    assert!(error.contains("leads back to it"), "{error}");
}

#[test]
fn each_rule_of_a_table_is_told() {
    let long = " ".repeat(MAX_LOOT_FILE_BYTES) + "(entries: [])";
    for (name, text, said) in [
        ("a.ron", "()", "entries"),
        ("a.ron", "(entries: [])", "gives nothing"),
        ("a.ron", &*long, "at most 65536"),
        ("A.ron", "(entries: [])", "A.ron"),
        (
            "a.ron",
            r#"(entries: [(itself: true, when: (state: { "age": "1" }))])"#,
            "no block has a property `age`",
        ),
    ] {
        let error = load(Files {
            loot: &[(name, text)],
            ..Files::default()
        })
        .unwrap_err();
        assert!(error.contains(said), "{text}: {error}");
        assert!(error.contains("content/m/crafting/loot/"), "{error}");
    }
}

/// The table a rule gives from is there, and so is the biome an entry names.
#[test]
fn what_names_a_table_and_a_biome_is_checked() {
    let rule = |table: &str| {
        format!(
            r#"(color: (1, 1, 1), components: [responds(rules: [
                (on: [loaded], do: [drops(), drops(table: "{table}")])])])"#
        )
    };
    let of = |table: &str| {
        load(Files {
            blocks: &[("bush.ron", &rule(table))],
            items: &[("gem.ron", "()")],
            loot: &[(
                "picked.ron",
                r#"(entries: [(item: "m:gem", when: (not: (biomes: ["m:cold"])))])"#,
            )],
            ..Files::default()
        })
    };
    let error = of("m:none").unwrap_err();
    assert!(error.contains("block `m:bush`"), "{error}");
    let loot = of("m:picked").unwrap();
    let errors = unknown_biomes(&loot, &[]);
    let [error] = &errors[..] else {
        panic!("{errors:?}");
    };
    let error = error.to_string();
    assert!(error.contains("table `m:picked`"), "{error}");
    assert!(error.contains("biome `m:cold`"), "{error}");
    // A choice's too.
    let loot = load(Files {
        items: &[("gem.ron", "()")],
        loot: &[(
            "picked.ron",
            r#"(entries: [(one_of: [(item: "m:gem", when: (biomes: ["m:warm"]))])])"#,
        )],
        ..Files::default()
    })
    .unwrap();
    let errors = unknown_biomes(&loot, &[]);
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].to_string().contains("biome `m:warm`"));
}

/// A tag of items holds those that join it, and one of blocks the items that place its blocks.
#[test]
fn a_tag_holds_the_items_of_its_blocks_and_those_that_join_it() {
    let tagged = r#"(color: (1, 1, 1), tags: ["m:boards"])"#;
    let files = Files {
        blocks: &[("dark.ron", tagged), ("light.ron", tagged)],
        block_tags: &[("boards.ron", "()")],
        items: &[
            ("bag.ron", r#"(places: "m:dark")"#),
            ("gem.ron", r#"(tags: ["m:shiny", "m:boards"])"#),
        ],
        item_tags: &[("shiny.ron", r#"(description: "It shines")"#)],
        ..Files::default()
    };
    let tags = load(files).unwrap().tags;
    let items = |tag: &str| tags.items(tag).map(|items| items.collect::<Vec<_>>());
    let boards = vec!["m:bag", "m:dark", "m:gem", "m:light"];
    assert_eq!(items("m:boards"), Some(boards));
    assert_eq!(items("m:shiny"), Some(vec!["m:gem"]));
    assert_eq!(items("m:none"), None);
    for (tags, said) in [
        (r#"["m:none"]"#, "not declared"),
        (r#"["m:shiny", "m:shiny"]"#, "listed twice"),
        (r#"["other:shiny"]"#, "does not depend on"),
    ] {
        let gem = format!("(tags: {tags})");
        let error = load(Files {
            items: &[("gem.ron", &gem)],
            ..files
        })
        .unwrap_err();
        assert!(error.contains(said), "{tags}: {error}");
        assert!(error.contains("content/m/items/gem.ron"), "{error}");
    }
}

#[test]
fn the_shipped_loot_loads() {
    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let tags = ItemTagSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_ITEM_TAG_FILES,
    };
    let tags = load_item_tags(&[tags], &loaded).unwrap();
    let tables = LootSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_LOOT_FILES,
        tags: &GAME_LOOT_TAG_FILES,
    };
    let loot = load_loot(&[tables], &loaded, tags).unwrap();
    let creatures = crate::test_support::shipped_creatures();
    let unknown = crate::creatures::unknown_tables(&creatures, &loot);
    assert!(unknown.is_empty(), "{unknown:?}");
}
