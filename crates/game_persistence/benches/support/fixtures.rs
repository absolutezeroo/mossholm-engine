//! What the chunk benches share: the realistic chunk they save, the positions of saved chunks
//! and the percentiles they print. Included by each bench with
//! `#[path = "support/fixtures.rs"] mod fixtures;` (a file directly in `benches/` would be a
//! bench of its own).

use std::time::Duration;

use game_persistence::ChunkBlob;
use game_protocol::{ChunkPayload, EncodedChunk};
use game_voxel::{BlockId, ChunkPos, ChunkStorage, LocalPos};

/// A saved chunk's position for index `index`: a square of 50 × 50 columns at 8 heights,
/// around the origin.
pub fn position(index: i32) -> ChunkPos {
    let side = 50;
    ChunkPos::new(
        index % side - 25,
        (index / (side * side)) % 8 - 4,
        (index / side) % side - 25,
    )
}

/// A paletted chunk like generated terrain (a few block kinds in layers, some noise), as the
/// wire's zstd bytes.
pub fn realistic_blob() -> ChunkBlob {
    let mut chunk = ChunkStorage::Uniform(BlockId(1));
    for (i, local) in LocalPos::all().enumerate() {
        let layer = local.y() / 6;
        let noise = (i.wrapping_mul(2_654_435_761) >> 13) % 7;
        let block = match (layer, noise) {
            (0, _) => 1,
            (1, 0) => 4,
            (1, _) => 2,
            (2, n) if n < 2 => 3,
            (2, _) => 2,
            _ => 0,
        };
        chunk.set(local, BlockId(block));
    }
    chunk.compact();
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    let bytes = chunk.encode_compressed().expect("the chunk compresses");
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    let payload = ChunkPayload::Encoded(EncodedChunk::try_from(bytes).expect("fits a payload"));
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    ChunkBlob::from_payload(&payload).expect("a valid blob")
}

/// p50, p95, p99 and max of `samples` (zero when there are none).
pub fn percentiles(mut samples: Vec<Duration>) -> [Duration; 4] {
    samples.sort();
    let at = |q: f64| {
        let index = ((samples.len() as f64 - 1.0) * q).round() as usize;
        samples.get(index).copied().unwrap_or_default()
    };
    [at(0.50), at(0.95), at(0.99), at(1.0)]
}
