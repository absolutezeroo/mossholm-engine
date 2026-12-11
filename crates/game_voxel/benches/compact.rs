//! `cargo bench -p game_voxel --bench compact`: `ChunkStorage::compact` on the chunks it
//! meets: a terrain-like chunk built by `set` (the generator's case: palette in first-seen
//! order), the same chunk already compact (a save or send of an unchanged chunk), one edit
//! later, and a direct chunk of more than 256 blocks narrowed back to a palette.

use divan::{Bencher, black_box};
use game_voxel::{BlockId, ChunkStorage, LocalPos};

/// Air above a wavy surface of grass over dirt over stone, written top down like the
/// generator does: a paletted chunk, not compacted.
fn terrain() -> ChunkStorage {
    let mut chunk = ChunkStorage::default();
    for z in 0..32_u16 {
        for x in 0..32_u16 {
            let surface = 12 + (x * 7 + z * 3) % 9;
            for y in (0..=surface).rev() {
                let block = match surface - y {
                    0 => BlockId(4),
                    1..=3 => BlockId(3),
                    _ => BlockId(1 + (x + z + y) % 2),
                };
                if let Some(pos) = LocalPos::new(x, y, z) {
                    chunk.set(pos, block);
                }
            }
        }
    }
    chunk
}

/// Every voxel its own block among 300, then all but 3 blocks cleared to air: direct storage
/// that compacts to a 2-bit palette.
fn narrowing_direct() -> ChunkStorage {
    let mut chunk = ChunkStorage::default();
    let positions = || (0..300_u16).filter_map(LocalPos::from_index);
    for (block, pos) in (1..).zip(positions()) {
        chunk.set(pos, BlockId(block));
    }
    for pos in positions().skip(3) {
        chunk.set(pos, BlockId::AIR);
    }
    chunk
}

fn main() {
    divan::main();
}

fn bench_compact(bencher: Bencher<'_, '_>, chunk: &ChunkStorage) {
    bencher
        .with_inputs(|| chunk.clone())
        .bench_local_refs(|chunk| chunk.compact());
}

#[divan::bench]
fn generated_terrain(bencher: Bencher<'_, '_>) {
    bench_compact(bencher, &terrain());
}

#[divan::bench]
fn already_compact(bencher: Bencher<'_, '_>) {
    let mut chunk = terrain();
    chunk.compact();
    bench_compact(bencher, &chunk);
}

#[divan::bench]
fn one_edit_after_compact(bencher: Bencher<'_, '_>) {
    let mut chunk = terrain();
    chunk.compact();
    if let Some(pos) = LocalPos::new(9, 30, 17) {
        chunk.set(pos, BlockId(7));
    }
    bench_compact(bencher, &chunk);
}

#[divan::bench]
fn direct_to_paletted(bencher: Bencher<'_, '_>) {
    bench_compact(bencher, black_box(&narrowing_direct()));
}
