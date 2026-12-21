//! What the server knows of the sky (ADR 0042, amendment of the open sky, step L5): which
//! columns of a chunk hold a **blocker**, a cell the sky cannot fall through (it hides its top
//! or its bottom face: a full opaque cube, a bottom or top half; not a thin connected post nor a
//! transparent block). A chunk's open mask is the columns with no blocker in any chunk above
//! it.

use crate::Cell;
use crate::chunk::columns::ColumnMask;
use crate::chunk::storage::{BlockId, ChunkStorage};
use crate::registry::BlockRegistry;
use crate::spatial::coords::{CHUNK_SIZE, LocalPos};
use crate::spatial::raycast::Face;

/// The faces a blocker hides at least one of.
const FALL: u8 = (1 << Face::PosY as u8) | (1 << Face::NegY as u8);

/// Whether `id` alone stops the sky's fall.
#[must_use]
pub fn is_sky_blocker(registry: &BlockRegistry, id: BlockId) -> bool {
    registry.occluded_faces(id) & FALL != 0
}

/// The columns of the chunk `blocks` (with its second layer `seconds`, mixed cells read
/// whole) that hold a blocker. A palette without a blocker answers at once.
#[must_use]
pub fn blocker_columns(
    blocks: &ChunkStorage,
    seconds: Option<&ChunkStorage>,
    registry: &BlockRegistry,
) -> ColumnMask {
    if seconds.is_none()
        && let Some(ids) = blocks.palette()
    {
        let blocking: Vec<bool> = ids.iter().map(|&id| is_sky_blocker(registry, id)).collect();
        if blocking.iter().all(|&blocks| !blocks) {
            return ColumnMask::EMPTY;
        }
        if blocking.iter().all(|&blocks| blocks) {
            return ColumnMask::FULL;
        }
    }
    let side = CHUNK_SIZE as u16;
    let mut columns = ColumnMask::EMPTY;
    for z in 0..side {
        for x in 0..side {
            let blocked = (0..side).any(|y| {
                LocalPos::new(x, y, z).is_some_and(|local| {
                    let cell = Cell {
                        first: blocks.get(local),
                        second: seconds.map_or(BlockId::AIR, |layer| layer.get(local)),
                    };
                    let hidden = if cell.is_mixed() {
                        registry.cell_occluded_faces(cell)
                    } else {
                        registry.occluded_faces(cell.first)
                    };
                    hidden & FALL != 0
                })
            });
            if blocked {
                columns.insert(x, z);
            }
        }
    }
    columns
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::{AIR_NAME, BlockDef, BlockFlags};

    fn registry() -> BlockRegistry {
        let def = |name: &str, flags: BlockFlags| BlockDef {
            name: name.to_owned(),
            flags,
            color: [0; 3],
        };
        BlockRegistry::new(vec![
            def(AIR_NAME, BlockFlags::default()),
            def("t:stone", BlockFlags::SOLID.union(BlockFlags::OPAQUE)),
            def("t:glass", BlockFlags::SOLID),
        ])
        .unwrap()
    }

    #[test]
    fn blockers_are_found_by_column() {
        let registry = registry();
        let (stone, glass) = (BlockId(1), BlockId(2));
        assert_eq!(
            blocker_columns(&ChunkStorage::default(), None, &registry),
            ColumnMask::EMPTY
        );
        assert_eq!(
            blocker_columns(&ChunkStorage::from_fn(|_| stone), None, &registry),
            ColumnMask::FULL
        );
        assert_eq!(
            blocker_columns(&ChunkStorage::from_fn(|_| glass), None, &registry),
            ColumnMask::EMPTY,
            "glass lets the sky through"
        );
        let one = ChunkStorage::from_fn(|local| {
            if (local.x(), local.y(), local.z()) == (3, 20, 5) {
                stone
            } else {
                glass
            }
        });
        let mut expected = ColumnMask::EMPTY;
        expected.insert(3, 5);
        assert_eq!(blocker_columns(&one, None, &registry), expected);
        // A blocker held only by the second layer counts.
        let seconds = ChunkStorage::from_fn(|local| {
            if (local.x(), local.y(), local.z()) == (7, 0, 9) {
                stone
            } else {
                BlockId::AIR
            }
        });
        let mut expected = ColumnMask::EMPTY;
        expected.insert(7, 9);
        assert_eq!(
            blocker_columns(&ChunkStorage::from_fn(|_| glass), Some(&seconds), &registry),
            expected
        );
    }
}
