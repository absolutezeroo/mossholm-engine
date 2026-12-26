//! The land as generated: continuous across chunks and biomes, its surface blocks, its floor, and
//! the heights a world can hold.

use std::collections::BTreeMap;

use game_content::{ContentError, worldgen::WorldgenSettings};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, LocalPos, WORLD_MAX_Y, WORLD_MIN_Y};
use game_worldgen::{WorldGenError, WorldGenerator};

use super::{SEED, base_points, floor_chunk, full_registry, generator, registry, settings};

/// Largest difference of top solid block between neighbouring columns anywhere. The W2
/// surface steps by at most 8 (6 measured over about a million columns with seed 42), and
/// the 3D density keeps the top within 26 blocks of it (mountains' reach), so overhang lips
/// and cliffs step by at most 8 + 2 × 26 (36 measured over 1.6 million columns). A seam
/// between chunks would still show as a jump of a hundred blocks or more.
const MAX_STEP: i32 = 60;
/// Same in plains and across biome borders: no cliff (3 measured in W2, 4 with the density).
const GENTLE_STEP: i32 = 4;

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
    shape.height.value = game_content::worldgen::FieldNode::X;
    shape.height.range = height;
    shape.amplitude.value = game_content::worldgen::FieldNode::Const(128.0);
    shape.amplitude.range = (0.0, 128.0);
    shape.overhang.noise.period = 1.0;
    shape.overhang.y_scale = y_scale;
    settings
}

/// At the bounds of the validated ranges, the land's heights are computed exactly and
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

/// The widest land that fits in the world, from its floor to its ceiling, generates whole. This
/// crate is built with overflow checks for its tests: an integer that leaves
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
