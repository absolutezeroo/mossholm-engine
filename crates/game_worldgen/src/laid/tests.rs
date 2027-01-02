//! Rooms where they are laid, in whatever chunks they are.

use std::collections::BTreeSet;

use game_content::realms::Generation;
use game_content::test_support::shipped_registry;
use game_voxel::{BlockRegistry, ChunkPos};

use super::*;

/// A hall of 40 by 3 by 2, stone under and around two rows of air, and a door way of air in its west wall, laid over a part of it
/// with a corner that leaves what was there.
fn land(registry: &BlockRegistry) -> LaidLand {
    let (full, hollow) = ("S".repeat(40), format!("S{}S", " ".repeat(38)));
    let text = format!(
        r#"plan(text: "(keys: {{\"S\": \"mossholm_survival:stone\", \"D\": \"mossholm_survival:dirt\"}},
            rooms: {{
                \"hall\": [[\"{full}\", \"{full}\"], [\"{hollow}\", \"{full}\"], [\"{full}\", \"{full}\"]],
                \"way\": [[\"D.\", \" D\"]],
            }},
            lays: [(room: \"hall\", at: (-5, 30, 31)), (room: \"way\", at: (-5, 31, 31))])")"#
    );
    match Generation::of_kept(&text, registry).unwrap().0 {
        Generation::Plan(plan) => LaidLand::new(plan),
        other => panic!("{other:?}"),
    }
}

#[test]
fn rooms_are_where_they_are_laid_and_the_last_goes_over() {
    let registry = shipped_registry();
    let of = |name: &str| registry.id_of(name).unwrap();
    let (stone, dirt) = (of("mossholm_survival:stone"), of("mossholm_survival:dirt"));
    let land = land(&registry);
    for ([x, y, z], block) in [
        ([-5, 30, 31], stone),
        ([34, 32, 32], stone),
        ([35, 32, 32], BlockId::AIR),
        ([-6, 30, 31], BlockId::AIR),
        ([0, 31, 31], BlockId::AIR),
        // The way, over the hall.
        ([-5, 31, 31], dirt),
        ([-5, 31, 32], BlockId::AIR),
        ([-4, 31, 32], dirt),
        // Its dot leaves the air of the hall.
        ([-4, 31, 31], BlockId::AIR),
    ] {
        assert_eq!(land.block_at(BlockPos::new(x, y, z)), block, "{x} {y} {z}");
    }
    assert_eq!(
        land.highest(0, 31, |block| block != BlockId::AIR),
        Some((32, stone))
    );
    assert_eq!(
        land.highest(-4, 32, |block| block == dirt),
        Some((31, dirt))
    );
    assert_eq!(land.highest(0, 31, |block| block == dirt), None);
    assert_eq!(land.highest(0, 33, |_| true), None);
}

/// Each chunk has what each of its cells is, and one that no room reaches is nothing at all.
#[test]
fn chunks_are_cut_out_of_the_rooms() {
    let registry = shipped_registry();
    let land = land(&registry);
    let mut filled = BTreeSet::new();
    for (x, y, z) in
        (-2..=2).flat_map(|x| (0..=2).flat_map(move |y| (0..=2).map(move |z| (x, y, z))))
    {
        let pos = ChunkPos::new(x, y, z);
        let chunk = land.generate_chunk(pos);
        let whole = ChunkStorage::from_fn(|local| land.block_at(pos.block(local)));
        // Equal chunks are equal bytes, once compacted.
        let mut compacted = whole;
        compacted.compact();
        assert_eq!(chunk, compacted, "{x} {y} {z}");
        if chunk != ChunkStorage::Uniform(BlockId::AIR) {
            filled.insert((x, y, z));
        }
    }
    let reached = [
        (-1, 0, 0),
        (-1, 0, 1),
        (-1, 1, 0),
        (-1, 1, 1),
        (0, 0, 0),
        (0, 0, 1),
    ];
    let and = [
        (0, 1, 0),
        (0, 1, 1),
        (1, 0, 0),
        (1, 0, 1),
        (1, 1, 0),
        (1, 1, 1),
    ];
    assert_eq!(filled, reached.into_iter().chain(and).collect());
}
