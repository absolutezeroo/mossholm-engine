//! The world's clock rides every batch and goes alone when it must; a stop saves the last tick's,
//! and a world opened again goes on from there.

use crate::realm::{MainState as _, RealmBlocks};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use bevy::app::ScheduleRunnerPlugin;
use bevy::prelude::*;
use game_persistence::{DbSettings, RealmId, Request, RequestId, SendError, TickBatch, WorldDb};
use game_sim::Tick;
use game_voxel::ChunkPos;

use super::*;
use crate::shutdown::{ShutdownSettings, run};
use crate::test_support::{TempDir, wait_until};
use crate::world::save::{ChunkSaves, SaveSchedule};
use crate::world::{ChunkMessages, WorldDatabase};

const EVERY: u64 = 100;

/// Only what is due, the clock at `now`.
fn at(now: u64) -> SaveSchedule {
    SaveSchedule {
        budget: 0,
        age_ticks: u32::MAX,
        max_journal_rows: usize::MAX,
        now: Tick(0),
        clock: Some(ClockTurn { now, every: EVERY }),
    }
}

/// The batch `saves` sends at clock `now`, if any; `full` gives it back.
fn send(saves: &mut ChunkSaves, now: u64, full: bool) -> Option<TickBatch> {
    let mut sent = None;
    saves.send_with(&ChunkMessages::default(), at(now), |request| {
        let Request::CommitTick(batch) = &request else {
            panic!("{request:?}");
        };
        sent = Some(batch.clone());
        if full {
            Err(SendError::Full(Box::new(request)))
        } else {
            Ok(RequestId(now))
        }
    });
    sent
}

fn sky_row(saves: &mut ChunkSaves) {
    saves
        .of_mut(RealmId::MAIN)
        .record_sky([(ChunkPos::new(0, 0, 0), None)]);
}

#[test]
fn the_clock_goes_with_every_batch_and_alone_once_due() {
    let mut saves = ChunkSaves::default();
    assert!(send(&mut saves, 1_000, false).is_none(), "just opened");
    assert!(send(&mut saves, 1_099, false).is_none());
    assert!(!saves.has_unsent());
    let alone = send(&mut saves, 1_100, false).unwrap();
    assert_eq!(alone.clock, Some(1_100));
    assert!(alone.sky.is_empty() && alone.edits.is_empty() && alone.checkpoints.is_empty());
    assert!(send(&mut saves, 1_101, false).is_none(), "from there again");
    // With something to store, whatever the interval: and it counts from that one.
    sky_row(&mut saves);
    let with = send(&mut saves, 1_150, false).unwrap();
    assert_eq!((with.clock, with.sky.len()), (Some(1_150), 1));
    assert!(send(&mut saves, 1_249, false).is_none());
    assert_eq!(send(&mut saves, 1_250, false).unwrap().clock, Some(1_250));
}

/// A batch a full queue refused keeps the clock of its own tick, and goes before any later one.
#[test]
fn a_refused_batch_keeps_its_clock() {
    let mut saves = ChunkSaves::default();
    sky_row(&mut saves);
    assert_eq!(send(&mut saves, 10, true).unwrap().clock, Some(10));
    assert_eq!(send(&mut saves, 11, true).unwrap().clock, Some(10));
    sky_row(&mut saves);
    assert_eq!(send(&mut saves, 12, false).unwrap().clock, Some(10));
    assert_eq!(send(&mut saves, 13, false).unwrap().clock, Some(13));
}

/// While the server stops, a clock that moved since its last save holds the barrier back, once.
#[test]
fn a_stop_saves_the_clock_as_it_is() {
    let limits = WorldLimits::default();
    let stopping = |now: u64| SaveSchedule::of(&limits, Tick(0), Some(WorldClock::at(now)), true);
    let mut saves = ChunkSaves::default();
    let mut clocks = Vec::new();
    // The queue is full when the stop comes: the carried batch goes first, the clock after it.
    sky_row(&mut saves);
    send(&mut saves, 5, true);
    for _ in 0..3 {
        saves.send_with(&ChunkMessages::default(), stopping(9), |request| {
            let Request::CommitTick(batch) = request else {
                panic!("{request:?}");
            };
            clocks.push((batch.clock, batch.sky.len()));
            Ok(RequestId(clocks.len() as u64))
        });
        assert_eq!(saves.has_unsent(), clocks.len() == 1);
    }
    assert_eq!(clocks, [(Some(5), 1), (Some(9), 0)]);
}

/// Nothing more is saved after a failure, the clock included.
#[test]
fn a_halt_stops_the_clock_saves() {
    let mut saves = ChunkSaves::default();
    send(&mut saves, 0, false);
    saves.halt("test");
    assert!(send(&mut saves, EVERY * 2, false).is_none());
    assert!(!saves.has_unsent());
}

/// Three runs of one world with nothing in it, each stopped as the binaries stop: each goes on
/// from the clock the one before ended with.
#[test]
fn a_world_opened_again_goes_on_from_its_clock() {
    let temp = TempDir::new("saves", "clock");
    let mut stored = 0;
    for _ in 0..3 {
        let WorldDb {
            mut client, writer, ..
        } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
        let opened = WorldClock::saved(&mut client).unwrap();
        assert_eq!(opened.ticks(), stored);
        let last = Arc::new(AtomicU64::new(0));
        let seen = Arc::clone(&last);
        let mut app = App::new();
        app.add_plugins((
            MinimalPlugins.build().disable::<ScheduleRunnerPlugin>(),
            crate::world::clock::plugin,
            crate::world::save::plugin,
            crate::opening::plugin,
        ))
        .init_resource::<WorldLimits>()
        .init_resource::<Tick>()
        .init_main::<ChunkMessages>()
        .init_main::<crate::world::StaleChunks>()
        .init_main::<RealmBlocks>()
        .insert_resource(opened)
        .insert_resource(WorldDatabase(client))
        .add_systems(Last, move |clock: Res<'_, WorldClock>| {
            seen.store(clock.ticks(), Ordering::Relaxed);
        });
        app.finish();
        app.cleanup();
        wait_until(Duration::from_secs(10), || {
            app.update();
            app.world().resource::<WorldClock>().ticks() > stored + 2
        });
        let outcome = run(app, &AtomicBool::new(true), ShutdownSettings::default());
        assert!(outcome.save.saved, "{outcome:?}");
        writer.shutdown().unwrap();
        stored = last.load(Ordering::Relaxed);
    }
    let WorldDb {
        mut client, writer, ..
    } = WorldDb::open(&temp.db(), DbSettings::default()).unwrap();
    assert_eq!(client.world_clock_blocking().unwrap(), stored);
    writer.shutdown().unwrap();
}
