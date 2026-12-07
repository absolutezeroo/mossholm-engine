//! `cargo bench -p game_worldgen`: time to generate one chunk, by kind.

use std::sync::LazyLock;

use divan::{Bencher, black_box};
use game_voxel::ChunkPos;
use game_worldgen::WorldGenerator;

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
static GENERATOR: LazyLock<WorldGenerator> = LazyLock::new(|| {
    let registry = game_content::load_core_pack(
        include_str!("../../../content/core/pack.ron"),
        include_str!("../../../content/core/blocks.ron"),
    )
    .expect("the core pack loads");
    WorldGenerator::new(42, &registry).expect("the core pack has the worldgen blocks")
});

fn main() {
    divan::main();
}

/// Mixed chunks crossing the surface (heightmap, layers, `set` per voxel, `compact`).
#[divan::bench(args = [ChunkPos::new(0, 0, 0), ChunkPos::new(-4, 0, 0)])]
fn surface(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher.bench(|| GENERATOR.generate_chunk(black_box(pos)));
}

/// Uniform chunks: global early exit (high air, deep stone) and per-column early exit.
#[divan::bench(args = [ChunkPos::new(0, 8, 0), ChunkPos::new(0, -8, 0), ChunkPos::new(0, -1, 0)])]
fn uniform(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher.bench(|| GENERATOR.generate_chunk(black_box(pos)));
}

/// The world floor: bedrock with a hashed top, otherwise stone.
#[divan::bench]
fn bedrock(bencher: Bencher<'_, '_>) {
    bencher.bench(|| GENERATOR.generate_chunk(black_box(ChunkPos::new(-3, -16, 2))));
}
