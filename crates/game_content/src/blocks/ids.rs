//! The world's block ids (ADR 0009, ADR 0033): [`assign_block_ids`] turns the content's blocks
//! and the world's persisted name table into the registry the world runs with. Pure: the
//! server reads the table from the world database and stores the new rows.
//!
//! The table is a record, never rewritten: at every open each stored key is
//! interpreted by the current content. Its block name goes to a definition, else to a block
//! declaring it among its `aliases`, else to a named placeholder; each current property takes
//! the key's value (under a former name of `property_aliases` too, and through the block's
//! `value_aliases`), else its default; properties the key
//! has but the block no longer has are dropped. The first row (smallest id) to reach a state
//! is its canonical id; later ones are aliases (never placeable, so new edits never write
//! them). Every state no row reaches gets a new row, in content order. Indexes are `BTreeMap`s:
//! O(n log n) for n rows (a scan per row before).

use std::collections::{BTreeMap, BTreeSet};

use game_voxel::{
    AIR_NAME, BlockFlags, BlockId, BlockRegistry,
    registry::{
        BlockDef, BlockNameRow, BlockType, BlockTypeDef, PropertyAlias, PropertyId, RegistryError,
        RowState, StateKey, ValueAlias,
    },
};

/// Colour of a placeholder block (ADR 0009: magenta), for maps.
pub const UNKNOWN_BLOCK_COLOR: [u8; 3] = [255, 0, 255];

/// The registry of a world and what changed in its name table.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct WorldBlocks {
    /// Every row of the table, in id order: the content's definition for a known name, a
    /// placeholder for a name no pack defines anymore.
    pub registry: BlockRegistry,
    /// Rows to append to the table (names new to this world), in id order.
    pub new_rows: Vec<BlockNameRow>,
    /// Names of the table no pack defines: kept as placeholders ([`BlockFlags::UNKNOWN_BLOCK`],
    /// [`UNKNOWN_BLOCK_COLOR`], same name), so their blocks stay in the world untouched and
    /// come back when the pack does.
    pub placeholders: Vec<String>,
    /// The rows resolved otherwise than to exactly their own key, in id order: for
    /// the start-up report (a changed default or a value without its alias shows here).
    pub resolutions: Vec<Resolution>,
}

/// How one row of the table was resolved, when not to exactly its own key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Resolution {
    pub id: BlockId,
    /// The key the table stores.
    pub key: String,
    /// The canonical key of the state it resolves to.
    pub state: String,
    pub how: Vec<HowResolved>,
}

/// One step of a resolution.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum HowResolved {
    /// The key's block is an alias of the block that replaced it.
    BlockAlias,
    /// The key lacks this property (written before it existed): the default value.
    DefaultFilled(String),
    /// The key writes the property `to` under its former name `from`.
    PropertyAlias { from: String, to: String },
    /// The key's value of `property` was removed and declared as an alias of `to`.
    ValueAlias {
        property: String,
        from: String,
        to: String,
    },
    /// The key's value of `property` was removed without an alias: the default value (a
    /// warning: declare a `value_aliases` entry).
    ValueFallback { property: String, value: String },
    /// The key has a property its block no longer has: ignored.
    DroppedProperty(String),
    /// A smaller id already names this state: this row is an alias of it.
    SharedState,
}

/// Why a world's name table cannot be used. A table this code wrote never has these: they
/// mean a damaged or hand-edited database, which the server refuses rather than guess.
#[derive(Clone, PartialEq, Eq, Debug, thiserror::Error)]
pub enum BlockTableError {
    #[error(
        "world block table: row {index} has id {found}, expected {index} (ids start at 0 and \
         have no gap)"
    )]
    Gap { index: usize, found: u16 },
    #[error("world block table: id 0 is `{0}`, expected `{AIR_NAME}`")]
    FirstNotAir(String),
    #[error(
        "world block table: {needed} ids needed, a world has 65536 for its whole life (ids are \
         never reused)"
    )]
    Full { needed: usize },
    #[error("world block table: {0}")]
    Registry(#[from] RegistryError),
    /// A stored key that is not one (damaged or hand-edited database).
    #[error("world block table: row {id} holds {key:?}, which is no state key")]
    BadKey { id: u16, key: String },
}

/// The registry of a world whose persisted table is `table` (rows by id, as stored), for the
/// blocks of `content` (a registry built from the packs, whose order is the order new rows are
/// added in: pack load order, then name, then state index). See the module for the rules.
///
/// - An empty table (a new world) takes the content's ids as they are.
/// - An id is never reused nor its row rewritten; `mossholm:air` stays 0.
/// - Same inputs, same result (no `HashMap` order).
/// - An untyped content registry (`BlockRegistry::new`) matches keys exactly.
pub fn assign_block_ids(
    content: &BlockRegistry,
    table: &[BlockNameRow],
) -> Result<WorldBlocks, BlockTableError> {
    for (index, row) in table.iter().enumerate() {
        if usize::from(row.id.0) != index {
            return Err(BlockTableError::Gap {
                index,
                found: row.id.0,
            });
        }
    }
    if let Some(first) = table.first()
        && !game_voxel::registry::is_air_name(&first.name)
    {
        return Err(BlockTableError::FirstNotAir(first.name.clone()));
    }
    if content.type_count() == 0 {
        return assign_untyped(content, table);
    }
    let types = content.type_defs();
    let mut alias_of: BTreeMap<&str, BlockType> = BTreeMap::new();
    for (number, def) in (0..=u16::MAX).map(BlockType).zip(&types) {
        for alias in &def.aliases {
            // Loading the packs refuses an alias claimed twice, by one pack or by two.
            alias_of.entry(alias.as_str()).or_insert(number);
        }
    }
    let capacity = table.len().max(content.len());
    let mut defs = Vec::with_capacity(capacity);
    let mut rows: Vec<Option<RowState>> = Vec::with_capacity(capacity);
    let mut placeholders = Vec::new();
    let mut resolutions = Vec::new();
    let mut reached: BTreeSet<(u16, u16)> = BTreeSet::new();
    for row in table {
        let key = StateKey::parse(&row.name).map_err(|_| BlockTableError::BadKey {
            id: row.id.0,
            key: row.name.chars().take(48).collect(),
        })?;
        let found = match content.type_of(key.block()) {
            Some(block) => Some((block, false)),
            None => alias_of.get(key.block()).map(|block| (*block, true)),
        };
        let Some((block, via_alias)) = found else {
            placeholders.push(row.name.clone());
            defs.push(placeholder(&row.name));
            rows.push(None);
            continue;
        };
        let (content_id, mut how) = resolve(content, block, types.get(usize::from(block.0)), &key);
        if via_alias {
            how.insert(0, HowResolved::BlockAlias);
        }
        let Some(index) = content.state_index(content_id) else {
            // Every content id of a typed content registry has a state.
            placeholders.push(row.name.clone());
            defs.push(placeholder(&row.name));
            rows.push(None);
            continue;
        };
        let mut def = def_of(content, content_id, &row.name);
        if !reached.insert((block.0, index)) {
            how.push(HowResolved::SharedState);
            // An alias is never placed: new edits write canonical ids only.
            def.flags = BlockFlags(def.flags.0 & !BlockFlags::PLACEABLE.0);
        }
        let state = content.name(content_id).unwrap_or_default();
        if !how.is_empty() || state != row.name {
            resolutions.push(Resolution {
                id: row.id,
                key: row.name.clone(),
                state: state.to_owned(),
                how,
            });
        }
        defs.push(def);
        rows.push(Some(RowState { block, index }));
    }
    let mut new_rows = Vec::new();
    for content_id in content.ids() {
        let (Some(block), Some(index)) = (
            content.block_type(content_id),
            content.state_index(content_id),
        ) else {
            continue;
        };
        if !reached.insert((block.0, index)) {
            continue;
        }
        let Some(name) = content.name(content_id) else {
            continue;
        };
        let id = u16::try_from(defs.len()).map_err(|_| BlockTableError::Full {
            needed: defs.len() + 1,
        })?;
        new_rows.push(BlockNameRow {
            id: BlockId(id),
            name: name.to_owned(),
        });
        defs.push(def_of(content, content_id, name));
        rows.push(Some(RowState { block, index }));
    }
    Ok(WorldBlocks {
        // The content's block tags (ADR 0040): its types' `#` supports resolve through them.
        registry: BlockRegistry::with_states_and_tags(
            defs,
            types,
            content.tag_defs().to_vec(),
            rows,
        )?,
        new_rows,
        placeholders,
        resolutions,
    })
}

/// What a stored key says of one property its block has today.
pub(crate) struct ReadValue<'k> {
    /// The name the key writes it under, today's or a former one; `None`: it does not have it.
    pub(crate) written_as: Option<&'k str>,
    /// One of the property's values; `None`: its default is taken.
    pub(crate) value: Option<String>,
    pub(crate) how: Vec<HowResolved>,
}

/// Reads in `key` the property `name`, whose values are `values`, through the aliases of its block: the one
/// rule of what becomes of a stored value, for a world that opens as for the content report.
pub(crate) fn read_value<'k>(
    key: &'k StateKey,
    (name, values): (&str, &[String]),
    property_aliases: &[PropertyAlias],
    value_aliases: &[ValueAlias],
) -> ReadValue<'k> {
    let written = |wanted: &str| key.properties().iter().find(|(name, _)| name == wanted);
    // Its own name first: a former one beside it is a property the block no longer has.
    let (found, renamed) = match written(name) {
        Some(found) => (Some(found), false),
        None => {
            let mut former = property_aliases.iter().filter(|alias| alias.to == name);
            (former.find_map(|alias| written(&alias.from)), true)
        }
    };
    let Some((written_as, value)) = found else {
        return ReadValue {
            written_as: None,
            value: None,
            how: vec![HowResolved::DefaultFilled(name.to_owned())],
        };
    };
    let mut how = Vec::new();
    if renamed {
        how.push(HowResolved::PropertyAlias {
            from: written_as.clone(),
            to: name.to_owned(),
        });
    }
    let value = if values.contains(value) {
        Some(value.clone())
    } else if let Some(alias) = value_aliases
        .iter()
        .find(|alias| alias.property == name && alias.from == *value)
    {
        how.push(HowResolved::ValueAlias {
            property: name.to_owned(),
            from: value.clone(),
            to: alias.to.clone(),
        });
        Some(alias.to.clone())
    } else {
        how.push(HowResolved::ValueFallback {
            property: name.to_owned(),
            value: value.clone(),
        });
        None
    };
    ReadValue {
        written_as: Some(written_as),
        value,
        how,
    }
}

/// The content id of the state `key` resolves to within `block`, whose definition is `def`, and how.
fn resolve(
    content: &BlockRegistry,
    block: BlockType,
    def: Option<&BlockTypeDef>,
    key: &StateKey,
) -> (BlockId, Vec<HowResolved>) {
    let mut how = Vec::new();
    let Some(mut id) = content.default_state(block) else {
        return (BlockId::AIR, how);
    };
    let (property_aliases, value_aliases) = def.map_or((&[][..], &[][..]), |def| {
        (&def.property_aliases[..], &def.value_aliases[..])
    });
    let mut used: BTreeSet<&str> = BTreeSet::new();
    for (number, property) in content.properties(block).iter().enumerate() {
        let Ok(slot) = u8::try_from(number) else {
            break;
        };
        let read = read_value(
            key,
            (&property.name, &property.values),
            property_aliases,
            value_aliases,
        );
        used.extend(read.written_as);
        how.extend(read.how);
        let number = (read.value)
            .and_then(|target| property.values.iter().position(|value| *value == target));
        if let Some(number) = number.and_then(|number| u16::try_from(number).ok())
            && let Some(changed) = content.with_property(id, PropertyId(slot), number)
        {
            id = changed;
        }
    }
    for (name, _) in key.properties() {
        if !used.contains(name.as_str()) {
            how.push(HowResolved::DroppedProperty(name.clone()));
        }
    }
    (id, how)
}

/// The registry of an untyped content registry: keys matched exactly, new names appended in
/// content order, removed ones placeholders.
fn assign_untyped(
    content: &BlockRegistry,
    table: &[BlockNameRow],
) -> Result<WorldBlocks, BlockTableError> {
    let mut defs = Vec::with_capacity(table.len().max(content.len()));
    let mut placeholders = Vec::new();
    let stored: BTreeSet<&str> = table.iter().map(|row| row.name.as_str()).collect();
    for row in table {
        defs.push(match content.id_of(&row.name) {
            Some(id) => def_of(content, id, &row.name),
            None => {
                placeholders.push(row.name.clone());
                placeholder(&row.name)
            }
        });
    }
    let mut new_rows = Vec::new();
    for content_id in content.ids() {
        let Some(name) = content.name(content_id) else {
            continue;
        };
        if stored.contains(name) {
            continue;
        }
        let id = u16::try_from(defs.len()).map_err(|_| BlockTableError::Full {
            needed: defs.len() + 1,
        })?;
        new_rows.push(BlockNameRow {
            id: BlockId(id),
            name: name.to_owned(),
        });
        defs.push(def_of(content, content_id, name));
    }
    Ok(WorldBlocks {
        registry: BlockRegistry::new(defs)?,
        new_rows,
        placeholders,
        resolutions: Vec::new(),
    })
}

/// A named placeholder: a block no pack defines any more.
fn placeholder(name: &str) -> BlockDef {
    BlockDef {
        name: name.to_owned(),
        flags: BlockFlags::UNKNOWN_BLOCK,
        color: UNKNOWN_BLOCK_COLOR,
    }
}

/// The content's definition of `id`, under the world's key `name`.
fn def_of(content: &BlockRegistry, id: BlockId, name: &str) -> BlockDef {
    BlockDef {
        name: name.to_owned(),
        flags: content.flags(id),
        // Every id of `content` has a colour.
        color: content.color(id).unwrap_or(UNKNOWN_BLOCK_COLOR),
    }
}

#[cfg(test)]
mod resolution_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn def(name: &str, color: u8) -> BlockDef {
        BlockDef {
            name: name.to_owned(),
            flags: if name == AIR_NAME {
                BlockFlags::default()
            } else {
                BlockFlags::SOLID.union(BlockFlags::BREAKABLE)
            },
            color: [color; 3],
        }
    }

    /// A content registry of air then `names`, in that order.
    fn content(names: &[&str]) -> BlockRegistry {
        let mut defs = vec![def(AIR_NAME, 0)];
        defs.extend(
            names
                .iter()
                .enumerate()
                .map(|(i, name)| def(name, u8::try_from(i + 1).unwrap())),
        );
        BlockRegistry::new(defs).unwrap()
    }

    fn rows(names: &[&str]) -> Vec<BlockNameRow> {
        names
            .iter()
            .enumerate()
            .map(|(i, name)| BlockNameRow {
                id: BlockId(u16::try_from(i).unwrap()),
                name: (*name).to_owned(),
            })
            .collect()
    }

    /// The table after `assigned`: the old rows plus the new ones.
    fn table_after(old: &[BlockNameRow], assigned: &WorldBlocks) -> Vec<BlockNameRow> {
        old.iter().chain(&assigned.new_rows).cloned().collect()
    }

    #[test]
    fn a_new_world_takes_the_content_ids() {
        let content = content(&["mossholm:dirt", "mossholm:stone"]);
        let world = assign_block_ids(&content, &[]).unwrap();
        assert_eq!(world.registry, content);
        assert_eq!(
            world.new_rows,
            rows(&[AIR_NAME, "mossholm:dirt", "mossholm:stone"])
        );
        assert!(world.placeholders.is_empty());
    }

    #[test]
    fn an_added_block_goes_after_the_largest_id() {
        let table = rows(&[AIR_NAME, "mossholm:dirt", "mossholm:stone"]);
        // Sorted content order would put `mossholm:clay` at 1: the world keeps its ids.
        let world = assign_block_ids(
            &content(&["mossholm:clay", "mossholm:dirt", "mossholm:stone"]),
            &table,
        )
        .unwrap();
        assert_eq!(
            world.new_rows,
            [BlockNameRow {
                id: BlockId(3),
                name: "mossholm:clay".to_owned()
            }]
        );
        assert_eq!(world.registry.id_of("mossholm:dirt"), Some(BlockId(1)));
        assert_eq!(world.registry.id_of("mossholm:stone"), Some(BlockId(2)));
        assert_eq!(world.registry.id_of("mossholm:clay"), Some(BlockId(3)));
        // The definition follows the name, not the content's id.
        assert_eq!(world.registry.color(BlockId(3)), Some([1; 3]));
    }

    #[test]
    fn a_removed_block_keeps_its_id_as_a_named_placeholder() {
        let table = rows(&[AIR_NAME, "mossholm:dirt", "mossholm:stone"]);
        let world = assign_block_ids(&content(&["mossholm:stone"]), &table).unwrap();
        assert!(world.new_rows.is_empty());
        assert_eq!(world.placeholders, ["mossholm:dirt"]);
        let dirt = BlockId(1);
        assert_eq!(world.registry.name(dirt), Some("mossholm:dirt"));
        assert_eq!(world.registry.flags(dirt), BlockFlags::UNKNOWN_BLOCK);
        assert_eq!(world.registry.color(dirt), Some(UNKNOWN_BLOCK_COLOR));
        assert_eq!(world.registry.id_of("mossholm:stone"), Some(BlockId(2)));
        // The pack comes back: same id, its definition again.
        let back =
            assign_block_ids(&content(&["mossholm:dirt", "mossholm:stone"]), &table).unwrap();
        assert!(back.placeholders.is_empty() && back.new_rows.is_empty());
        assert!(back.registry.is(dirt, BlockFlags::BREAKABLE));
    }

    #[test]
    fn a_rename_is_a_removal_and_an_addition() {
        let table = rows(&[AIR_NAME, "mossholm:dirt", "mossholm:stone"]);
        let world =
            assign_block_ids(&content(&["mossholm:soil", "mossholm:stone"]), &table).unwrap();
        assert_eq!(world.placeholders, ["mossholm:dirt"]);
        assert_eq!(
            world.new_rows,
            [BlockNameRow {
                id: BlockId(3),
                name: "mossholm:soil".to_owned()
            }]
        );
        assert_eq!(world.registry.len(), 4);
    }

    #[test]
    fn a_bad_table_is_refused() {
        let content = content(&["mossholm:stone"]);
        let mut gap = rows(&[AIR_NAME, "mossholm:stone"]);
        gap[1].id = BlockId(2);
        assert_eq!(
            assign_block_ids(&content, &gap),
            Err(BlockTableError::Gap { index: 1, found: 2 })
        );
        assert_eq!(
            assign_block_ids(&content, &rows(&["mossholm:stone", AIR_NAME])),
            Err(BlockTableError::FirstNotAir("mossholm:stone".to_owned()))
        );
        assert_eq!(
            assign_block_ids(
                &content,
                &rows(&[AIR_NAME, "mossholm:stone", "mossholm:stone"])
            ),
            Err(BlockTableError::Registry(RegistryError::Duplicate(
                "mossholm:stone".to_owned()
            )))
        );
    }

    #[test]
    fn a_full_table_refuses_a_new_name() {
        let mut names = vec![AIR_NAME.to_owned()];
        names.extend((1..=65_535).map(|i| format!("old:b{i}")));
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let table = rows(&names);
        assert_eq!(
            assign_block_ids(&content(&["mossholm:new"]), &table),
            Err(BlockTableError::Full { needed: 65_537 })
        );
    }

    /// Names drawn from a small pool, so that runs share, drop and add names.
    fn name_set() -> impl Strategy<Value = Vec<String>> {
        prop::collection::btree_set(0..12u8, 0..8)
            .prop_map(|set| set.into_iter().map(|i| format!("mossholm:b{i}")).collect())
    }

    proptest! {
        /// A world opened again and again with changing content: an id once given keeps its
        /// name forever, ids are dense and never reused, air stays 0, the same inputs give the
        /// same table, and every name the content defines is in the registry with its flags.
        #[test]
        fn ids_are_stable_across_content_changes(runs in prop::collection::vec(name_set(), 1..6)) {
            let mut table: Vec<BlockNameRow> = Vec::new();
            for names in &runs {
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                let content = content(&names);
                let world = assign_block_ids(&content, &table).unwrap();
                prop_assert_eq!(&assign_block_ids(&content, &table).unwrap(), &world);
                let next = table_after(&table, &world);
                for (index, row) in next.iter().enumerate() {
                    prop_assert_eq!(usize::from(row.id.0), index);
                    prop_assert_eq!(world.registry.name(row.id), Some(row.name.as_str()));
                }
                // Old rows unchanged.
                prop_assert_eq!(&next[..table.len()], &table[..]);
                prop_assert_eq!(world.registry.id_of(AIR_NAME), Some(BlockId::AIR));
                for name in &names {
                    let id = world.registry.id_of(name).unwrap();
                    let content_id = content.id_of(name).unwrap();
                    prop_assert_eq!(world.registry.flags(id), content.flags(content_id));
                }
                for name in &world.placeholders {
                    prop_assert!(!names.contains(&name.as_str()));
                }
                table = next;
            }
        }
    }
}
