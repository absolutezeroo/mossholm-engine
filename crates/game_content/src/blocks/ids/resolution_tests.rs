//! A world's rows resolved by typed content, each pack edit of the report's table
//! (`reports/Block states B1.md`) worked on `mossholm:oak_log`, and a proptest over successive
//! random edits (ids never reused nor rewritten, an edit then its revert gives the original
//! resolution exactly).

use std::collections::BTreeMap;

use proptest::prelude::*;

use super::super::{BlockEntry, PropertyKind, build_engine_registry};
use super::*;
use crate::pack::parse_manifest;

/// A block of the engine pack: its properties (enum values, first = default), its block
/// aliases and value aliases.
#[derive(Clone, Copy)]
struct Block<'a> {
    name: &'a str,
    properties: &'a [(&'a str, &'a [&'a str])],
    aliases: &'a [&'a str],
    /// Former names of its properties, each with today's.
    property_aliases: &'a [(&'a str, &'a str)],
    value_aliases: &'a [(&'a str, &'a str, &'a str)],
}

const fn plain(name: &str) -> Block<'_> {
    Block {
        name,
        properties: &[],
        aliases: &[],
        property_aliases: &[],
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
                tags: Vec::new(),
                components: Vec::new(),
                permutations: Vec::new(),
                solid: block.name != "air",
                opaque: block.name != "air",
                breakable: block.name != "air",
                placeable: block.name != "air",
                item: crate::blocks::BlockItem::Made,
                mining: None,
                drops: None,
                render: crate::blocks::Render::Opaque,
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
                property_aliases: (block.property_aliases.iter())
                    .map(|(from, to)| ((*from).to_owned(), (*to).to_owned()))
                    .collect(),
                value_aliases,
            }
        })
        .collect();
    build_engine_registry(&manifest, &entries).unwrap()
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
    property_aliases: &[],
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

/// A property that changed name keeps the value of every stored state, one of its values gone included; a
/// former name beside today's own, or beside another former one, is dropped, and said to be.
#[test]
fn a_renamed_property_keeps_its_values() {
    let table = rows(&[
        "mossholm:air",
        "mossholm:oak_log[lean=x]",
        "mossholm:oak_log[lean=w]",
        "mossholm:oak_log[grain=z,lean=x]",
        "mossholm:oak_log[lean=x,tilt=z]",
    ]);
    let renamed = Block {
        property_aliases: &[("lean", "grain"), ("tilt", "grain")],
        value_aliases: &[("grain", "w", "y")],
        ..LOG_AXIS
    };
    let world = assign_block_ids(&content(&[renamed]), &table).unwrap();
    let found = states(&world);
    let found: Vec<&str> = found.iter().flatten().map(String::as_str).collect();
    assert_eq!(
        found,
        [
            "mossholm:air",
            "mossholm:oak_log[grain=x]",
            "mossholm:oak_log[grain=y]",
            "mossholm:oak_log[grain=z]",
            "mossholm:oak_log[grain=x]",
        ]
    );
    assert!(world.new_rows.is_empty(), "every state had a row");
    let from = |from: &str| HowResolved::PropertyAlias {
        from: from.to_owned(),
        to: "grain".to_owned(),
    };
    let how: Vec<&[HowResolved]> = world.resolutions.iter().map(|row| &row.how[..]).collect();
    assert_eq!(how[0], [from("lean")]);
    assert_eq!(
        how[1],
        [
            from("lean"),
            HowResolved::ValueAlias {
                property: "grain".to_owned(),
                from: "w".to_owned(),
                to: "y".to_owned(),
            }
        ]
    );
    assert_eq!(how[2], [HowResolved::DroppedProperty("lean".to_owned())]);
    assert_eq!(
        how[3],
        [
            from("lean"),
            HowResolved::DroppedProperty("tilt".to_owned()),
            HowResolved::SharedState,
        ]
    );
    // The old pack put back finds its own states again.
    let old = Block {
        properties: &[("lean", &["w", "x"])],
        ..LOG_AXIS
    };
    let back = assign_block_ids(&content(&[old]), &table).unwrap();
    assert_eq!(
        states(&back)[1].as_deref(),
        Some("mossholm:oak_log[lean=x]")
    );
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
                property_aliases: &[],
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

/// A pack holding the blocks the shipped `worldgen.ron` names, under the engine pack's
/// manifest (`former_ids: ["core"]`): the mechanism ADR 0039 keeps for the
/// engine pack's own blocks, on a pack of game-like blocks.
fn core_era_pack() -> (BlockRegistry, String) {
    use crate::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
    const SHIPPED: &str =
        include_str!("../../../../../content/mossholm_survival/world/worldgen.ron");
    // The terrain's blocks only: the features name species and salts, not blocks of the era.
    let worldgen = crate::test_support::worldgen_without_features(SHIPPED)
        // The era had no sea.
        .replace("    sea: Some((fluid: \"mossholm_survival:water\")),\n", "")
        .replace("\"mossholm_survival:", "\"mossholm:");
    let mut names: Vec<String> = worldgen
        .split("\"mossholm:")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(|name| format!("{name}.ron"))
        .collect();
    names.sort();
    names.dedup();
    let mut files: Vec<(&str, &str)> = vec![("air.ron", "(solid: false, color: (0, 0, 0))")];
    files.extend(
        names
            .iter()
            .map(|name| (name.as_str(), "(color: (1, 2, 3))")),
    );
    let registry = crate::blocks::load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap();
    (registry, worldgen)
}

/// A world made when the base pack was `core` (its rows `core:air` at 0,
/// `core:stone`...) opens with the `mossholm` pack: the same ids, every row resolved through
/// the pack's `former_ids`, nothing appended, no placeholder.
#[test]
fn a_world_of_the_core_pack_keeps_its_ids_under_mossholm() {
    let (content, _) = core_era_pack();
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

/// A world's worldgen snapshot of the `core` era (`core:stone`...) names its blocks
/// through the world's registry, so the world still opens.
#[test]
fn a_core_era_worldgen_snapshot_loads_through_the_worlds_registry() {
    let (content, worldgen) = core_era_pack();
    let keys: Vec<String> = content
        .iter()
        .map(|(_, name, _, _)| name.replacen("mossholm:", "core:", 1))
        .collect();
    let world = assign_block_ids(
        &content,
        &rows(&keys.iter().map(String::as_str).collect::<Vec<_>>()),
    )
    .unwrap();
    let pack = crate::worldgen::load_worldgen(&worldgen, &content).unwrap();
    // Block names alone: the land's fields are named by the pack, and no block.
    let (before, rest) = worldgen.split_once("    fields: {").unwrap();
    let (land, rest) = rest.split_once("    surface: [").unwrap();
    let (rules, rest) = rest.split_once("    climate: (").unwrap();
    let (shape, after) = rest.split_once("    biomes: [").unwrap();
    // Nor does the field a surface rule asks.
    let renamed = |text: &str| {
        text.replace("\"mossholm:", "\"core:")
            .replace("where: Some(\"core:", "where: Some(\"mossholm:")
    };
    let old_text = format!(
        "{}    fields: {{{land}    surface: [{}    climate: ({shape}    biomes: [{}",
        renamed(before),
        renamed(rules),
        renamed(after)
    );
    let old = crate::worldgen::load_worldgen(&old_text, &world.registry).unwrap();
    assert_ne!(old, pack, "the names differ as written");
    for (old, new) in [
        (&old.default_block, &pack.default_block),
        (&old.biomes[0].top, &pack.biomes[0].top),
        (&old.surface[0].top, &pack.surface[0].top),
    ] {
        assert_eq!(
            world.registry.resolve_name(old),
            world.registry.resolve_name(new)
        );
        assert!(world.registry.resolve_name(old).is_some(), "{old}");
    }
}
