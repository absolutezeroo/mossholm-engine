//! Step B1-4: a world's rows resolved by typed content, each pack edit of the report's table
//! (`reports/Block states B1.md`) worked on `mossholm:oak_log`, and a proptest over successive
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
    let manifest = parse_manifest(r#"(id: "mossholm", version: "0.1.0", api_version: 1)"#).unwrap();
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
                name: format!("mossholm:{}", block.name),
                file: String::new(),
                // Not this test's concern (step T1, ADR 0036).
                halves: Some(false),
                components: Vec::new(),
                permutations: Vec::new(),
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
    properties: &[("grain", &["y", "x", "z"])],
    aliases: &[],
    value_aliases: &[],
};

#[test]
fn a_bare_log_keeps_its_id_when_logs_gain_an_grain() {
    let world = assign_block_ids(
        &content(&[LOG_AXIS]),
        &rows(&["mossholm:air", "mossholm:oak_log"]),
    )
    .unwrap();
    let log = &world.registry;
    assert_eq!(
        states(&world)[1].as_deref(),
        Some("mossholm:oak_log[grain=y]")
    );
    assert_eq!(
        log.canonical(BlockId(1)),
        BlockId(1),
        "the old row is canonical"
    );
    let new: Vec<&str> = world.new_rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(
        new,
        ["mossholm:oak_log[grain=x]", "mossholm:oak_log[grain=z]"]
    );
    assert_eq!(
        world.resolutions,
        [Resolution {
            id: BlockId(1),
            key: "mossholm:oak_log".to_owned(),
            state: "mossholm:oak_log[grain=y]".to_owned(),
            how: vec![HowResolved::DefaultFilled("grain".to_owned())],
        }]
    );
}

#[test]
fn a_removed_value_goes_to_its_alias_or_the_default() {
    let table = rows(&[
        "mossholm:air",
        "mossholm:oak_log[grain=x]",
        "mossholm:oak_log[grain=y]",
        "mossholm:oak_log[grain=z]",
    ]);
    // `z` removed without an alias: the default `y`, already named by id 2: an alias.
    let without = assign_block_ids(
        &content(&[Block {
            properties: &[("grain", &["y", "x"])],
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
                property: "grain".to_owned(),
                value: "z".to_owned()
            },
            HowResolved::SharedState
        ])
    );
    assert!(without.new_rows.is_empty());
    // With `value_aliases: { "grain": { "z": "x" } }`: to `x`, named by id 1.
    let aliased = assign_block_ids(
        &content(&[Block {
            properties: &[("grain", &["y", "x"])],
            value_aliases: &[("grain", "z", "x")],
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
        "mossholm:air",
        "mossholm:oak_log[grain=x]",
        "mossholm:oak_log[grain=y]",
        "mossholm:oak_log[grain=z]",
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
            Some("mossholm:air".to_owned()),
            Some("mossholm:oak_log[grain=x]".to_owned()),
            Some("mossholm:oak_log[grain=y]".to_owned()),
            Some("mossholm:oak_log[grain=z]".to_owned()),
        ]
    );
    assert!(back.resolutions.is_empty() && back.new_rows.is_empty());
}

#[test]
fn a_renamed_block_resolves_through_its_alias() {
    let table = rows(&[
        "mossholm:air",
        "mossholm:old_log[grain=x]",
        "mossholm:old_log[grain=y]",
    ]);
    let world = assign_block_ids(
        &content(&[Block {
            aliases: &["mossholm:old_log"],
            ..LOG_AXIS
        }]),
        &table,
    )
    .unwrap();
    assert_eq!(
        states(&world)[1].as_deref(),
        Some("mossholm:oak_log[grain=x]")
    );
    assert_eq!(world.registry.canonical(BlockId(1)), BlockId(1));
    assert_eq!(world.resolutions[0].how, [HowResolved::BlockAlias]);
    // Only `z` had no old row.
    let new: Vec<&str> = world.new_rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(new, ["mossholm:oak_log[grain=z]"]);
    assert!(world.placeholders.is_empty());
    // Without the alias: placeholders, keys kept.
    let gone = assign_block_ids(&content(&[LOG_AXIS]), &table).unwrap();
    assert_eq!(
        gone.placeholders,
        ["mossholm:old_log[grain=x]", "mossholm:old_log[grain=y]"]
    );
}

#[test]
fn a_property_the_block_lost_is_dropped_and_a_bad_key_refused() {
    let world = assign_block_ids(
        &content(&[plain("stone")]),
        &rows(&["mossholm:air", "mossholm:stone[polished=true]"]),
    )
    .unwrap();
    assert_eq!(states(&world)[1].as_deref(), Some("mossholm:stone"));
    assert_eq!(
        world.resolutions[0].how,
        [HowResolved::DroppedProperty("polished".to_owned())]
    );
    assert!(matches!(
        assign_block_ids(
            &content(&[plain("stone")]),
            &rows(&["mossholm:air", "mossholm:stone[x"])
        ),
        Err(BlockTableError::BadKey { id: 1, .. })
    ));
}

/// One random content: for each of three blocks, absent, plain, or with `grain` over a random
/// subset of four values (in a random order; fewer than two values is a plain block, as a
/// property needs two).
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
        .map(|values| [("grain", values.as_slice())])
        .collect();
    let blocks: Vec<Block<'_>> = spec
        .iter()
        .zip(NAMES)
        .zip(&properties)
        .filter_map(|(((kind, values), name), property)| match kind {
            0 => None,
            1 => Some(plain(name)),
            _ if values.len() < 2 => Some(plain(name)),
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

/// Step B1-4b: a world made when the base pack was `core` (its rows `core:air` at 0,
/// `core:stone`...) opens with the `mossholm` pack: the same ids, every row resolved through
/// the pack's `former_ids`, nothing appended, no placeholder.
#[test]
fn a_world_of_the_core_pack_keeps_its_ids_under_mossholm() {
    use crate::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};

    let content = crate::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES).unwrap();
    let old: Vec<String> = content
        .iter()
        .map(|(_, name, _, _)| name.replacen("mossholm:", "core:", 1))
        .collect();
    let keys: Vec<&str> = old.iter().map(String::as_str).collect();
    let world = assign_block_ids(&content, &rows(&keys)).unwrap();
    assert!(world.placeholders.is_empty(), "{:?}", world.placeholders);
    assert!(world.new_rows.is_empty());
    for (id, name) in content.ids().zip(&old) {
        assert_eq!(
            world.registry.name(id),
            Some(name.as_str()),
            "the row keeps its key"
        );
        assert_eq!(
            world.registry.state_key(id),
            content.state_key(id),
            "{name}"
        );
    }
    assert_eq!(world.registry.name(BlockId::AIR), Some("core:air"));
    assert!(
        world
            .resolutions
            .iter()
            .all(|r| r.how == [HowResolved::BlockAlias])
    );
}

/// Step B1-4b: a world's worldgen snapshot of the `core` era (`core:stone`...) and the renamed
/// pack's (`mossholm:stone`...) name the same blocks through the world's registry, so the
/// world still opens; a real change of a block still differs.
#[test]
fn a_core_era_worldgen_snapshot_equals_the_renamed_packs() {
    use crate::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};
    const CORE_WORLDGEN: &str = include_str!("../../../../../content/mossholm/worldgen.ron");

    let content = crate::load_core_pack(CORE_DIR, CORE_MANIFEST, CORE_BLOCK_FILES).unwrap();
    let keys: Vec<String> = content
        .iter()
        .map(|(_, name, _, _)| name.replacen("mossholm:", "core:", 1))
        .collect();
    let world = assign_block_ids(
        &content,
        &rows(&keys.iter().map(String::as_str).collect::<Vec<_>>()),
    )
    .unwrap();
    let pack = crate::load_worldgen(CORE_WORLDGEN, &content).unwrap();
    let old_text = CORE_WORLDGEN.replace("\"mossholm:", "\"core:");
    let old = crate::load_worldgen(&old_text, &world.registry).unwrap();
    assert_ne!(old, pack, "the names differ as written");
    assert_eq!(
        old.with_canonical_blocks(&world.registry),
        pack.with_canonical_blocks(&world.registry)
    );
    let mut changed = pack.clone();
    changed.default_block = "mossholm:dirt".to_owned();
    assert_ne!(
        old.with_canonical_blocks(&world.registry),
        changed.with_canonical_blocks(&world.registry)
    );
}

/// Review of T1 (ADR 0036): a world from before halves (its `mossholm:stone` and
/// `mossholm:oak_log[axis=y]` rows, no `part`) reopens with the same ids, every row resolved
/// exactly as written (`part=whole` is implicit, never a default filled in), the halves
/// appended after its rows.
#[test]
fn a_world_from_before_halves_keeps_its_ids_and_gains_them() {
    use crate::test_support::{CORE_DIR, CORE_MANIFEST};
    let content = crate::load_core_pack(
        CORE_DIR,
        CORE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "oak_log.ron",
                "(color: (1, 1, 1), components: [orientable(family: axis)])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap();
    let old = [
        "mossholm:air",
        "mossholm:stone",
        "mossholm:oak_log[axis=x]",
        "mossholm:oak_log[axis=y]",
        "mossholm:oak_log[axis=z]",
    ];
    let world = assign_block_ids(&content, &rows(&old)).unwrap();
    assert!(world.resolutions.is_empty(), "{:?}", world.resolutions);
    assert!(world.placeholders.is_empty());
    for (number, key) in old.iter().enumerate() {
        let id = BlockId(u16::try_from(number).unwrap());
        assert_eq!(world.registry.state_key(id).as_deref(), Some(*key));
    }
    // The halves: six for the stone, six per axis for the log, after the old rows.
    assert_eq!(world.new_rows.len(), 6 + 3 * 6);
    assert_eq!(world.registry.len(), old.len() + 6 + 3 * 6);
}
