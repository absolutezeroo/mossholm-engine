//! Generation tests through the public API: golden hashes, determinism, continuity,
//! order independence, early exits, biomes.

#[path = "generate/rivers.rs"]
mod rivers;
#[path = "generate/rocks.rs"]
mod rocks;
#[path = "generate/terrain.rs"]
mod terrain;
#[path = "generate/water.rs"]
mod water;
#[path = "generate/work.rs"]
mod work;

use game_content::{ContentError, worldgen::WorldgenSettings};
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, LocalPos, WORLD_MAX_Y,
    WORLD_MIN_Y, registry::BlockDef,
};
use game_worldgen::{GENERATOR_VERSION, WorldGenError, WorldGenerator};

#[path = "support/fnv.rs"]
mod fnv;

const SEED: u64 = 42;

/// Fixed ids, independent of the shipped packs' order, so goldens only move when generation
/// does: air 0, stone 1, dirt 2, grass 3, sand 4, bedrock 5. Full opaque cubes, the only blocks
/// the land and the covers of cave biomes are made of.
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn registry(names: &[&str]) -> BlockRegistry {
    let defs = ["mossholm:air"]
        .iter()
        .chain(names)
        .enumerate()
        .map(|(i, name)| BlockDef {
            name: (*name).to_owned(),
            flags: if i == 0 {
                BlockFlags::default()
            } else {
                BlockFlags::SOLID.union(BlockFlags::OPAQUE)
            },
            color: [0; 3],
        })
        .collect();
    BlockRegistry::new(defs).unwrap()
}

fn full_registry() -> BlockRegistry {
    registry(&[
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
    ])
}

/// The lowest chunk of the world at x = z = 0.
fn floor_chunk() -> ChunkPos {
    BlockPos::new(0, WORLD_MIN_Y, 0).chunk()
}

/// The points of the frozen settings' base height.
#[expect(clippy::panic, reason = "test fixture: a panic fails the test")]
fn base_points(settings: &mut WorldgenSettings) -> &mut Vec<game_content::worldgen::SplinePoint> {
    match settings.fields.get_mut("core:base_height") {
        Some(game_content::worldgen::FieldNode::Spline { points, .. }) => points,
        other => panic!("core:base_height is no spline: {other:?}"),
    }
}

/// Frozen copy of the settings the goldens were computed with: tuning the shipped
/// `content/mossholm_survival/world/worldgen.ron` does not move them. Update both together only for an
/// intentional change of generation, with human review.
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn settings() -> WorldgenSettings {
    game_content::worldgen::parse_worldgen(include_str!("data/worldgen.ron")).unwrap()
}

#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn generator(seed: u64) -> WorldGenerator {
    WorldGenerator::new(seed, &settings(), &full_registry()).unwrap()
}

/// FNV-1a 64 of the canonical encoding: stable, and independent of the generator's own hash.
fn chunk_hash(chunk: &ChunkStorage) -> u64 {
    fnv::fnv1a_64(&chunk.encode())
}

/// GOLDEN: update only on an intentional change of generation or chunk format, with human
/// review of the diff. A mismatch on one OS only means float drift (fastnoise-lite).
/// `(chunk, FNV-1a 64 of encode())`.
const GOLDEN: &[((i32, i32, i32), u64)] = &[
    // Surface chunks around the origin (plains and desert), sharing borders along x and z.
    ((0, 0, 0), 0x948224B226F24E17),
    ((1, 0, 0), 0x05343E8C3A44ADDD),
    ((0, 0, 1), 0x0E9B54C20756C1EA),
    // Mountains crossing a vertical chunk border.
    ((3, 1, -9), 0xE0B861C58D5CCCA4),
    ((3, 2, -9), 0xE0445C183525F635),
    // Desert, and a plains/mountains border.
    ((2, 0, -2), 0xA63E48CF366E7471),
    ((-4, 0, 1), 0x3131DDF4A8E47645),
    // Below every surface of its columns: uniform stone from the per-column early exit.
    ((0, -1, 0), 0xAD2E3077479B3A8D),
    // Negative coordinates, sand (surface at or below sea level), a sea floor.
    ((-1, 0, -1), 0x5536A5DEA16FB838),
    ((-1, 0, 0), 0xBAB92D7A4E716E65),
    ((-4, 0, 0), 0x0441613D84906861),
    ((-2, -1, 4), 0xA99FF587164534F2),
    ((-7, 0, 5), 0xD08F6F6392FE003A),
    // Near the world's horizontal edges.
    ((-1024, 0, -1024), 0x6F28FF40D2CBF66C),
    ((1023, 0, 1023), 0x67163B301EC902FA),
    // Deep stone, high air, bedrock floor.
    ((0, -8, 0), 0xAD2E3077479B3A8D),
    ((0, 8, 0), 0xAD2ACA7747985764),
    ((-3, -16, 2), 0x769D94786E369ED2),
    // W3: mountain overhangs (air under the top block of column (-966, 240)).
    ((-31, 0, 7), 0xF324F74DA2789F6D),
    ((-31, -1, 7), 0x099752F605E15D30),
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

/// The second frozen file: the frozen terrain with oaks on the plains. Its goldens
/// move only with an intended change of the trees' placement or shape, with human review;
/// the terrain's goldens above stay as they were (no feature: no change).
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn tree_generator() -> WorldGenerator {
    let settings =
        game_content::worldgen::parse_worldgen(include_str!("data/worldgen_trees.ron")).unwrap();
    let registry = registry(&[
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
        "mossholm_survival:oak_log",
        "mossholm_survival:oak_leaves",
        "mossholm_survival:oak_branch[radius=1]",
        "mossholm_survival:oak_branch[radius=2]",
        "mossholm_survival:oak_branch[radius=3]",
        "mossholm_survival:oak_branch[radius=4]",
        "mossholm_survival:oak_branch[radius=5]",
        "mossholm_survival:oak_branch[radius=6]",
        "mossholm_survival:oak_branch[radius=7]",
        "mossholm_survival:oak_branch[radius=8]",
    ]);
    WorldGenerator::new(SEED, &settings, &registry).unwrap()
}

/// GOLDEN: chunks of the second frozen file, each holding trees (checked), with
/// canopies crossing their borders. Same rules as [`GOLDEN`].
const TREE_GOLDEN: &[((i32, i32, i32), u64)] = &[
    // Plains around the origin and two of its neighbours.
    ((0, 0, 0), 0xE306F64B719A379B),
    ((1, 0, 0), 0x0769D92CC992B6BE),
    ((0, 0, 1), 0x01C80843C39EE344),
    // Negative coordinates, and a dense grove (-2, 0, -2).
    ((-1, 0, -1), 0xBF668E4B7510B038),
    ((-2, 0, -2), 0xC18E0AE28526E576),
    ((0, 0, -3), 0x93DA91726C5A3576),
];

#[test]
fn tree_golden_chunk_hashes() {
    let generator = tree_generator();
    // The stem's states of radius 1 to 8, after air and the seven blocks.
    let stem = |id: BlockId| (8..=15).contains(&id.0);
    let actual: Vec<_> = TREE_GOLDEN
        .iter()
        .map(|&((x, y, z), _)| {
            let chunk = generator.generate_chunk(ChunkPos::new(x, y, z));
            assert!(
                LocalPos::all().any(|local| stem(chunk.get(local))),
                "({x}, {y}, {z}) holds no tree"
            );
            ((x, y, z), chunk_hash(&chunk))
        })
        .collect();
    if actual != TREE_GOLDEN {
        for (pos, hash) in &actual {
            println!("    ({pos:?}, {hash:#018X}),");
        }
    }
    assert_eq!(TREE_GOLDEN, actual.as_slice());
}

/// The third frozen file (the caves step): terrain, trees and every cave kind. Its goldens move
/// only with an intended change of the caves, with human review; the terrain's and the trees'
/// stay as they were (no caves: no change).
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn cave_generator() -> WorldGenerator {
    let settings =
        game_content::worldgen::parse_worldgen(include_str!("data/worldgen_caves.ron")).unwrap();
    let registry = registry(&[
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
        "mossholm_survival:bedrock",
        "mossholm_survival:oak_log",
        "mossholm_survival:oak_leaves",
        "mossholm_survival:test_spike[half=bottom]",
        "mossholm_survival:test_spike[half=top]",
        "mossholm_survival:oak_branch[radius=1]",
        "mossholm_survival:oak_branch[radius=2]",
        "mossholm_survival:oak_branch[radius=3]",
        "mossholm_survival:oak_branch[radius=4]",
        "mossholm_survival:oak_branch[radius=5]",
        "mossholm_survival:oak_branch[radius=6]",
        "mossholm_survival:oak_branch[radius=7]",
        "mossholm_survival:oak_branch[radius=8]",
    ]);
    WorldGenerator::new(SEED, &settings, &registry).unwrap()
}

/// GOLDEN (the caves step): chunks of the third frozen file in the caves' band, each holding
/// cave air (checked). Same rules as [`GOLDEN`].
const CAVE_GOLDEN: &[((i32, i32, i32), u64)] = &[
    ((0, -2, 0), 0xF84BCBE29DF352FC),
    ((0, -3, 0), 0xBA836DAA1E3D39E5),
    ((3, -3, -9), 0xCC3968A130AE0278),
    ((-1, -2, -1), 0xFF73DD684C89826A),
    ((2, -4, -2), 0x21D3B9024F9EE53F),
];

#[test]
fn cave_golden_chunk_hashes() {
    let generator = cave_generator();
    let actual: Vec<_> = CAVE_GOLDEN
        .iter()
        .map(|&((x, y, z), _)| {
            let pos = ChunkPos::new(x, y, z);
            let chunk = generator.generate_chunk(pos);
            let carved = LocalPos::all().any(|local| {
                chunk.get(local) == BlockId::AIR
                    && pos.block(local).y
                        < generator
                            .column(pos.block(local).x, pos.block(local).z)
                            .height
            });
            assert!(carved, "({x}, {y}, {z}) holds no cave");
            ((x, y, z), chunk_hash(&chunk))
        })
        .collect();
    if actual != CAVE_GOLDEN {
        for (pos, hash) in &actual {
            println!("    ({pos:?}, {hash:#018X}),");
        }
    }
    assert_eq!(CAVE_GOLDEN, actual.as_slice());
}

/// FNV-1a 64 of every golden hash, `water`, `rivers` and `rocks` those of the three wet worlds.
fn fingerprint(
    water: impl Iterator<Item = u64>,
    rivers: impl Iterator<Item = u64>,
    rocks: impl Iterator<Item = u64>,
) -> u64 {
    let dry = [GOLDEN, TREE_GOLDEN, CAVE_GOLDEN].into_iter().flatten();
    let hashes = dry.map(|&(_, hash)| hash).chain(water).chain(rivers);
    let hashes = hashes.chain(rocks);
    fnv::fnv1a_64(&hashes.flat_map(u64::to_le_bytes).collect::<Vec<u8>>())
}

/// The goldens and the version of the code that makes them, pinned together, so that
/// moving a golden without thinking of the version fails. Nothing did before: a correction of the
/// generator left it at 1, and a world made before it would have opened with a seam around the
/// land already generated.
#[test]
fn moved_goldens_ask_for_a_new_generator_version() {
    let [water, rivers, rocks] =
        [water::GOLDEN, rivers::GOLDEN, rocks::GOLDEN].map(water::hashes_of);
    let pinned = (GENERATOR_VERSION, fingerprint(water, rivers, rocks));
    assert_eq!(
        pinned,
        (3, 0x25C3_F056_E520_ADBD),
        "the goldens moved (now {:#018X}): bump GENERATOR_VERSION too, unless only the frozen \
         settings, a chunk's encoding or the list of goldens changed",
        pinned.1
    );
}

#[test]
fn deep_and_high_chunks_are_uniform() {
    let generator = generator(SEED);
    let stone = full_registry().id_of("mossholm_survival:stone").unwrap();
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
    // Plains, and mountains with overhangs (3D density lattice).
    for pos in [ChunkPos::new(-2, 0, 3), ChunkPos::new(-31, 0, 7)] {
        let alone = generator(SEED).generate_chunk(pos);
        let busy = generator(SEED);
        for dy in [1, -1, 0] {
            for dz in [1, -1, 0] {
                for dx in [0, 1, -1] {
                    let neighbour = pos.offset(dx, dy, dz);
                    if neighbour != pos {
                        let _ = busy.generate_chunk(neighbour);
                    }
                }
            }
        }
        assert_eq!(alone, busy.generate_chunk(pos));
    }
}

#[test]
fn concurrent_generation_gives_the_same_chunks() {
    let mut positions: Vec<ChunkPos> = (-2..2)
        .flat_map(|x| (-1..2).flat_map(move |y| (-2..2).map(move |z| ChunkPos::new(x, y, z))))
        .collect();
    // Mountains with overhangs.
    positions.extend([ChunkPos::new(-31, 0, 7), ChunkPos::new(-31, -1, 7)]);
    let alone: Vec<_> = positions
        .iter()
        .map(|&pos| generator(SEED).generate_chunk(pos))
        .collect();
    let shared = generator(SEED);
    let results: Vec<Vec<ChunkStorage>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    positions
                        .iter()
                        .map(|&p| shared.generate_chunk(p))
                        .collect()
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    for result in results {
        assert_eq!(result, alone);
    }
}

/// Every block the settings name must exist: terrain, shore and bedrock blocks are
/// checked like the biomes' (all errors at once).
#[test]
fn missing_block_is_a_typed_error() {
    let registry = registry(&[
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
    ]);
    let unknown = |at: &str, name: &str| ContentError::UnknownBlock {
        at: at.into(),
        name: name.into(),
    };
    assert_eq!(
        WorldGenerator::new(SEED, &settings(), &registry).err(),
        Some(WorldGenError::Invalid(vec![
            unknown("shore_block", "mossholm_survival:sand"),
            unknown("floor.block", "mossholm_survival:bedrock"),
            unknown("biomes[1].top", "mossholm_survival:sand"),
            unknown("biomes[1].filler", "mossholm_survival:sand"),
        ]))
    );
}

/// The shipped packs (blocks and settings, whatever their tuning) builds a generator.
#[test]
fn shipped_packs_provide_every_block_and_valid_settings() {
    let registry = game_content::test_support::shipped_registry();
    let settings = game_content::worldgen::load_worldgen(
        include_str!("../../../content/mossholm_survival/world/worldgen.ron"),
        &registry,
    )
    .unwrap();
    let fluids = game_content::test_support::shipped_fluids();
    assert!(WorldGenerator::with_fluids(SEED, &settings, &registry, &fluids).is_ok());
    // Its courses hold a fluid whose flow has to be known.
    assert!(matches!(
        WorldGenerator::new(SEED, &settings, &registry).err(),
        Some(WorldGenError::MissingFlow(_))
    ));
}

/// Settings are validated by `new` too: unknown biome blocks and bad splines are typed
/// errors, never a panic.
#[test]
fn invalid_settings_are_a_typed_error() {
    let mut bad = settings();
    bad.biomes[0].top = "mossholm:snow".into();
    base_points(&mut bad).reverse();
    match WorldGenerator::new(SEED, &bad, &full_registry()) {
        Err(WorldGenError::Invalid(errors)) => assert_eq!(errors.len(), 2, "{errors:?}"),
        other => panic!("{:?}", other.err()),
    }
}
