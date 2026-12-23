//! Generation tests through the public API: golden hashes, determinism, continuity,
//! order independence, early exits, biomes.

#[path = "support/fnv.rs"]
mod fnv;

use std::collections::BTreeMap;

use game_content::{ContentError, WorldgenSettings};
use game_voxel::{
    BlockDef, BlockFlags, BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkStorage, LocalPos,
    WORLD_MAX_Y, WORLD_MIN_Y,
};
use game_worldgen::{GENERATOR_VERSION, GenerationWork, WorldGenError, WorldGenerator};

const SEED: u64 = 42;
/// Largest difference of top solid block between neighbouring columns anywhere. The W2
/// surface steps by at most 8 (6 measured over about a million columns with seed 42), and
/// the 3D density keeps the top within 26 blocks of it (mountains' reach), so overhang lips
/// and cliffs step by at most 8 + 2 × 26 (36 measured over 1.6 million columns). A seam
/// between chunks would still show as a jump of a hundred blocks or more.
const MAX_STEP: i32 = 60;
/// Same in plains and across biome borders: no cliff (3 measured in W2, 4 with the density).
const GENTLE_STEP: i32 = 4;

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
fn base_points(settings: &mut WorldgenSettings) -> &mut Vec<game_content::SplinePoint> {
    match settings.fields.get_mut("core:base_height") {
        Some(game_content::FieldNode::Spline { points, .. }) => points,
        other => panic!("core:base_height is no spline: {other:?}"),
    }
}

/// Frozen copy of the settings the goldens were computed with: tuning the shipped
/// `content/mossholm_survival/worldgen.ron` does not move them. Update both together only for an
/// intentional change of generation, with human review.
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn settings() -> WorldgenSettings {
    game_content::parse_worldgen(include_str!("data/worldgen.ron")).unwrap()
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

/// The second frozen file (step W5): the frozen terrain with oaks on the plains. Its goldens
/// move only with an intended change of the trees' placement or shape, with human review;
/// the terrain's goldens above stay as they were (no feature: no change).
#[expect(clippy::unwrap_used, reason = "test fixture: a panic fails the test")]
fn tree_generator() -> WorldGenerator {
    let settings = game_content::parse_worldgen(include_str!("data/worldgen_trees.ron")).unwrap();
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

/// GOLDEN (step W5): chunks of the second frozen file, each holding trees (checked), with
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
    // The stem's states of radius 1 to 8 (forests stage G2), after air and the seven blocks.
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
    let settings = game_content::parse_worldgen(include_str!("data/worldgen_caves.ron")).unwrap();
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

/// Audit A83: the goldens and the version of the code that makes them, pinned together, so that
/// moving a golden without thinking of the version fails. Nothing did before: a correction of the
/// generator left it at 1, and a world made before it would have opened with a seam around the
/// land already generated.
#[test]
fn moved_goldens_ask_for_a_new_generator_version() {
    let goldens: Vec<u8> = [GOLDEN, TREE_GOLDEN, CAVE_GOLDEN]
        .into_iter()
        .flatten()
        .flat_map(|(_, hash)| hash.to_le_bytes())
        .collect();
    let pinned = (GENERATOR_VERSION, fnv::fnv1a_64(&goldens));
    assert_eq!(
        pinned,
        (3, 0x5705_A2CD_9DD9_5DA0),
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
    // Top blocks stay within -146..=146 (splines' ranges plus the density band).
    (x0..x0 + 64)
        .map(|x| {
            (-160..160)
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
    // offset, wrong column index) would show as a jump of tens of blocks. (64, -270) crosses
    // the mountains of chunk column (3, -9), where the density lattice matters most.
    for (x0, z) in [(-32, 5), (0, -17), (96, 40), (64, -270), (-4096, -4000)] {
        let tops = surface_row(&generator, x0, z);
        let steps: Vec<i32> = tops.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        assert!(steps.iter().all(|&s| s <= MAX_STEP), "steps {steps:?}");
        // The column API agrees with the generated chunks.
        let heights: Vec<i32> = (x0..x0 + 64)
            .map(|x| generator.column(x, z).height)
            .collect();
        assert_eq!(tops, heights);
    }
}

#[test]
fn height_is_continuous_across_biome_borders_and_gentle_in_plains() {
    let generator = generator(SEED);
    let (mut borders, mut plains) = (0, 0);
    // Rows through the plains, desert and mountains around the origin (see GOLDEN).
    for z in (-320..320).step_by(8) {
        let row: Vec<_> = (-320..320).map(|x| generator.column(x, z)).collect();
        for w in row.windows(2) {
            let step = (w[1].height - w[0].height).abs();
            assert!(step <= MAX_STEP, "{w:?}");
            let border = w[0].biome != w[1].biome;
            let is_plains =
                |c: &game_worldgen::Column| generator.biome_name(c.biome) == Some("core:plains");
            let in_plains = is_plains(&w[0]) && is_plains(&w[1]);
            if border || in_plains {
                assert!(step <= GENTLE_STEP, "{w:?}");
            }
            borders += usize::from(border);
            plains += usize::from(in_plains);
        }
    }
    assert!(
        borders > 100 && plains > 1000,
        "{borders} borders, {plains} plains"
    );
}

#[test]
fn biomes_choose_the_surface_blocks() {
    let generator = generator(SEED);
    let mut chunks = BTreeMap::new();
    let mut seen = [0; 3];
    // Plains, desert and mountains all occur within 160 blocks of the origin.
    for x in (-160..160).step_by(5) {
        for z in (-160..160).step_by(5) {
            let column = generator.column(x, z);
            // air 0, stone 1, dirt 2, grass 3, sand 4.
            let expected = match generator.biome_name(column.biome) {
                _ if column.height <= 1 => BlockId(4),
                Some("core:plains") => BlockId(3),
                Some("core:desert") => BlockId(4),
                Some("core:mountains") => BlockId(1),
                other => panic!("unexpected biome {other:?}"),
            };
            let (chunk, local) = BlockPos::new(x, column.height, z).split();
            let chunk = chunks
                .entry(chunk)
                .or_insert_with(|| generator.generate_chunk(chunk));
            assert_eq!(chunk.get(local), expected, "{column:?}");
            seen[usize::from(column.biome.0)] += 1;
        }
    }
    assert!(seen.iter().all(|&n| n > 0), "every biome occurs: {seen:?}");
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

/// `floor: None` gives a stone floor, and no bedrock block is needed.
#[test]
fn bedrock_is_optional() {
    let registry = registry(&[
        "mossholm_survival:stone",
        "mossholm_survival:dirt",
        "mossholm_survival:grass_block",
        "mossholm_survival:sand",
    ]);
    let mut settings = settings();
    settings.floor = None;
    let generator = WorldGenerator::new(SEED, &settings, &registry).unwrap();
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

/// The shipped packs (blocks and settings, whatever their tuning) builds a generator.
#[test]
fn shipped_packs_provide_every_block_and_valid_settings() {
    let registry = game_content::test_support::shipped_registry();
    let settings = game_content::load_worldgen(
        include_str!("../../../content/mossholm_survival/worldgen.ron"),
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

/// Terrain that would reach beyond the world's height is refused.
#[test]
fn terrain_beyond_the_world_is_refused() {
    let mut tall = settings();
    for p in base_points(&mut tall) {
        p.y *= 20.0;
    }
    let Some(WorldGenError::Invalid(errors)) =
        WorldGenerator::new(SEED, &tall, &full_registry()).err()
    else {
        panic!("a land beyond the world was taken");
    };
    assert!(
        matches!(errors[..], [ContentError::LandOutOfWorld { .. }]),
        "{errors:?}"
    );
}

/// The steepest and roughest land the validation takes: a slope of one block per block all the
/// way across `height`, overhangs of 128 blocks everywhere, of the shortest period.
fn widest(height: (f32, f32), y_scale: f32) -> WorldgenSettings {
    let mut settings = settings();
    let shape = &mut settings.shape;
    shape.height.value = game_content::FieldNode::X;
    shape.height.range = height;
    shape.amplitude.value = game_content::FieldNode::Const(128.0);
    shape.amplitude.range = (0.0, 128.0);
    shape.overhang.noise.period = 1.0;
    shape.overhang.y_scale = y_scale;
    settings
}

/// Audit A78: at the bounds of the validated ranges, the land's heights are computed exactly and
/// refused as such (`game_content`'s `the_relief_is_bounded_at_both_ends` refuses anything
/// wider). Failed before the ranges existed: a height past the integers wrapped, and a world
/// that fits nowhere was taken.
#[test]
fn the_widest_relief_is_refused_with_its_exact_heights() {
    assert_eq!(
        WorldGenerator::new(SEED, &widest((-512.0, 512.0), 0.5), &full_registry()).err(),
        Some(WorldGenError::Invalid(vec![ContentError::LandOutOfWorld {
            lowest: -640,
            highest: 640,
        }]))
    );
}

/// The widest land that fits in the world, from its floor to its ceiling, generates whole
/// (audit A78). This crate is built with overflow checks for its tests: an integer that leaves
/// its type stops the test here, where it wraps in a release build.
#[test]
fn the_widest_relief_that_fits_generates() {
    for y_scale in [0.25, 4.0] {
        let settings = widest((-384.0, 383.0), y_scale);
        let generator = WorldGenerator::new(SEED, &settings, &full_registry()).unwrap();
        // The world's west edge and the foot of the slope, its middle, its top, the east edge.
        for x in [-1024, -13, 0, 11, 1023] {
            for y in WORLD_MIN_Y / 32..WORLD_MAX_Y / 32 {
                let _ = generator.generate_chunk(ChunkPos::new(x, y, 0));
            }
            for local in 0..32 {
                let height = generator.column(x * 32 + local, 0).height;
                assert!(
                    (WORLD_MIN_Y..WORLD_MAX_Y).contains(&height),
                    "chunk column {x}, block column {local}: {height}"
                );
            }
        }
    }
}

/// What generating costs, counted where the work happens (`WorldGenerator::work`), per
/// scenario from a fresh generator (empty caches) on one thread: exact on every machine, so
/// held like a golden (`reports/Performance regression tooling.md`, stage 1). A change here
/// is a change of how much work a chunk takes: check it is intended, and say why in the
/// commit, as for a golden hash. The cold cost of trees shows as nine chunk columns sampled
/// for one surface chunk.
#[expect(clippy::expect_used, reason = "test fixture: a panic fails the test")]
fn work_scenarios() -> Vec<(&'static str, GenerationWork)> {
    // The surface chunk at x = z = 0, found with a throwaway generator so the measured one
    // starts cold.
    let surface_of =
        |generator: WorldGenerator| BlockPos::new(0, generator.column(0, 0).height, 0).chunk();
    let mut scenarios = Vec::new();
    // A cold surface chunk of plain terrain.
    let surface = surface_of(generator(SEED));
    let terrain = generator(SEED);
    let _ = terrain.generate_chunk(surface);
    scenarios.push(("terrain_surface_cold", terrain.work()));
    // The whole chunk column of that terrain, floor to sky: which exit each chunk takes.
    let terrain = generator(SEED);
    for y in floor_chunk().y..=BlockPos::new(0, WORLD_MAX_Y - 1, 0).chunk().y {
        let _ = terrain.generate_chunk(ChunkPos::new(0, y, 0));
    }
    scenarios.push(("terrain_chunk_column", terrain.work()));
    // A cold surface chunk with trees.
    let surface = surface_of(tree_generator());
    let trees = tree_generator();
    let _ = trees.generate_chunk(surface);
    scenarios.push(("trees_surface_cold", trees.work()));
    // A cold chunk in the caves' band, below every terrain top (the caves' file has trees).
    let caves = cave_generator();
    let _ = caves.generate_chunk(ChunkPos::new(0, -2, 0));
    scenarios.push(("caves_band_cold", caves.work()));
    // The far view (ADR 0046): an estimated tile reads no chunk column, an exact level 1 tile
    // generates the chunks holding its tops (four chunk columns, with trees).
    let far = tree_generator();
    let key = game_voxel::TileKey::new(1, 0, 0).expect("tile (0, 0) of level 1 is in the world");
    let _ = far.surface_tile(key, game_worldgen::TilePath::Estimated);
    scenarios.push(("far_tile_estimated", far.work()));
    let far = tree_generator();
    let _ = far.surface_tile(key, game_worldgen::TilePath::Exact);
    scenarios.push(("far_tile_exact", far.work()));
    scenarios
}

/// GOLDEN (work counts): update only for an intended change of how much work generation
/// does, with the reason in the commit. `(scenario, work)`.
const WORK_GOLDEN: &[(&str, GenerationWork)] = &[
    (
        "terrain_surface_cold",
        GenerationWork {
            chunks: 1,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 1,
            column_samples: 1,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            tile_estimates: 0,
            exact_tiles: 0,
        },
    ),
    (
        "terrain_chunk_column",
        GenerationWork {
            chunks: 32,
            uniform_by_world_bounds: 21,
            uniform_by_column_bounds: 9,
            uniform_by_feature_view: 0,
            filled: 2,
            column_samples: 1,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            tile_estimates: 0,
            exact_tiles: 0,
        },
    ),
    // The trees' view draws the anchors of the 3×3 chunk columns around, but since forests
    // step F1b samples only its own chunk column: a neighbour's candidate reads its biome from
    // the 2D noises, then, once its chance passed, its own block column and its four
    // neighbours alone (150 block columns here, against nine chunk columns of 1,024 before).
    (
        "trees_surface_cold",
        GenerationWork {
            chunks: 1,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 1,
            column_samples: 1,
            feature_anchor_draws: 9,
            biome_samples: 144,
            anchor_columns: 150,
            feature_views: 1,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            tile_estimates: 0,
            exact_tiles: 0,
        },
    ),
    // A chunk below every terrain top samples only its own chunk column: no tree reaches it
    // (it lies under `solid_up_to`), so neither the neighbours nor the trees' view are needed.
    (
        "caves_band_cold",
        GenerationWork {
            chunks: 1,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 1,
            column_samples: 1,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 1,
            entrance_draws: 1,
            breached_tops: 0,
            tile_estimates: 0,
            exact_tiles: 0,
        },
    ),
    // The far view (ADR 0046): an estimated tile is its 1,024 samples of 2D noise, nothing
    // else; an exact level 1 tile samples its four chunk columns (and their trees) and
    // generates the seven chunks holding its tops.
    (
        "far_tile_estimated",
        GenerationWork {
            chunks: 0,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 0,
            column_samples: 0,
            feature_anchor_draws: 0,
            biome_samples: 0,
            anchor_columns: 0,
            feature_views: 0,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            tile_estimates: 1024,
            exact_tiles: 0,
        },
    ),
    (
        "far_tile_exact",
        GenerationWork {
            chunks: 7,
            uniform_by_world_bounds: 0,
            uniform_by_column_bounds: 0,
            uniform_by_feature_view: 0,
            filled: 7,
            column_samples: 4,
            feature_anchor_draws: 16,
            biome_samples: 256,
            anchor_columns: 150,
            feature_views: 4,
            cave_fields: 0,
            entrance_draws: 0,
            breached_tops: 0,
            tile_estimates: 0,
            exact_tiles: 1,
        },
    ),
];

#[test]
fn generation_work_is_pinned() {
    let measured = work_scenarios();
    for (name, work) in &measured {
        println!("{name}: {work:?}");
    }
    assert_eq!(
        measured, WORK_GOLDEN,
        "the work changed: see the printed table"
    );
}
