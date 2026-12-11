//! `cargo bench -p game_voxel --bench columns`: `ChunkStorage::differing_columns` on a
//! terrain-like chunk and the same chunk after one edit (what the client's grass compares when
//! an edit replaces a chunk). Its worst case reads every voxel of both chunks.

use divan::{Bencher, black_box};
use game_voxel::{BlockId, ChunkStorage, ColumnLayers, LocalPos};

/// Stone below a wavy surface, grass on top, air above: a paletted chunk like the terrain's.
fn terrain() -> ChunkStorage {
    let mut chunk = ChunkStorage::default();
    for z in 0..32_u16 {
        for x in 0..32_u16 {
            let surface = 12 + (x * 7 + z * 3) % 9;
            for y in 0..=surface {
                let block = if y == surface { BlockId(2) } else { BlockId(1) };
                if let Some(pos) = LocalPos::new(x, y, z) {
                    chunk.set(pos, block);
                }
            }
        }
    }
    chunk.compact();
    chunk
}

fn main() {
    divan::main();
}

#[divan::bench]
fn one_edit_all_layers(bencher: Bencher<'_, '_>) {
    let before = terrain();
    let mut after = before.clone();
    if let Some(pos) = LocalPos::new(9, 20, 17) {
        after.set(pos, BlockId(3));
    }
    bencher.bench(|| black_box(&before).differing_columns(black_box(&after), ColumnLayers::All));
}

#[divan::bench]
fn one_edit_bottom_layer(bencher: Bencher<'_, '_>) {
    let before = terrain();
    let mut after = before.clone();
    if let Some(pos) = LocalPos::new(9, 0, 17) {
        after.set(pos, BlockId(3));
    }
    bencher.bench(|| black_box(&before).differing_columns(black_box(&after), ColumnLayers::Bottom));
}
