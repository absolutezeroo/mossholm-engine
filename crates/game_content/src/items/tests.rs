use game_voxel::{AIR_NAME, ItemTypeId};

use super::*;
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, shipped};
use crate::{
    ContentError, LoadError,
    blocks::{LoadedPacks, PackSource},
};

mod changes;
mod consumed;
mod cooldown;
mod held;
mod holders;
mod lying;
mod places;
mod sections;
mod strikes;
mod wear;

const MOD_DIR: &str = "content/mymod";
const MOD_MANIFEST: &str = r#"(id: "mymod", version: "1.0.0", api_version: 1,
    depends: [(id: "mossholm", version: "^0.1")])"#;
const PLAIN: &str = "(color: (1, 1, 1))";

/// The engine pack and a pack `mymod` of these block and item files.
fn load(blocks: &[(&str, &str)], items: &[(&str, &str)]) -> Result<LoadedPacks, LoadError> {
    crate::blocks::load_packs(&[
        PackSource {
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
        },
        PackSource {
            dir: MOD_DIR,
            manifest: MOD_MANIFEST,
            block_files: blocks,
            tag_files: &[],
            item_files: items,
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
        },
    ])
}

fn names(items: &ItemRegistry) -> Vec<&str> {
    items.iter().map(|(_, item)| item.name.as_str()).collect()
}

#[test]
fn a_placeable_block_makes_the_item_that_places_it() {
    let loaded = load(
        &[
            ("floor.ron", PLAIN),
            ("fixed.ron", "(color: (1, 1, 1), placeable: false)"),
            ("quiet.ron", "(color: (1, 1, 1), item: none)"),
        ],
        &[],
    )
    .unwrap();
    // Neither air, the block that is not placed, nor the one that says `item: none`.
    assert_eq!(names(&loaded.items), ["mymod:floor"]);
    assert_eq!(
        loaded.items.get(ItemTypeId(0)).unwrap(),
        &ItemType {
            places: Some("mymod:floor".to_owned()),
            ..ItemType::plain("mymod:floor")
        }
    );
}

#[test]
fn an_item_file_adds_an_item_or_changes_a_block_item() {
    let loaded = load(
        &[
            ("floor.ron", PLAIN),
            ("wall.ron", PLAIN),
            ("door.ron", PLAIN),
        ],
        &[
            // A new item, and one that places a block under another name.
            ("pick.ron", "(durability: (max: 60))"),
            ("seed.ron", r#"(places: "mymod:wall", stack: (max: 16))"#),
            // Block items: each still places its block unless it says otherwise.
            ("floor.ron", "(stack: (max: 4))"),
            ("door.ron", r#"(places: "mymod:wall")"#),
        ],
    )
    .unwrap();
    let get = |name: &str| {
        let id = loaded.items.id_of(name).unwrap();
        let item = loaded.items.get(id).unwrap();
        (item.max_stack, item.uses(), item.places.as_deref())
    };
    assert_eq!(get("mymod:pick"), (1, Some(60), None));
    assert_eq!(get("mymod:seed"), (16, None, Some("mymod:wall")));
    assert_eq!(get("mymod:floor"), (4, None, Some("mymod:floor")));
    assert_eq!(get("mymod:door"), (99, None, Some("mymod:wall")));
    // In name order, whatever made them.
    assert_eq!(
        names(&loaded.items),
        [
            "mymod:door",
            "mymod:floor",
            "mymod:pick",
            "mymod:seed",
            "mymod:wall"
        ]
    );
}

#[test]
fn every_wrong_item_file_is_reported_at_once() {
    let huge = format!("({})", " ".repeat(MAX_ITEM_FILE_BYTES));
    let error = load(
        &[("floor.ron", PLAIN)],
        &[
            ("Bad Name.ron", "()"),
            ("unknown_field.ron", "(weight: 3)"),
            ("no_stack.ron", "(stack: (max: 0))"),
            ("big_stack.ron", "(stack: (max: 1000))"),
            ("no_uses.ron", "(durability: (max: 0))"),
            ("worn_pile.ron", "(durability: (max: 5), stack: (max: 2))"),
            ("nowhere.ron", r#"(places: "mymod:absent")"#),
            ("air.ron", r#"(places: "mossholm:air")"#),
            ("huge.ron", &huge),
            ("slow.ron", r#"(tool: (class: "mymod:pick", speed: 99))"#),
            ("no_class.ron", r#"(tool: (class: "pick", speed: 100))"#),
        ],
    )
    .unwrap_err();
    let LoadError::Invalid(errors) = error else {
        panic!("{error}");
    };
    let item = |file: &str, error: ItemError| ContentError::Item {
        at: format!("{MOD_DIR}/items/{file}"),
        error,
    };
    let range = |name: &str, stack| ItemError::StackRange {
        name: format!("mymod:{name}"),
        stack,
    };
    let not_a_block = |name: &str, block: &str| ItemError::NotABlock {
        name: format!("mymod:{name}"),
        block: block.to_owned(),
    };
    for expected in [
        item("no_stack.ron", range("no_stack", 0)),
        item("big_stack.ron", range("big_stack", 1000)),
        item(
            "no_uses.ron",
            ItemError::NoDurability("mymod:no_uses".to_owned()),
        ),
        item(
            "worn_pile.ron",
            ItemError::WearsAndStacks("mymod:worn_pile".to_owned()),
        ),
        item("nowhere.ron", not_a_block("nowhere", "mymod:absent")),
        item("air.ron", not_a_block("air", AIR_NAME)),
        item("huge.ron", ItemError::FileTooLarge),
        item("slow.ron", ItemError::BadTool("mymod:slow".to_owned())),
        item(
            "no_class.ron",
            ItemError::BadTool("mymod:no_class".to_owned()),
        ),
    ] {
        assert!(errors.contains(&expected), "{expected} not in {errors:?}");
    }
    assert_eq!(errors.len(), 11, "{errors:?}");
}

/// What a server's snapshot may hold is held to the same rules.
#[test]
fn a_registry_refuses_types_out_of_order_or_placing_nothing() {
    let blocks = load(&[("floor.ron", PLAIN)], &[]).unwrap().registry;
    let item = |name: &str, places: Option<&str>| ItemType {
        max_stack: 1,
        places: places.map(str::to_owned),
        ..ItemType::plain(name)
    };
    assert_eq!(
        ItemRegistry::new(vec![item("a:b", None), item("a:a", None)], &blocks),
        Err(ItemError::Unordered("a:a".to_owned()))
    );
    assert_eq!(
        ItemRegistry::new(vec![item("a:a", None), item("a:a", None)], &blocks),
        Err(ItemError::Unordered("a:a".to_owned()))
    );
    assert_eq!(
        ItemRegistry::new(vec![item("nameless", None)], &blocks),
        Err(ItemError::InvalidName("nameless".to_owned()))
    );
    assert_eq!(
        ItemRegistry::new(vec![item("a:a", Some("mymod:floor[x=y]"))], &blocks),
        Err(ItemError::NotABlock {
            name: "a:a".to_owned(),
            block: "mymod:floor[x=y]".to_owned(),
        })
    );
    let held = ItemRegistry::new(vec![item("a:a", Some("mymod:floor"))], &blocks).unwrap();
    assert_eq!(held.id_of("a:a"), Some(ItemTypeId(0)));
    assert_eq!(held.id_of("a:b"), None);
}

#[test]
fn the_shipped_tools_wear_and_blocks_stack() {
    let loaded = shipped();
    let get = |name: &str| loaded.items.get(loaded.items.id_of(name).unwrap()).unwrap();
    for tool in ["axe", "hammer", "hoe", "pickaxe", "shovel", "sword"] {
        let item = get(&format!("mossholm_survival:wooden_{tool}"));
        assert_eq!(
            (item.max_stack, item.uses(), &item.places),
            (1, Some(60), &None)
        );
        // Four of them mine faster, each its own class of blocks.
        let class = item.tools.first().map(|tool| tool.class.as_str());
        let expected = format!("mossholm_survival:{tool}");
        let mines = !matches!(tool, "hammer" | "sword");
        assert_eq!(class, mines.then_some(expected.as_str()), "{tool}");
    }
    let block = get("mossholm_survival:stone");
    assert_eq!(block.places.as_deref(), Some("mossholm_survival:stone"));
    // A block that cannot be placed makes no item, and neither does air.
    assert_eq!(loaded.items.id_of("mossholm_survival:bedrock"), None);
    assert_eq!(loaded.items.id_of(AIR_NAME), None);
}

/// What a bog is dug for: half the time of a coal, without a pickaxe.
#[test]
fn the_shipped_peat_burns_half_as_long_as_coal() {
    let loaded = shipped();
    let burns = |name: &str| {
        let mut fuels = loaded.rules.fuels.iter();
        fuels.find(|(item, _)| *item == name).unwrap().1.burns_ms
    };
    let peat = burns("mossholm_survival:peat");
    assert_eq!(peat * 2, burns("mossholm_survival:coal"));
    // It is still a block that can be put back.
    let item = loaded.items.id_of("mossholm_survival:peat").unwrap();
    let places = loaded.items.get(item).unwrap().places.as_deref();
    assert_eq!(places, Some("mossholm_survival:peat"));
}

#[test]
fn an_item_change_changes_the_content_hash_and_the_snapshot_carries_the_items() {
    let loaded = load(
        &[("floor.ron", PLAIN)],
        &[("pick.ron", "(durability: (max: 60))")],
    )
    .unwrap();
    let other = load(
        &[("floor.ron", PLAIN)],
        &[("pick.ron", "(durability: (max: 61))")],
    )
    .unwrap();
    assert_ne!(
        crate::content_hash(
            &loaded.registry,
            &loaded.items,
            &loaded.bodies,
            &loaded.screens,
            &loaded.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        ),
        crate::content_hash(
            &other.registry,
            &other.items,
            &other.bodies,
            &other.screens,
            &other.skies,
            &crate::gauges::GaugeTable::default(),
            &Default::default(),
            &crate::modes::ModeTable::default(),
        )
    );
    let built = crate::snapshot::build_snapshot(
        &loaded.registry,
        &loaded.items,
        &loaded.bodies,
        &loaded.screens,
        &loaded.skies,
        &crate::gauges::GaugeTable::default(),
        &Default::default(),
        &crate::modes::ModeTable::default(),
    )
    .unwrap();
    let verified =
        crate::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed)
            .unwrap();
    assert_eq!(verified.items(), &loaded.items);
    assert_eq!(verified.bodies(), &loaded.bodies);
}
