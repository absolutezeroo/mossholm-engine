//! The shipped packs load, and still have every state a world may hold.

use game_voxel::registry::BlockNameRow;

use super::*;

/// Every state the shipped packs have had, one name a line, in the order of a new world's ids: the
/// names a saved world's table holds. A name never leaves this file, whatever happens to its block.
const STATES: &str = include_str!("shipped_states.txt");

/// A world saved with the listed states opens with each of them: a block taken out of the pack,
/// renamed without an `aliases` line, or that lost a property or a value, fails here, and so does
/// one whose ids come in another order. A block added to the pack asks for nothing: list its
/// states once a world may hold them (the test prints the lines to add, `--no-capture`).
#[test]
fn a_world_with_every_shipped_state_loses_none() {
    let content = crate::test_support::shipped_registry();
    let listed: Vec<&str> = STATES.lines().collect();
    let table: Vec<BlockNameRow> = (0..)
        .zip(&listed)
        .map(|(id, name)| BlockNameRow {
            id: BlockId(id),
            name: (*name).to_owned(),
        })
        .collect();
    let world = assign_block_ids(&content, &table).unwrap();
    assert!(
        world.placeholders.is_empty(),
        "no block of the pack has these names, and none claims them in its `aliases`: {:#?}",
        world.placeholders
    );
    let lost: Vec<_> = (world.resolutions.iter())
        .filter(|row| {
            row.how.iter().any(|how| {
                matches!(
                    how,
                    HowResolved::ValueFallback { .. } | HowResolved::DroppedProperty(_)
                )
            })
        })
        .collect();
    assert!(lost.is_empty(), "states turned into others: {lost:#?}");

    let names: Vec<&str> = content.iter().map(|(_, name, _, _)| name).collect();
    let still: Vec<&str> = (names.iter().copied())
        .filter(|name| listed.contains(name))
        .collect();
    let mut expected = listed.clone();
    expected.retain(|name| names.contains(name));
    assert_eq!(still, expected, "the order of the ids of a new world");
    for name in names.iter().filter(|name| !listed.contains(name)) {
        println!("{name}");
    }
}

#[test]
fn shipped_engine_pack_loads() {
    let r = crate::test_support::shipped_registry();
    // The shipped fence and walls (the owner's choices of 2026-12-19): stone walls join
    // each other whatever the stone, and full faces; the wood fence joins neither the
    // walls nor (by its group) anything but wood and full faces. A smooth wall in line.
    let id = |name: &str| r.id_of(name).unwrap();
    let (fence, wall, cobble_wall) = (
        id("mossholm_survival:oak_planks_fence"),
        id("mossholm_survival:stone_wall"),
        id("mossholm_survival:cobblestone_wall"),
    );
    let mask = |block: BlockId, north: BlockId, south: BlockId| {
        r.connection_mask(block, |face| match face {
            game_voxel::Face::NegZ => Some(game_voxel::Cell::single(north)),
            game_voxel::Face::PosZ => Some(game_voxel::Cell::single(south)),
            _ => Some(game_voxel::Cell::single(BlockId::AIR)),
        })
    };
    let stone = id("mossholm_survival:stone");
    assert_eq!(mask(wall, cobble_wall, stone), 0b0101);
    assert_eq!(mask(fence, wall, fence), 0b0100);
    assert_eq!(mask(fence, stone, BlockId::AIR), 0b0001);
    let straight = r.collision_at(
        wall,
        Some(game_voxel::shape::ShapeVariant::Connected(0b0101)),
    );
    assert_eq!(
        straight.boxes().len(),
        1,
        "a smooth wall in line: {straight:?}"
    );
    assert_eq!(r.flags(BlockId::AIR), BlockFlags::default());
    let bedrock = r.flags(r.id_of("mossholm_survival:bedrock").unwrap());
    assert!(bedrock.contains(BlockFlags::SOLID.union(BlockFlags::OPAQUE)));
    assert!(!bedrock.contains(BlockFlags::BREAKABLE) && !bedrock.contains(BlockFlags::PLACEABLE));
    let grass = r.id_of("mossholm_survival:grass_block").unwrap();
    assert!(r.is(grass, BlockFlags::BREAKABLE) && r.is(grass, BlockFlags::PLACEABLE));
    assert_eq!(r.color(grass), Some([115, 199, 84]));
    let log = |axis: &str| {
        r.id_of(&format!("mossholm_survival:oak_log[axis={axis}]"))
            .unwrap()
    };
    assert!(r.is(log("y"), BlockFlags::PLACEABLE));
    assert!(!r.is(log("x"), BlockFlags::PLACEABLE) && !r.is(log("z"), BlockFlags::PLACEABLE));
    // The shipped slab and stairs: their shapes, solid in every state.
    let slab = |half: &str| {
        r.id_of(&format!(
            "mossholm_survival:cobblestone_slab[half_cell={half}]"
        ))
        .unwrap()
    };
    assert!(!r.collision(slab("bottom")).is_full() && r.collision(slab("double")).is_full());
    // The four shipped slabs (owner's request of 2026-12-19): any two of different
    // materials share a cell as opposite halves (ADR 0036 amendment), one of each slab
    // completes its own double, and a slab's look turns with its vertical halves.
    let slabs = ["cobblestone", "stone", "oak_planks", "oak_log"];
    let half = |slab: &str, side: &str| {
        r.id_of(&format!("mossholm_survival:{slab}_slab[half_cell={side}]"))
            .unwrap()
    };
    for low in slabs {
        assert!(r.is(half(low, "bottom"), BlockFlags::PLACEABLE), "{low}");
        for high in slabs {
            let cell = r
                .normalize_cell(half(low, "bottom"), half(high, "top"))
                .unwrap();
            if low == high {
                assert_eq!(cell, game_voxel::Cell::single(half(low, "double")));
            } else {
                assert!(cell.is_mixed(), "{low} under {high}");
                assert!(r.cell_collision(cell).is_full(), "{low} under {high}");
            }
        }
    }
    let stairs = r
        .id_of("mossholm_survival:cobblestone_stairs[facing=north,half=bottom]")
        .unwrap();
    assert!(r.is(stairs, BlockFlags::PLACEABLE));
    assert_eq!(r.collision(stairs).boxes().len(), 2);
    assert!(
        r.ids()
            .filter(|&id| r.name(id).is_some_and(|name| name.contains("cobblestone_")))
            .all(|id| r.is(id, BlockFlags::SOLID))
    );
}
