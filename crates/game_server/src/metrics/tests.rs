//! Tick measurement on a headless app (real time: lower bounds only, a loaded machine only
//! makes ticks longer), the counters, the slow-tick rate limit and publishing.

use crate::realm::{MainState as _, RealmBlocks};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bevy::app::MainScheduleOrder;
use bevy::ecs::schedule::{InternedScheduleLabel, ScheduleLabel};
use bevy::prelude::*;
use game_sim::{Tick, VoxelWorld};
use game_voxel::{ChunkPos, ChunkStorage};

use super::*;
use crate::edit::{EditLimiter, EditLimits};
use crate::schedule::TickEnd;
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

/// What a server holds and does is that of all its realms: a limit, or a slow tick, is explained by their sum.
#[test]
fn the_realms_are_counted_together() {
    let mut app = app(Duration::ZERO);
    let with = |chunks: i32, broken: u64| {
        let mut world = VoxelWorld::default();
        for x in 0..chunks {
            world.insert_chunk(ChunkPos::new(x, 0, 0), ChunkStorage::default());
        }
        let mut updates = crate::mechanisms::BlockUpdates::default();
        updates.broken = broken;
        (RealmBlocks(world), updates)
    };
    let (blocks, updates) = with(2, 5);
    app.insert_main(blocks).insert_main(updates);
    let number = game_persistence::RealmId::new(3).unwrap();
    let other = crate::realm::open_realm(app.world_mut(), number);
    app.world_mut().entity_mut(other).insert(with(1, 4));
    app.update();
    let counters = metrics(&app).counters;
    assert_eq!(
        (counters.chunks_loaded, counters.blocks.blocks_broken),
        (3, 9)
    );

    // What was done in one that closed was done; what it held is held no more.
    assert!(crate::realm::close_realm(app.world_mut(), number));
    app.update();
    let counters = metrics(&app).counters;
    assert_eq!(
        (counters.chunks_loaded, counters.blocks.blocks_broken),
        (2, 9)
    );
}

#[test]
fn the_counters_come_from_their_owners() {
    let mut app = app(Duration::ZERO);
    let mut world = VoxelWorld::default();
    world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
    world.insert_chunk(ChunkPos::new(1, 0, 0), ChunkStorage::default());
    app.insert_main(RealmBlocks(world))
        .insert_resource(Tick(10))
        .init_resource::<crate::world::ChunkGeneration>();
    let mut limiter = EditLimiter::new(Tick(0), &EditLimits::default());
    limiter.accepted = 3;
    limiter.rejected = 1;
    limiter.dropped = 4;
    let mut stream = ChunkStream::new(&StreamingLimits::default());
    stream.sent = 7;
    stream.sent_bytes = 700;
    stream.dropped_acks = 5;
    app.world_mut()
        .spawn((stream, limiter, game_net::RejectedInputs(6)));
    // A second link that never sent anything, with no limiter yet: counted as a client only.
    app.world_mut()
        .spawn(ChunkStream::new(&StreamingLimits::default()));
    app.update();
    let ServerMetrics {
        work, counters: m, ..
    } = metrics(&app);
    assert_eq!(
        (m.tick, m.clients, m.chunks_loaded, m.chunks_generating),
        (10, 2, 2, 0)
    );
    assert_eq!((m.chunks_sent, m.bytes_sent), (7, 700));
    assert_eq!((m.edits_accepted, m.edits_rejected), (3, 1));
    assert_eq!(
        (m.edit_requests_dropped, m.acks_dropped, m.inputs_rejected),
        (4, 5, 6)
    );
    assert_eq!(m.throttled_links, 0);
    // No world database nor sessions in this app: zero, never a failure.
    assert_eq!((m.db_pending, m.db_full_sends), (0, 0));
    assert_eq!(
        (m.players_online, m.players_joining, m.joins_refused),
        (0, 0, 0)
    );
    assert_eq!(
        work.fixed_steps, 0,
        "the first tick has nothing to count from"
    );

    app.insert_resource(Tick(12));
    app.update();
    assert_eq!(metrics(&app).work.fixed_steps, 2);
}

#[test]
fn work_is_the_difference_between_two_snapshots() {
    let before = ServerMetrics {
        ticks: 5,
        counters: Counters {
            tick: u32::MAX,
            chunks_generated: 100,
            chunks_read: 7,
            chunks_sent: 50,
            bytes_sent: 5000,
            edits_accepted: 4,
            edits_rejected: 1,
            ..Counters::default()
        },
        ..ServerMetrics::default()
    };
    let now = Counters {
        tick: 1,
        world_clock: 9_000,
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
        (after.counters.tick, after.counters.world_clock),
        (1, 9_000)
    );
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
    assert_eq!(after.counters, now);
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
        // Part of `send`, never a phase of its own.
        replication: ms(69),
        lateness: lateness(ms(80)),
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

fn histograms(app: &App) -> &PhaseHistograms {
    app.world().resource::<TickHistograms>().since_start()
}

#[test]
fn a_slow_tick_stays_in_the_histograms_and_makes_the_next_one_late() {
    // Real time: a sleep lasts at least its length, so these are lower bounds, met whatever
    // the machine's load (which only makes ticks longer).
    let slow = Duration::from_millis(100);
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, plugin)).add_systems(
        Update,
        move |mut updates: Local<'_, u32>| {
            *updates += 1;
            if *updates == 2 {
                std::thread::sleep(slow);
            }
        },
    );
    for _ in 0..4 {
        app.update();
    }
    let set = histograms(&app);
    let total = set.summary(TickPhase::Total);
    assert_eq!(total.samples, 4);
    assert!(total.max >= slow, "{total:?}");
    // The first tick has no period: three periods, one of them after the slow tick.
    let period = set.summary(TickPhase::Period);
    assert_eq!(period.samples, 3);
    assert!(period.max >= slow, "{period:?}");
    let late = set.summary(TickPhase::Lateness);
    assert_eq!(late.samples, 3);
    assert!(late.max >= slow - game_sim::TICK_DURATION, "{late:?}");
    // The snapshot carries the same lateness the histogram got.
    assert_eq!(
        metrics(&app).times.lateness,
        lateness(metrics(&app).times.period)
    );
}

#[test]
fn replication_is_timed_around_lightyears_replication_send_set() {
    use lightyear::prelude::ReplicationSystems;
    // A stand-in for Replicon's send systems, which lightyear puts in this set.
    let replication = Duration::from_millis(40);
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, plugin)).add_systems(
        PostUpdate,
        (move || std::thread::sleep(replication)).in_set(ReplicationSystems::Send),
    );
    app.update();
    app.update();
    let times = metrics(&app).times;
    // Both marks run inside `PostUpdate`, so the sub-phase never exceeds the send phase.
    assert!(times.replication >= replication, "{times:?}");
    assert!(times.replication <= times.send, "{times:?}");
    let summary = histograms(&app).summary(TickPhase::Replication);
    assert_eq!(summary.samples, 2);
    assert!(summary.max >= replication, "{summary:?}");
}

/// Measurement, not a check (`#[ignore]`; ADR 0030 step LT-1, results in
/// `research_notes/Server load testing with bots/lt1_idle_measurements.md`): ten seconds of
/// the real runner with nothing to do, to see how precisely it keeps `TICK_DURATION` on this
/// machine (period and lateness at rest), and what recording one tick costs. Run it in
/// release: `cargo nextest run -p game_server --release --run-ignored only --no-capture
/// idle_runner_pace_and_recording_cost`.
#[test]
#[ignore = "measurement: ten seconds of real time, run in release"]
fn idle_runner_pace_and_recording_cost() {
    use std::sync::atomic::{AtomicBool, Ordering};

    use bevy::app::ScheduleRunnerPlugin;

    use crate::shutdown::{ShutdownSettings, run};

    const TICKS: u32 = 300;
    #[derive(Resource)]
    struct Shared(Arc<AtomicBool>, Arc<Mutex<Vec<(TickPhase, Percentiles)>>>);

    let stop = Arc::new(AtomicBool::new(false));
    let report = Arc::new(Mutex::new(Vec::new()));
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins.build().disable::<ScheduleRunnerPlugin>(),
        plugin,
    ))
    .insert_resource(Shared(Arc::clone(&stop), Arc::clone(&report)))
    .add_systems(
        Update,
        |shared: Res<'_, Shared>, histograms: Res<'_, TickHistograms>| {
            let set = histograms.since_start();
            if set.summary(TickPhase::Total).samples + 1 >= u64::from(TICKS) {
                let mut report = shared.1.lock().expect("not poisoned");
                *report = TickPhase::ALL
                    .iter()
                    .map(|phase| (*phase, set.summary(*phase)))
                    .collect();
                shared.0.store(true, Ordering::Relaxed);
            }
        },
    );
    run(app, &stop, ShutdownSettings::default());
    for (phase, summary) in report.lock().expect("not poisoned").iter() {
        println!("{:<12} {summary:?}", phase.name());
    }

    let mut set = PhaseHistograms::new().expect("constant bounds are valid");
    let times = TickTimes {
        total: Duration::from_micros(4_321),
        period: Duration::from_micros(33_400),
        lateness: lateness(Duration::from_micros(33_400)),
        receive: Duration::from_micros(321),
        simulation: Duration::from_micros(1_234),
        update: Duration::from_micros(2_000),
        send: Duration::from_micros(766),
        replication: Duration::from_micros(500),
    };
    const RECORDS: u32 = 1_000_000;
    let started = Instant::now();
    for _ in 0..RECORDS {
        set.record(std::hint::black_box(&times));
    }
    println!(
        "recording one tick (8 histograms): {:?}",
        started.elapsed() / RECORDS
    );
}

/// The block updates and support catch-up counters (ADR 0038) reach the metrics; without the
/// resource they read zero.
#[test]
fn the_block_update_and_catch_up_counters_are_read() {
    let mut app = app(Duration::ZERO);
    app.update();
    let m = metrics(&app).counters.blocks;
    assert_eq!(
        (m.blocks_broken, m.support_checks, m.support_waiting),
        (0, 0, 0)
    );
    let mut updates = crate::mechanisms::BlockUpdates::default();
    updates.broken = 4;
    updates.push(game_voxel::BlockPos::new(1, 2, 3));
    updates.scheduled.stale = 3;
    updates.catch_up.checks = 9;
    updates.catch_up.breaks = 2;
    updates.catch_up.add(game_voxel::BlockPos::new(5, 5, 5));
    updates
        .catch_up
        .park(game_voxel::BlockPos::new(0, 31, 0), ChunkPos::new(0, 1, 0));
    updates.catch_up.hold(game_voxel::BlockPos::new(7, 7, 7));
    app.insert_main(updates);
    app.update();
    let m = metrics(&app).counters.blocks;
    assert_eq!((m.blocks_broken, m.block_updates_queued), (4, 1));
    assert_eq!(m.scheduled_stale, 3);
    assert_eq!(
        (
            m.support_checks,
            m.support_breaks,
            m.support_candidates,
            m.support_waiting,
            m.support_held
        ),
        (9, 2, 1, 1, 1)
    );
}

/// So do the stacks that lie in the world, and those of them that move (ADR 0091).
#[test]
fn the_stacks_that_lie_are_counted() {
    use crate::lying::{Gathered, Lies, Lying};
    use game_sim::LyingBody;
    use game_voxel::{BlockPos, SUB_BLOCK_UNITS, SubBlockPos};

    let counted = |app: &App| {
        let counters = metrics(app).counters;
        (counters.lying, counters.lying_moving)
    };
    let mut app = app(Duration::ZERO);
    app.update();
    assert_eq!(counted(&app), (0, 0));
    let mut lying = Lying::default();
    let at = SubBlockPos::from_block(BlockPos::new(1, 2, 3));
    let lies = Lies {
        at: (ChunkPos::new(0, 0, 0), 0),
        item: game_protocol::ItemId::new(1).expect("not zero"),
        body: LyingBody::still(at),
        kind: None,
        count: std::num::NonZeroU16::MIN,
        until: None,
        taken_from: 0,
        thrower: None,
        source: None,
        within: SUB_BLOCK_UNITS,
        stuck: None,
        improved: false,
        gathered: Gathered::default(),
    };
    lying.put(lies, false).expect("a free slot");
    app.insert_main(lying);
    app.update();
    // Until a tick finds it at rest, it may fall.
    assert_eq!(counted(&app), (1, 1));
}

/// Under the ground the host's player gets the cave biome of its block, beside its column's; back
/// up, or without a host, none.
#[test]
fn the_hosts_biomes_follow_its_player_under_the_ground() {
    use game_voxel::{BlockPos, SubBlockPos};
    use lightyear::prelude::{ControlledBy, Lifetime};

    let generator = crate::test_support::shipped_generator();
    let top = generator.column(0, 0).height;
    let at = |y| game_sim::SimPos(SubBlockPos::from_block(BlockPos::new(0, y, 0)));
    let mut app = App::new();
    app.insert_main(crate::world::ChunkGenerator::new(Arc::new(generator)))
        .init_resource::<tick::HostBiomes>()
        .add_systems(Update, tick::track_host_biomes);
    let owner = app.world_mut().spawn(crate::HostLink).id();
    let lifetime = Lifetime::SessionBased;
    let player = app
        .world_mut()
        .spawn((at(top + 1), ControlledBy { owner, lifetime }))
        .id();
    let found = |app: &mut App, y: i32| {
        app.world_mut().entity_mut(player).insert(at(y));
        app.update();
        app.world().resource::<tick::HostBiomes>().found
    };
    let above = found(&mut app, top + 1);
    assert!(above.surface.is_some() && above.cave.is_none(), "{above:?}");
    let below = found(&mut app, top - 100);
    assert_eq!(below.surface, above.surface);
    assert!(below.cave.is_some(), "{below:?}");
    assert_eq!(found(&mut app, top + 1), above);
    app.world_mut()
        .entity_mut(owner)
        .remove::<crate::HostLink>();
    assert_eq!(
        found(&mut app, top - 100),
        crate::world::BlockBiomes::default()
    );
}
