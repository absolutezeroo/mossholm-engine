//! What moves the fingerprint and what does not, on the shipped blocks with one of them changed.

use super::*;
use crate::test_support::{GAME_BLOCK_FILES, shipped_with};

/// A land of stone under the sea, with slabs, webs and molten rock in it.
const LAND: &str = r#"(
    default_block: "mossholm_survival:stone", // not "mossholm_survival:sand", said here only
    sea: Some((fluid: "mossholm_survival:water")),
    kinds: ["mossholm_survival:cobweb", "mossholm_survival:lava",
        "mossholm_survival:oak_log_slab[half=bottom]", "mossholm_survival:no_such_block"],
)"#;

/// The fingerprint of `LAND` with the game's block `file` rewritten, a new file when there is none.
fn hash_with(file: &str, rewrite: impl Fn(&str) -> String) -> String {
    let mut files: Vec<(String, String)> = GAME_BLOCK_FILES
        .iter()
        .map(|(name, src)| ((*name).to_owned(), (*src).to_owned()))
        .collect();
    match files.iter_mut().find(|(name, _)| name == file) {
        Some((_, src)) => {
            let changed = rewrite(src);
            assert_ne!(*src, changed, "{file} is as it was");
            *src = changed;
        }
        None => {
            files.push((file.to_owned(), rewrite("")));
            files.sort();
        }
    }
    let packs = shipped_with(&files).unwrap();
    fluid_rest_hash(
        [LAND],
        &packs.registry,
        &packs.rules.fluids,
        &packs.rules.floodable,
    )
}

fn shipped() -> String {
    let packs = crate::test_support::shipped();
    fluid_rest_hash(
        [LAND],
        &packs.registry,
        &packs.rules.fluids,
        &packs.rules.floodable,
    )
}

/// Failed before: any of these made the world distrust the sea it had generated, for good.
#[test]
fn what_the_land_does_not_hold_or_a_flow_does_not_read_changes_nothing() {
    let made = shipped();
    let replaced =
        |from: &'static str, to: &'static str| move |src: &str| src.replacen(from, to, 1);
    for (what, now) in [
        // Every id after it moves too.
        (
            "a block added",
            hash_with("aaa.ron", |_| "(color: (1, 2, 3))".to_owned()),
        ),
        (
            "a block the land does not name",
            hash_with("obsidian.ron", replaced("color: (", "color: (1")),
        ),
        (
            "a colour",
            hash_with("stone.ron", replaced("(140, 145, 158)", "(1, 2, 3)")),
        ),
        (
            "when a fluid moves",
            hash_with("water.ron", replaced("delay_ms: 250", "delay_ms: 500")),
        ),
        (
            "how a body swims",
            hash_with("water.ron", replaced("swim: 2.0", "swim: 3.0")),
        ),
    ] {
        assert_eq!(now, made, "{what}");
    }
}

/// Failed before: a changed `spread`, `reactions` or `floodable` was not in the hash compared, and
/// the world went on trusting a land that no longer rests.
#[test]
fn what_sets_the_land_s_fluid_in_motion_changes_it() {
    let made = shipped();
    let mut seen = BTreeSet::from([made]);
    let replaced =
        |from: &'static str, to: &'static str| move |src: &str| src.replacen(from, to, 1);
    for (what, now) in [
        (
            "drop_off",
            hash_with("water.ron", replaced("drop_off: 1", "drop_off: 2")),
        ),
        (
            "slope_search",
            hash_with("water.ron", replaced("slope_search: 4", "slope_search: 5")),
        ),
        (
            "renewable",
            hash_with("water.ron", replaced("sources: 2", "sources: 3")),
        ),
        (
            "a reaction",
            hash_with("lava.ron", replaced("side: beside", "side: any")),
        ),
        (
            "a floodable block of the land",
            hash_with("cobweb.ron", |src| {
                src.lines()
                    .filter(|line| !line.contains("floodable"))
                    .collect::<Vec<_>>()
                    .join("\n")
            }),
        ),
        (
            "a block of the land that lets fluid through",
            hash_with("stone.ron", |_| {
                "(color: (140, 145, 158), solid: false, opaque: false)".to_owned()
            }),
        ),
    ] {
        assert!(seen.insert(now), "{what}");
    }
}

/// The land's frozen texts, whatever the order the world reads them in; a name is a whole word.
#[test]
fn the_land_is_the_names_its_texts_hold() {
    let packs = crate::test_support::shipped();
    let hash = |land: &[&str]| {
        fluid_rest_hash(
            land.iter().copied(),
            &packs.registry,
            &packs.rules.fluids,
            &packs.rules.floodable,
        )
    };
    let (stone, water) = ("\"mossholm_survival:stone\"", "\"mossholm_survival:water\"");
    assert_eq!(hash(&[stone, water]), hash(&[water, stone, stone]));
    assert_ne!(hash(&[stone, water]), hash(&[stone]));
    assert_eq!(hash(&["mossholm_survival:stonework"]), hash(&[]));
}
