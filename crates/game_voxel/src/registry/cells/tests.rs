//! Cells of two parts (ADR 0036 amendment): which pairs exist, in one form.

use proptest::prelude::*;

use super::*;
use crate::{
    AIR_NAME,
    registry::{BlockDef, BlockTypeDef, PropertyDef},
};

const SLAB_VALUES: [&str; 7] = ["bottom", "top", "double", "north", "south", "east", "west"];

/// Air, a stone, and two slabs (oak, stone) of every side.
fn registry() -> BlockRegistry {
    let slab = |name: &str| BlockTypeDef {
        name: name.to_owned(),
        properties: vec![PropertyDef {
            name: "half_cell".to_owned(),
            values: SLAB_VALUES.map(str::to_owned).to_vec(),
        }],
        default: vec![0],
        ..BlockTypeDef::default()
    };
    let plain = |name: &str| BlockTypeDef {
        name: name.to_owned(),
        ..BlockTypeDef::default()
    };
    let types = vec![
        plain(AIR_NAME),
        slab("mossholm:oak_slab"),
        plain("mossholm:stone"),
        slab("mossholm:stone_slab"),
    ];
    let defs = types
        .iter()
        .flat_map(|def| def.state_keys())
        .map(|name| BlockDef {
            flags: if name == AIR_NAME {
                BlockFlags::default()
            } else {
                BlockFlags::SOLID.union(BlockFlags::OPAQUE)
            },
            name,
            color: [0; 3],
        })
        .collect();
    BlockRegistry::with_types(defs, types).unwrap()
}

fn id(registry: &BlockRegistry, key: &str) -> BlockId {
    registry.id_of(key).unwrap_or_else(|| panic!("no {key}"))
}

#[test]
fn only_opposite_halves_of_two_slabs_make_a_mixed_cell() {
    let r = registry();
    let oak = |side: &str| id(&r, &format!("mossholm:oak_slab[half_cell={side}]"));
    let stone = |side: &str| id(&r, &format!("mossholm:stone_slab[half_cell={side}]"));
    let pair = |first, second| Cell { first, second };
    // Opposite halves of two slabs: a mixed cell, the low side first.
    assert_eq!(
        r.normalize_cell(oak("bottom"), stone("top")),
        Some(pair(oak("bottom"), stone("top")))
    );
    assert_eq!(
        r.normalize_cell(stone("top"), oak("bottom")),
        Some(pair(oak("bottom"), stone("top")))
    );
    assert_eq!(
        r.normalize_cell(stone("east"), oak("west")),
        Some(pair(oak("west"), stone("east")))
    );
    // Two halves of one slab: its double state.
    assert_eq!(
        r.normalize_cell(oak("north"), oak("south")),
        Some(Cell::single(oak("double")))
    );
    // A second part alone moves first; none at all is a single cell.
    assert_eq!(
        r.normalize_cell(BlockId::AIR, oak("top")),
        Some(Cell::single(oak("top")))
    );
    assert_eq!(
        r.normalize_cell(oak("top"), BlockId::AIR),
        Some(Cell::single(oak("top")))
    );
    // No other pair: perpendicular or same sides, a double, a full block, air with nothing.
    for (first, second) in [
        (oak("bottom"), stone("north")),
        (oak("bottom"), stone("bottom")),
        (oak("double"), stone("top")),
        (id(&r, "mossholm:stone"), stone("top")),
    ] {
        assert_eq!(
            r.normalize_cell(first, second),
            None,
            "{first:?} {second:?}"
        );
    }
}

proptest! {
    /// The form is one: normalizing a normalized cell gives it back, either order of a pair
    /// gives the same cell, and a mixed cell's parts are two halves on opposite sides.
    #[test]
    fn a_cell_has_one_form(a in 0_u16..24, b in 0_u16..24) {
        let r = registry();
        let (a, b) = (BlockId(a % u16::try_from(r.len()).unwrap()), BlockId(b % u16::try_from(r.len()).unwrap()));
        let forward = r.normalize_cell(a, b);
        prop_assert_eq!(forward, r.normalize_cell(b, a));
        if let Some(cell) = forward {
            prop_assert_eq!(r.normalize_cell(cell.first, cell.second), Some(cell));
            if cell.is_mixed() {
                let (one, other) = (r.half_cell_side(cell.first).unwrap(), r.half_cell_side(cell.second).unwrap());
                prop_assert_eq!(one, other.opposite());
                prop_assert!(!face_axis(one).1, "low side first");
                prop_assert_ne!(r.block_type(cell.first), r.block_type(cell.second));
            }
        }
    }
}
