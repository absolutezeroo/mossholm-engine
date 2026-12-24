//! The sky's light: down a stack of chunks, into its shadows, and through what caps it, always the
//! oracle's.

use super::*;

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

pub(super) fn check_with_sky(
    world: &LightWorld,
    cells: &Cells,
    skies: &BTreeMap<ChunkPos, ColumnMask>,
) {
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
                        4 => pane(0b1011_1001 << 8),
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
