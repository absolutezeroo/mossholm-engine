//! What a file of `rules/improvements/` says, which items and which others it goes with, and every wrong one with its
//! file.

use super::*;
use crate::blocks::{LoadedPacks, PackSource, load_packs};
use crate::pack_rules::{PackRules, Settled, settle};
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};

const MANIFEST: &str = r#"(id: "mymod", version: "0.1.0", api_version: 1, depends: [(id: "mossholm", version: "^0.1")])"#;
const KEEN: &str = r##"(
    on: ["#mymod:blades"], levels: 5, excludes: ["mymod:blunt"],
    changes: [strike(first: 1, each: 0.5), gives("mymod:quick")],
)"##;
const BLUNT: &str = r#"(on: ["mymod:knife"])"#;

type Files<'a> = &'a [(&'a str, &'a str)];

/// The pack `mymod` with two items, one of them in the tag `mymod:blades`, two statuses and these improvements.
fn settled(improvements: Files<'_>) -> Result<LoadedPacks, String> {
    Ok(settled_with(improvements, &[])?.0)
}

/// The same with these recipes, of the place `mymod:bench`.
fn settled_with(
    improvements: Files<'_>,
    recipes: Files<'_>,
) -> Result<(LoadedPacks, Settled), String> {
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
        dir: "content/mymod",
        manifest: MANIFEST,
        block_files: &[],
        item_files: &[
            ("knife.ron", r#"(tags: ["mymod:blades"])"#),
            ("rock.ron", "()"),
        ],
        ..engine
    };
    let mut loaded = load_packs(&[engine, pack]).map_err(|error| error.to_string())?;
    let rules = PackRules::read("mymod", "content/mymod", |folder| {
        let files: Files<'_> = match folder {
            "rules/improvements" => improvements,
            "rules/statuses" => &[("quick.ron", "()"), ("slow.ron", "(lasts_s: 1)")],
            "tags/items" => &[("blades.ron", "()")],
            "crafting/recipe_kinds" => &[("bench.ron", "()")],
            "crafting/recipes" => recipes,
            _ => &[],
        };
        let owned = files
            .iter()
            .map(|&(name, text)| (name.to_owned(), text.to_owned()));
        Ok::<_, ()>(owned.collect())
    });
    let rules = settle(&mut loaded, &[rules.unwrap()]);
    let rules = rules.map_err(|error| error.error.to_string())?;
    Ok((loaded, rules))
}

fn refused(improvements: Files<'_>, why: &str) {
    let error = settled(improvements).unwrap_err();
    assert!(error.contains(why), "{error}\nexpected: {why}");
}

/// The number of `name`, and that of the item `item`.
fn numbers(loaded: &LoadedPacks, name: &str, item: &str) -> (u16, ItemTypeId) {
    let number = loaded.items.improvements().number(name).unwrap();
    (number, loaded.items.id_of(item).unwrap())
}

#[test]
fn both_sides_know_its_items_its_levels_and_what_it_is_never_beside() {
    let loaded = settled(&[("blunt.ron", BLUNT), ("keen.ron", KEEN)]).unwrap();
    let (keen, knife) = numbers(&loaded, "mymod:keen", "mymod:knife");
    let (blunt, _) = numbers(&loaded, "mymod:blunt", "mymod:knife");
    let table = loaded.items.improvements();
    let told = table.get(keen).unwrap();
    assert_eq!((told.levels, &*told.on), (5, &[knife][..]));
    // Said by one of the two alone.
    assert_eq!(told.excludes, [blunt]);
    assert_eq!(table.get(blunt).unwrap().excludes, [keen]);
    let rules = &loaded.rules.improvements;
    assert_eq!(rules.iter().len(), table.iter().len());
    assert_eq!(
        rules.given(),
        BTreeMap::from([("mymod:quick", "mymod:keen")])
    );
}

#[test]
fn it_goes_up_to_its_levels_on_its_items_beside_what_it_does_not_exclude() {
    let loaded = settled(&[("blunt.ron", BLUNT), ("keen.ron", KEEN)]).unwrap();
    let (keen, knife) = numbers(&loaded, "mymod:keen", "mymod:knife");
    let (blunt, rock) = numbers(&loaded, "mymod:blunt", "mymod:rock");
    let table = loaded.items.improvements();
    let raised = |carried: &[Carried], level| table.raised(knife, (carried, 0), (keen, level));
    assert_eq!(raised(&[], None), Ok(1));
    assert_eq!(raised(&[], Some(3)), Ok(3));
    assert_eq!(raised(&[(keen, 3)], None), Ok(4));
    assert_eq!(raised(&[(keen, 3)], Some(5)), Ok(5));
    assert_eq!(
        raised(&[(keen, 3)], Some(3)),
        Err(NotImproved::AlreadyThere)
    );
    assert_eq!(raised(&[(keen, 5)], None), Err(NotImproved::AlreadyThere));
    // Kept from before its levels were fewer.
    assert_eq!(raised(&[(keen, 9)], None), Err(NotImproved::AlreadyThere));
    for level in [0, 6] {
        assert_eq!(raised(&[], Some(level)), Err(NotImproved::NoSuchLevel));
    }
    assert_eq!(raised(&[(blunt, 1)], None), Err(NotImproved::Excluded));
    let on = |item, others, number| table.raised(item, (&[], others), (number, None));
    assert_eq!(on(rock, 0, keen), Err(NotImproved::NotForIt));
    assert_eq!(on(knife, 0, 99), Err(NotImproved::Unknown));
    // Those no pack has count too.
    assert_eq!(on(knife, MAX_ON_A_STACK, keen), Err(NotImproved::TooMany));
    let full = table.raised(knife, (&[(keen, 1)], MAX_ON_A_STACK), (keen, None));
    assert_eq!(full, Ok(2));
}

#[test]
fn two_of_one_group_are_never_together() {
    let of = r#"(on: ["mymod:knife"], group: "mymod:edge")"#;
    let loaded = settled(&[("a.ron", of), ("b.ron", of), ("c.ron", of)]).unwrap();
    let excludes = |number| {
        loaded
            .items
            .improvements()
            .get(number)
            .unwrap()
            .excludes
            .clone()
    };
    assert_eq!(
        [excludes(0), excludes(1), excludes(2)],
        [[1, 2], [0, 2], [0, 1]]
    );
}

#[test]
fn every_wrong_one_is_told_with_why() {
    for (file, why) in [
        (
            r#"(on: ["mymod:gone"])"#,
            "no loaded pack has the item `mymod:gone`",
        ),
        (
            r##"(on: ["#mymod:gone"])"##,
            "no loaded pack has the tag `mymod:gone`",
        ),
        ("(on: [])", "`on` takes 1 to 64 names"),
        (
            r#"(on: ["mymod:knife"], levels: 0)"#,
            "`levels` is from 1 to 100",
        ),
        (
            r#"(on: ["mymod:knife"], excludes: ["mymod:gone"])"#,
            "no loaded pack has the improvement `mymod:gone`",
        ),
        (
            r#"(on: ["mymod:knife"], excludes: ["mymod:it"])"#,
            "it excludes itself",
        ),
        (
            r#"(on: ["mymod:knife"], changes: [strike(first: 0)])"#,
            "`strike`: above 0",
        ),
        (
            r#"(on: ["mymod:knife"], levels: 5, changes: [wear(first: 20, each: 20)])"#,
            "`wear`: above 0, and up to 95",
        ),
        (
            r#"(on: ["mymod:knife"], changes: [throws_more(first: 9)])"#,
            "`throws_more`: 1 to 8",
        ),
        (
            r#"(on: ["mymod:knife"], changes: [throws_more(first: 1, apart: 50)])"#,
            "`apart` is from 0 to 45",
        ),
        (
            r#"(on: ["mymod:knife"], changes: [gives("mymod:gone")])"#,
            "mymod:gone",
        ),
        (
            r#"(on: ["mymod:knife"], changes: [gives("mymod:slow")])"#,
            "it has no `lasts_s`",
        ),
        (
            r#"(on: ["mymod:knife"], changes: [gives_struck(status: "mymod:gone", first: 1)])"#,
            "mymod:gone",
        ),
        (r#"(on: ["mymod:knife"], levles: 2)"#, "levles"),
    ] {
        refused(&[("it.ron", file)], why);
    }
}

#[test]
fn a_recipe_puts_one_on_what_it_hands_on() {
    let recipe = |keeps: &str, gives: &str| {
        format!(
            r#"(at: ["mymod:bench"], takes: [(item: "mymod:knife", {keeps}), (item: "mymod:rock")],
            gives: [(item: "mymod:{gives}")])"#
        )
    };
    let keen = KEEN.replace(r#"excludes: ["mymod:blunt"],"#, "");
    let made = |recipe: &str| settled_with(&[("keen.ron", &keen)], &[("keen.ron", recipe)]);
    for (level, expected) in [("", None), (", level: 2", Some(2))] {
        let improves = format!(r#"keeps_data: true, improves: (with: "mymod:keen"{level})"#);
        let (_, rules) = made(&recipe(&improves, "knife")).unwrap();
        let recipe = rules.recipes.named("mymod:keen").unwrap();
        assert_eq!(recipe.ingredients[0].improves, Some((0, expected)));
    }
    let with = |rest: &str| format!(r#"improves: (with: "mymod:{rest})"#);
    for (keeps, gives, why) in [
        (
            with(r#"keen""#),
            "knife",
            "`improves` is for one that `keeps_data`",
        ),
        (
            format!("keeps_data: true, {}", with(r#"keen", level: 6"#)),
            "knife",
            "by a level there is",
        ),
        (
            format!("keeps_data: true, {}", with(r#"keen""#)),
            "rock",
            "may have it",
        ),
        (
            format!("keeps_data: true, {}", with(r#"gone""#)),
            "knife",
            "no loaded pack has the improvement `mymod:gone`",
        ),
    ] {
        let error = made(&recipe(&keeps, gives)).unwrap_err();
        assert!(error.contains(why), "{error}\nexpected: {why}");
    }
}

/// What a server's snapshot may say of them is held to the same rules.
#[test]
fn a_table_that_cannot_be_is_refused() {
    let one = |name: &str, excludes: &[u16]| Improvement {
        name: name.to_owned(),
        levels: 1,
        on: vec![ItemTypeId(0)],
        excludes: excludes.to_vec(),
    };
    let sound = vec![one("a:a", &[1]), one("a:b", &[0])];
    assert!(ImprovementTable::new(sound.clone(), 1).is_ok());
    for wrong in [
        vec![one("a:b", &[]), one("a:a", &[])],
        vec![one("a:a", &[]), one("a:a", &[])],
        vec![one("a:a", &[0])],
        vec![one("a:a", &[7])],
        vec![one("a:a", &[1]), one("a:b", &[])],
        vec![Improvement {
            levels: 0,
            ..one("a:a", &[])
        }],
        vec![Improvement {
            on: vec![ItemTypeId(1)],
            ..one("a:a", &[])
        }],
        vec![one("no name", &[])],
    ] {
        assert!(
            ImprovementTable::new(wrong.clone(), 1).is_err(),
            "{wrong:?}"
        );
    }
    assert!(ImprovementTable::new(sound, 0).is_err());
}

#[test]
fn a_value_grows_by_each_level_after_the_first() {
    assert_eq!(
        [1, 2, 5].map(|level| at_level(1_000, 500, level)),
        [1_000, 1_500, 3_000]
    );
    assert_eq!(at_level(i32::MAX, i32::MAX, u8::MAX), i32::MAX);
}
