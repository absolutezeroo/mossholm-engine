//! The runner (ADR 0030, step LT-6): many bots in one process, each its own app, stepped by a
//! few OS threads at the tick rate.
//!
//! - Bot `i` lives on thread `i % threads` and starts `i / joins_per_second` seconds after the
//!   run (the join ramp: `max_pending_udp_links` on the server bounds how many may wait).
//! - Every bot's app is built **before** the run's clock starts (a barrier holds every thread
//!   until all are ready): building an app costs tens of milliseconds, which inside the loop
//!   would show as lateness and delay the other bots. At its time a bot only connects.
//! - Each thread runs on **absolute** deadlines (`start + n × TICK_DURATION`) and records how
//!   late each of its iterations starts: when a thread cannot step its bots within a tick, its
//!   lateness grows and the run is marked **saturated**. Its numbers then measure the bots'
//!   machine, not the server: the run fails (`RunReport::saturated`).
//! - Each bot's **join latency** is the time from its connection's start to its player being
//!   in game (handshake, snapshot, join), measured here rather than in the server.
//! - Once a second the calling thread merges the threads' snapshots (each published under a
//!   mutex it only holds to copy) and, with `stats_file`, appends a JSON Lines row; a `header`
//!   row first and an `end` row with the whole run.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use game_sim::TICK_DURATION;
use hdrhistogram::Histogram;
use serde::Serialize;

use crate::behaviour::{Behaviour, IntentCounts, IntentKind, IntentTable, Profile};
use crate::bot::{BotStats, bot_app, connect, dev_authentication, udp_transport};
use crate::config::BotsConfig;
use crate::scenario::Scenario;
use crate::session::Session;

/// Version of the bots' stats rows.
pub const STATS_FORMAT_VERSION: u32 = 1;

/// The bots playing one profile, and what they sent.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BehaviourCounts {
    /// Bots whose connection started, and of those in game now.
    pub bots: u32,
    pub in_game: u32,
    pub intents: IntentTable,
}

impl BehaviourCounts {
    fn merge(&mut self, other: &Self) {
        self.bots += other.bots;
        self.in_game += other.in_game;
        self.intents.merge(&other.intents);
    }
}

/// What the threads publish and the runner merges: counters over their bots and two
/// distributions.
#[derive(Clone)]
pub struct Snapshot {
    /// Bots whose connection started, and of those: connected now, in game now, ever
    /// joined, refused, failed to start.
    pub started: u32,
    pub connected: u32,
    pub in_game: u32,
    pub joined: u32,
    pub refused: u32,
    pub failed: u32,
    pub chunks_received: u64,
    pub tiles_received: u64,
    /// Every profile some bot plays.
    pub behaviours: BTreeMap<Profile, BehaviourCounts>,
    /// By player's number, the capabilities a bot needs to play its part.
    pub wants: BTreeMap<u32, Vec<String>>,
    /// Join latencies, in milliseconds.
    pub join_ms: Histogram<u64>,
    /// How late each thread iteration started, in microseconds.
    pub lateness_us: Histogram<u64>,
}

impl std::fmt::Debug for Snapshot {
    /// The counters and the distributions' summaries (never every bucket).
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Snapshot")
            .field("started", &self.started)
            .field("connected", &self.connected)
            .field("in_game", &self.in_game)
            .field("joined", &self.joined)
            .field("refused", &self.refused)
            .field("failed", &self.failed)
            .field("chunks_received", &self.chunks_received)
            .field("tiles_received", &self.tiles_received)
            .field("behaviours", &self.behaviours)
            .field("join_p50_ms", &self.join_ms.value_at_quantile(0.5))
            .field("join_max_ms", &self.join_ms.max())
            .field("lateness_p99_us", &self.lateness_us.value_at_quantile(0.99))
            .field("lateness_max_us", &self.lateness_us.max())
            .finish()
    }
}

impl Snapshot {
    #[expect(
        clippy::expect_used,
        reason = "constant bounds that hdrhistogram documents as valid (low 1, high >= 2, 2 figures)"
    )]
    fn new() -> Self {
        // Two significant figures: the bots' side needs 1 %, not 0.1 %.
        let histogram = |max: u64| {
            Histogram::new_with_bounds(1, max, 2).expect("valid constant histogram bounds")
        };
        Self {
            started: 0,
            connected: 0,
            in_game: 0,
            joined: 0,
            refused: 0,
            failed: 0,
            chunks_received: 0,
            tiles_received: 0,
            behaviours: BTreeMap::new(),
            wants: BTreeMap::new(),
            join_ms: histogram(600_000),
            lateness_us: histogram(60_000_000),
        }
    }

    fn merge(&mut self, other: &Self) {
        self.started += other.started;
        self.connected += other.connected;
        self.in_game += other.in_game;
        self.joined += other.joined;
        self.refused += other.refused;
        self.failed += other.failed;
        self.chunks_received += other.chunks_received;
        self.tiles_received += other.tiles_received;
        for (&profile, counts) in &other.behaviours {
            self.behaviours.entry(profile).or_default().merge(counts);
        }
        self.wants.extend(
            other
                .wants
                .iter()
                .map(|(&player, needs)| (player, needs.clone())),
        );
        // Same bounds on both sides: adding cannot fail.
        let _ = self.join_ms.add(&other.join_ms);
        let _ = self.lateness_us.add(&other.lateness_us);
    }

    /// What became of every bot's actions of one kind.
    pub fn intents(&self, kind: IntentKind) -> IntentCounts {
        let mut total = IntentCounts::default();
        for counts in self.behaviours.values() {
            total.add(counts.intents.get(kind));
        }
        total
    }

    /// Whether the threads fell behind the tick: the run measured the bots' machine.
    pub fn saturated(&self) -> bool {
        let tick_us = u64::try_from(TICK_DURATION.as_micros()).unwrap_or(u64::MAX);
        self.lateness_us.value_at_quantile(0.99) > tick_us
    }
}

/// What a run ends with.
#[derive(Clone, Debug)]
pub struct RunReport {
    pub total: Snapshot,
    /// A thread panicked (its bots' numbers are missing).
    pub thread_failures: u32,
    pub saturated: bool,
}

/// One bot on a thread.
struct Slot {
    app: App,
    connected_at: Instant,
    joined: bool,
}

/// Runs the bots of `config` until its duration has passed or `stop` is raised; `stats` gets
/// the JSON Lines rows (header, one a second, end) if given.
pub fn run(config: &BotsConfig, stop: &AtomicBool, mut stats: Option<Box<dyn Write>>) -> RunReport {
    let duration = Duration::from_secs(u64::from(config.duration_secs.value));
    let threads = config.threads.value.max(1);
    let quit = Arc::new(AtomicBool::new(false));
    // Before the clock: the first bot's connection would otherwise pay it in a tick.
    game_net::calibrate_transport_clock();
    // Every thread, then this one: the clock starts once every app is built.
    let ready = Arc::new(Barrier::new(usize::try_from(threads).unwrap_or(1) + 1));
    let clock: Arc<OnceLock<Instant>> = Arc::new(OnceLock::new());
    let published: Vec<Arc<Mutex<Snapshot>>> = (0..threads)
        .map(|_| Arc::new(Mutex::new(Snapshot::new())))
        .collect();
    let handles: Vec<std::io::Result<JoinHandle<()>>> = published
        .iter()
        .enumerate()
        .map(|(thread, shared)| {
            let indices: Vec<u32> = (0..config.bots.value)
                .filter(|i| *i % threads == u32::try_from(thread).unwrap_or(u32::MAX))
                .collect();
            let config = config.clone();
            let quit = Arc::clone(&quit);
            let shared = Arc::clone(shared);
            let ready = Arc::clone(&ready);
            let clock = Arc::clone(&clock);
            std::thread::Builder::new()
                .name(format!("bots ({thread})"))
                .spawn(move || {
                    let apps: Vec<(u32, App)> = indices
                        .iter()
                        .map(|&index| (index, prepare_bot(&config, index)))
                        .collect();
                    ready.wait();
                    // Set by the runner before it waited: never unset here.
                    let start = clock.get().copied().unwrap_or_else(Instant::now);
                    step_bots(&config, apps, start, &quit, &shared);
                })
        })
        .collect();
    let start = *clock.get_or_init(Instant::now);
    // A thread that failed to spawn never reaches the barrier: wait only for a full set.
    if handles.iter().all(Result::is_ok) {
        ready.wait();
    }
    write_row(&mut stats, &Row::Header(Header::new(config)));
    let mut next_row = start + Duration::from_secs(1);
    while start.elapsed() < duration && !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(20));
        if Instant::now() >= next_row {
            next_row += Duration::from_secs(1);
            let total = merged(&published);
            write_row(&mut stats, &Row::Interval(Interval::new(start, &total)));
        }
    }
    quit.store(true, Ordering::Relaxed);
    let mut thread_failures = 0;
    for handle in handles {
        let finished = handle.map(|handle| handle.join().is_ok());
        if !matches!(finished, Ok(true)) {
            thread_failures += 1;
        }
    }
    let total = merged(&published);
    let saturated = total.saturated();
    write_row(
        &mut stats,
        &Row::End(End {
            interval: Interval::new(start, &total),
            thread_failures,
            join_ms: recorded(&total.join_ms),
            lateness_us: recorded(&total.lateness_us),
        }),
    );
    RunReport {
        total,
        thread_failures,
        saturated,
    }
}

fn merged(published: &[Arc<Mutex<Snapshot>>]) -> Snapshot {
    let mut total = Snapshot::new();
    for shared in published {
        if let Ok(snapshot) = shared.lock() {
            total.merge(&snapshot);
        }
    }
    total
}

/// One thread: starts its bots on the ramp, steps them once per tick on absolute deadlines,
/// publishes its snapshot about once a second.
fn step_bots(
    config: &BotsConfig,
    apps: Vec<(u32, App)>,
    start: Instant,
    quit: &AtomicBool,
    shared: &Mutex<Snapshot>,
) {
    let per_second = u64::from(config.joins_per_second.value.max(1));
    let mut slots: Vec<Slot> = Vec::with_capacity(apps.len());
    let mut waiting = apps.into_iter().peekable();
    let mut own = Snapshot::new();
    let mut tick: u32 = 0;
    while !quit.load(Ordering::Relaxed) {
        let scheduled = start + TICK_DURATION * tick;
        if let Some(wait) = scheduled.checked_duration_since(Instant::now()) {
            std::thread::sleep(wait);
        }
        let now = Instant::now();
        let late =
            u64::try_from(now.saturating_duration_since(scheduled).as_micros()).unwrap_or(u64::MAX);
        own.lateness_us.saturating_record(late.max(1));
        while let Some((index, _)) = waiting.peek() {
            let due = start + Duration::from_millis(u64::from(*index) * 1_000 / per_second);
            if due > now {
                break;
            }
            let Some((index, mut app)) = waiting.next() else {
                break;
            };
            own.started += 1;
            // The app has not been updated since it was prepared: one update now, before its
            // client exists, so that its clock is current. Otherwise the client's first update
            // carries the whole wait as one delta and netcode times its own connection request
            // out at once (every bot started more than 3 s into the ramp never joined).
            app.update();
            if connect_bot(config, index, &mut app) {
                slots.push(Slot {
                    app,
                    connected_at: Instant::now(),
                    joined: false,
                });
            } else {
                own.failed += 1;
            }
        }
        for slot in &mut slots {
            slot.app.update();
            let stats = slot.app.world().resource::<BotStats>();
            if !slot.joined && stats.in_game {
                slot.joined = true;
                let ms = u64::try_from(slot.connected_at.elapsed().as_millis()).unwrap_or(u64::MAX);
                own.join_ms.saturating_record(ms.max(1));
            }
        }
        tick = tick.wrapping_add(1);
        if tick.is_multiple_of(30) {
            publish(&own, &slots, shared);
        }
    }
    publish(&own, &slots, shared);
}

/// Bot `index`'s app with its behaviour, not connected yet, already updated once: Bevy
/// builds and initializes its schedules on the first update, which costs far more than a tick.
fn prepare_bot(config: &BotsConfig, index: u32) -> App {
    let mut app = bot_app();
    let (rng, profile) = config.bot(index);
    app.insert_resource(Behaviour::new(profile, rng, &config.behaviours.value))
        .insert_resource(Session::new(&config.session.value, index));
    app.update();
    app
}

/// Starts bot `index`'s connection; false if its client could not start (logged).
fn connect_bot(config: &BotsConfig, index: u32, app: &mut App) -> bool {
    let server = config.server.value;
    match connect(
        app.world_mut(),
        dev_authentication(server, config.id_of(index)),
        udp_transport(server),
    ) {
        Ok(_) => true,
        Err(error) => {
            warn!(index, %error, "a bot could not start");
            false
        }
    }
}

/// The thread's snapshot: its own distributions and counters, and its bots' current state.
fn publish(own: &Snapshot, slots: &[Slot], shared: &Mutex<Snapshot>) {
    let mut snapshot = own.clone();
    for slot in slots {
        let stats = slot.app.world().resource::<BotStats>();
        snapshot.connected += u32::from(stats.connected);
        snapshot.in_game += u32::from(stats.in_game);
        snapshot.joined += u32::from(slot.joined);
        snapshot.refused += u32::from(stats.refused.is_some());
        snapshot.chunks_received += stats.chunks_received;
        snapshot.tiles_received += stats.tiles_received;
        if let Some(behaviour) = slot.app.world().get_resource::<Behaviour>() {
            let counts = snapshot.behaviours.entry(behaviour.profile()).or_default();
            counts.bots += 1;
            counts.in_game += u32::from(stats.in_game);
            counts.intents.merge(behaviour.counts());
            if let Some((player, needs)) = behaviour.wants() {
                snapshot.wants.insert(player, needs.to_vec());
            }
        }
    }
    if let Ok(mut shared) = shared.lock() {
        *shared = snapshot;
    }
}

/// Opens `path` to append the bots' rows (never truncating an earlier run).
pub fn open_stats(path: &str) -> std::io::Result<Box<dyn Write>> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    Ok(Box::new(BufWriter::new(file)))
}

fn write_row(out: &mut Option<Box<dyn Write>>, row: &Row) {
    let Some(writer) = out else {
        return;
    };
    let written = serde_json::to_writer(&mut *writer, row)
        .map_err(std::io::Error::other)
        .and_then(|()| writer.write_all(b"\n"))
        .and_then(|()| writer.flush());
    if let Err(error) = written {
        warn!(%error, "the bots' stats file cannot be written: no more rows");
        *out = None;
    }
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Row {
    Header(Header),
    Interval(Interval),
    End(End),
}

#[derive(Serialize)]
struct Header {
    format: u32,
    package_version: String,
    build: &'static str,
    bots: u32,
    threads: u32,
    seed: u64,
    joins_per_second: u32,
    duration_secs: u32,
    logical_cpus: usize,
    /// What the bots play (absent if it cannot be written, which no parameter type does).
    scenario: Option<Scenario>,
}

impl Header {
    fn new(config: &BotsConfig) -> Self {
        Self {
            format: STATS_FORMAT_VERSION,
            package_version: game_content::program_version(),
            build: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            bots: config.bots.value,
            threads: config.threads.value,
            seed: config.seed.value,
            joins_per_second: config.joins_per_second.value,
            duration_secs: config.duration_secs.value,
            logical_cpus: std::thread::available_parallelism().map_or(0, usize::from),
            scenario: Scenario::new(config).ok(),
        }
    }
}

#[derive(Serialize)]
struct Interval {
    t_ms: u64,
    started: u32,
    connected: u32,
    in_game: u32,
    joined: u32,
    refused: u32,
    failed: u32,
    chunks_received: u64,
    tiles_received: u64,
    edits_sent: u64,
    edits_accepted: u64,
    edits_rejected: u64,
    join_p50_ms: u64,
    join_p99_ms: u64,
    join_max_ms: u64,
    lateness_p99_us: u64,
    lateness_max_us: u64,
    saturated: bool,
    /// By profile, what its bots sent and what the server answered (step B4). The `edits_*`
    /// above are its sums, kept for the rows' readers.
    behaviours: BTreeMap<Profile, BehaviourCounts>,
    /// The rights to give: `cargo xtask load-test` reads them here (step B7).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    wants: BTreeMap<u32, Vec<String>>,
}

impl Interval {
    fn new(start: Instant, total: &Snapshot) -> Self {
        let edits = total.intents(IntentKind::EditRequest);
        Self {
            t_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            started: total.started,
            connected: total.connected,
            in_game: total.in_game,
            joined: total.joined,
            refused: total.refused,
            failed: total.failed,
            chunks_received: total.chunks_received,
            tiles_received: total.tiles_received,
            edits_sent: edits.sent,
            edits_accepted: edits.accepted,
            edits_rejected: edits.rejected,
            join_p50_ms: total.join_ms.value_at_quantile(0.5),
            join_p99_ms: total.join_ms.value_at_quantile(0.99),
            join_max_ms: total.join_ms.max(),
            lateness_p99_us: total.lateness_us.value_at_quantile(0.99),
            lateness_max_us: total.lateness_us.max(),
            saturated: total.saturated(),
            behaviours: total.behaviours.clone(),
            wants: total.wants.clone(),
        }
    }
}

#[derive(Serialize)]
struct End {
    #[serde(flatten)]
    interval: Interval,
    thread_failures: u32,
    /// `[value, count]` pairs, by increasing value.
    join_ms: Vec<[u64; 2]>,
    lateness_us: Vec<[u64; 2]>,
}

fn recorded(histogram: &Histogram<u64>) -> Vec<[u64; 2]> {
    histogram
        .iter_recorded()
        .map(|value| [value.value_iterated_to(), value.count_at_value()])
        .collect()
}
