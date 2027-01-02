//! What a region is made of and what it costs: its time, the work counted while it was made, and its ores by height.

use std::hint::black_box;
use std::time::Instant;

use game_voxel::{BlockId, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos, WORLD_MAX_Y, WORLD_MIN_Y};
use game_worldgen::{Generated, WorldGenerator};

/// Chunk columns along the side of a region.
const SIDE: i32 = 4;
/// The chunks of a chunk column, from the lowest.
const LAYERS: std::ops::Range<i32> = WORLD_MIN_Y / CHUNK_SIZE..WORLD_MAX_Y / CHUNK_SIZE;

/// Every chunk of the region of block column `(x, z)`, made by `fresh`, a generator that made nothing yet and has the
/// seed and the settings of `world`: a region costs the same whatever was asked before it. In u32: microseconds, then
/// how many chunks were filled, chunk columns sampled, columns read for features, cave fields and draws of veins; then
/// for each of `ores` how many blocks of it each layer of chunks holds, from the lowest.
pub(super) fn region(
    world: &WorldGenerator,
    fresh: WorldGenerator,
    ores: &[(String, Vec<BlockId>)],
    (x, z): (i32, i32),
    out: &mut Vec<u8>,
) {
    // The pass over the watercourses is the world's, and no region's: here it is over, before the clock starts.
    black_box(world.column(x, z));
    let fresh = fresh.sharing_courses(world);
    let (made, micros) = timed(&fresh, (x, z));
    let work = fresh.work();
    let counted = [
        micros,
        work.filled,
        work.column_samples,
        work.anchor_columns,
        work.cave_fields,
        work.vein_draws,
    ];
    let counted = counted.into_iter().chain(by_layer(&made, ores));
    out.extend(counted.flat_map(|count| u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes()));
}

/// The chunks of the region of block column `(x, z)`, each column from the lowest, and the microseconds they took.
#[expect(
    clippy::disallowed_methods,
    reason = "a measuring tool: it reads the clock"
)]
fn timed(fresh: &WorldGenerator, (x, z): (i32, i32)) -> (Vec<Generated>, u64) {
    let first = |c: i32| c.div_euclid(SIDE * CHUNK_SIZE) * SIDE;
    let (cx, cz) = (first(x), first(z));
    let columns = (0..SIDE).flat_map(|dz| (0..SIDE).map(move |dx| (cx + dx, cz + dz)));
    let places: Vec<ChunkPos> = columns
        .flat_map(|(x, z)| LAYERS.map(move |y| ChunkPos::new(x, y, z)))
        .collect();
    let started = Instant::now();
    let made = places.iter().map(|&pos| fresh.generate(pos)).collect();
    let micros = u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX);
    (made, micros)
}

/// How many blocks of each ore each layer of chunks holds.
fn by_layer(made: &[Generated], ores: &[(String, Vec<BlockId>)]) -> Vec<u64> {
    let layers = LAYERS.len();
    // By the id of a block, which ore it is.
    let mut which: Vec<Option<usize>> = Vec::new();
    for (ore, (_, blocks)) in ores.iter().enumerate() {
        for block in blocks {
            let id = usize::from(block.0);
            if which.len() <= id {
                which.resize(id + 1, None);
            }
            if let Some(known) = which.get_mut(id) {
                *known = Some(ore);
            }
        }
    }
    let of = |block: BlockId| which.get(usize::from(block.0)).copied().flatten();
    let mut counts = vec![0; layers * ores.len()];
    for (i, chunk) in made.iter().enumerate() {
        // One block alone is rock or air.
        if matches!(chunk.blocks, ChunkStorage::Uniform(_)) {
            continue;
        }
        for ore in LocalPos::all().filter_map(|at| of(chunk.blocks.get(at))) {
            if let Some(count) = counts.get_mut(ore * layers + i % layers) {
                *count += 1;
            }
        }
    }
    counts
}
