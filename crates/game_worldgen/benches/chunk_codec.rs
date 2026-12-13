//! `cargo bench -p game_worldgen --bench chunk_codec`: the chunk compression bench of
//! ADR 0005 (note of 2026-12-07). Candidates: lz4 (`lz4_flex`, block format) and zstd at
//! levels 1 and 3 (`zstd::bulk`), on the real output of `ChunkStorage::encode` for the
//! generated chunks around the origin that are not uniform (uniform chunks are sent as
//! `ChunkPayload::Uniform`, a few bytes, never compressed).
//!
//! Before the timings, `main` prints the compression ratio of each candidate over the sample:
//! the ratio decides the bytes on the wire and on disk, the timings what it costs per chunk.

use std::sync::LazyLock;

use divan::counter::ItemsCount;
use divan::{Bencher, black_box};
use game_content::WorldgenSettings;
use game_voxel::{BlockRegistry, ChunkPos, ChunkStorage};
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

/// Half width, in chunks, of the square of columns sampled around the origin.
const SAMPLE_HALF_WIDTH: i32 = 8;
/// Chunk heights sampled: the surface band of the core worldgen.
const SAMPLE_Y: std::ops::RangeInclusive<i32> = -2..=3;

/// The encoded bytes of every non-uniform chunk of the sample.
#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
static SAMPLE: LazyLock<Vec<Vec<u8>>> = LazyLock::new(|| {
    let generator = WorldGenerator::new(42, &SETTINGS, &REGISTRY)
        .expect("the core pack has the worldgen blocks");
    let mut sample = Vec::new();
    for x in -SAMPLE_HALF_WIDTH..SAMPLE_HALF_WIDTH {
        for z in -SAMPLE_HALF_WIDTH..SAMPLE_HALF_WIDTH {
            for y in SAMPLE_Y {
                let chunk = generator.generate_chunk(ChunkPos::new(x, y, z));
                if !matches!(chunk, ChunkStorage::Uniform(_)) {
                    sample.push(chunk.encode());
                }
            }
        }
    }
    sample
});

#[derive(Clone, Copy, Debug)]
enum Codec {
    Lz4,
    Zstd1,
    Zstd3,
}

impl Codec {
    const ALL: [Self; 3] = [Self::Lz4, Self::Zstd1, Self::Zstd3];

    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    fn compress(self, bytes: &[u8]) -> Vec<u8> {
        match self {
            Self::Lz4 => lz4_flex::block::compress(bytes),
            Self::Zstd1 => zstd::bulk::compress(bytes, 1).expect("zstd compresses"),
            Self::Zstd3 => zstd::bulk::compress(bytes, 3).expect("zstd compresses"),
        }
    }

    /// Decompresses into `out`, whose length is the encoded size (known to the receiver
    /// through a length prefix in a real format).
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    fn decompress(self, compressed: &[u8], out: &mut [u8]) -> usize {
        match self {
            Self::Lz4 => {
                lz4_flex::block::decompress_into(compressed, out).expect("lz4 decompresses")
            }
            Self::Zstd1 | Self::Zstd3 => {
                zstd::bulk::decompress_to_buffer(compressed, out).expect("zstd decompresses")
            }
        }
    }
}

#[expect(
    clippy::print_stdout,
    reason = "the bench prints its compression ratios next to divan's timing table"
)]
fn main() {
    let raw: usize = SAMPLE.iter().map(Vec::len).sum();
    let count = SAMPLE.len();
    println!(
        "sample: {count} non-uniform chunks, {raw} encoded bytes ({} per chunk)",
        raw / count.max(1)
    );
    for codec in Codec::ALL {
        let compressed: usize = SAMPLE.iter().map(|b| codec.compress(b).len()).sum();
        println!(
            "{codec:?}: {compressed} bytes ({} per chunk), ratio {:.2}",
            compressed / count.max(1),
            raw as f64 / compressed.max(1) as f64
        );
    }
    divan::main();
}

/// Compressing every chunk of the sample (the server does it once per chunk revision).
#[divan::bench(args = Codec::ALL)]
fn compress(bencher: Bencher<'_, '_>, codec: Codec) {
    bencher.counter(ItemsCount::new(SAMPLE.len())).bench(|| {
        for bytes in SAMPLE.iter() {
            black_box(codec.compress(black_box(bytes)));
        }
    });
}

/// Decompressing every chunk of the sample (each client, for each chunk it receives).
#[divan::bench(args = Codec::ALL)]
fn decompress(bencher: Bencher<'_, '_>, codec: Codec) {
    let compressed: Vec<(Vec<u8>, usize)> = SAMPLE
        .iter()
        .map(|b| (codec.compress(b), b.len()))
        .collect();
    let mut out = vec![0u8; SAMPLE.iter().map(Vec::len).max().unwrap_or(0)];
    bencher
        .counter(ItemsCount::new(compressed.len()))
        .bench_local(|| {
            for (bytes, len) in &compressed {
                black_box(codec.decompress(black_box(bytes), &mut out[..*len]));
            }
        });
}
