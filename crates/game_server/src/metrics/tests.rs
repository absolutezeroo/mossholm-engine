//! Tick measurement on a headless app (real time: lower bounds only, a loaded machine only
//! makes ticks longer), the counters, the slow-tick rate limit and publishing.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::app::MainScheduleOrder;
use bevy::ecs::schedule::{InternedScheduleLabel, ScheduleLabel};
use bevy::prelude::*;
use game_sim::{Tick, VoxelWorld};
use game_voxel::{ChunkPos, ChunkStorage};

use super::*;
use crate::edit::{EditLimiter, EditLimits};
use crate::streaming::{ChunkStream, StreamingLimits};

/// The metrics alone, on `MinimalPlugins`, with `update_sleep` spent in `Update` every tick.
fn app(update_sleep: Duration) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, plugin))
        .add_systems(Update, move || std::thread::sleep(update_sleep));
    app
}

fn metrics(app: &App) -> ServerMetrics {
    *app.world().resource::<ServerMetrics>()
}

#[test]
fn the_marks_wrap_main_and_split_it_into_phases() {
    let app = app(Duration::ZERO);
    let labels = &app.world().resource::<MainScheduleOrder>().labels;
    let at =
        |label: InternedScheduleLabel| labels.iter().position(|l| *l == label).expect("scheduled");
    assert_eq!(at(TickStart.intern()), 0);
    assert_eq!(at(TickEnd.intern()), labels.len() - 1);
    assert!(at(TickStart.intern()) < at(First.intern()));
    assert!(at(Last.intern()) < at(TickEnd.intern()));
    assert_eq!(
        at(SimulationStart.intern()) + 1,
        at(RunFixedMainLoop.intern())
    );
    assert_eq!(at(UpdateStart.intern()) + 1, at(Update.intern()));
    assert_eq!(at(SendStart.intern()) + 1, at(PostUpdate.intern()));
    assert!(at(PreUpdate.intern()) < at(SimulationStart.intern()));
}

#[test]
fn a_tick_is_measured_whole_and_by_phase() {
    // Far above what an empty phase takes even when the machine is busy (a 5 ms sleep once
    // lost to another phase preempted longer under a full parallel test run).
    let sleep = Duration::from_millis(50);
    let mut app = app(sleep);
    app.update();
    let first = metrics(&app);
    assert_eq!(first.ticks, 1);
    assert_eq!(first.times.period, Duration::ZERO, "no previous tick");
    app.update();
    let times = metrics(&app).times;
    assert_eq!(metrics(&app).ticks, 2);
    assert!(times.update >= sleep, "{times:?}");
    assert!(times.total >= sleep, "{times:?}");
    assert!(times.period >= sleep, "{times:?}");
    let phases = times.receive + times.simulation + times.update + times.send;
    assert!(phases <= times.total, "{times:?}");
    assert_eq!(times.largest_phase().0, "update");
}

#[test]
fn the_counters_come_from_their_owners() {
    let mut app = app(Duration::ZERO);
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.insert_chunk(ChunkPos::new(1, 0, 0), ChunkStorage::default());
    app.insert_resource(world)
        .insert_resource(Tick(10))
        .init_resource::<crate::world::ChunkGeneration>();
    let mut limiter = EditLimiter::new(Tick(0), &EditLimits::default());
    limiter.accepted = 3;
    limiter.rejected = 1;
    let mut stream = ChunkStream::new(&StreamingLimits::default());
    stream.sent = 7;
    stream.sent_bytes = 700;
    app.world_mut().spawn((stream, limiter));
    app.update();
    let m = metrics(&app);
    assert_eq!(
        (m.tick, m.clients, m.chunks_loaded, m.chunks_generating),
        (10, 1, 2, 0)
    );
    assert_eq!((m.chunks_sent, m.bytes_sent), (7, 700));
    assert_eq!((m.edits_accepted, m.edits_rejected), (3, 1));
    assert_eq!(
        m.work.fixed_steps, 0,
        "the first tick has nothing to count from"
    );

    app.insert_resource(Tick(12));
    app.update();
    assert_eq!(metrics(&app).work.fixed_steps, 2);
}

#[test]
fn work_is_the_difference_between_two_snapshots() {
    let before = ServerMetrics {
        tick: u32::MAX,
        ticks: 5,
        chunks_generated: 100,
        chunks_read: 7,
        chunks_sent: 50,
        bytes_sent: 5000,
        edits_accepted: 4,
        edits_rejected: 1,
        ..ServerMetrics::default()
    };
    let now = Counters {
        tick: 1,
        chunks_generated: 164,
        chunks_read: 10,
        chunk_loads_failed: 2,
        chunks_quarantined: 1,
        lookup_waits: [9, 1, 0, 0],
        acquire_updates: [170, 3, 1],
        chunks_sent: 60,
        bytes_sent: 6000,
        edits_accepted: 6,
        edits_rejected: 2,
        ..Counters::default()
    };
    let after = before.next(TickTimes::default(), now, true);
    assert_eq!(
        after.work,
        TickWork {
            // The tick wraps.
            fixed_steps: 2,
            chunks_generated: 64,
            chunks_read: 3,
            chunks_sent: 10,
            bytes_sent: 1000,
            edits: 3,
        }
    );
    assert_eq!((after.ticks, after.slow_ticks), (6, 1));
    // The running totals are the counters'.
    assert_eq!(
        (
            after.chunks_read,
            after.chunk_loads_failed,
            after.chunks_quarantined
        ),
        (10, 2, 1)
    );
    assert_eq!(after.lookup_waits, [9, 1, 0, 0]);
    assert_eq!(after.acquire_updates, [170, 3, 1]);
    // A client left: its share of the sums goes with it, the difference reads zero.
    let left = Counters {
        chunks_sent: 0,
        bytes_sent: 0,
        edits_accepted: 0,
        edits_rejected: 0,
        ..now
    };
    let work = after.next(TickTimes::default(), left, false).work;
    assert_eq!((work.chunks_sent, work.bytes_sent, work.edits), (0, 0, 0));
}

#[test]
fn the_largest_phase_names_where_a_tick_went() {
    let ms = Duration::from_millis;
    let times = TickTimes {
        total: ms(80),
        period: ms(80),
        receive: ms(1),
        simulation: ms(3),
        update: ms(4),
        send: ms(70),
    };
    assert_eq!(times.largest_phase(), ("send", ms(70)));
    assert_eq!(
        TickTimes::default().largest_phase(),
        ("receive", Duration::ZERO)
    );
}

#[test]
fn slow_ticks_are_all_counted_and_logged_at_most_once_per_interval() {
    let mut app = app(Duration::from_millis(3));
    app.insert_resource(SlowTickSettings {
        threshold: Duration::from_millis(1),
        log_interval: Duration::from_secs(3600),
    });
    for _ in 0..4 {
        app.update();
    }
    assert_eq!(metrics(&app).slow_ticks, 4);
    assert_eq!(app.world().resource::<SlowTickLog>().warnings, 1);

    // A zero interval logs every slow tick.
    app.insert_resource(SlowTickSettings {
        threshold: Duration::from_millis(1),
        log_interval: Duration::ZERO,
    });
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(metrics(&app).slow_ticks, 7);
    assert_eq!(app.world().resource::<SlowTickLog>().warnings, 4);
}

#[test]
fn fast_ticks_are_never_slow() {
    let mut app = app(Duration::ZERO);
    app.insert_resource(SlowTickSettings {
        threshold: Duration::from_secs(10),
        log_interval: Duration::ZERO,
    });
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(metrics(&app).slow_ticks, 0);
    assert_eq!(app.world().resource::<SlowTickLog>().warnings, 0);
}

#[test]
fn the_rate_limit_reports_the_slow_ticks_it_skipped() {
    let mut log = SlowTickLog::default();
    let start = Instant::now();
    let interval = Duration::from_secs(10);
    let at = |s: u64| start + Duration::from_secs(s);
    assert_eq!(
        log.should_warn(at(0), interval),
        Some(0),
        "the first is logged"
    );
    assert_eq!(log.should_warn(at(1), interval), None);
    assert_eq!(log.should_warn(at(9), interval), None);
    assert_eq!(
        log.should_warn(at(10), interval),
        Some(2),
        "one interval later, with the two skipped"
    );
    assert_eq!(log.should_warn(at(11), interval), None);
    assert_eq!(log.warnings, 2);
}

#[test]
fn every_tick_is_published_once_measured() {
    let published = Arc::new(Mutex::new(Vec::new()));
    let mut app = app(Duration::ZERO);
    publish_metrics(&mut app, {
        let published = Arc::clone(&published);
        move |metrics: &ServerMetrics| published.lock().unwrap().push(*metrics)
    });
    for _ in 0..3 {
        app.update();
    }
    let published = published.lock().unwrap();
    let ticks: Vec<u64> = published.iter().map(|m| m.ticks).collect();
    assert_eq!(ticks, [1, 2, 3]);
    assert_eq!(published.last(), Some(&metrics(&app)));
}
