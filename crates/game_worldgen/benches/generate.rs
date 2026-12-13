//! `cargo bench -p game_worldgen`: time to generate one chunk, by kind.

use std::sync::LazyLock;

use divan::{Bencher, black_box};
use game_content::WorldgenSettings;
use game_voxel::{BlockRegistry, ChunkPos};
use game_worldgen::WorldGenerator;

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
static REGISTRY: LazyLock<BlockRegistry> = LazyLock::new(|| {
    game_content::load_core_pack(
        game_content::test_support::CORE_DIR,
        game_content::test_support::CORE_MANIFEST,
        game_content::test_support::CORE_BLOCK_FILES,
    )
    .expect("the core pack loads")
});

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
static SETTINGS: LazyLock<WorldgenSettings> = LazyLock::new(|| {
    game_content::load_worldgen(
        include_str!("../../../content/mossholm/worldgen.ron"),
        &REGISTRY,
    )
    .expect("the core worldgen settings load")
});

#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
fn new_generator() -> WorldGenerator {
    WorldGenerator::new(42, &SETTINGS, &REGISTRY).expect("the core pack has the worldgen blocks")
}

/// Shared generator: its column cache is warm after the first iteration.
static GENERATOR: LazyLock<WorldGenerator> = LazyLock::new(new_generator);

fn main() {
    divan::main();
}

/// Mixed chunks crossing the surface, column data cached (layers, `set` per voxel, `compact`).
#[divan::bench(args = [ChunkPos::new(0, 0, 0), ChunkPos::new(-4, 0, 0), ChunkPos::new(3, 1, -9)])]
fn surface(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher.bench(|| GENERATOR.generate_chunk(black_box(pos)));
}

/// Same, on a fresh generator: includes the column data (climate, splines, biomes) that the
/// 32 vertical chunks of a column share. The generator is dropped outside the timing.
#[divan::bench(args = [ChunkPos::new(0, 0, 0), ChunkPos::new(-4, 0, 0), ChunkPos::new(3, 1, -9)])]
fn surface_cold(bencher: Bencher<'_, '_>, pos: ChunkPos) {
    bencher
        .with_inputs(new_generator)
        .bench_local_values(|generator| {
            let chunk = generator.generate_chunk(black_box(pos));
            (generator, chunk)
        });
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
