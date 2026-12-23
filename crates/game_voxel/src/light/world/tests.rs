use std::collections::BTreeMap;

use proptest::prelude::*;

use super::*;
use crate::chunk::columns::ColumnMask;
use crate::light::{Dampening, Emission, LightRegion, flood_light};
use crate::shape::ALL_FACES;

/// Chunks of cells, the blocks a client holds; a chunk not in the map is not loaded.
#[derive(Clone, Default)]
struct Cells(BTreeMap<ChunkPos, Vec<LightCell>>);

impl CellSource for Cells {
    fn cell(&mut self, pos: BlockPos) -> Option<LightCell> {
        self.at(pos)
    }
}

impl Cells {
    fn at(&self, pos: BlockPos) -> Option<LightCell> {
        let (chunk, local) = pos.split();
        self.0.get(&chunk)?.get(local.index()).copied()
    }

    fn set(&mut self, pos: BlockPos, cell: LightCell) -> Option<LightCell> {
        let (chunk, local) = pos.split();
        let slot = self.0.get_mut(&chunk)?.get_mut(local.index())?;
        Some(std::mem::replace(slot, cell))
    }
}

/// The chunks every test world is made of: two by two, one high, across the origin.
const GRID: [ChunkPos; 4] = [
    ChunkPos::new(-1, 0, -1),
    ChunkPos::new(0, 0, -1),
    ChunkPos::new(-1, 0, 0),
    ChunkPos::new(0, 0, 0),
];

/// The oracle: `flood_light` over the grid's box, a chunk not loaded blocking.
fn expected(cells: &Cells) -> BTreeMap<BlockPos, Light> {
    let (min, size) = (-32, [64_usize, 32, 64]);
    let mut all = Vec::with_capacity(64 * 32 * 64);
    let mut positions = Vec::with_capacity(64 * 32 * 64);
    for y in 0..32 {
        for z in min..min + 64 {
            for x in min..min + 64 {
                let pos = BlockPos::new(x, y, z);
                all.push(cells.at(pos).unwrap_or(LightCell::BLOCKING));
                positions.push(pos);
            }
        }
    }
    let region = LightRegion::new(size, all, vec![false; 64 * 64]).unwrap();
    positions.into_iter().zip(flood_light(&region)).collect()
}

/// The engine's light equals the oracle on every cell of a loaded chunk, and it holds
/// exactly the loaded chunks.
fn check(world: &LightWorld, cells: &Cells) {
    assert_eq!(world.len(), cells.0.len());
    let expected = expected(cells);
    for (pos, light) in expected {
        if cells.at(pos).is_some() {
            assert_eq!(world.light(pos), Some(light), "at {pos:?}");
        }
    }
}

fn lamp(red: u8, green: u8, blue: u8) -> LightCell {
    LightCell {
        occludes: 0,
        emission: Emission::new(red, green, blue).unwrap(),
        ..LightCell::CLEAR
    }
}

/// Leaves (ADR 0042 amendment of 2026-12-20): occluding nothing, the sky entering them capped.
fn leaf(cap: u8) -> LightCell {
    LightCell {
        sky_cap: cap,
        ..LightCell::CLEAR
    }
}

/// A cell taking up to 7 levels of block light per channel, by the bits of `state`.
fn pane(state: u64) -> LightCell {
    let level = |shift: u32| (state >> shift) as u8 & 7;
    LightCell {
        dampens: Dampening::new(level(8), level(11), level(14)).unwrap(),
        ..LightCell::CLEAR
    }
}

fn empty_chunk() -> Vec<LightCell> {
    vec![LightCell::CLEAR; CHUNK_VOLUME]
}

/// A world of the four chunks of air, every one arrived.
fn open_world() -> (LightWorld, Cells) {
    let mut cells = Cells::default();
    let mut world = LightWorld::default();
    for pos in GRID {
        cells.0.insert(pos, empty_chunk());
        world.arrive_cells(pos, ColumnMask::EMPTY, &mut cells);
    }
    (world, cells)
}

/// The audit's F06-B: two lamps lighting the same cells across a chunk border; the one on the
/// border goes out, and the light left is the other's, everywhere.
#[test]
fn a_lamp_going_out_on_a_border_leaves_the_others_light() {
    let (mut world, mut cells) = open_world();
    for (pos, cell) in [
        (BlockPos::new(-1, 10, 5), lamp(15, 0, 0)),
        (BlockPos::new(6, 10, 5), lamp(10, 10, 0)),
    ] {
        let old = cells.set(pos, cell).unwrap();
        world.change_cells(pos, old, &mut cells);
    }
    check(&world, &cells);
    let old = cells
        .set(BlockPos::new(-1, 10, 5), LightCell::CLEAR)
        .unwrap();
    world.change_cells(BlockPos::new(-1, 10, 5), old, &mut cells);
    check(&world, &cells);
    // The other lamp's (10, 10, 0) seven cells away.
    assert_eq!(world.light(BlockPos::new(-1, 10, 5)), Some([3, 3, 0, 0]));
}

/// A wall placed across the light, on the border, then broken: the light comes back.
#[test]
fn a_wall_cuts_light_across_a_border_and_breaking_it_lets_it_back() {
    let (mut world, mut cells) = open_world();
    let lamp_at = BlockPos::new(-3, 10, 3);
    let old = cells.set(lamp_at, lamp(15, 15, 15)).unwrap();
    world.change_cells(lamp_at, old, &mut cells);
    let lit = world.light(BlockPos::new(2, 10, 3));
    for z in -32..32 {
        for y in 0..32 {
            let wall = BlockPos::new(0, y, z);
            let old = cells.set(wall, LightCell::BLOCKING).unwrap();
            world.change_cells(wall, old, &mut cells);
        }
    }
    check(&world, &cells);
    assert_eq!(world.light(BlockPos::new(2, 10, 3)), Some([0; 4]));
    let hole = BlockPos::new(0, 10, 3);
    let old = cells.set(hole, LightCell::CLEAR).unwrap();
    world.change_cells(hole, old, &mut cells);
    check(&world, &cells);
    assert_eq!(world.light(BlockPos::new(2, 10, 3)), lit);
}

/// A chunk leaves and comes back without its lamp: no light of the old lamp is left in its
/// neighbours (cleared when it left), and what it lit from outside comes back.
#[test]
fn a_chunk_that_leaves_takes_its_light_away() {
    let (mut world, mut cells) = open_world();
    let lamp_at = BlockPos::new(1, 10, 1);
    let old = cells.set(lamp_at, lamp(15, 15, 15)).unwrap();
    world.change_cells(lamp_at, old, &mut cells);
    assert_eq!(world.light(BlockPos::new(-2, 10, 1)), Some([12, 12, 12, 0]));
    let chunk = ChunkPos::new(0, 0, 0);
    world.leave_cells(chunk, &mut cells);
    cells.0.remove(&chunk);
    check(&world, &cells);
    assert_eq!(world.light(BlockPos::new(-2, 10, 1)), Some([0; 4]));
    cells.0.insert(chunk, empty_chunk());
    world.arrive_cells(chunk, ColumnMask::EMPTY, &mut cells);
    check(&world, &cells);
}

/// A dark chunk and an evenly lit one keep a single level per channel.
#[test]
fn even_light_is_kept_as_one_level() {
    let (world, _) = open_world();
    for pos in GRID {
        assert_eq!(world.chunk(pos).unwrap().heap_bytes(), 0);
    }
}

/// An opaque lamp lights its neighbours in another chunk; covered by a wall, its light stops.
#[test]
fn an_opaque_lamp_lights_across_a_border() {
    let (mut world, mut cells) = open_world();
    let glowing = LightCell {
        occludes: ALL_FACES,
        emission: Emission::new(9, 0, 9).unwrap(),
        ..LightCell::CLEAR
    };
    let at = BlockPos::new(-1, 4, -1);
    let old = cells.set(at, glowing).unwrap();
    world.change_cells(at, old, &mut cells);
    assert_eq!(world.light(BlockPos::new(0, 4, -1)), Some([8, 0, 8, 0]));
    check(&world, &cells);
}

/// A generated chunk: mostly air, walls, slabs and lamps by `seed`.
fn random_chunk(seed: u64) -> Vec<LightCell> {
    let mut state = seed | 1;
    (0..CHUNK_VOLUME)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            match state % 64 {
                0..=7 => LightCell::BLOCKING,
                8 => LightCell {
                    occludes: (state >> 8) as u8 & ALL_FACES,
                    emission: Emission::NONE,
                    ..LightCell::CLEAR
                },
                9 => lamp(
                    (state >> 8) as u8 & 15,
                    (state >> 12) as u8 & 15,
                    (state >> 16) as u8 & 15,
                ),
                10..=11 => leaf(1 + ((state >> 8) % 14) as u8),
                12..=14 => pane(state),
                _ => LightCell::CLEAR,
            }
        })
        .collect()
}

#[derive(Clone, Debug)]
enum Event {
    Arrive(usize, u64),
    Leave(usize),
    Change([i32; 3], u8),
}

fn arbitrary_event() -> impl Strategy<Value = Event> {
    prop_oneof![
        3 => (0..4_usize, any::<u64>()).prop_map(|(chunk, seed)| Event::Arrive(chunk, seed)),
        1 => (0..4_usize).prop_map(Event::Leave),
        4 => ((-32..32_i32, 0..32_i32, -32..32_i32), 0..5_u8)
            .prop_map(|((x, y, z), kind)| Event::Change([x, y, z], kind)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// After any arrivals, changes and departures, in any order, every loaded cell's light is
    /// the oracle's over the loaded chunks.
    #[test]
    fn the_engine_always_equals_the_oracle(events in prop::collection::vec(arbitrary_event(), 1..10)) {
        let mut cells = Cells::default();
        let mut world = LightWorld::default();
        for event in events {
            match event {
                Event::Arrive(index, seed) => {
                    let pos = GRID[index];
                    if let std::collections::btree_map::Entry::Vacant(slot) = cells.0.entry(pos) {
                        slot.insert(random_chunk(seed));
                        world.arrive_cells(pos, ColumnMask::EMPTY, &mut cells);
                    }
                }
                Event::Leave(index) => {
                    let pos = GRID[index];
                    world.leave_cells(pos, &mut cells);
                    cells.0.remove(&pos);
                }
                Event::Change([x, y, z], kind) => {
                    let pos = BlockPos::new(x, y, z);
                    let cell = match kind {
                        0 => LightCell::CLEAR,
                        1 => LightCell::BLOCKING,
                        2 => lamp(14, 7, 3),
                        3 => pane(0b010_111_001 << 8),
                        _ => lamp(0, 12, 15),
                    };
                    if let Some(old) = cells.set(pos, cell) {
                        world.change_cells(pos, old, &mut cells);
                    }
                }
            }
            check(&world, &cells);
        }
    }
}

/// The meshes to rebuild are those reading a cell whose light changed: a dim lamp in the
/// middle of a chunk only its own; a bright one by a face also the chunk across it; a change
/// that lights nothing, none.
#[test]
fn the_changed_meshes_are_those_reading_a_changed_cell() {
    let (mut world, mut cells) = open_world();
    world.take_changed();
    let middle = BlockPos::new(16, 16, 16);
    let old = cells.set(middle, lamp(5, 0, 0)).unwrap();
    world.change_cells(middle, old, &mut cells);
    assert_eq!(
        world.take_changed().into_iter().collect::<Vec<_>>(),
        [ChunkPos::new(0, 0, 0)]
    );
    let dark = BlockPos::new(-20, 20, -20);
    let old = cells.set(dark, LightCell::BLOCKING).unwrap();
    world.change_cells(dark, old, &mut cells);
    assert!(world.take_changed().is_empty(), "no light changed");
    let by_face = BlockPos::new(1, 16, 16);
    let old = cells.set(by_face, lamp(15, 15, 15)).unwrap();
    world.change_cells(by_face, old, &mut cells);
    let changed = world.take_changed();
    assert!(changed.contains(&ChunkPos::new(0, 0, 0)));
    assert!(
        changed.contains(&ChunkPos::new(-1, 0, 0)),
        "it lights the border cells"
    );
}

/// The game's path (chunks and a registry, read a chunk at a time) gives exactly the light
/// of the same cells read one at a time.
#[test]
fn chunks_read_through_the_registry_light_as_their_cells() {
    use crate::chunk::storage::{BlockId, ChunkStorage};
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
    use crate::chunk::storage::{BlockId, ChunkStorage};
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
    use crate::chunk::storage::{BlockId, ChunkStorage};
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

/// A change that changes nothing for light (stone for stone, the same block again) marks no
/// mesh to rebuild.
#[test]
fn a_change_light_cannot_see_rebuilds_nothing() {
    let (mut world, mut cells) = open_world();
    let at = BlockPos::new(3, 3, 3);
    let old = cells.set(at, lamp(9, 9, 9)).unwrap();
    world.change_cells(at, old, &mut cells);
    world.take_changed();
    let same = cells.set(at, lamp(9, 9, 9)).unwrap();
    world.change_cells(at, same, &mut cells);
    assert!(world.take_changed().is_empty());
    check(&world, &cells);
}

/// The chunks of the sky tests: two by two across the origin, two high.
const STACKS: [ChunkPos; 8] = [
    ChunkPos::new(-1, 0, -1),
    ChunkPos::new(0, 0, -1),
    ChunkPos::new(-1, 0, 0),
    ChunkPos::new(0, 0, 0),
    ChunkPos::new(-1, 1, -1),
    ChunkPos::new(0, 1, -1),
    ChunkPos::new(-1, 1, 0),
    ChunkPos::new(0, 1, 0),
];

/// The oracle with the sky (step L5): `flood_light` over the stacks' box, the sky entering the
/// top cells of each loaded chunk with no loaded chunk above, in the columns its mask opens.
fn expected_with_sky(
    cells: &Cells,
    skies: &BTreeMap<ChunkPos, ColumnMask>,
) -> BTreeMap<BlockPos, Light> {
    let mut all = Vec::with_capacity(64 * 64 * 64);
    let mut sources = Vec::with_capacity(64 * 64 * 64);
    let mut positions = Vec::with_capacity(64 * 64 * 64);
    for y in 0..64 {
        for z in -32..32 {
            for x in -32..32 {
                let pos = BlockPos::new(x, y, z);
                all.push(cells.at(pos).unwrap_or(LightCell::BLOCKING));
                let (chunk, local) = pos.split();
                let top = local.y() == 31
                    && cells.0.contains_key(&chunk)
                    && !cells.0.contains_key(&chunk.offset(0, 1, 0))
                    && skies
                        .get(&chunk)
                        .is_some_and(|mask| mask.contains(local.x(), local.z()));
                sources.push(top);
                positions.push(pos);
            }
        }
    }
    let region = LightRegion::new([64, 64, 64], all, vec![false; 64 * 64])
        .unwrap()
        .with_sky_sources(sources)
        .unwrap();
    positions.into_iter().zip(flood_light(&region)).collect()
}

fn check_with_sky(world: &LightWorld, cells: &Cells, skies: &BTreeMap<ChunkPos, ColumnMask>) {
    assert_eq!(world.len(), cells.0.len());
    for (pos, light) in expected_with_sky(cells, skies) {
        if cells.at(pos).is_some() {
            assert_eq!(world.light(pos), Some(light), "at {pos:?}");
        }
    }
}

/// The sky falls down an open stack without loss; a roof darkens what is under it but for the
/// light that comes round its edge; the chunk above leaving gives the stack top back to the
/// chunk below, its own mask deciding.
#[test]
fn the_sky_falls_through_a_stack_and_a_roof_shades_it() {
    let mut cells = Cells::default();
    let mut skies = BTreeMap::new();
    let mut world = LightWorld::default();
    for pos in STACKS {
        cells.0.insert(pos, empty_chunk());
        skies.insert(pos, ColumnMask::FULL);
        world.arrive_cells(pos, ColumnMask::FULL, &mut cells);
    }
    check_with_sky(&world, &cells, &skies);
    assert_eq!(world.light(BlockPos::new(5, 0, 5)).map(|l| l[3]), Some(15));
    // A roof over (0..4) × (0..4) at y 40.
    for x in 0..4 {
        for z in 0..4 {
            let at = BlockPos::new(x, 40, z);
            let old = cells.set(at, LightCell::BLOCKING).unwrap();
            world.change_cells(at, old, &mut cells);
        }
    }
    check_with_sky(&world, &cells, &skies);
    // Under its middle, two cells in from the open edge: 13.
    assert_eq!(world.light(BlockPos::new(1, 10, 1)).map(|l| l[3]), Some(13));
    // The upper chunks leave; the lower ones' masks say closed: dark below.
    for pos in STACKS.into_iter().filter(|pos| pos.y == 1) {
        world.leave_cells(pos, &mut cells);
        cells.0.remove(&pos);
        skies.remove(&pos);
    }
    for pos in STACKS.into_iter().filter(|pos| pos.y == 0) {
        world.set_sky_cells(pos, ColumnMask::EMPTY, &mut cells);
        skies.insert(pos, ColumnMask::EMPTY);
    }
    check_with_sky(&world, &cells, &skies);
    assert_eq!(world.light(BlockPos::new(5, 0, 5)).map(|l| l[3]), Some(0));
}

/// ADR 0042 amendment of 2026-12-20: a canopy of leaves capped at 11 under the open sky
/// shades evenly inside (11 in every leaf layer), the ground under it is lit from the canopy
/// and from the side, and a torch's light crosses a leaf as it crosses air.
#[test]
fn leaves_cap_the_sky_evenly_and_let_block_light_through() {
    let mut cells = Cells::default();
    let mut skies = BTreeMap::new();
    let mut world = LightWorld::default();
    for pos in STACKS {
        cells.0.insert(pos, empty_chunk());
        skies.insert(pos, ColumnMask::FULL);
        world.arrive_cells(pos, ColumnMask::FULL, &mut cells);
    }
    // A canopy three leaves thick over (-6..6) × (-6..6), y 40 to 42.
    for x in -6..6 {
        for z in -6..6 {
            for y in 40..43 {
                let at = BlockPos::new(x, y, z);
                let old = cells.set(at, leaf(11)).unwrap();
                world.change_cells(at, old, &mut cells);
            }
        }
    }
    check_with_sky(&world, &cells, &skies);
    let sky = |world: &LightWorld, at: BlockPos| world.light(at).map(|l| l[3]);
    for y in 40..43 {
        assert_eq!(
            sky(&world, BlockPos::new(0, y, 0)),
            Some(11),
            "leaf layer {y}"
        );
    }
    // Under the middle, the canopy's 11 falls one level a block, below the side's light.
    assert!(sky(&world, BlockPos::new(0, 39, 0)).is_some_and(|level| level == 10));
    // A torch beside a leaf: one level a step, as through air.
    let torch = BlockPos::new(-8, 41, 0);
    let old = cells.set(torch, lamp(14, 0, 0)).unwrap();
    world.change_cells(torch, old, &mut cells);
    check_with_sky(&world, &cells, &skies);
    assert_eq!(
        world.light(BlockPos::new(-6, 41, 0)).map(|l| l[0]),
        Some(12)
    );
}

/// A chunk arriving with a leaf in a shaft one block wide, and another at a shaft's top (rock all around, so no light
/// comes from the side): the sky falls down the shaft and enters the leaf at its cap; below
/// it, one level less a block (the column fill stops above the leaf and leaves it to the
/// flood).
#[test]
fn the_sky_enters_a_leaf_in_a_shaft_at_its_cap() {
    let pos = ChunkPos::new(0, 0, 0);
    let mut chunk = vec![LightCell::BLOCKING; CHUNK_VOLUME];
    for y in 0..32_u16 {
        let at = LocalPos::new(5, y, 5).unwrap().index();
        chunk[at] = if y == 20 { leaf(11) } else { LightCell::CLEAR };
        // A second shaft whose top cell is a leaf, under the open sky.
        let top = LocalPos::new(9, y, 9).unwrap().index();
        chunk[top] = if y == 31 { leaf(9) } else { LightCell::CLEAR };
    }
    let mut cells = Cells::default();
    cells.0.insert(pos, chunk);
    let skies = BTreeMap::from([(pos, ColumnMask::FULL)]);
    let mut world = LightWorld::default();
    world.arrive_cells(pos, ColumnMask::FULL, &mut cells);
    check_with_sky(&world, &cells, &skies);
    let sky = |y: i32| world.light(BlockPos::new(5, y, 5)).map(|l| l[3]);
    assert_eq!(sky(21), Some(15));
    assert_eq!(sky(20), Some(11));
    assert_eq!(sky(19), Some(10));
    assert_eq!(sky(10), Some(1));
    let second = |y: i32| world.light(BlockPos::new(9, y, 9)).map(|l| l[3]);
    assert_eq!(second(31), Some(9), "a capped top cell takes its cap");
    assert_eq!(second(30), Some(8));
}

/// A random open mask: all, none, or columns by `seed`.
fn random_mask(seed: u64) -> ColumnMask {
    match seed % 4 {
        0 => ColumnMask::FULL,
        1 => ColumnMask::EMPTY,
        _ => {
            let mut state = seed | 1;
            let mut rows = [0_u32; 32];
            for row in &mut rows {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                // Mostly open, holes in places.
                *row = (state as u32) | (state >> 32) as u32;
            }
            ColumnMask::from_rows(rows)
        }
    }
}

#[derive(Clone, Debug)]
enum SkyEvent {
    Arrive(usize, u64, u64),
    Leave(usize),
    Change([i32; 3], u8),
    Sky(usize, u64),
}

fn arbitrary_sky_event() -> impl Strategy<Value = SkyEvent> {
    prop_oneof![
        4 => (0..8_usize, any::<u64>(), any::<u64>())
            .prop_map(|(chunk, blocks, sky)| SkyEvent::Arrive(chunk, blocks, sky)),
        1 => (0..8_usize).prop_map(SkyEvent::Leave),
        3 => ((-32..32_i32, 0..64_i32, -32..32_i32), 0..6_u8)
            .prop_map(|((x, y, z), kind)| SkyEvent::Change([x, y, z], kind)),
        2 => (0..8_usize, any::<u64>()).prop_map(|(chunk, sky)| SkyEvent::Sky(chunk, sky)),
    ]
}

/// One chunk in three a sea: capped cells up to a height of its own (or throughout), nearly all
/// at one cap, over a bumpy ground, with a few walls and holes of air. The others [`airy_chunk`].
fn sky_chunk(seed: u64) -> Vec<LightCell> {
    if !seed.is_multiple_of(3) {
        return airy_chunk(seed);
    }
    let surface = 8 + (seed >> 8) as usize % 40;
    let mut state = seed | 1;
    (0..CHUNK_VOLUME)
        .map(|i| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let (x, z, y) = (i % 32, i / 32 % 32, i / 1024);
            let ground = (x * 7 + z * 13) % 9;
            match state % 256 {
                _ if y >= surface => LightCell::CLEAR,
                _ if y < ground && (seed >> 16).is_multiple_of(2) => LightCell::BLOCKING,
                0 => LightCell::BLOCKING,
                1 => LightCell::CLEAR,
                2 => leaf(1 + (state >> 8) as u8 % 14),
                3 => LightCell {
                    occludes: (state >> 8) as u8 & ALL_FACES,
                    ..leaf(12)
                },
                _ => leaf(12),
            }
        })
        .collect()
}

/// Mostly air, a few walls and lamps: the sky has room to fall and to be shaded.
fn airy_chunk(seed: u64) -> Vec<LightCell> {
    let mut state = seed | 1;
    (0..CHUNK_VOLUME)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            match state % 128 {
                0..=5 => LightCell::BLOCKING,
                6 => LightCell {
                    occludes: (state >> 8) as u8 & ALL_FACES,
                    emission: Emission::NONE,
                    ..LightCell::CLEAR
                },
                7 => lamp(12, 3, 9),
                // Leaves, often enough to stack into canopies.
                8..=15 => leaf(8 + ((state >> 8) % 6) as u8),
                16..=19 => pane(state),
                _ => LightCell::CLEAR,
            }
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// With the sky (step L5): after any arrivals with any masks, mask changes, cell changes and
    /// departures, every loaded cell's light is the oracle's.
    #[test]
    fn the_engine_with_the_sky_always_equals_the_oracle(
        events in prop::collection::vec(arbitrary_sky_event(), 1..10),
    ) {
        let mut cells = Cells::default();
        let mut skies = BTreeMap::new();
        let mut world = LightWorld::default();
        for event in events {
            match event {
                SkyEvent::Arrive(index, blocks, sky) => {
                    let pos = STACKS[index];
                    if let std::collections::btree_map::Entry::Vacant(slot) = cells.0.entry(pos) {
                        slot.insert(sky_chunk(blocks));
                        skies.insert(pos, random_mask(sky));
                        world.arrive_cells(pos, random_mask(sky), &mut cells);
                    }
                }
                SkyEvent::Leave(index) => {
                    let pos = STACKS[index];
                    world.leave_cells(pos, &mut cells);
                    cells.0.remove(&pos);
                    skies.remove(&pos);
                }
                SkyEvent::Change([x, y, z], kind) => {
                    let pos = BlockPos::new(x, y, z);
                    let cell = match kind {
                        0 => LightCell::CLEAR,
                        1 => LightCell::BLOCKING,
                        2 => lamp(14, 7, 3),
                        3 => leaf(11),
                        4 => pane(0b010_111_001 << 8),
                        _ => LightCell { occludes: 1 << Face::NegY as u8, emission: Emission::NONE, ..LightCell::CLEAR },
                    };
                    if let Some(old) = cells.set(pos, cell) {
                        world.change_cells(pos, old, &mut cells);
                    }
                }
                SkyEvent::Sky(index, sky) => {
                    let pos = STACKS[index];
                    if let Some(mask) = skies.get_mut(&pos) {
                        *mask = random_mask(sky);
                        world.set_sky_cells(pos, random_mask(sky), &mut cells);
                    }
                }
            }
            check_with_sky(&world, &cells, &skies);
        }
    }
}

/// A stack top covered: the chunk below loses its sky sources when a chunk arrives above it
/// with a floor across its bottom (mutation-checked: without it the old sources stayed lit).
#[test]
fn a_chunk_arriving_above_takes_the_sky_from_the_one_below() {
    let below = ChunkPos::new(0, 0, 0);
    let above = ChunkPos::new(0, 1, 0);
    let mut cells = Cells::default();
    let mut skies = BTreeMap::new();
    let mut world = LightWorld::default();
    cells.0.insert(below, empty_chunk());
    skies.insert(below, ColumnMask::FULL);
    world.arrive_cells(below, ColumnMask::FULL, &mut cells);
    assert_eq!(world.light(BlockPos::new(3, 3, 3)).map(|l| l[3]), Some(15));
    let floor: Vec<LightCell> = LocalPos::all()
        .map(|local| {
            if local.y() == 0 {
                LightCell::BLOCKING
            } else {
                LightCell::CLEAR
            }
        })
        .collect();
    cells.0.insert(above, floor);
    skies.insert(above, ColumnMask::FULL);
    world.arrive_cells(above, ColumnMask::FULL, &mut cells);
    check_with_sky(&world, &cells, &skies);
    assert_eq!(world.light(BlockPos::new(3, 3, 3)).map(|l| l[3]), Some(0));
}

/// ADR 0047: a fluid's light and sky cap count in its cell. A sea (a uniform fluid layer over
/// air) caps the open sky at its level everywhere; a glowing fluid in a paletted fluid layer
/// lights its neighbours; both read a chunk at a time give exactly the light of their cells
/// read one at a time.
#[test]
fn fluids_in_their_layer_light_and_cap_the_sky() {
    use crate::chunk::storage::{BlockId, ChunkStorage};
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
