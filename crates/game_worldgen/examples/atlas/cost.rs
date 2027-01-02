//! What a region costs to generate: its time, and the work counted while it was made.

use std::hint::black_box;
use std::time::Instant;

use game_voxel::{CHUNK_SIZE, ChunkPos, WORLD_MAX_Y, WORLD_MIN_Y};
use game_worldgen::WorldGenerator;

/// Chunk columns along the side of a region.
const SIDE: i32 = 4;

/// Every chunk of the region of block column `(x, z)`, made by `fresh`, a generator that made nothing yet and has the
/// seed and the settings of `world`: a region costs the same whatever was asked before it. Six u32: microseconds, then
/// how many chunks were filled, chunk columns sampled, columns read for features, cave fields and draws of veins.
#[expect(
    clippy::disallowed_methods,
    reason = "a measuring tool: it reads the clock"
)]
pub(super) fn cost(
    world: &WorldGenerator,
    fresh: WorldGenerator,
    (x, z): (i32, i32),
    out: &mut Vec<u8>,
) {
    // The pass over the watercourses is the world's, and no region's: here it is over, before the clock starts.
    black_box(world.column(x, z));
    let fresh = fresh.sharing_courses(world);
    let first = |c: i32| c.div_euclid(SIDE * CHUNK_SIZE) * SIDE;
    let (cx, cz) = (first(x), first(z));
    let started = Instant::now();
    for (dx, dz) in (0..SIDE).flat_map(|dz| (0..SIDE).map(move |dx| (dx, dz))) {
        for cy in WORLD_MIN_Y / CHUNK_SIZE..WORLD_MAX_Y / CHUNK_SIZE {
            black_box(fresh.generate(ChunkPos::new(cx + dx, cy, cz + dz)));
        }
    }
    let spent = started.elapsed();
    let work = fresh.work();
    let counted = [
        work.filled,
        work.column_samples,
        work.anchor_columns,
        work.cave_fields,
        work.vein_draws,
    ];
    out.extend(
        u32::try_from(spent.as_micros())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    for count in counted {
        out.extend(u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
    }
}
