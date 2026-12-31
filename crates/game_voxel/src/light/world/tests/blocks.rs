//! Light read through a registry: the blocks, the two layers and the fluids of the game's chunks.

use super::sky::check_with_sky;
use super::*;

/// The game's path (chunks and a registry, read a chunk at a time) gives exactly the light
/// of the same cells read one at a time.
#[test]
fn chunks_read_through_the_registry_light_as_their_cells() {
    use crate::BlockId;
    use crate::chunk::storage::ChunkStorage;
    use crate::registry::{AIR_NAME, BlockDef, BlockFlags, BlockRegistry, BlockTypeDef};
    let def = |name: &str, flags: BlockFlags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    };
    let typed = |name: &str, light: Vec<Emission>| BlockTypeDef {
        name: name.to_owned(),
        light,
        ..BlockTypeDef::default()
    };
    let registry = BlockRegistry::with_types(
        vec![
            def(AIR_NAME, BlockFlags::default()),
            def("t:stone", BlockFlags::SOLID.union(BlockFlags::OPAQUE)),
            def("t:lamp", BlockFlags::SOLID.union(BlockFlags::OPAQUE)),
        ],
        vec![
            typed(AIR_NAME, Vec::new()),
            typed("t:stone", Vec::new()),
            typed("t:lamp", vec![Emission::new(12, 3, 9).unwrap()]),
        ],
    )
    .unwrap();
    let (stone, lamp) = (BlockId(1), BlockId(2));
    struct Chunks(BTreeMap<ChunkPos, ChunkStorage>);
    impl ChunkSource for Chunks {
        fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
            self.0.get(&pos).map(|blocks| ChunkCells {
                blocks,
                seconds: None,
                fluids: None,
            })
        }
    }
    let mut chunks = Chunks(
        GRID.iter()
            .map(|&pos| (pos, ChunkStorage::default()))
            .collect(),
    );
    let set = |chunks: &mut Chunks, pos: BlockPos, id: BlockId| {
        let (chunk, local) = pos.split();
        chunks.0.get_mut(&chunk).unwrap().set(local, id);
    };
    set(&mut chunks, BlockPos::new(-1, 10, -1), lamp);
    for y in 0..32 {
        set(&mut chunks, BlockPos::new(2, y, -1), stone);
    }
    let cells = Cells(
        chunks
            .0
            .iter()
            .map(|(&pos, blocks)| {
                let cells = crate::spatial::coords::LocalPos::all()
                    .map(|local| {
                        light_cell(&registry, Cell::single(blocks.get(local)), BlockId::AIR)
                    })
                    .collect();
                (pos, cells)
            })
            .collect(),
    );
    let (mut by_chunks, mut by_cells) = (LightWorld::default(), LightWorld::default());
    let mut one_at_a_time = cells.clone();
    for pos in GRID {
        by_chunks.arrive(pos, ColumnMask::EMPTY, &chunks, &registry);
        by_cells.arrive_cells(pos, ColumnMask::EMPTY, &mut one_at_a_time);
    }
    assert_eq!(by_chunks, by_cells);
    assert_eq!(
        by_chunks.light(BlockPos::new(0, 10, -1)),
        Some([11, 2, 8, 0])
    );
    check(&by_chunks, &cells);
}

/// What a cell takes from block light is the most any of its parts and its fluid take, channel
/// by channel, whichever part is first (ADR 0042 amendment of 2026-12-23).
#[test]
fn a_cell_dampens_as_the_most_of_what_it_holds() {
    use crate::registry::{AIR_NAME, BlockDef, BlockFlags, BlockRegistry, BlockTypeDef};
    let names = [AIR_NAME, "t:red", "t:blue", "t:deep"];
    let dampens = [
        Vec::new(),
        vec![Dampening::new(3, 1, 0).unwrap()],
        vec![Dampening::new(0, 2, 5).unwrap()],
        vec![Dampening::new(4, 0, 1).unwrap()],
    ];
    let registry = BlockRegistry::with_types(
        names
            .iter()
            .map(|name| BlockDef {
                name: (*name).to_owned(),
                flags: BlockFlags::default(),
                color: [0; 3],
            })
            .collect(),
        names
            .iter()
            .zip(dampens)
            .map(|(name, dampens)| BlockTypeDef {
                name: (*name).to_owned(),
                dampens,
                ..BlockTypeDef::default()
            })
            .collect(),
    )
    .unwrap();
    let (red, blue, deep) = (BlockId(1), BlockId(2), BlockId(3));
    let taken = |first, second, fluid| {
        light_cell(&registry, Cell { first, second }, fluid)
            .dampens
            .channels()
    };
    assert_eq!(taken(BlockId::AIR, BlockId::AIR, BlockId::AIR), [0; 3]);
    assert_eq!(taken(red, blue, BlockId::AIR), [3, 2, 5]);
    assert_eq!(taken(blue, red, BlockId::AIR), [3, 2, 5]);
    assert_eq!(taken(red, BlockId::AIR, deep), [4, 1, 1]);
    assert_eq!(taken(BlockId::AIR, BlockId::AIR, deep), [4, 0, 1]);
}

/// Light through leaves read the game's way (review of T1): a type's `sky_cap` reaches the
/// engine through the registry and `light_cell`, in a paletted chunk, a uniform one and under
/// the open sky, as when the cells are read one at a time; a mixed cell takes its darker
/// part's cap, whichever part is first.
#[test]
fn leaves_read_through_the_registry_cap_the_sky() {
    use crate::BlockId;
    use crate::chunk::storage::ChunkStorage;
    use crate::registry::{AIR_NAME, BlockDef, BlockFlags, BlockRegistry, BlockTypeDef};
    let def = |name: &str, flags: BlockFlags| BlockDef {
        name: name.to_owned(),
        flags,
        color: [0; 3],
    };
    let typed = |name: &str, sky_cap: Option<u8>| BlockTypeDef {
        name: name.to_owned(),
        sky_cap,
        ..BlockTypeDef::default()
    };
    let registry = BlockRegistry::with_types(
        vec![
            def(AIR_NAME, BlockFlags::default()),
            def("t:leaves", BlockFlags::SOLID),
            def("t:glass", BlockFlags::SOLID),
        ],
        vec![
            typed(AIR_NAME, None),
            typed("t:leaves", Some(9)),
            typed("t:glass", None),
        ],
    )
    .unwrap();
    let (leaves, glass) = (BlockId(1), BlockId(2));
    // A mixed cell: the capped part shades it, first or second.
    for cell in [
        Cell {
            first: leaves,
            second: glass,
        },
        Cell {
            first: glass,
            second: leaves,
        },
    ] {
        assert_eq!(light_cell(&registry, cell, BlockId::AIR).sky_cap, 9);
    }
    assert_eq!(
        light_cell(&registry, Cell::single(glass), BlockId::AIR).sky_cap,
        MAX_LIGHT_LEVEL
    );
    struct Chunks(BTreeMap<ChunkPos, ChunkStorage>);
    impl ChunkSource for Chunks {
        fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
            self.0.get(&pos).map(|blocks| ChunkCells {
                blocks,
                seconds: None,
                fluids: None,
            })
        }
    }
    // A canopy at y 20 over three chunks; the fourth all leaves (uniform).
    let mut chunks = Chunks(
        GRID.iter()
            .map(|&pos| (pos, ChunkStorage::default()))
            .collect(),
    );
    for &pos in &GRID[..3] {
        let chunk = chunks.0.get_mut(&pos).unwrap();
        for local in crate::spatial::coords::LocalPos::all().filter(|l| l.y() == 20) {
            chunk.set(local, leaves);
        }
    }
    chunks.0.insert(GRID[3], ChunkStorage::Uniform(leaves));
    let cells = Cells(
        chunks
            .0
            .iter()
            .map(|(&pos, blocks)| {
                let cells = crate::spatial::coords::LocalPos::all()
                    .map(|local| {
                        light_cell(&registry, Cell::single(blocks.get(local)), BlockId::AIR)
                    })
                    .collect();
                (pos, cells)
            })
            .collect(),
    );
    let (mut by_chunks, mut by_cells) = (LightWorld::default(), LightWorld::default());
    let mut one_at_a_time = cells.clone();
    for pos in GRID {
        by_chunks.arrive(pos, ColumnMask::FULL, &chunks, &registry);
        by_cells.arrive_cells(pos, ColumnMask::FULL, &mut one_at_a_time);
    }
    assert_eq!(by_chunks, by_cells);
    let sky = |pos: BlockPos| by_chunks.light(pos).map(|light| light[3]);
    // Above the canopy, the open sky; in it, the cap; under it, one less.
    assert_eq!(sky(BlockPos::new(-5, 21, -5)), Some(15));
    assert_eq!(sky(BlockPos::new(-5, 20, -5)), Some(9));
    assert_eq!(sky(BlockPos::new(-5, 19, -5)), Some(8));
    // The uniform chunk of leaves: capped from its top down, without loss.
    assert_eq!(sky(BlockPos::new(5, 31, 5)), Some(9));
    assert_eq!(sky(BlockPos::new(5, 0, 5)), Some(9));
    let skies = GRID.iter().map(|&pos| (pos, ColumnMask::FULL)).collect();
    check_with_sky(&by_chunks, &cells, &skies);
}

/// The palette shortcut of `arrive` (review of L4b-2): a lamp held only by a mixed cell's
/// second part, and a lamp in a chunk stored directly (no palette), both light as their
/// cells read one at a time.
#[test]
fn a_lamp_in_a_second_layer_or_a_direct_chunk_is_found() {
    use crate::BlockId;
    use crate::chunk::storage::ChunkStorage;
    use crate::registry::{AIR_NAME, BlockDef, BlockFlags, BlockRegistry, BlockTypeDef};
    let def = |name: &str| BlockDef {
        name: name.to_owned(),
        flags: BlockFlags::SOLID.union(BlockFlags::OPAQUE),
        color: [0; 3],
    };
    let typed = |name: &str, light: Vec<Emission>| BlockTypeDef {
        name: name.to_owned(),
        light,
        ..BlockTypeDef::default()
    };
    let air = BlockDef {
        flags: BlockFlags::default(),
        ..def(AIR_NAME)
    };
    // Enough kinds of stone for a chunk past the paletted forms (more than 256 ids).
    let mut defs = vec![air, def("t:lamp")];
    let mut types = vec![
        typed(AIR_NAME, Vec::new()),
        typed("t:lamp", vec![Emission::new(9, 0, 4).unwrap()]),
    ];
    for i in 0..300 {
        defs.push(def(&format!("t:stone_{i}")));
        types.push(typed(&format!("t:stone_{i}"), Vec::new()));
    }
    let registry = BlockRegistry::with_types(defs, types).unwrap();
    let lamp = BlockId(1);
    struct Chunks(BTreeMap<ChunkPos, (ChunkStorage, Option<ChunkStorage>)>);
    impl ChunkSource for Chunks {
        fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
            self.0.get(&pos).map(|(blocks, seconds)| ChunkCells {
                blocks,
                seconds: seconds.as_ref(),
                fluids: None,
            })
        }
    }
    // Chunk (0, 0, 0): many stones at y 31 (a direct chunk), a lamp under them. Chunk
    // (-1, 0, 0): air, with a lamp only in the second layer.
    let direct = ChunkStorage::from_fn(|local| {
        if local.y() == 31 {
            BlockId(2 + u16::try_from(local.index() % 300).unwrap())
        } else if local.index() == 5 {
            lamp
        } else {
            BlockId::AIR
        }
    });
    assert!(direct.palette().is_none(), "the chunk is stored directly");
    let seconds = ChunkStorage::from_fn(|local| {
        if local.index() == 40 {
            lamp
        } else {
            BlockId::AIR
        }
    });
    let mut chunks = Chunks(BTreeMap::new());
    chunks.0.insert(ChunkPos::new(0, 0, 0), (direct, None));
    chunks.0.insert(
        ChunkPos::new(-1, 0, 0),
        (ChunkStorage::default(), Some(seconds)),
    );
    let mut cells = Cells(
        chunks
            .0
            .iter()
            .map(|(&pos, (blocks, seconds))| {
                let cells = crate::spatial::coords::LocalPos::all()
                    .map(|local| {
                        let cell = Cell {
                            first: blocks.get(local),
                            second: seconds.as_ref().map_or(BlockId::AIR, |s| s.get(local)),
                        };
                        light_cell(&registry, cell, BlockId::AIR)
                    })
                    .collect();
                (pos, cells)
            })
            .collect(),
    );
    let (mut by_chunks, mut by_cells) = (LightWorld::default(), LightWorld::default());
    for pos in [ChunkPos::new(0, 0, 0), ChunkPos::new(-1, 0, 0)] {
        by_chunks.arrive(pos, ColumnMask::EMPTY, &chunks, &registry);
        by_cells.arrive_cells(pos, ColumnMask::EMPTY, &mut cells);
    }
    assert_eq!(by_chunks, by_cells);
    assert!(
        by_chunks
            .light(BlockPos::new(6, 0, 0))
            .is_some_and(|l| l[0] == 8)
    );
    assert!(
        by_chunks
            .light(BlockPos::new(-23, 0, 1))
            .is_some_and(|l| l[0] == 8)
    );
}

/// ADR 0047: a fluid's light and sky cap count in its cell. A sea (a uniform fluid layer over
/// air) caps the open sky at its level everywhere; a glowing fluid in a paletted fluid layer
/// lights its neighbours; both read a chunk at a time give exactly the light of their cells
/// read one at a time.
#[test]
fn fluids_in_their_layer_light_and_cap_the_sky() {
    use crate::BlockId;
    use crate::chunk::storage::ChunkStorage;
    use crate::fluid::test_registry::{CAP, CAPPED, CUBE, GLOWING, PASSABLE, registry};
    let registry = registry();
    struct Chunks(BTreeMap<ChunkPos, (ChunkStorage, ChunkStorage)>);
    impl ChunkSource for Chunks {
        fn chunk(&self, pos: ChunkPos) -> Option<ChunkCells<'_>> {
            self.0.get(&pos).map(|(blocks, fluids)| ChunkCells {
                blocks,
                seconds: None,
                fluids: Some(fluids),
            })
        }
    }
    let sea = ChunkPos::new(0, 0, 0);
    let pool = ChunkPos::new(-1, 0, 0);
    let mut blocks = ChunkStorage::default();
    let mut fluids = ChunkStorage::default();
    let local = |x, y, z| crate::spatial::coords::LocalPos::new(x, y, z).unwrap();
    fluids.set(local(4, 10, 4), GLOWING);
    // A holder standing in the glowing fluid, and a wall beside it.
    blocks.set(local(5, 10, 4), PASSABLE);
    fluids.set(local(5, 10, 4), GLOWING);
    blocks.set(local(3, 10, 4), CUBE);
    let mut chunks = Chunks(BTreeMap::new());
    chunks.0.insert(
        sea,
        (ChunkStorage::default(), ChunkStorage::Uniform(CAPPED)),
    );
    chunks.0.insert(pool, (blocks, fluids));
    let mut cells = Cells(
        chunks
            .0
            .iter()
            .map(|(&pos, (blocks, fluids))| {
                let cells = crate::spatial::coords::LocalPos::all()
                    .map(|at| light_cell(&registry, Cell::single(blocks.get(at)), fluids.get(at)))
                    .collect();
                (pos, cells)
            })
            .collect(),
    );
    let (mut by_chunks, mut by_cells) = (LightWorld::default(), LightWorld::default());
    for pos in [sea, pool] {
        by_chunks.arrive(pos, ColumnMask::FULL, &chunks, &registry);
        by_cells.arrive_cells(pos, ColumnMask::FULL, &mut cells);
    }
    assert_eq!(by_chunks, by_cells);
    assert_eq!(
        by_chunks
            .light(BlockPos::new(7, 3, 7))
            .map(|light| light[3]),
        Some(CAP),
        "the sea caps the sky"
    );
    assert_eq!(
        by_chunks
            .light(BlockPos::new(-28, 10, 4))
            .map(|light| light[0]),
        Some(15),
        "the glowing fluid emits"
    );
    assert_eq!(
        by_chunks
            .light(BlockPos::new(-26, 10, 4))
            .map(|light| light[0]),
        Some(14),
        "and lights its neighbours"
    );
    assert_eq!(
        light_cell(&registry, Cell::single(BlockId::AIR), CAPPED).occludes,
        0,
        "a fluid hides no face"
    );
}
