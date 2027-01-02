//! What packs change of the items of others, read with the packs: one that only a block makes, a section of which one field
//! changes, names of the pack that changes; and which rules of items the result is held to.

use super::*;
use crate::pack_rules::{ItemTagSource, load_holders, load_item_tags, settle_thrown};

const OTHER_MANIFEST: &str = r#"(id: "other", version: "1.0.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;
/// The pack that changes: it depends on `other`, which knows nothing of it.
const CHANGER: &str = r#"(id: "changer", version: "1.0.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1"), (id: "other", version: "*")])"#;

const PICK: &str = r#"(
    durability: (max: 60, costs: (mine: 2), at_end: broken),
    tool: (class: "other:pick", tier: 1, speed: 200),
    tags: ["other:tools"],
)"#;

/// The items of the pack `other`, as the one that depends on it changes them by these files of `item_changes/`.
fn changed(changes: &[(&str, &str)]) -> Result<LoadedPacks, String> {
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
    let other = PackSource {
        dir: "content/other",
        manifest: OTHER_MANIFEST,
        block_files: &[("floor.ron", PLAIN)],
        item_files: &[
            ("pick.ron", PICK),
            ("bag.ron", "(holds: (slots: 4, per_slot: 9))"),
            ("crumb.ron", r#"(consumed: (takes_s: 1), stack: (max: 9))"#),
        ],
        ..engine
    };
    let changer = PackSource {
        dir: "content/changer",
        manifest: CHANGER,
        block_files: &[],
        item_files: &[(
            "gem.ron",
            r#"(projectile: "changer:gem", tags: ["changer:shiny"])"#,
        )],
        projectile_files: &[("gem.ron", "()")],
        item_change_files: changes,
        ..engine
    };
    crate::blocks::load_packs(&[engine, other, changer]).map_err(|error| error.to_string())
}

fn item<'a>(loaded: &'a LoadedPacks, name: &str) -> &'a ItemType {
    let items = &loaded.items;
    items.get(items.id_of(name).unwrap()).unwrap()
}

#[test]
fn a_change_says_one_field_of_a_section_and_the_rest_stays() {
    let file = r#"(items: ["other:pick"], changes: (
        durability: (max: 90),
        tool: (class: "other:pick", speed: 300),
    ))"#;
    let loaded = changed(&[("strong.ron", file)]).unwrap();
    let pick = item(&loaded, "other:pick");
    let wears = pick.durability.as_ref().unwrap();
    assert_eq!((wears.max, wears.costs.mine), (90, 2));
    assert_eq!(wears.at_end(), &AtEnd::Broken);
    assert_eq!(pick.tools.len(), 1);
    assert_eq!((pick.tools[0].tier, pick.tools[0].speed), (1, 300));
    let changes = &loaded.item_changes["other:pick"];
    assert_eq!(changes.files, ["content/changer/item_changes/strong.ron"]);
    // The others are as their files say.
    assert_eq!(loaded.item_changes.len(), 1);
    assert_eq!(item(&loaded, "other:crumb").max_stack, 9);
    // A tool of one more class.
    let file = r#"(items: ["other:pick"], changes: (tool: [(class: "changer:saw", speed: 150)]))"#;
    let loaded = changed(&[("saw.ron", file)]).unwrap();
    let pick = item(&loaded, "other:pick");
    assert!(pick.is_tool("other:pick", 1) && pick.is_tool("changer:saw", 0));
}

/// The item of a block has no file: it is changed all the same, and still places its block.
#[test]
fn the_item_that_a_block_makes_is_changed_too() {
    let file = r#"(items: ["other:floor", "other:crumb"], changes: (stack: (max: 5)))"#;
    let loaded = changed(&[("few.ron", file)]).unwrap();
    let floor = item(&loaded, "other:floor");
    assert_eq!(floor.max_stack, 5);
    assert_eq!(floor.places.as_deref(), Some("other:floor"));
    assert_eq!(item(&loaded, "other:crumb").max_stack, 5);
}

/// What it comes to is an item like any other: one that wears does not stack, and the message names who changed it.
#[test]
fn a_changed_item_is_held_to_the_rules_of_items() {
    let wrong = |changes: &str| {
        let file = format!(r#"(items: ["other:crumb"], changes: ({changes}))"#);
        changed(&[("bad.ron", &file)]).unwrap_err()
    };
    let wears = wrong("durability: (max: 3)");
    assert!(wears.contains("stacks to 1"), "{wears}");
    assert!(
        wears.contains("other/items/crumb.ron, changed by content/changer/item_changes/bad.ron"),
        "{wears}"
    );
    assert!(wrong("stack: (max: 0)").contains("a stack of 0"));
    assert!(wrong("stak: (max: 3)").contains("changer/item_changes/bad.ron:1:"));
    assert!(wrong("consumed: (leaves: \"other:gone\")").contains("other:gone"));
    assert!(wrong(r#"tags: ["far:one"]"#).contains("does not depend on `far`"));
}

/// The pack of the item does not know the one that changes it: what that one names is found all the same, in what is read
/// once the packs are loaded too.
#[test]
fn a_change_names_things_of_its_own_pack() {
    let bag = r##"(items: ["other:bag"], changes: (
        holds: (accepts: ["changer:gem", "#changer:shiny"]),
    ))"##;
    let pick = r##"(items: ["other:pick"], changes: (
        throws: (takes: "#changer:shiny", speed: 20),
        tags: ["changer:old"],
    ))"##;
    let mut loaded = changed(&[("bag.ron", bag), ("pick.ron", pick)]).unwrap();
    let sources: Vec<ItemTagSource<'_, &str>> = [
        ("other", &[("tools.ron", "()")][..]),
        ("changer", &[("old.ron", "()"), ("shiny.ron", "()")]),
    ]
    .into_iter()
    .map(|(id, files)| ItemTagSource {
        dir: id,
        manifest: loaded.manifest(id).unwrap(),
        files,
    })
    .collect();
    let tags = load_item_tags(&sources, &loaded).unwrap();
    let old: Vec<&str> = tags.items("changer:old").unwrap().collect();
    assert_eq!(old, ["other:pick"]);
    settle_thrown(&mut loaded, &tags).unwrap();
    let throws = item(&loaded, "other:pick").throws.as_ref().unwrap();
    assert!(throws.takes(loaded.items.id_of("changer:gem").unwrap()));
    let holders = load_holders(&loaded, &tags).unwrap();
    assert!(holders.accepts("other:bag", "changer:gem"));
    assert!(!holders.accepts("other:bag", "other:pick"));
}

/// What a pack adds to an item of another is a section of it like the others, and who added it is known.
#[test]
fn a_section_that_another_pack_adds_is_there() {
    let loaded = changed(&[(
        "slow.ron",
        r#"(items: ["other:crumb"], changes: (without: ["stack"], cooldown: (lasts_s: 1)))"#,
    )])
    .unwrap();
    let said = &loaded.rules.item_sections;
    assert_eq!(said.of("other:crumb"), ["consumed", "cooldown"]);
    assert!(said.is_changed_by("other:crumb", "changer"));
    assert!(!said.is_changed_by("other:crumb", "other"));
    assert!(!said.is_changed_by("other:pick", "changer"));
}
