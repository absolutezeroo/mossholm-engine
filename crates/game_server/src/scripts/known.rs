//! What scripts read of the packs' items, of what improves them and of the loot tables, the same for every world and at any
//! time: read by the server and by the tests of mods (`examples/mod_test.rs`).

use game_content::improvements::Improvement;
use game_content::items::ItemRegistry;
use game_script::{ItemKind, ItemTool};
use game_voxel::SUB_BLOCK_UNITS;

mod tables;

pub use tables::LootTables;
pub(crate) use tables::WorldTables;

/// The names one answer gives, as of recipes: those after the last are asked for with it.
const PAGE: usize = 64;

/// What the file of `item` says.
#[must_use]
pub fn item_kind(items: &ItemRegistry, item: &str) -> Option<ItemKind> {
    let kind = items.get(items.id_of(item)?)?;
    let flies = (kind.projectile).and_then(|number| items.flights().get(number));
    Some(ItemKind {
        stack: kind.max_stack.into(),
        uses: kind.uses().map(u32::from),
        tools: (kind.tools.iter())
            .map(|tool| ItemTool {
                tool_class: tool.class.clone(),
                tier: tool.tier.into(),
                speed: tool.speed.into(),
            })
            .collect(),
        places: kind.places.clone(),
        places_takes: kind.placing.consumes.into(),
        places_within: (kind.placing.range)
            .map(|range| f64::from(range) / f64::from(SUB_BLOCK_UNITS)),
        projectile: flies.map(|(name, _)| name.to_owned()),
        thrown: (kind.throws.as_ref()).is_some_and(|throws| throws.takes.is_empty()),
        drawn: kind.drawn.is_some(),
        consumed: kind.consumed.is_some(),
        holds: kind.holds.map(|holds| holds.slots.into()),
    })
}

/// Whether `item` may be placed against `block`, a name with or without its state.
#[must_use]
pub fn goes_on(items: &ItemRegistry, item: &str, block: &str) -> bool {
    let kind = (items.id_of(item)).and_then(|item| items.get(item));
    let Some(kind) = kind.filter(|kind| kind.places.is_some()) else {
        return false;
    };
    let block = block.split('[').next().unwrap_or(block);
    let on = &kind.placing.on;
    on.is_empty() || on.binary_search_by(|name| name.as_str().cmp(block)).is_ok()
}

/// Whether the use of `item` throws one of `other`.
#[must_use]
pub fn shoots(items: &ItemRegistry, item: &str, other: &str) -> bool {
    let throws = (items.id_of(item))
        .and_then(|item| items.get(item)?.throws.as_ref())
        .zip(items.id_of(other));
    throws.is_some_and(|(throws, other)| throws.takes.contains(&other))
}

/// The improvements there are, those after `after`.
#[must_use]
pub fn all_improvements(items: &ItemRegistry, after: Option<&str>) -> Vec<String> {
    page(items, after, |_| true)
}

/// Those that may be on `item`, after `after`.
#[must_use]
pub fn improvements_fitting(items: &ItemRegistry, item: &str, after: Option<&str>) -> Vec<String> {
    let Some(item) = items.id_of(item) else {
        return Vec::new();
    };
    page(items, after, |one| one.on.binary_search(&item).is_ok())
}

/// The highest level of the improvement `name`.
#[must_use]
pub fn improvement_levels(items: &ItemRegistry, name: &str) -> Option<u32> {
    let table = items.improvements();
    Some(table.get(table.number(name)?)?.levels.into())
}

/// Whether the improvements `one` and `other` are never on one stack.
#[must_use]
pub fn improvement_excludes(items: &ItemRegistry, one: &str, other: &str) -> bool {
    let table = items.improvements();
    let both = (table.number(one).and_then(|one| table.get(one))).zip(table.number(other));
    both.is_some_and(|(one, other)| one.excludes.binary_search(&other).is_ok())
}

/// The names of the improvements that `are`, those after `after`.
fn page(
    items: &ItemRegistry,
    after: Option<&str>,
    are: impl Fn(&Improvement) -> bool,
) -> Vec<String> {
    (items.improvements().iter())
        .skip_while(|one| after.is_some_and(|after| one.name.as_str() <= after))
        .filter(|one| are(one))
        .take(PAGE)
        .map(|one| one.name.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inventory::improving;

    const PICK: &str = "mossholm_survival:wooden_pickaxe";
    const KEEN: &str = "mossholm_survival:keen";
    const BLUNT: &str = "mossholm_survival:blunt";

    /// The shipped items, with two improvements that exclude one another.
    fn items() -> ItemRegistry {
        let mut world = bevy::prelude::World::new();
        let on = r#"on: ["mossholm_survival:wooden_pickaxe"]"#;
        let keen = format!("({on}, levels: 3)");
        let blunt = format!(r#"({on}, excludes: ["{KEEN}"])"#);
        improving(
            &mut world,
            &[("blunt.ron", blunt.as_str()), ("keen.ron", keen.as_str())],
        );
        world.resource::<game_sim::Items>().0.clone()
    }

    #[test]
    fn an_item_is_told_as_its_file_says_it() {
        let items = items();
        let pick = item_kind(&items, PICK).unwrap();
        assert_eq!(pick.stack, 1);
        assert!(pick.uses.is_some() && pick.places.is_none());
        assert_eq!(pick.tools.len(), 1);
        let block = item_kind(&items, "mossholm_survival:stone").unwrap();
        assert_eq!(block.places.as_deref(), Some("mossholm_survival:stone"));
        assert_eq!((block.places_takes, block.places_within), (1, None));
        assert!(block.tools.is_empty() && block.uses.is_none());
        assert!(item_kind(&items, "mossholm_survival:none").is_none());
        // One that says nothing goes on any block, with its state or not; one that places nothing on none.
        let stone = "mossholm_survival:stone";
        assert!(goes_on(&items, stone, "mossholm_survival:lamp[lit=true]"));
        assert!(!goes_on(&items, PICK, stone));
    }

    #[test]
    fn a_bow_shoots_what_its_file_says() {
        use game_content::pack_rules::{HarmSource, load_harms};
        use game_content::test_support::{
            GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, shipped, shipped_item_tags,
        };

        let mut loaded = shipped();
        // What flies names the harm it does.
        let manifest = game_content::pack::parse_manifest(GAME_MANIFEST).unwrap();
        let harms = HarmSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_HARM_FILES,
        };
        loaded.rules.harms = load_harms(&[harms], &loaded).unwrap();
        let tags = shipped_item_tags(&loaded);
        game_content::pack_rules::settle_thrown(&mut loaded, &tags).unwrap();
        let items = loaded.items;
        let bow = item_kind(&items, "mossholm_survival:bow").unwrap();
        assert!(bow.drawn && !bow.thrown && bow.projectile.is_none());
        let arrow = "mossholm_survival:arrow";
        assert!(shoots(&items, "mossholm_survival:bow", arrow));
        assert!(!shoots(&items, arrow, "mossholm_survival:bow"));
        assert!(item_kind(&items, arrow).unwrap().projectile.is_some());
    }

    #[test]
    fn improvements_are_listed_by_name_and_by_item() {
        let items = items();
        assert_eq!(all_improvements(&items, None), [BLUNT, KEEN]);
        assert_eq!(all_improvements(&items, Some(BLUNT)), [KEEN]);
        assert_eq!(improvements_fitting(&items, PICK, None), [BLUNT, KEEN]);
        let none: [String; 0] = [];
        assert_eq!(
            improvements_fitting(&items, "mossholm_survival:stone", None),
            none
        );
        assert_eq!(improvement_levels(&items, KEEN), Some(3));
        assert_eq!(improvement_levels(&items, "gone:one"), None);
        assert!(improvement_excludes(&items, KEEN, BLUNT));
        assert!(improvement_excludes(&items, BLUNT, KEEN));
        assert!(!improvement_excludes(&items, KEEN, KEEN));
    }
}
