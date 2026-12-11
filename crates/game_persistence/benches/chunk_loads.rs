//! `cargo bench -p game_persistence --bench chunk_loads`: the chunk load path of step S4b-3,
//! measured through the public API (`WorldDb`, `ChunkLoads`) on a real file, for the
//! existence-index decision of step S4b-5 (`research_notes/Chunk existence index/`).
//!
//! Fixture: `CHUNKS` checkpoints of a realistic paletted chunk (zstd level 1, the wire's
//! bytes) committed in ticks of `PER_TICK`, in a temporary folder. Then, for 1, 2 and 4
//! readers:
//!
//! - latency of one load at a time (`load_blocking`): hits (saved chunks) and misses (chunks
//!   never saved, the case of a new world), p50 / p95 / p99 / max in µs;
//! - throughput with `WINDOW` load tasks in flight (`load`, each awaiting its own answer, as
//!   the server's acquire tasks do), hits then misses, in loads/s.
//!
//! Then (step S4b-10), with 2 readers, the same one-at-a-time hits while the writer commits a
//! tick of `PER_TICK` checkpoints every `TICK` (the checkpoint scheduler's default budget, at
//! the server's rate): what a load costs while explored chunks are being saved.
//!
//! In the server each acquire task awaits its own answer on its pool; this measures the path itself,
//! not that wait. Run it on the machine and disk the server runs on.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, ChunkLoads, DbSettings, Request, TickBatch, WorldDb,
};
use game_protocol::{ChunkPayload, EncodedChunk};
use game_voxel::{BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos};

/// Checkpoints saved before measuring.
const CHUNKS: i32 = 10_000;
/// Checkpoints per committed tick while filling.
const PER_TICK: usize = 64;
/// Loads measured one at a time, per kind.
const SINGLE: usize = 2_000;
/// Loads in flight for the throughput runs.
const WINDOW: usize = 64;
/// Loads per throughput run.
const THROUGHPUT: usize = 10_000;
/// The server's tick, the pace of the concurrent writes.
const TICK: Duration = Duration::from_millis(33);

/// A saved chunk's position: a square of columns at 8 heights.
fn saved(index: i32) -> ChunkPos {
    let side = 50;
    ChunkPos::new(
        index % side - 25,
        (index / (side * side)) % 8 - 4,
        (index / side) % side - 25,
    )
}

/// A position never saved: far from the saved square.
fn unsaved(index: i32) -> ChunkPos {
    ChunkPos::new(500 + index % 100, 0, 500 + index / 100)
}

/// A paletted chunk like generated terrain (a few block kinds in layers, some noise).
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

#[expect(clippy::print_stdout, reason = "a bench prints its results")]
#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
fn fill(db: &mut WorldDb) {
    let blob = realistic_blob();
    println!(
        "fixture: {CHUNKS} checkpoints of {} bytes",
        blob.bytes().len()
    );
    let positions: Vec<ChunkPos> = (0..CHUNKS).map(saved).collect();
    for tick in positions.chunks(PER_TICK) {
        let batch = TickBatch {
            edits: Vec::new(),
            checkpoints: tick
                .iter()
                .map(|&pos| Checkpoint {
                    chunk: ChunkKey::of(pos).expect("in the world"),
                    revision: ChunkRevision(1),
                    blob: blob.clone(),
                })
                .collect(),
            ..Default::default()
        };
        db.client
            .call_blocking(Request::CommitTick(batch))
            .expect("the fixture commits");
    }
}

/// p50 / p95 / p99 / max of `samples`, in µs.
fn percentiles(mut samples: Vec<Duration>) -> String {
    samples.sort();
    let at = |q: f64| {
        let index = ((samples.len() as f64 - 1.0) * q).round() as usize;
        samples.get(index).map_or(0.0, |d| d.as_secs_f64() * 1e6)
    };
    format!(
        "p50 {:7.1} µs  p95 {:7.1} µs  p99 {:7.1} µs  max {:8.1} µs",
        at(0.50),
        at(0.95),
        at(0.99),
        at(1.0)
    )
}

#[expect(
    clippy::expect_used,
    reason = "a bench that cannot reach its database cannot run"
)]
fn one_at_a_time(loads: &ChunkLoads, keys: impl Iterator<Item = ChunkPos>) -> String {
    let mut samples = Vec::with_capacity(SINGLE);
    for pos in keys {
        let key = ChunkKey::of(pos).expect("in the world");
        let started = Instant::now();
        let answer = loads.load_blocking(key);
        samples.push(started.elapsed());
        assert!(answer.is_ok(), "{answer:?}");
    }
    percentiles(samples)
}

/// `THROUGHPUT` loads as tasks on a current-thread runtime, `WINDOW` of them in flight, each
/// awaiting its own answer (as the server's acquire tasks do).
#[expect(
    clippy::expect_used,
    reason = "a bench that cannot reach its database cannot run"
)]
fn throughput(loads: &ChunkLoads, key: impl Fn(i32) -> ChunkPos) -> f64 {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime");
    runtime.block_on(async {
        let started = Instant::now();
        let mut in_flight = tokio::task::JoinSet::<game_persistence::LoadAnswer>::new();
        for sent in 0..THROUGHPUT {
            if in_flight.len() == WINDOW {
                let answer = in_flight
                    .join_next()
                    .await
                    .expect("a task")
                    .expect("joined");
                assert!(answer.is_ok(), "{answer:?}");
            }
            let pos = key(i32::try_from(sent).expect("small") % CHUNKS);
            let loads = loads.clone();
            in_flight
                .spawn(async move { loads.load(ChunkKey::of(pos).expect("in the world")).await });
        }
        while let Some(answer) = in_flight.join_next().await {
            let answer = answer.expect("joined");
            assert!(answer.is_ok(), "{answer:?}");
        }
        THROUGHPUT as f64 / started.elapsed().as_secs_f64()
    })
}

#[expect(clippy::print_stdout, reason = "a bench prints its results")]
#[expect(clippy::expect_used, reason = "a bench without its fixture cannot run")]
fn main() {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("voxel-bench-loads-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary folder");
    let path = dir.join("world.sqlite");
    {
        let mut db = WorldDb::open(&path, DbSettings::default()).expect("the database opens");
        let started = Instant::now();
        fill(&mut db);
        println!("filled in {:.2} s", started.elapsed().as_secs_f64());
        db.writer.shutdown().expect("closes");
    }
    for readers in [1, 2, 4] {
        let db = WorldDb::open(
            &path,
            DbSettings {
                read_connections: readers,
                ..DbSettings::default()
            },
        )
        .expect("the database opens");
        println!("\n{readers} reader(s)");
        // Warm the page cache like a running server would have it.
        let _ = one_at_a_time(&db.loads, (0..SINGLE as i32).map(saved));
        println!(
            "  hit,  one at a time: {}",
            one_at_a_time(&db.loads, (0..SINGLE as i32).map(saved))
        );
        println!(
            "  miss, one at a time: {}",
            one_at_a_time(&db.loads, (0..SINGLE as i32).map(unsaved))
        );
        println!(
            "  hit,  window {WINDOW}: {:9.0} loads/s",
            throughput(&db.loads, saved)
        );
        println!(
            "  miss, window {WINDOW}: {:9.0} loads/s",
            throughput(&db.loads, unsaved)
        );
        db.writer.shutdown().expect("closes");
    }
    while_writing(&path);
    let _ = std::fs::remove_dir_all(&dir);
}

/// One-at-a-time hits with 2 readers while another thread commits a tick of `PER_TICK`
/// checkpoints (of saved keys, upserts) every `TICK`, as the checkpoint scheduler does.
#[expect(clippy::print_stdout, reason = "a bench prints its results")]
#[expect(
    clippy::expect_used,
    reason = "a bench without its database cannot run"
)]
fn while_writing(path: &std::path::Path) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(
        path,
        DbSettings {
            read_connections: 2,
            ..DbSettings::default()
        },
    )
    .expect("the database opens");
    let blob = realistic_blob();
    let stop = Arc::new(AtomicBool::new(false));
    let writing = std::thread::spawn({
        let stop = Arc::clone(&stop);
        move || {
            let mut ticks = 0_u32;
            let mut next = Instant::now();
            while !stop.load(Ordering::Relaxed) {
                let first = (ticks as usize * PER_TICK) % CHUNKS as usize;
                let batch = TickBatch {
                    edits: Vec::new(),
                    checkpoints: (0..PER_TICK)
                        .map(|i| Checkpoint {
                            chunk: ChunkKey::of(saved(
                                i32::try_from((first + i) % CHUNKS as usize).expect("small"),
                            ))
                            .expect("in the world"),
                            revision: ChunkRevision(2 + ticks),
                            blob: blob.clone(),
                        })
                        .collect(),
                    ..Default::default()
                };
                client
                    .call_blocking(Request::CommitTick(batch))
                    .expect("the tick commits");
                ticks += 1;
                next += TICK;
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
            ticks
        }
    });
    // Warm the page cache, then measure while the writes go on.
    let _ = one_at_a_time(&loads, (0..SINGLE as i32).map(saved));
    println!(
        "\n2 readers, the writer committing {PER_TICK} checkpoints every {} ms",
        TICK.as_millis()
    );
    println!(
        "  hit,  one at a time: {}",
        one_at_a_time(&loads, (0..SINGLE as i32).map(saved))
    );
    println!(
        "  miss, one at a time: {}",
        one_at_a_time(&loads, (0..SINGLE as i32).map(unsaved))
    );
    stop.store(true, Ordering::Relaxed);
    let ticks = writing.join().expect("the writing thread");
    println!("  ({ticks} ticks committed meanwhile)");
    drop(loads);
    writer.shutdown().expect("closes");
}
