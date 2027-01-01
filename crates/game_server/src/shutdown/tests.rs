//! `run` on a headless app with a real world database: the stop flag, `AppExit`, the barrier,
//! an expired deadline, the tick pace.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

use bevy::app::ScheduleRunnerPlugin;
use bevy::prelude::*;
use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, DbSettings, Request, TickBatch, WorldDb, WriterThread,
};
use game_protocol::ChunkPayload;
use game_sim::TICK_DURATION;
use game_voxel::{BlockId, ChunkPos, ChunkRevision};

use super::{RunOutcome, ShutdownSettings, run};
use crate::test_support::{TempDir, WriteLock};
use crate::world::WorldDatabase;

/// A headless app (no runner) with the world database's tick side.
fn app_with_database(temp: &TempDir, settings: DbSettings) -> (App, WriterThread) {
    let WorldDb { client, writer, .. } = WorldDb::open(&temp.db(), settings).unwrap();
    let mut app = App::new();
    app.add_plugins(MinimalPlugins.build().disable::<ScheduleRunnerPlugin>())
        .insert_resource(WorldDatabase(client));
    app.finish();
    app.cleanup();
    (app, writer)
}

fn short(timeout_ms: u64) -> ShutdownSettings {
    ShutdownSettings {
        save_timeout: Duration::from_millis(timeout_ms),
        close_reserve: Duration::from_millis(50),
    }
}

#[test]
fn a_stop_request_saves_and_the_closed_world_leaves_no_wal() {
    let temp = TempDir::new("shutdown", "stop");
    let (app, writer) = app_with_database(&temp, DbSettings::default());
    let stop = AtomicBool::new(true);
    let outcome = run(app, &stop, ShutdownSettings::default());
    assert_eq!(outcome.exit, None);
    assert!(outcome.save.saved, "{outcome:?}");
    writer.shutdown().unwrap();
    let wal = temp.0.join("world.sqlite-wal");
    let wal_len = std::fs::metadata(&wal).map_or(0, |m| m.len());
    assert_eq!(wal_len, 0, "the last checkpoint truncates the WAL");
}

#[test]
fn an_app_exit_also_saves() {
    let temp = TempDir::new("shutdown", "exit");
    let (mut app, writer) = app_with_database(&temp, DbSettings::default());
    app.add_systems(Update, |mut exit: MessageWriter<'_, AppExit>| {
        exit.write(AppExit::Success);
    });
    let RunOutcome { exit, save } = run(app, &AtomicBool::new(false), ShutdownSettings::default());
    assert_eq!(exit, Some(AppExit::Success));
    assert!(save.saved);
    writer.shutdown().unwrap();
}

#[test]
fn a_stalled_writer_ends_the_final_save_at_its_deadline() {
    let temp = TempDir::new("shutdown", "stalled");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(20),
        ..DbSettings::default()
    };
    let (mut app, writer) = app_with_database(&temp, settings);
    // Another connection holds the write lock: the writer stalls on the tick below.
    let lock = WriteLock::hold(&temp.db());
    let chunk = ChunkKey::main(ChunkPos::new(0, 0, 0)).unwrap();
    app.world_mut()
        .resource_mut::<WorldDatabase>()
        .0
        .try_send(Request::CommitTick(TickBatch {
            edits: Vec::new(),
            checkpoints: vec![Checkpoint {
                chunk,
                revision: ChunkRevision(1),
                blob: ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(1))).unwrap(),
                parts: None,
                fluids: None,
            }],
            ..Default::default()
        }))
        .unwrap();
    let started = Instant::now();
    let outcome = run(app, &AtomicBool::new(true), short(300));
    let took = started.elapsed();
    assert!(!outcome.save.saved, "{outcome:?}");
    assert!(!outcome.save.lost, "everything was queued: {outcome:?}");
    assert!(
        took < Duration::from_secs(3),
        "the final save took {took:?}"
    );
    // Released: the queued tick and the barrier commit while the world closes.
    lock.release();
    writer.shutdown().unwrap();
}

#[test]
fn the_loop_runs_one_update_per_tick() {
    #[derive(Resource)]
    struct Stop(Arc<AtomicBool>, Arc<AtomicU32>);

    let stop = Arc::new(AtomicBool::new(false));
    let updates = Arc::new(AtomicU32::new(0));
    let mut app = App::new();
    app.add_plugins(MinimalPlugins.build().disable::<ScheduleRunnerPlugin>())
        .insert_resource(Stop(Arc::clone(&stop), Arc::clone(&updates)))
        .add_systems(Update, |stop: Res<'_, Stop>| {
            if stop.1.fetch_add(1, Ordering::Relaxed) + 1 == 6 {
                stop.0.store(true, Ordering::Relaxed);
            }
        });
    let started = Instant::now();
    let outcome = run(app, &stop, ShutdownSettings::default());
    assert!(outcome.save.saved, "no database: nothing to wait for");
    // Six ticks, then the two stopping frames (`STOP_FRAMES`).
    assert_eq!(updates.load(Ordering::Relaxed), 8);
    // At least five sleeps between the six ticks; a lower bound only (the machine may be
    // slower).
    assert!(
        started.elapsed() >= TICK_DURATION * 5,
        "{:?}",
        started.elapsed()
    );
}

/// A uniform checkpoint of chunk `x` at `revision`.
fn checkpoint(x: i32, revision: u32) -> Checkpoint {
    Checkpoint {
        chunk: ChunkKey::main(ChunkPos::new(x, 0, 0)).unwrap(),
        revision: ChunkRevision(revision),
        blob: ChunkBlob::from_payload(&ChunkPayload::Uniform(BlockId(1))).unwrap(),
        parts: None,
        fluids: None,
    }
}

#[test]
fn a_request_that_failed_during_the_drain_means_not_saved() {
    let temp = TempDir::new("shutdown", "failed-request");
    let (mut app, writer) = app_with_database(&temp, DbSettings::default());
    // Two checkpoints of one chunk: the writer refuses the batch (InvalidBatch).
    app.world_mut()
        .resource_mut::<WorldDatabase>()
        .0
        .try_send(Request::CommitTick(TickBatch {
            edits: Vec::new(),
            checkpoints: vec![checkpoint(0, 1), checkpoint(0, 2)],
            ..Default::default()
        }))
        .unwrap();
    let outcome = run(app, &AtomicBool::new(true), ShutdownSettings::default());
    assert!(!outcome.save.saved, "{outcome:?}");
    assert_eq!(outcome.save.failed_requests, 1);
    // Failed before: the program ended promising that the journal would bring everything back.
    assert!(outcome.save.next_start().contains("lost"), "{outcome:?}");
    let _ = writer.shutdown();
}

#[test]
fn a_full_queue_delays_the_barrier_until_the_writer_catches_up() {
    let temp = TempDir::new("shutdown", "full-queue");
    let settings = DbSettings {
        busy_timeout: Duration::from_secs(20),
        queue_capacity: 1,
        ..DbSettings::default()
    };
    let (mut app, writer) = app_with_database(&temp, settings);
    let lock = WriteLock::hold(&temp.db());
    // The writer takes the first tick and stalls on the lock; the second fills the queue, so
    // the barrier is refused at first (`Full`) and must be sent again later.
    let database = &mut app.world_mut().resource_mut::<WorldDatabase>().0;
    for x in 0..2 {
        database
            .try_send(Request::CommitTick(TickBatch {
                edits: Vec::new(),
                checkpoints: vec![checkpoint(x, 1)],
                ..Default::default()
            }))
            .unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        lock.release();
    });
    let outcome = run(app, &AtomicBool::new(true), ShutdownSettings::default());
    release.join().unwrap();
    assert!(outcome.save.saved, "{outcome:?}");
    assert_eq!(outcome.save.failed_requests, 0);
    writer.shutdown().unwrap();
}

#[test]
fn saves_halted_during_the_run_mean_the_world_is_not_saved() {
    let temp = TempDir::new("shutdown", "halted-saves");
    let (mut app, writer) = app_with_database(&temp, DbSettings::default());
    let mut saves = crate::world::ChunkSaves::default();
    saves.halt("a commit failed in this test");
    app.insert_resource(saves);
    let outcome = run(app, &AtomicBool::new(true), ShutdownSettings::default());
    assert!(!outcome.save.saved, "{outcome:?}");
    assert!(outcome.save.next_start().contains("lost"), "{outcome:?}");
    writer.shutdown().unwrap();
}
