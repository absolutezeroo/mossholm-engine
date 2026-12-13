//! Step B1-4: a world's rows resolved by typed content, each pack edit of the report's table
//! (`reports/Block states B1.md`) worked on `core:oak_log`, and a proptest over successive
//! random edits (ids never reused nor rewritten, an edit then its revert gives the original
//! resolution exactly).

use std::collections::BTreeMap;

use proptest::prelude::*;

use super::super::{BlockEntry, PropertyKind, build_core_registry};
use super::*;
use crate::parse_manifest;

/// A block of the `core` pack: its properties (enum values, first = default), its block
/// aliases and value aliases.
#[derive(Clone, Copy)]
struct Block<'a> {
    name: &'a str,
    properties: &'a [(&'a str, &'a [&'a str])],
    aliases: &'a [&'a str],
    value_aliases: &'a [(&'a str, &'a str, &'a str)],
}

const fn plain(name: &str) -> Block<'_> {
    Block {
        name,
        properties: &[],
        aliases: &[],
        value_aliases: &[],
    }
}

fn content(blocks: &[Block<'_>]) -> BlockRegistry {
    let manifest = parse_manifest(r#"(id: "core", version: "0.1.0", api_version: 1)"#).unwrap();
    let entries: Vec<BlockEntry> = std::iter::once(plain("air"))
        .chain(blocks.iter().copied())
        .map(|block| {
            let mut value_aliases: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
            for (property, from, to) in block.value_aliases {
                value_aliases
                    .entry((*property).to_owned())
                    .or_default()
                    .insert((*from).to_owned(), (*to).to_owned());
            }
            BlockEntry {
                name: format!("core:{}", block.name),
                solid: block.name != "air",
                opaque: block.name != "air",
                breakable: block.name != "air",
                placeable: block.name != "air",
                color: [1, 2, 3],
                properties: block
                    .properties
                    .iter()
                    .map(|(name, values)| {
                        (
                            (*name).to_owned(),
                            PropertyKind::Enum(values.iter().map(|v| (*v).to_owned()).collect()),
                        )
                    })
                    .collect(),
                default: BTreeMap::new(),
                aliases: block
                    .aliases
                    .iter()
                    .map(|alias| (*alias).to_owned())
                    .collect(),
                value_aliases,
            }
        })
        .collect();
    build_core_registry(&manifest, &entries).unwrap()
}

fn rows(keys: &[&str]) -> Vec<BlockNameRow> {
    (0u16..)
        .zip(keys)
        .map(|(id, key)| BlockNameRow {
            id: BlockId(id),
            name: (*key).to_owned(),
        })
        .collect()
}

/// The canonical key of the state each row of `world` names (`None` for a placeholder).
fn states(world: &WorldBlocks) -> Vec<Option<String>> {
    let registry = &world.registry;
    registry.ids().map(|id| registry.state_key(id)).collect()
}

const LOG_AXIS: Block<'static> = Block {
    name: "oak_log",
    properties: &[("axis", &["y", "x", "z"])],
    aliases: &[],
    value_aliases: &[],
};

#[test]
fn a_bare_log_keeps_its_id_when_logs_gain_an_axis() {
    let world =
        assign_block_ids(&content(&[LOG_AXIS]), &rows(&["core:air", "core:oak_log"])).unwrap();
    let log = &world.registry;
    assert_eq!(states(&world)[1].as_deref(), Some("core:oak_log[axis=y]"));
    assert_eq!(
        log.canonical(BlockId(1)),
        BlockId(1),
        "the old row is canonical"
    );
    let new: Vec<&str> = world.new_rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(new, ["core:oak_log[axis=x]", "core:oak_log[axis=z]"]);
    assert_eq!(
        world.resolutions,
        [Resolution {
            id: BlockId(1),
            key: "core:oak_log".to_owned(),
            state: "core:oak_log[axis=y]".to_owned(),
            how: vec![HowResolved::DefaultFilled("axis".to_owned())],
        }]
    );
}

#[test]
fn a_removed_value_goes_to_its_alias_or_the_default() {
    let table = rows(&[
        "core:air",
        "core:oak_log[axis=x]",
        "core:oak_log[axis=y]",
        "core:oak_log[axis=z]",
    ]);
    // `z` removed without an alias: the default `y`, already named by id 2: an alias.
    let without = assign_block_ids(
        &content(&[Block {
            properties: &[("axis", &["y", "x"])],
            ..LOG_AXIS
        }]),
        &table,
    )
    .unwrap();
    assert_eq!(without.registry.canonical(BlockId(3)), BlockId(2));
    assert!(
        !without.registry.is(BlockId(3), BlockFlags::PLACEABLE),
        "an alias is never placed"
    );
    assert!(without.registry.is(BlockId(2), BlockFlags::PLACEABLE));
    assert_eq!(
        without.resolutions.last().map(|r| r.how.clone()),
        Some(vec![
            HowResolved::ValueFallback {
                property: "axis".to_owned(),
                value: "z".to_owned()
            },
            HowResolved::SharedState
        ])
    );
    assert!(without.new_rows.is_empty());
    // With `value_aliases: { "axis": { "z": "x" } }`: to `x`, named by id 1.
    let aliased = assign_block_ids(
        &content(&[Block {
            properties: &[("axis", &["y", "x"])],
            value_aliases: &[("axis", "z", "x")],
            ..LOG_AXIS
        }]),
        &table,
    )
    .unwrap();
    assert_eq!(aliased.registry.canonical(BlockId(3)), BlockId(1));
}

#[test]
fn a_removed_property_makes_aliases_and_adding_it_back_restores_every_row() {
    let table = rows(&[
        "core:air",
        "core:oak_log[axis=x]",
        "core:oak_log[axis=y]",
        "core:oak_log[axis=z]",
    ]);
    let removed = assign_block_ids(&content(&[plain("oak_log")]), &table).unwrap();
    assert_eq!(
        (1..=3)
            .map(|id| removed.registry.canonical(BlockId(id)))
            .collect::<Vec<_>>(),
        [BlockId(1); 3],
        "the first row is canonical"
    );
    assert!(removed.new_rows.is_empty());
    let back = assign_block_ids(&content(&[LOG_AXIS]), &table).unwrap();
    assert_eq!(
        states(&back),
        [
            Some("core:air".to_owned()),
            Some("core:oak_log[axis=x]".to_owned()),
            Some("core:oak_log[axis=y]".to_owned()),
            Some("core:oak_log[axis=z]".to_owned()),
        ]
    );
    assert!(back.resolutions.is_empty() && back.new_rows.is_empty());
}

#[test]
fn a_renamed_block_resolves_through_its_alias() {
    let table = rows(&["core:air", "core:old_log[axis=x]", "core:old_log[axis=y]"]);
    let world = assign_block_ids(
        &content(&[Block {
            aliases: &["core:old_log"],
            ..LOG_AXIS
        }]),
        &table,
    )
    .unwrap();
    assert_eq!(states(&world)[1].as_deref(), Some("core:oak_log[axis=x]"));
    assert_eq!(world.registry.canonical(BlockId(1)), BlockId(1));
    assert_eq!(world.resolutions[0].how, [HowResolved::BlockAlias]);
    // Only `z` had no old row.
    let new: Vec<&str> = world.new_rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(new, ["core:oak_log[axis=z]"]);
    assert!(world.placeholders.is_empty());
    // Without the alias: placeholders, keys kept.
    let gone = assign_block_ids(&content(&[LOG_AXIS]), &table).unwrap();
    assert_eq!(
        gone.placeholders,
        ["core:old_log[axis=x]", "core:old_log[axis=y]"]
    );
}

#[test]
fn a_property_the_block_lost_is_dropped_and_a_bad_key_refused() {
    let world = assign_block_ids(
        &content(&[plain("stone")]),
        &rows(&["core:air", "core:stone[polished=true]"]),
    )
    .unwrap();
    assert_eq!(states(&world)[1].as_deref(), Some("core:stone"));
    assert_eq!(
        world.resolutions[0].how,
        [HowResolved::DroppedProperty("polished".to_owned())]
    );
    assert!(matches!(
        assign_block_ids(
            &content(&[plain("stone")]),
            &rows(&["core:air", "core:stone[x"])
        ),
        Err(BlockTableError::BadKey { id: 1, .. })
    ));
}

/// One random content: for each of three blocks, absent, plain, or with `axis` over a random
/// subset of four values (in a random order).
fn random_content() -> impl Strategy<Value = Vec<(usize, Vec<&'static str>)>> {
    const VALUES: [&str; 4] = ["a", "b", "c", "d"];
    proptest::collection::vec(
        (
            0usize..3,
            proptest::sample::subsequence(VALUES.to_vec(), 0..=4).prop_shuffle(),
        ),
        3,
    )
}

fn build(spec: &[(usize, Vec<&'static str>)]) -> BlockRegistry {
    const NAMES: [&str; 3] = ["log", "rock", "plank"];
    let values: Vec<Vec<&str>> = spec.iter().map(|(_, values)| values.clone()).collect();
    let properties: Vec<[(&str, &[&str]); 1]> = values
        .iter()
        .map(|values| [("axis", values.as_slice())])
        .collect();
    let blocks: Vec<Block<'_>> = spec
        .iter()
        .zip(NAMES)
        .zip(&properties)
        .filter_map(|(((kind, values), name), property)| match kind {
            0 => None,
            1 => Some(plain(name)),
            _ if values.is_empty() => Some(plain(name)),
            _ => Some(Block {
                name,
                properties: property.as_slice(),
                aliases: &[],
                value_aliases: &[],
            }),
        })
        .collect();
    content(&blocks)
}

proptest! {
    /// Over successive random pack edits: ids dense, air 0, a row never rewritten nor its id
    /// reused; every row a state or a placeholder; one canonical id per state; and going back
    /// to an earlier content gives exactly the resolution it gave then.
    #[test]
    fn ids_stay_stable_and_a_revert_restores_the_resolution(
        edits in proptest::collection::vec(random_content(), 1..6),
    ) {
        let mut table: Vec<BlockNameRow> = Vec::new();
        let mut seen: Vec<(Vec<BlockNameRow>, Vec<Option<String>>, usize)> = Vec::new();
        for (step, spec) in edits.iter().enumerate() {
            let world = assign_block_ids(&build(spec), &table).unwrap();
            let old = table.clone();
            table.extend(world.new_rows.iter().cloned());
            prop_assert_eq!(&table[..old.len()], &old[..], "rows never rewritten");
            for (index, row) in table.iter().enumerate() {
                prop_assert_eq!(usize::from(row.id.0), index);
            }
            prop_assert_eq!(table[0].name.as_str(), AIR_NAME);
            let resolved = states(&world);
            // One canonical id per state.
            let mut canonical: BTreeMap<String, BlockId> = BTreeMap::new();
            for (id, state) in world.registry.ids().zip(&resolved) {
                if let Some(state) = state {
                    let first = *canonical.entry(state.clone()).or_insert(id);
                    prop_assert_eq!(world.registry.canonical(id), first);
                }
            }
            seen.push((table.clone(), resolved, step));
        }
        // Revert: each earlier content, on today's table, resolves its old rows as it did.
        for (spec, (old_table, old_resolved, _)) in edits.iter().zip(&seen) {
            let again = assign_block_ids(&build(spec), &table).unwrap();
            let now = states(&again);
            prop_assert_eq!(&now[..old_table.len()], &old_resolved[..]);
        }
    }
}
