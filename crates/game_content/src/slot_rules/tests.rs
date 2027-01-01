use super::*;
use crate::blocks::{PackSource, load_packs};
use crate::pack::parse_manifest;
use crate::pack_rules::{ItemTagSource, load_item_tags};
use crate::recipes::{RecipeSource, load_recipes};
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;

const ITEMS: [(&str, &str); 4] = [
    ("a.ron", r#"(tags: ["m:some"])"#),
    ("b.ron", r#"(tags: ["m:some"], fuel: (burns_s: 1.5))"#),
    ("c.ron", "()"),
    ("d.ron", "()"),
];

/// The rules of a screen whose third group accepts `accepts`, and what they are asked with.
fn rules(accepts: &str) -> Result<(SlotRules, LoadedPacks), String> {
    let screen = format!(
        r#"(slots: [
            (name: "in", count: 2, from: Block, makes: ["m:press"]),
            (name: "burns", count: 1, from: Block, accepts: Fuel),
            (name: "named", count: 1, from: Block, accepts: {accepts}),
            (name: "none", count: 1, from: Block, accepts: Nothing),
            (name: "any", count: 1, from: Block),
        ])"#
    );
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES[..],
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
    let screens = [("oven.ron", screen.as_str()), ("plain.ron", "()")];
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &[],
        item_files: &ITEMS,
        item_change_files: &[],
        screen_files: &screens,
        ..engine
    };
    let loaded = load_packs(&[engine, pack]).map_err(|error| format!("{error:?}"))?;
    let manifest = parse_manifest(MANIFEST).unwrap();
    let tags = ItemTagSource {
        dir: "content/m",
        manifest: &manifest,
        files: &[("some.ron", "()")],
    };
    let tags = load_item_tags(&[tags], &loaded).unwrap();
    let source = RecipeSource {
        dir: "content/m",
        manifest: &manifest,
        recipes: &[
            (
                "one.ron",
                r#"(at: ["m:press"], takes: [(item: "m:a")], gives: [(item: "m:d")])"#,
            ),
            // Too large for the two slots there are.
            (
                "three.ron",
                r#"(at: ["m:press"], takes: [(item: "m:c"), (item: "m:c"), (item: "m:c")],
                    gives: [(item: "m:d")])"#,
            ),
        ],
        kinds: &[("press.ron", "()")],
    };
    let recipes = load_recipes(&[source], &loaded, &tags).unwrap();
    let rules = load_slot_rules(&loaded, &tags, &recipes).map_err(|error| format!("{error:?}"))?;
    Ok((rules, loaded))
}

#[test]
fn each_group_takes_what_it_says() {
    let (rules, loaded) = rules(r##"Items(["#m:some", "m:d"])"##).unwrap();
    let screen = loaded.screens.number_of("m:oven").unwrap();
    let taken = |slot| -> Vec<&str> {
        let named = ITEMS.iter().map(|(file, _)| file.trim_end_matches(".ron"));
        named
            .filter(|name| {
                let item = loaded.items.id_of(&format!("m:{name}")).unwrap();
                rules.accepts(screen, slot, item)
            })
            .collect()
    };
    // What a recipe that has room there takes.
    assert_eq!(taken(0), ["a"]);
    assert_eq!(taken(1), ["a"]);
    assert_eq!(taken(2), ["b"]);
    assert_eq!(taken(3), ["a", "b", "d"]);
    assert!(taken(4).is_empty());
    assert_eq!(taken(5), ["a", "b", "c", "d"]);
    assert!(rules.alike(screen, 0, 1));
    assert!(!rules.alike(screen, 1, 2));
    assert!(!rules.takes_all(screen));
    assert!(rules.takes_all(loaded.screens.number_of("m:plain").unwrap()));
}

#[test]
fn a_name_nothing_has_is_told() {
    for (accepts, told) in [
        (r#"Items(["m:gone"])"#, "the item `m:gone`"),
        (r##"Items(["#m:gone"])"##, "the tag `m:gone`"),
        (r#"Items(["other:a"])"#, "does not depend on"),
        ("Items([])", "1 to 64 items"),
        (r#"Items(["m:a", "m:a"])"#, "each once"),
    ] {
        let error = rules(accepts).unwrap_err();
        assert!(error.contains(told), "{accepts}\n{error}");
    }
}
