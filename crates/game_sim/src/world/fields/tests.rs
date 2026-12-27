//! The index of the fields says what the blocks of the chunks do, whatever was written, loaded or unloaded.

use std::sync::LazyLock;

use game_content::blocks::load_engine_pack;
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use proptest::prelude::*;

use super::*;

static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    let core = r#"(color: (1, 1, 1), properties: { "on": bool }, permutations: [(when: { "on": true },
        components: [field(mode: attract, reach: 6, strength: 8)])])"#;
    let files = [
        ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
        ("core.ron", core),
        ("stone.ron", "(color: (1, 1, 1))"),
    ];
    load_engine_pack(ENGINE_DIR, ENGINE_MANIFEST, &files).unwrap()
});

fn id(name: &str) -> BlockId {
    REGISTRY.id_of(&format!("mossholm:{name}")).unwrap()
}

/// What the index should hold, read cell by cell.
fn agrees(world: &VoxelWorld) {
    let mut any = false;
    for x in -1..=2 {
        let chunk = ChunkPos::new(x, 0, 0);
        let mut cells: Vec<_> = LocalPos::all()
            .map(|local| chunk.block(local))
            .filter_map(|cell| Some((cell, REGISTRY.motion(world.block(cell)?).field?)))
            .collect();
        cells.sort_unstable_by_key(|&(cell, _)| cell);
        any |= !cells.is_empty();
        assert_eq!(world.fields_in(chunk), cells.len());
        cells.truncate(MOST_FIELDS);
        assert_eq!(world.acting_fields(chunk).collect::<Vec<_>>(), cells);
    }
    assert_eq!(world.has_fields(), any);
}

#[test]
fn a_world_knows_its_fields_only_once_told_which_blocks_have_one() {
    let mut world = VoxelWorld::default();
    let chunk = ChunkPos::new(0, 0, 0);
    world.insert_chunk(chunk, ChunkStorage::default());
    let cell = BlockPos::new(3, 4, 5);
    world.set_block(cell, id("core[on=true]"));
    assert!(!world.follows_fields() && !world.has_fields());
    let before = world.clone();
    world.follow_fields(&REGISTRY);
    assert!(world.follows_fields());
    assert_eq!(world.fields_in(chunk), 1);
    assert_eq!(world, before, "the same blocks: the same world");
    // Off, it has none.
    world.set_block(cell, id("core[on=false]"));
    assert!(!world.has_fields());
}

#[test]
fn of_a_crowded_chunk_the_lowest_cells_act() {
    let mut world = VoxelWorld::default();
    world.follow_fields(&REGISTRY);
    let chunk = ChunkPos::new(0, 0, 0);
    world.insert_chunk(chunk, ChunkStorage::Uniform(id("core[on=true]")));
    agrees(&world);
    assert_eq!(world.acting_fields(chunk).count(), MOST_FIELDS);
    // One of them gone, the next one acts.
    world.set_block(BlockPos::new(0, 0, 0), id("stone"));
    agrees(&world);
    assert_eq!(world.acting_fields(chunk).count(), MOST_FIELDS);
}

#[test]
fn a_field_reaches_a_ball_around_the_middle_of_its_cell() {
    let field = REGISTRY.motion(id("core[on=true]")).field.unwrap();
    let cell = BlockPos::new(-2, 0, 7);
    let half = SUB_BLOCK_UNITS / 2;
    let middle = SubBlockPos::new(
        -2 * SUB_BLOCK_UNITS + half,
        half,
        7 * SUB_BLOCK_UNITS + half,
    );
    let at = |x, y, z| within_field(cell, &field, middle_plus(middle, x, y, z));
    assert_eq!(at(0, 0, 0), Some((SubBlockPos::default(), 0)));
    let reach = 6 * SUB_BLOCK_UNITS;
    assert!(at(reach, 0, 0).is_some() && at(0, 0, -reach).is_some());
    assert_eq!(at(reach + 1, 0, 0), None);
    // The corner of the box around the ball.
    assert_eq!(at(reach, reach, reach), None);
    // As far as a position goes.
    assert_eq!(
        within_field(cell, &field, SubBlockPos::new(i32::MIN, i32::MAX, 0)),
        None
    );
}

fn middle_plus(middle: SubBlockPos, x: i32, y: i32, z: i32) -> SubBlockPos {
    SubBlockPos::new(middle.x + x, middle.y + y, middle.z + z)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn the_index_follows_whatever_the_world_does(
        steps in proptest::collection::vec((0_u8..12, -1_i32..=2, 0_i32..4, 0_usize..4), 0..40),
        followed_at in 0_usize..40,
    ) {
        let blocks = ["air", "stone", "core[on=false]", "core[on=true]"].map(id);
        let mut world = VoxelWorld::default();
        for (index, (does, x, along, kind)) in steps.into_iter().enumerate() {
            if index == followed_at {
                world.follow_fields(&REGISTRY);
            }
            let chunk = ChunkPos::new(x, 0, 0);
            let cell = BlockPos::new(x * 32 + along, along, 0);
            match does {
                0 => {
                    world.insert_chunk(chunk, ChunkStorage::default());
                }
                1 => {
                    world.insert_chunk(chunk, ChunkStorage::Uniform(blocks[kind]));
                }
                2 => {
                    world.remove_chunk(chunk);
                }
                3 => {
                    let cell_of = game_voxel::Cell::single(blocks[kind]);
                    world.write_cell(&REGISTRY, cell, cell_of);
                }
                _ => {
                    world.set_block(cell, blocks[kind]);
                }
            }
        }
        // Else what was kept with each write is what is judged.
        if !world.follows_fields() {
            world.follow_fields(&REGISTRY);
        }
        agrees(&world);
    }
}
