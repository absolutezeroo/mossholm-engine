//! What a pack says its things were called, and what follows of it: for each kind, held against all that the packs have.

use super::*;
use crate::blocks::{PackSource, load_packs};
use crate::pack_rules::{PackRules, settle};
use crate::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};

/// Two packs: `a`, whose manifest has `of_a` beside what it must, with something of each kind, and `b`, whose manifest has
/// `of_b`, with an item.
fn renames(of_a: &str, of_b: &str) -> Result<Renames, String> {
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
    let manifest = |id: &str, rest: &str| {
        format!(
            r#"(id: "{id}", version: "0.1.0", api_version: 1,
                depends: [(id: "mossholm", version: "*")], {rest})"#
        )
    };
    let (manifest_a, manifest_b) = (manifest("a", of_a), manifest("b", of_b));
    let a = PackSource {
        dir: "content/a",
        manifest: &manifest_a,
        block_files: &[
            (
                "slab.ron",
                r#"(color: (1, 2, 3), aliases: ["a:plank", "c:plate"])"#,
            ),
            ("vein.ron", r#"(color: (1, 2, 3), aliases: ["a:gem"])"#),
        ],
        item_files: &[("gem.ron", "()"), ("ruby.ron", "()")],
        body_files: &[("walker.ron", "()")],
        gauge_files: &[("warmth.ron", "(max: 20)")],
        mode_files: &[("calm.ron", r#"(inventory: "a:bag")"#)],
        ..engine
    };
    let b = PackSource {
        dir: "content/b",
        manifest: &manifest_b,
        item_files: &[("gem.ron", "()")],
        ..engine
    };
    let mut loaded = load_packs(&[engine, a, b]).map_err(|error| error.to_string())?;
    let rules = PackRules::read("a", "content/a", |folder| {
        let files: &[(&str, &str)] = match folder {
            "rules/improvements" => &[("keen.ron", r#"(on: ["a:gem"])"#)],
            "rules/statuses" => &[("slow.ron", "(lasts_s: 1)")],
            "creatures" => &[(
                "grazer.ron",
                r#"(body: "walker", gauges: {"life": (max: 8, at_min: die)},
                    does: [(name: "wait", do: stand(s: 3))])"#,
            )],
            "rules/dangers" => &[("calm.ron", "(order: 0, first: true)")],
            "world/realms" => &[("depths.ron", "(generation: empty, arrival: (0, 64, 0))")],
            _ => &[],
        };
        let owned = files
            .iter()
            .map(|&(name, text)| (name.to_owned(), text.to_owned()));
        Ok::<_, ()>(owned.collect())
    });
    let settled = settle(&mut loaded, &[rules.unwrap()]);
    settled
        .map(|settled| settled.renames)
        .map_err(|error| error.error.to_string())
}

fn refused(of_a: &str, of_b: &str, why: &str) {
    let error = renames(of_a, of_b).unwrap_err();
    assert!(error.contains(why), "{error}\nexpected: {why}");
}

/// Those of `kind`, each as it was and as it is.
fn of(renames: &Renames, kind: NameKind) -> Vec<(&str, &str)> {
    let of_kind = renames.iter().filter(|(of, ..)| *of == kind);
    of_kind.map(|(_, was, is)| (was, is)).collect()
}

#[test]
fn a_pack_says_what_each_of_its_things_was_called() {
    let all = renames(
        r#"former_names: (
            items: {"stone": "ruby", "old_mod:gem": "a:gem"},
            improvements: {"sharp": "keen"},
            creatures: {"cow": "grazer"},
            gauges: {"heat": "warmth"},
            creature_gauges: {"health": "life"},
            statuses: {"slowed": "slow"},
            modes: {"quiet": "calm"},
            inventories: {"sack": "bag"},
            dangers: {"still": "calm"},
            realms: {"cellar": "depths"},
        )"#,
        "",
    )
    .unwrap();
    for (kind, was, is) in [
        (NameKind::Item, "a:stone", "a:ruby"),
        (NameKind::Item, "old_mod:gem", "a:gem"),
        (NameKind::Improvement, "a:sharp", "a:keen"),
        (NameKind::Creature, "a:cow", "a:grazer"),
        (NameKind::Gauge, "a:heat", "a:warmth"),
        (NameKind::CreatureGauge, "a:health", "a:life"),
        (NameKind::Status, "a:slowed", "a:slow"),
        (NameKind::Mode, "a:quiet", "a:calm"),
        (NameKind::Inventory, "a:sack", "a:bag"),
        (NameKind::Danger, "a:still", "a:calm"),
        (NameKind::Realm, "a:cellar", "a:depths"),
    ] {
        assert_eq!(all.today(kind, was), is, "{kind:?}");
    }
    // Of its kind alone, and what was not renamed is itself.
    assert_eq!(all.today(NameKind::Gauge, "a:stone"), "a:stone");
    assert_eq!(all.today(NameKind::Item, "a:ruby"), "a:ruby");
}

/// The item that a block makes was called as the block was: its `aliases` are enough. Not where an item has that name today.
#[test]
fn the_item_of_a_block_follows_its_aliases() {
    let all = renames("", "").unwrap();
    assert_eq!(
        of(&all, NameKind::Item),
        [("a:plank", "a:slab"), ("c:plate", "a:slab")]
    );
    // The blocks themselves too, where they are named alone: a fluid that a block keeps.
    for (was, is) in [
        ("a:gem", "a:vein"),
        ("a:plank", "a:slab"),
        ("core:air", "mossholm:air"),
    ] {
        assert_eq!(all.today(NameKind::Block, was), is);
    }
    for kind in NameKind::ALL {
        let none = !matches!(kind, NameKind::Block | NameKind::Item);
        assert!(!none || of(&all, kind).is_empty(), "{kind:?}");
    }
    // What is written is stronger than what follows.
    let all = renames(r#"former_names: (items: {"c:plate": "ruby"})"#, "").unwrap();
    assert_eq!(all.today(NameKind::Item, "c:plate"), "a:ruby");
    assert_eq!(all.today(NameKind::Item, "a:plank"), "a:slab");
}

/// A pack that had another id had everything under it, what it renamed since too.
#[test]
fn a_renamed_pack_takes_all_its_names_with_it() {
    let all = renames(
        r#"former_ids: ["z"], former_names: (items: {"stone": "ruby", "z:dust": "gem"})"#,
        "",
    )
    .unwrap();
    let items = of(&all, NameKind::Item);
    for pair in [
        ("z:gem", "a:gem"),
        ("z:ruby", "a:ruby"),
        ("z:stone", "a:ruby"),
        ("a:stone", "a:ruby"),
        ("z:dust", "a:gem"),
        ("z:slab", "a:slab"),
    ] {
        assert!(items.contains(&pair), "{pair:?}: {items:?}");
    }
    for (kind, was, is) in [
        (NameKind::Improvement, "z:keen", "a:keen"),
        (NameKind::Creature, "z:grazer", "a:grazer"),
        (NameKind::Gauge, "z:warmth", "a:warmth"),
        (NameKind::CreatureGauge, "z:life", "a:life"),
        (NameKind::Status, "z:slow", "a:slow"),
        (NameKind::Mode, "z:calm", "a:calm"),
        (NameKind::Inventory, "z:bag", "a:bag"),
        (NameKind::Danger, "z:calm", "a:calm"),
        (NameKind::Realm, "z:depths", "a:depths"),
    ] {
        assert_eq!(of(&all, kind), [(was, is)], "{kind:?}");
    }
    assert!(items.iter().all(|(_, is)| !is.starts_with("b:")));
}

#[test]
fn a_name_that_cannot_be_followed_is_refused() {
    let items = |list: &str| format!("former_names: (items: {{{list}}})");
    // Nobody's, and another pack's.
    refused(
        &items(r#""stone": "emerald""#),
        "",
        "pack `a`: `former_names`, `items`, `a:stone`: this pack has no `a:emerald`",
    );
    refused(
        &items(r#""stone": "b:gem""#),
        "",
        "this pack has no `b:gem`",
    );
    // What bears it would be taken.
    refused(
        &items(r#""gem": "ruby""#),
        "",
        "something has this name still",
    );
    refused(
        &items(r#""b:gem": "ruby""#),
        "",
        "something has this name still",
    );
    // A gauge of players is none of a creature.
    refused(
        r#"former_names: (creature_gauges: {"heat": "warmth"})"#,
        "",
        "this pack has no `a:warmth`",
    );
    // Two things had it.
    refused(
        &items(r#""c:stone": "ruby""#),
        &items(r#""c:stone": "gem""#),
        "pack `a` says it too",
    );
    refused(
        &items(r#""stone": "ruby", "stone": "gem""#),
        "",
        "written twice",
    );
    // Every one of them is told.
    let error = renames(&items(r#""gem": "ruby", "stone": "emerald""#), "").unwrap_err();
    assert!(
        error.contains("`a:gem`") && error.contains("`a:emerald`"),
        "{error}"
    );
}

#[test]
fn a_former_name_is_a_name_and_they_are_not_without_end() {
    let items = |list: &str| format!("former_names: (items: {{{list}}})");
    for bad in [r#""Stone": "ruby""#, r#""stone": "a:b:c""#, r#""": "ruby""#] {
        refused(&items(bad), "", "is no name");
    }
    let many: Vec<String> = (0..=crate::renamed::MAX_FORMER_NAMES)
        .map(|number| format!(r#""old_{number}": "ruby""#))
        .collect();
    refused(&items(&many.join(", ")), "", "more than 4096 former names");
    assert!(renames(&items(&many[1..].join(", ")), "").is_ok());
}

/// A former id that two packs had names nothing for sure: what bears it stays as it is.
#[test]
fn what_two_packs_would_have_had_is_nobodys() {
    let all = renames(r#"former_ids: ["z"]"#, r#"former_ids: ["z"]"#).unwrap();
    assert_eq!(all.today(NameKind::Item, "z:gem"), "z:gem");
    assert_eq!(all.today(NameKind::Item, "z:ruby"), "a:ruby");
}
