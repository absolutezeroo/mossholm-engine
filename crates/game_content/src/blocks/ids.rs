//! The world's block ids (ADR 0009): [`assign_block_ids`] turns the content's blocks and the
//! world's persisted name table into the registry the world runs with. Pure: the server reads
//! the table from the world database and stores the new rows.

use game_voxel::{
    AIR_NAME, BlockDef, BlockFlags, BlockId, BlockNameRow, BlockRegistry, RegistryError,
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
}

/// The registry of a world whose persisted table is `table` (rows by id, as stored), for the
/// blocks of `content` (a registry built from the packs, whose order is the order new names
/// are added in: pack load order, then name).
///
/// - An empty table (a new world) takes the content's ids as they are.
/// - A known name keeps its id; a name new to the world gets the next id after the largest;
///   a name the content no longer defines keeps its id as a named placeholder. An id is never
///   reused, so a rename is a removal plus an addition, and `core:air` stays 0.
/// - Same inputs, same result (no `HashMap` order).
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
        && first.name != AIR_NAME
    {
        return Err(BlockTableError::FirstNotAir(first.name.clone()));
    }
    let mut defs = Vec::with_capacity(table.len().max(content.len()));
    let mut placeholders = Vec::new();
    for row in table {
        defs.push(match content.id_of(&row.name) {
            Some(id) => def_of(content, id, &row.name),
            None => {
                placeholders.push(row.name.clone());
                BlockDef {
                    name: row.name.clone(),
                    flags: BlockFlags::UNKNOWN_BLOCK,
                    color: UNKNOWN_BLOCK_COLOR,
                }
            }
        });
    }
    let mut new_rows = Vec::new();
    for index in 0..content.len() {
        let Ok(content_id) = u16::try_from(index).map(BlockId) else {
            break;
        };
        let Some(name) = content.name(content_id) else {
            continue;
        };
        if table.iter().any(|row| row.name == name) {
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
    // The content's types (step B1-3): a key the content defines names one of its states, a
    // removed one is a placeholder. An untyped content registry gives an untyped one.
    let registry = if content.type_count() == 0 {
        BlockRegistry::new(defs)?
    } else {
        BlockRegistry::with_types(defs, content.type_defs())?
    };
    Ok(WorldBlocks {
        registry,
        new_rows,
        placeholders,
    })
}

/// The content's definition of `id`, under the world's id.
fn def_of(content: &BlockRegistry, id: BlockId, name: &str) -> BlockDef {
    BlockDef {
        name: name.to_owned(),
        flags: content.flags(id),
        // Every id of `content` has a colour.
        color: content.color(id).unwrap_or(UNKNOWN_BLOCK_COLOR),
    }
}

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
        let content = content(&["core:dirt", "core:stone"]);
        let world = assign_block_ids(&content, &[]).unwrap();
        assert_eq!(world.registry, content);
        assert_eq!(world.new_rows, rows(&[AIR_NAME, "core:dirt", "core:stone"]));
        assert!(world.placeholders.is_empty());
    }

    #[test]
    fn an_added_block_goes_after_the_largest_id() {
        let table = rows(&[AIR_NAME, "core:dirt", "core:stone"]);
        // Sorted content order would put `core:clay` at 1: the world keeps its ids.
        let world =
            assign_block_ids(&content(&["core:clay", "core:dirt", "core:stone"]), &table).unwrap();
        assert_eq!(
            world.new_rows,
            [BlockNameRow {
                id: BlockId(3),
                name: "core:clay".to_owned()
            }]
        );
        assert_eq!(world.registry.id_of("core:dirt"), Some(BlockId(1)));
        assert_eq!(world.registry.id_of("core:stone"), Some(BlockId(2)));
        assert_eq!(world.registry.id_of("core:clay"), Some(BlockId(3)));
        // The definition follows the name, not the content's id.
        assert_eq!(world.registry.color(BlockId(3)), Some([1; 3]));
    }

    #[test]
    fn a_removed_block_keeps_its_id_as_a_named_placeholder() {
        let table = rows(&[AIR_NAME, "core:dirt", "core:stone"]);
        let world = assign_block_ids(&content(&["core:stone"]), &table).unwrap();
        assert!(world.new_rows.is_empty());
        assert_eq!(world.placeholders, ["core:dirt"]);
        let dirt = BlockId(1);
        assert_eq!(world.registry.name(dirt), Some("core:dirt"));
        assert_eq!(world.registry.flags(dirt), BlockFlags::UNKNOWN_BLOCK);
        assert_eq!(world.registry.color(dirt), Some(UNKNOWN_BLOCK_COLOR));
        assert_eq!(world.registry.id_of("core:stone"), Some(BlockId(2)));
        // The pack comes back: same id, its definition again.
        let back = assign_block_ids(&content(&["core:dirt", "core:stone"]), &table).unwrap();
        assert!(back.placeholders.is_empty() && back.new_rows.is_empty());
        assert!(back.registry.is(dirt, BlockFlags::BREAKABLE));
    }

    #[test]
    fn a_rename_is_a_removal_and_an_addition() {
        let table = rows(&[AIR_NAME, "core:dirt", "core:stone"]);
        let world = assign_block_ids(&content(&["core:soil", "core:stone"]), &table).unwrap();
        assert_eq!(world.placeholders, ["core:dirt"]);
        assert_eq!(
            world.new_rows,
            [BlockNameRow {
                id: BlockId(3),
                name: "core:soil".to_owned()
            }]
        );
        assert_eq!(world.registry.len(), 4);
    }

    #[test]
    fn a_bad_table_is_refused() {
        let content = content(&["core:stone"]);
        let mut gap = rows(&[AIR_NAME, "core:stone"]);
        gap[1].id = BlockId(2);
        assert_eq!(
            assign_block_ids(&content, &gap),
            Err(BlockTableError::Gap { index: 1, found: 2 })
        );
        assert_eq!(
            assign_block_ids(&content, &rows(&["core:stone", AIR_NAME])),
            Err(BlockTableError::FirstNotAir("core:stone".to_owned()))
        );
        assert_eq!(
            assign_block_ids(&content, &rows(&[AIR_NAME, "core:stone", "core:stone"])),
            Err(BlockTableError::Registry(RegistryError::Duplicate(
                "core:stone".to_owned()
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
            assign_block_ids(&content(&["core:new"]), &table),
            Err(BlockTableError::Full { needed: 65_537 })
        );
    }

    /// Names drawn from a small pool, so that runs share, drop and add names.
    fn name_set() -> impl Strategy<Value = Vec<String>> {
        prop::collection::btree_set(0..12u8, 0..8)
            .prop_map(|set| set.into_iter().map(|i| format!("core:b{i}")).collect())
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
