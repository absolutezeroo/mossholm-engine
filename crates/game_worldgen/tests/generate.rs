//! Generation tests through the public API: golden hashes, determinism, continuity,
//! order independence, early exits.

use std::collections::BTreeMap;

use game_voxel::{
    BlockDef, BlockFlags, BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, LocalPos,
    WORLD_MAX_Y, WORLD_MIN_Y,
};
use game_worldgen::{MissingBlock, WorldGenerator};

const SEED: u64 = 42;
/// Largest height difference between neighbouring columns at this noise frequency.
const MAX_STEP: i32 = 3;

/// Fixed ids, independent of the `core` pack's order, so goldens only move when generation
/// does: air 0, stone 1, dirt 2, grass 3, sand 4, bedrock 5.
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn registry(names: &[&str]) -> BlockRegistry {
    let defs = ["core:air"]
        .iter()
        .chain(names)
        .map(|name| BlockDef {
            name: (*name).to_owned(),
            flags: BlockFlags::SOLID,
            color: [0; 3],
        })
        .collect();
    BlockRegistry::new(defs).unwrap()
}

fn full_registry() -> BlockRegistry {
    registry(&[
        "core:stone",
        "core:dirt",
        "core:grass",
        "core:sand",
        "core:bedrock",
    ])
}

/// The lowest chunk of the world at x = z = 0.
fn floor_chunk() -> ChunkPos {
    BlockPos::new(0, WORLD_MIN_Y, 0).chunk()
}

#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn generator(seed: u64) -> WorldGenerator {
    WorldGenerator::new(seed, &full_registry()).unwrap()
}

/// FNV-1a 64 of the canonical encoding: stable, and independent of the generator's own hash.
fn chunk_hash(chunk: &ChunkStorage) -> u64 {
    chunk.encode().iter().fold(0xCBF2_9CE4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// GOLDEN: update only on an intentional change of generation or chunk format, with human
/// review of the diff. A mismatch on one OS only means float drift (fastnoise-lite).
/// `(chunk, FNV-1a 64 of encode())`.
const GOLDEN: &[((i32, i32, i32), u64)] = &[
    // Surface chunks around the origin, sharing borders along x, y and z.
    ((0, 0, 0), 0x1CE891A7B0ECF256),
    ((1, 0, 0), 0xACE9B7846CE9441A),
    ((0, 0, 1), 0x3344644762332B62),
    ((0, 1, 0), 0x7E61A19E67C64BB0),
    // Below every surface of its columns: uniform stone from the per-column early exit.
    ((0, -1, 0), 0xAD2E3077479B3A8D),
    // Negative coordinates, sand (surface at or below sea level).
    ((-1, 0, -1), 0x963792604F8E167F),
    ((-1, 0, 0), 0x3642316DDF9E31DE),
    ((-4, 0, 0), 0x3C2A56D208238454),
    ((-8, -1, 0), 0x7A625AAE9E56E05F),
    ((-7, 0, 5), 0xF80FB2FAC127005A),
    // Near the world's horizontal edges.
    ((-1024, 0, -1024), 0x3A810D6BB0BAC7FE),
    ((1023, 0, 1023), 0x60F72FD56F7C9D56),
    // Deep stone, high air, bedrock floor.
    ((0, -8, 0), 0xAD2E3077479B3A8D),
    ((0, 8, 0), 0xAD2ACA7747985764),
    ((-3, -16, 2), 0x769D94786E369ED2),
];

#[test]
fn golden_chunk_hashes() {
    let generator = generator(SEED);
    let actual: Vec<_> = GOLDEN
        .iter()
        .map(|&((x, y, z), _)| {
            let hash = chunk_hash(&generator.generate_chunk(ChunkPos::new(x, y, z)));
            ((x, y, z), hash)
        })
        .collect();
    if actual != GOLDEN {
        for (pos, hash) in &actual {
            println!("    ({pos:?}, {hash:#018X}),");
        }
    }
    assert_eq!(GOLDEN, actual.as_slice());
}

#[test]
fn deep_and_high_chunks_are_uniform() {
    let generator = generator(SEED);
    let stone = full_registry().id_of("core:stone").unwrap();
    for x in -3..3 {
        assert_eq!(
            generator.generate_chunk(ChunkPos::new(x, -8, -x)),
            ChunkStorage::Uniform(stone)
        );
        assert_eq!(
            generator.generate_chunk(ChunkPos::new(x, 8, -x)),
            ChunkStorage::Uniform(BlockId::AIR)
        );
    }
}

#[test]
fn chunks_outside_the_world_are_air() {
    let generator = generator(SEED);
    for pos in [
        BlockPos::new(0, WORLD_MIN_Y - 1, 0).chunk(),
        BlockPos::new(0, WORLD_MAX_Y, 0).chunk(),
        ChunkPos::new(1024, 0, 0),
        ChunkPos::new(0, 0, -1025),
        ChunkPos::new(i32::MAX, i32::MIN, i32::MAX),
    ] {
        assert_eq!(
            generator.generate_chunk(pos),
            ChunkStorage::Uniform(BlockId::AIR)
        );
    }
}

#[test]
fn surface_chunks_are_mixed_and_compacted() {
    let generator = generator(SEED);
    let chunk = generator.generate_chunk(ChunkPos::new(0, 0, 0));
    assert!(matches!(chunk, ChunkStorage::Paletted(_)), "{chunk:?}");
    let mut compacted = chunk.clone();
    compacted.compact();
    assert_eq!(chunk, compacted);
}

#[test]
fn same_seed_gives_same_bytes_and_other_seed_differs() {
    let (a, b, c) = (generator(SEED), generator(SEED), generator(SEED + 1));
    for pos in [ChunkPos::new(0, 0, 0), ChunkPos::new(-5, -1, 9)] {
        let bytes = a.generate_chunk(pos).encode();
        assert_eq!(bytes, b.generate_chunk(pos).encode());
        assert_ne!(bytes, c.generate_chunk(pos).encode());
    }
}

#[test]
fn generation_order_does_not_matter() {
    let pos = ChunkPos::new(-2, 0, 3);
    let alone = generator(SEED).generate_chunk(pos);
    let busy = generator(SEED);
    for dy in [1, -1, 0] {
        for dz in [1, -1, 0] {
            for dx in [0, 1, -1] {
                let neighbour = ChunkPos::new(pos.x + dx, pos.y + dy, pos.z + dz);
                if neighbour != pos {
                    busy.generate_chunk(neighbour);
                }
            }
        }
    }
    assert_eq!(alone, busy.generate_chunk(pos));
}

/// Top solid block of each column `(x, z)` for `x` in `x0..x0 + 64`, read from generated chunks.
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn surface_row(generator: &WorldGenerator, x0: i32, z: i32) -> Vec<i32> {
    let mut chunks = BTreeMap::new();
    let mut solid = |pos: BlockPos| {
        let (chunk, local) = pos.split();
        let chunk = chunks
            .entry(chunk)
            .or_insert_with(|| generator.generate_chunk(chunk));
        chunk.get(local) != BlockId::AIR
    };
    // Surface heights stay within -24..=56 (BASE_HEIGHT 16 ± AMPLITUDE 40).
    (x0..x0 + 64)
        .map(|x| {
            (-64..64)
                .rev()
                .find(|&y| solid(BlockPos::new(x, y, z)))
                .unwrap()
        })
        .collect()
}

#[test]
fn surface_is_continuous_across_chunk_borders() {
    let generator = generator(SEED);
    // Each row starts on a chunk border, so step 31 crosses the next border. A seam (wrong
    // offset, wrong column index) would show as a jump of tens of blocks.
    for (x0, z) in [(-32, 5), (0, -17), (96, 40), (-4096, -4000)] {
        let tops = surface_row(&generator, x0, z);
        let steps: Vec<i32> = tops.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        assert!(steps.iter().all(|&s| s <= MAX_STEP), "steps {steps:?}");
    }
}

#[test]
fn missing_required_block_is_a_typed_error() {
    let registry = registry(&["core:stone", "core:dirt", "core:grass"]);
    assert_eq!(
        WorldGenerator::new(SEED, &registry).err(),
        Some(MissingBlock("core:sand"))
    );
}

#[test]
fn bedrock_is_optional() {
    let registry = registry(&["core:stone", "core:dirt", "core:grass", "core:sand"]);
    let generator = WorldGenerator::new(SEED, &registry).unwrap();
    let floor = generator.generate_chunk(floor_chunk());
    assert_eq!(floor, ChunkStorage::Uniform(BlockId(1)));
}

#[test]
fn bedrock_floor_is_one_to_three_blocks_thick() {
    let generator = generator(SEED);
    let bedrock = BlockId(5);
    let floor = generator.generate_chunk(floor_chunk());
    let mut thicknesses = std::collections::BTreeSet::new();
    for x in 0..32 {
        for z in 0..32 {
            let at = |y| floor.get(LocalPos::new(x, y, z).unwrap());
            let thickness = (0..32).take_while(|&y| at(y) == bedrock).count();
            assert!((1..=3).contains(&thickness), "column ({x}, {z})");
            assert!((thickness..32).all(|y| at(y as u16) != bedrock));
            thicknesses.insert(thickness);
        }
    }
    assert_eq!(thicknesses.len(), 3, "every thickness occurs");
}

#[test]
fn core_pack_provides_every_block() {
    let registry = game_content::load_core_pack(
        include_str!("../../../content/core/pack.ron"),
        include_str!("../../../content/core/blocks.ron"),
    )
    .unwrap();
    assert!(WorldGenerator::new(SEED, &registry).is_ok());
}
