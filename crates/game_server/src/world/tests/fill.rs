//! Fill tests of step S4b-5d (acceptance B of `reports/Chunk existence index.md`): one stream
//! fills its cylinder from nothing, without a database, on a new world (every lookup a miss),
//! on a saved world (every lookup a hit) and on a half-saved one. The deterministic tests wait
//! after each update until every task started in it is finished, so that "every lookup answers
//! within its tick" holds by construction: they check the scheduling (no tick added by the
//! lookups, nothing saved ever generated), not the machine. The paced radius-32 variant
//! (`#[ignore]`, real generator, real time) measures it on the machine.

use std::path::PathBuf;

use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, ChunkLoads, DbClient, DbSettings, Request, TickBatch, WorldDb,
    WriterThread,
};
use game_protocol::ChunkPayload;
use game_voxel::ChunkRevision;

use super::*;

/// The cylinder of the deterministic tests: radius 8, half-height 4 (1,773 chunks).
const FILL: Interest = match Interest::new(8, 4) {
    Some(interest) => interest,
    None => panic!("valid"),
};
const CENTRE: ChunkPos = ChunkPos::new(0, 0, 0);
/// What a stub-generated chunk holds, and a saved one (so a chunk tells where it came from).
const GENERATED: BlockId = BlockId(1);
const SAVED: BlockId = BlockId(2);
const SAVED_REVISION: ChunkRevision = ChunkRevision(5);

/// A fresh folder, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new(test: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("voxel-fill-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A world database in `dir` holding `saved` as checkpoints (uniform `SAVED`, at
/// `SAVED_REVISION`), written in checkpoint-only ticks of 64 like a prefilled world.
fn saved_world(dir: &TempDir, saved: &[ChunkPos]) -> (ChunkLoads, DbClient, WriterThread) {
    let WorldDb {
        mut client,
        loads,
        writer,
        ..
    } = WorldDb::open(&dir.0.join("world.sqlite"), DbSettings::default()).unwrap();
    let blob = ChunkBlob::from_payload(&ChunkPayload::Uniform(SAVED)).unwrap();
    for batch in saved.chunks(64) {
        let checkpoints = batch
            .iter()
            .map(|&pos| Checkpoint {
                chunk: ChunkKey::of(pos).unwrap(),
                revision: SAVED_REVISION,
                blob: blob.clone(),
            })
            .collect();
        client
            .call_blocking(Request::CommitTick(TickBatch {
                edits: Vec::new(),
                checkpoints,
                ..Default::default()
            }))
            .unwrap();
    }
    (loads, client, writer)
}

/// How a fill went.
struct Filled {
    app: App,
    /// Server updates until every chunk of the cylinder was in the world.
    ticks: u32,
    /// The chunks the generator was called for.
    generated: Vec<ChunkPos>,
    /// How long each server update took.
    updates: Vec<Duration>,
}

/// Fills `interest` around `CENTRE` with the stub generator, from `loads` if given; when
/// `paced`, real time (one update per `TICK_DURATION`, tasks not waited for), else every
/// update's tasks finished before the next.
fn fill(
    interest: Interest,
    loads: Option<ChunkLoads>,
    client: Option<DbClient>,
    generator: Option<ChunkGenerator>,
) -> Filled {
    let generated = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&generated);
    let stub = ChunkGenerator::from_fn(move |pos| {
        calls.lock().unwrap().push(pos);
        ChunkStorage::Uniform(GENERATED)
    });
    let paced = generator.is_some();
    let mut app = app(generator.unwrap_or(stub), WorldLimits::default());
    if let Some(loads) = loads {
        app.insert_resource(WorldLoads(loads));
    }
    if let Some(client) = client {
        app.insert_resource(WorldDatabase(client));
    }
    add_stream(&mut app, interest, CENTRE);
    let wanted = interest.wanted(CENTRE).len();
    let mut ticks = 0;
    let mut updates = Vec::new();
    // A lookup that never answers must fail fast here, not after the paced test's minutes.
    let deadline = Instant::now() + Duration::from_secs(if paced { 600 } else { 60 });
    while app.world().resource::<VoxelWorld>().len() < wanted {
        assert!(Instant::now() < deadline, "not filled in time");
        let started = Instant::now();
        tick(&mut app);
        updates.push(started.elapsed());
        ticks += 1;
        if paced {
            std::thread::sleep(game_sim::TICK_DURATION.saturating_sub(started.elapsed()));
        } else {
            while !app.world().resource::<ChunkGeneration>().all_finished() {
                assert!(Instant::now() < deadline, "tasks never finish");
                std::thread::sleep(Duration::from_micros(200));
            }
        }
    }
    let generated = generated.lock().unwrap().clone();
    Filled {
        app,
        ticks,
        generated,
        updates,
    }
}

/// The block and the revision the world holds at `pos`.
fn held(app: &App, pos: ChunkPos) -> (Option<ChunkStorage>, Option<ChunkRevision>) {
    let chunk = app.world().resource::<VoxelWorld>().chunk(pos).cloned();
    let revision = match app.world().resource::<ChunkMessages>().0.get(&pos) {
        Some(WorldToClient::ChunkData { revision, .. }) => Some(*revision),
        _ => None,
    };
    (chunk, revision)
}

/// Acceptance B1 to B4: the lookups add no tick to a fill, and nothing saved is ever
/// generated.
#[test]
fn a_fill_takes_no_more_ticks_with_the_database_and_never_generates_a_saved_chunk() {
    let wanted = FILL.wanted(CENTRE);
    let n = wanted.len();
    assert_eq!(n, 1773);
    let per_tick = WorldLimits::default().generation_tasks_per_tick;

    // B1: no database, the reference: a tick starts `per_tick` acquires, the next one
    // integrates them.
    let reference = fill(FILL, None, None, None);
    let b1 = reference.ticks;
    assert_eq!(b1 as usize, n.div_ceil(per_tick) + 1);
    assert_eq!(reference.generated.len(), n);

    // B2: a new world, every lookup a miss: the same ticks, every acquire integrated in the
    // update after it started.
    let dir = TempDir::new("new");
    let (loads, _client, writer) = saved_world(&dir, &[]);
    let new = fill(FILL, Some(loads), None, None);
    assert_eq!(new.ticks, b1, "the lookups added ticks");
    assert_eq!(new.generated.len(), n);
    let generation = new.app.world().resource::<ChunkGeneration>();
    assert_eq!(generation.acquire_updates, [n as u64, 0, 0]);
    assert_eq!(generation.lookup_waits.iter().sum::<u64>(), n as u64);
    assert_eq!((generation.loaded, generation.generated), (0, n as u64));
    drop(new);
    writer.shutdown().unwrap();

    // B3: a saved world, every lookup a hit: no more ticks, no generator call, every chunk
    // its saved blocks at its saved revision.
    let dir = TempDir::new("saved");
    let (loads, _client, writer) = saved_world(&dir, &wanted);
    let saved = fill(FILL, Some(loads), None, None);
    assert!(saved.ticks <= b1, "{} > {b1}", saved.ticks);
    assert!(saved.generated.is_empty(), "{:?}", saved.generated);
    for &pos in &wanted {
        assert_eq!(
            held(&saved.app, pos),
            (Some(ChunkStorage::Uniform(SAVED)), Some(SAVED_REVISION)),
            "{pos:?}"
        );
    }
    let generation = saved.app.world().resource::<ChunkGeneration>();
    assert_eq!((generation.loaded, generation.generated), (n as u64, 0));
    assert_eq!(generation.acquire_updates, [n as u64, 0, 0]);
    assert_eq!(generation.lookup_waits.iter().sum::<u64>(), n as u64);
    drop(saved);
    writer.shutdown().unwrap();

    // B4: half the columns saved: those are read, never generated; the others generated.
    let half: Vec<ChunkPos> = wanted
        .iter()
        .copied()
        .filter(|pos| (pos.x + pos.z).rem_euclid(2) == 0)
        .collect();
    let dir = TempDir::new("half");
    let (loads, _client, writer) = saved_world(&dir, &half);
    let mixed = fill(FILL, Some(loads), None, None);
    assert!(mixed.ticks <= b1, "{} > {b1}", mixed.ticks);
    assert_eq!(mixed.generated.len(), n - half.len());
    assert!(
        mixed.generated.iter().all(|pos| !half.contains(pos)),
        "a saved chunk was generated"
    );
    for &pos in &wanted {
        let (chunk, revision) = held(&mixed.app, pos);
        if half.contains(&pos) {
            assert_eq!(
                (chunk, revision),
                (Some(ChunkStorage::Uniform(SAVED)), Some(SAVED_REVISION)),
                "{pos:?}"
            );
        } else {
            assert_eq!(chunk, Some(ChunkStorage::Uniform(GENERATED)), "{pos:?}");
        }
    }
    let generation = mixed.app.world().resource::<ChunkGeneration>();
    assert_eq!(generation.acquire_updates, [n as u64, 0, 0]);
    assert_eq!(generation.lookup_waits.iter().sum::<u64>(), n as u64);
    assert_eq!(generation.loaded, half.len() as u64);
    drop(mixed);
    writer.shutdown().unwrap();
}

/// The paced fill at radius 32 with the real generator (acceptance B, measured on the
/// machine): `cargo nextest run -p game_server --release --run-ignored only fill_radius_32`.
/// Reports ticks and wall time; a new world takes at most one tick more than no database, a
/// saved world no more, and at least 99 % of the acquires are integrated in the next update.
/// With the world database's writer plugged in (step S4b-10), it also reports the server
/// update times of the fill (p50 / p95 / p99 / max / mean) and, for a new world, of the ticks
/// after it until every explored chunk got its first save (the checkpoint scheduler at its
/// default budget).
#[test]
#[ignore = "real time, minutes in a debug build: run in release on demand"]
fn fill_radius_32() {
    let interest = Interest::new(32, 4).unwrap();
    let wanted = interest.wanted(CENTRE);
    let real = || ChunkGenerator::new(Arc::new(generator()));
    let timed = |name: &str, loads: Option<ChunkLoads>, client: Option<DbClient>| {
        let started = Instant::now();
        let mut filled = fill(interest, loads, client, Some(real()));
        let generation = filled.app.world().resource::<ChunkGeneration>();
        let updates = generation.acquire_updates;
        let total = updates.iter().sum::<u64>().max(1);
        eprintln!(
            "{name}: {} chunks, {} ticks, {:.2} s, acquires by updates {updates:?} ({:.1} % in \
             one), lookups by wait {:?}",
            wanted.len(),
            filled.ticks,
            started.elapsed().as_secs_f64(),
            updates[0] as f64 * 100.0 / total as f64,
            generation.lookup_waits,
        );
        let next = updates[0] as f64 / total as f64;
        eprintln!("  fill updates: {}", update_times(&filled.updates));
        // The first saves of the explored chunks, at the scheduler's pace.
        let mut saving = Vec::new();
        let pending = |app: &App| {
            let saves = app.world().resource::<ChunkSaves>();
            wanted
                .iter()
                .filter(|&&pos| saves.needs_first_save(pos))
                .count()
        };
        if pending(&filled.app) > 0 {
            while pending(&filled.app) > 0 {
                assert!(saving.len() < 10_000, "the first saves never end");
                let tick_started = Instant::now();
                tick(&mut filled.app);
                saving.push(tick_started.elapsed());
                std::thread::sleep(game_sim::TICK_DURATION.saturating_sub(tick_started.elapsed()));
            }
            eprintln!(
                "  first saves: {} ticks, updates: {}",
                saving.len(),
                update_times(&saving)
            );
        }
        (filled.ticks, next)
    };
    let (b1, _) = timed("B1 no database", None, None);
    let dir = TempDir::new("paced-new");
    let (loads, client, writer) = saved_world(&dir, &[]);
    let (b2, b2_next) = timed("B2 new world", Some(loads), Some(client));
    writer.shutdown().unwrap();
    let dir = TempDir::new("paced-saved");
    let (loads, client, writer) = saved_world(&dir, &wanted);
    let (b3, b3_next) = timed("B3 saved world", Some(loads), Some(client));
    writer.shutdown().unwrap();
    assert!(b2 <= b1 + 1, "B2 {b2} > B1 {b1} + 1");
    assert!(b3 <= b1, "B3 {b3} > B1 {b1}");
    assert!(b2_next >= 0.99 && b3_next >= 0.99, "{b2_next} {b3_next}");
}

/// p50 / p95 / p99 / max / mean of server update times, in ms.
fn update_times(samples: &[Duration]) -> String {
    let mut sorted = samples.to_vec();
    sorted.sort();
    let at = |q: f64| {
        let index = ((sorted.len() as f64 - 1.0) * q).round() as usize;
        sorted.get(index).map_or(0.0, |d| d.as_secs_f64() * 1e3)
    };
    let mean = sorted.iter().sum::<Duration>().as_secs_f64() * 1e3 / sorted.len().max(1) as f64;
    format!(
        "p50 {:.3} ms  p95 {:.3} ms  p99 {:.3} ms  max {:.3} ms  mean {:.3} ms",
        at(0.50),
        at(0.95),
        at(0.99),
        at(1.0),
        mean
    )
}
