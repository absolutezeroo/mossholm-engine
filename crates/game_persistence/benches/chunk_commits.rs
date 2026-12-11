//! `cargo bench -p game_persistence --bench chunk_commits`: the tick commit of steps S4b-2 and
//! S4b-6 measured through the public API on a real file (step S4b-10 of
//! `reports/Chunk persistence S4b.md`), for the checkpoint scheduler's budget
//! (`chunk_checkpoints_per_tick`, default 64) and `shutdown_close_reserve_ms`.
//!
//! For `synchronous` NORMAL and FULL, and 1, 16 and 64 checkpoints per tick (each tick also
//! carries `EDITS` journal rows, like players editing), `TICKS` ticks are committed one after
//! the other (`call_blocking`, the writer's round trip: what the tick waits for at most if the
//! queue were empty), over `KEYS` chunk keys (new rows first, then upserts that delete the
//! journal). Printed: the commit time p50 / p95 / p99 / max, checkpoints per second, the
//! writer's shutdown time (its `wal_checkpoint(TRUNCATE)` and `optimize`) and the file size
//! per 10,000 saved chunks. Run it on the machine and disk the server runs on.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, DbSettings, Durability, JournalEdit, Request, TickBatch,
    WorldDb,
};
use game_protocol::{ChunkPayload, EncodedChunk};
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

/// Ticks committed per run.
const TICKS: usize = 300;
/// Journal rows per tick.
const EDITS: usize = 8;
/// Chunk keys the checkpoints go round.
const KEYS: usize = 10_000;

/// A chunk position for key index `index`: a square of columns at 8 heights.
fn position(index: usize) -> ChunkPos {
    #[expect(clippy::expect_used, reason = "a small index")]
    let index = i32::try_from(index).expect("small");
    let side = 50;
    ChunkPos::new(
        index % side - 25,
        (index / (side * side)) % 8 - 4,
        (index / side) % side - 25,
    )
}

#[expect(
    clippy::expect_used,
    reason = "positions near the origin are in the world"
)]
fn key(index: usize) -> ChunkKey {
    ChunkKey::of(position(index)).expect("in the world")
}

/// A paletted chunk like generated terrain (a few block kinds in layers, some noise): the
/// fixture of `chunk_loads`.
fn realistic_blob() -> ChunkBlob {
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

/// The worst case of an edited chunk: 16 block kinds at random over the whole chunk (4 bits a
/// cell, which zstd cannot shrink). Generated terrain is far smaller: in a prefilled world
/// 88 % of the chunks are uniform (4 bytes) and the others 200 to 1,700 bytes.
fn heavy_blob() -> ChunkBlob {
    let mut chunk = ChunkStorage::Uniform(BlockId(1));
    let mut state = 0x1234_5678_u64;
    for local in LocalPos::all() {
        // splitmix64: no pattern zstd could use.
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        let noise = (z ^ (z >> 31)) % 16;
        #[expect(clippy::expect_used, reason = "under 16")]
        chunk.set(local, BlockId(u16::try_from(noise).expect("small")));
    }
    chunk.compact();
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    let bytes = chunk.encode_compressed().expect("the chunk compresses");
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    let payload = ChunkPayload::Encoded(EncodedChunk::try_from(bytes).expect("fits a payload"));
    #[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
    ChunkBlob::from_payload(&payload).expect("a valid blob")
}

/// Tick `tick` with `per_tick` checkpoints: the next keys in turn, at a revision above any
/// row of theirs, and `EDITS` journal rows of other keys (the ones the next tick will
/// checkpoint).
fn batch(tick: usize, per_tick: usize, blob: &ChunkBlob) -> TickBatch {
    let revision = |tick: usize| ChunkRevision(u32::try_from(tick).unwrap_or(u32::MAX));
    let first = tick * per_tick;
    TickBatch {
        edits: (0..EDITS)
            .map(|i| JournalEdit {
                chunk: key((first + per_tick + i) % KEYS),
                revision: revision(tick * 2 + 1),
                #[expect(clippy::expect_used, reason = "a cell index under 32³")]
                local: LocalPos::from_index(u16::try_from(i * 97).expect("small"))
                    .expect("in the chunk"),
                block: BlockId(3),
            })
            .collect(),
        checkpoints: (0..per_tick)
            .map(|i| Checkpoint {
                chunk: key((first + i) % KEYS),
                revision: revision(tick * 2 + 2),
                blob: blob.clone(),
            })
            .collect(),
        ..Default::default()
    }
}

/// p50 / p95 / p99 / max of `samples`, in ms.
fn percentiles(mut samples: Vec<Duration>) -> String {
    samples.sort();
    let at = |q: f64| {
        let index = ((samples.len() as f64 - 1.0) * q).round() as usize;
        samples.get(index).map_or(0.0, |d| d.as_secs_f64() * 1e3)
    };
    format!(
        "p50 {:6.2} ms  p95 {:6.2} ms  p99 {:6.2} ms  max {:7.2} ms",
        at(0.50),
        at(0.95),
        at(0.99),
        at(1.0)
    )
}

fn file_size(path: &Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

#[expect(clippy::print_stdout, reason = "a bench prints its results")]
#[expect(
    clippy::expect_used,
    reason = "a bench without its database cannot run"
)]
fn run(dir: &Path, durability: Durability, per_tick: usize, blob: &ChunkBlob) {
    let path = dir.join(format!(
        "world-{durability:?}-{per_tick}-{}.sqlite",
        blob.bytes().len()
    ));
    let mut db = WorldDb::open(
        &path,
        DbSettings {
            durability,
            ..DbSettings::default()
        },
    )
    .expect("the database opens");
    let mut samples = Vec::with_capacity(TICKS);
    let started = Instant::now();
    for tick in 0..TICKS {
        let request = Request::CommitTick(batch(tick, per_tick, blob));
        let sent = Instant::now();
        db.client.call_blocking(request).expect("the tick commits");
        samples.push(sent.elapsed());
    }
    let total = started.elapsed();
    let saved = (TICKS * per_tick).min(KEYS);
    let closing = Instant::now();
    db.writer.shutdown().expect("closes");
    let closed = closing.elapsed();
    let bytes = file_size(&path);
    println!(
        "{durability:?}, {per_tick:2} checkpoints of {:5} B + {EDITS} rows a tick: {}  \
         {:7.0} checkpoints/s  shutdown {:6.1} ms  {:5.1} MiB per 10,000 chunks",
        blob.bytes().len(),
        percentiles(samples),
        (TICKS * per_tick) as f64 / total.as_secs_f64(),
        closed.as_secs_f64() * 1e3,
        bytes as f64 / saved as f64 * 10_000.0 / (1024.0 * 1024.0),
    );
}

#[expect(clippy::print_stdout, reason = "a bench prints its results")]
#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
fn main() {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("voxel-bench-commits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    let blob = realistic_blob();
    println!(
        "{TICKS} ticks per run, checkpoints of {} bytes, keys go round {KEYS}",
        blob.bytes().len()
    );
    for durability in [Durability::Normal, Durability::Full] {
        for per_tick in [1, 16, 64] {
            run(&dir, durability, per_tick, &blob);
        }
    }
    let heavy = heavy_blob();
    for durability in [Durability::Normal, Durability::Full] {
        for per_tick in [16, 64] {
            run(&dir, durability, per_tick, &heavy);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
