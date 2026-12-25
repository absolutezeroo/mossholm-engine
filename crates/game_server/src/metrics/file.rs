//! The metrics file (ADR 0030, step LT-2a): with `metrics_file` set in `server.ron`, the
//! dedicated server appends its measurements to a JSON Lines file, for load tests and
//! operators. Off by default.
//!
//! One line per row, each a JSON object with a `kind`:
//! - `header`, once when the file opens: the format version, the build, the start time, the
//!   settings that shape a run;
//! - `interval`, every `metrics_interval_ms`: the counters of [`ServerMetrics`] and, per
//!   [`TickPhase`], the interval's percentiles and its recorded values as `[µs, count]` pairs
//!   (each value is the top of its histogram bucket), so that a reader can merge intervals
//!   exactly into the distribution of a whole plateau;
//! - `end`, when the server stops: the same for every tick of the run.
//!
//! **Never blocking the tick (INV-09).** The tick only builds a row once per interval and
//! hands it to a bounded queue ([`QUEUE_ROWS`]) with `try_send`; a thread writes the rows and
//! flushes each one (a killed server keeps every row written). A full queue (a stalled disk)
//! drops the row and counts it, as does a writer that stopped on an error; the next row that
//! gets through says how many were dropped. The file is opened in append mode, so a restart
//! never erases an earlier run: each run starts with its `header` row.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::{self, BufWriter, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy::ecs::entity::EntityHashMap;
use bevy::prelude::*;
use game_sim::TICK_HZ;
use lightyear::prelude::{ConnectionSystems, Link, LinkSystems};
use serde::Serialize;
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

use super::ServerMetrics;
use super::histogram::{PhaseHistograms, TickHistograms, TickPhase};
use super::tick::{TickEnd, end_tick};
use crate::config::ServerConfig;
use crate::streaming::ChunkStream;

/// Version of the rows' format: a reader refuses another one.
pub const FORMAT_VERSION: u32 = 1;

/// Default `metrics_interval_ms`: one row a second.
pub const DEFAULT_METRICS_INTERVAL_MS: u32 = 1_000;
/// Range of `metrics_interval_ms`. At most a minute keeps a row's values bounded (a value per
/// distinct tick time, at most 1,800 ticks a phase); at least three ticks.
pub const METRICS_INTERVAL_MS_RANGE: RangeInclusive<u32> = 100..=60_000;

/// How long dropping the metrics file waits for its writer to finish.
const WRITER_JOIN_TIMEOUT: Duration = Duration::from_secs(2);

/// Rows waiting for the writer thread. One row a second by default: a minute of a stalled
/// disk before the first row is dropped.
const QUEUE_ROWS: usize = 64;

/// Why the metrics file could not be started. Either one stops the server's start: a file
/// that was asked for and cannot be written is a configuration error.
#[derive(Debug, thiserror::Error)]
pub enum MetricsFileError {
    #[error("cannot open the metrics file {}: {source}", path.display())]
    Open { path: PathBuf, source: io::Error },
    #[error("cannot start the metrics file's writer thread: {0}")]
    Thread(io::Error),
}

/// Opens the metrics file `config` names and writes it during the run: nothing when
/// `metrics_file` is empty (the default). Call it once, after `add_server_plugins`, at
/// start-up (it opens the file: blocking I/O, never in the tick). Returns whether a file was
/// opened.
pub fn start_metrics_file(app: &mut App, config: &ServerConfig) -> Result<bool, MetricsFileError> {
    let Some(path) = config.metrics_file_path() else {
        return Ok(false);
    };
    let out = open(&path)?;
    let header = Header::new(config);
    install(
        app,
        Box::new(out),
        config.metrics_interval_ticks(),
        QUEUE_ROWS,
        header,
    )?;
    info!(path = %path.display(), "writing the server's metrics to a file");
    Ok(true)
}

/// `path` in append mode, created if missing, buffered.
fn open(path: &Path) -> Result<BufWriter<std::fs::File>, MetricsFileError> {
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map(BufWriter::new)
        .map_err(|source| MetricsFileError::Open {
            path: path.to_owned(),
            source,
        })
}

/// Starts the writer thread on `out`, queues `header` and adds the system that writes a row
/// every `interval_ticks` ticks (at least one).
fn install(
    app: &mut App,
    out: Box<dyn Write + Send>,
    interval_ticks: u32,
    queue_rows: usize,
    header: Header,
) -> Result<(), MetricsFileError> {
    let (sender, receiver) = mpsc::sync_channel(queue_rows);
    let writer = std::thread::Builder::new()
        .name("metrics-file".into())
        .spawn(move || write_rows(&receiver, out))
        .map_err(MetricsFileError::Thread)?;
    let mut file = MetricsFile {
        sender: Some(sender),
        writer: Some(writer),
        interval_ticks: interval_ticks.max(1),
        ticks: 0,
        started: Instant::now(),
        dropped: 0,
        link_bytes: EntityHashMap::default(),
        packet_bytes: EntityHashMap::default(),
    };
    file.send(Row::Header(header));
    app.insert_resource(file)
        // What the connection just sealed, before the socket takes it away.
        .add_systems(
            PostUpdate,
            count_packet_bytes
                .after(ConnectionSystems::Send)
                .before(LinkSystems::Send),
        )
        // Never while stopping: the `end` row, queued before the stopping frames, stays last.
        .add_systems(
            TickEnd,
            write_interval
                .after(end_tick)
                .run_if(crate::shutdown::running),
        );
    Ok(())
}

/// The tick's side of the metrics file: the queue to the writer thread and the interval's
/// count. Dropping it (with the app) closes the queue and waits for the thread to write what
/// is queued (at most [`QUEUE_ROWS`] rows).
#[derive(Resource)]
pub struct MetricsFile {
    sender: Option<SyncSender<Row>>,
    writer: Option<JoinHandle<()>>,
    interval_ticks: u32,
    /// Ticks since the last interval row.
    ticks: u32,
    started: Instant,
    dropped: u64,
    /// Each connected link's chunk bytes sent at the last row: what it got since is its share
    /// of the interval. Rebuilt every row, so a link that left is forgotten (at most
    /// `max_players` entries).
    link_bytes: EntityHashMap<u64>,
    /// The bytes of the packets each link was sent since the last row, every channel together.
    /// Emptied every row.
    packet_bytes: EntityHashMap<u64>,
}

impl MetricsFile {
    /// Rows never queued since the file was opened: the queue was full or the writer stopped.
    pub fn dropped_rows(&self) -> u64 {
        self.dropped
    }

    /// Whether the writer thread has ended (it ends only on a write error, or once the queue
    /// is closed).
    pub fn writer_stopped(&self) -> bool {
        self.writer
            .as_ref()
            .is_none_or(std::thread::JoinHandle::is_finished)
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// The chunk bytes each connected link was sent since the last row (all of them for a
    /// link that connected since), as a distribution over the links; remembers the totals.
    /// Once per row, over at most `max_players` links.
    fn link_bytes(&mut self, streams: &Query<'_, '_, (Entity, &ChunkStream)>) -> LinkSpread {
        let mut totals = EntityHashMap::default();
        let shares: Vec<u64> = streams
            .iter()
            .map(|(link, stream)| {
                totals.insert(link, stream.sent_bytes);
                let before = self.link_bytes.get(&link).copied().unwrap_or(0);
                stream.sent_bytes.saturating_sub(before)
            })
            .collect();
        self.link_bytes = totals;
        LinkSpread::of(shares)
    }

    /// The packets' bytes of each streaming link since the last row, as a distribution; starts
    /// the count again.
    fn take_packet_bytes(&mut self, streams: &Query<'_, '_, (Entity, &ChunkStream)>) -> LinkSpread {
        let sent = std::mem::take(&mut self.packet_bytes);
        LinkSpread::of(
            streams
                .iter()
                .map(|(link, _)| sent.get(&link).copied().unwrap_or(0))
                .collect(),
        )
    }

    /// Queues `row` without waiting; a row that cannot be queued is counted.
    fn send(&mut self, row: Row) {
        let Some(sender) = &self.sender else {
            self.dropped = self.dropped.saturating_add(1);
            return;
        };
        match sender.try_send(row) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.dropped = self.dropped.saturating_add(1);
                debug!(
                    dropped = self.dropped,
                    "metrics file queue full: row dropped"
                );
            }
            // The writer logged why it stopped.
            Err(TrySendError::Disconnected(_)) => {
                self.dropped = self.dropped.saturating_add(1);
            }
        }
    }
}

impl Drop for MetricsFile {
    /// Closes the queue and waits for the writer to write what is queued, at most
    /// [`WRITER_JOIN_TIMEOUT`]: a file on a stalled disk or network share never holds the
    /// server's exit (the world is closed after the app is dropped). Past it the thread is left
    /// to the process's end, and its last rows may be lost.
    fn drop(&mut self) {
        self.sender = None;
        let Some(writer) = self.writer.take() else {
            return;
        };
        let deadline = Instant::now() + WRITER_JOIN_TIMEOUT;
        while !writer.is_finished() {
            if Instant::now() >= deadline {
                warn!(
                    "the metrics file's writer did not finish in time: its last rows may be lost"
                );
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        if writer.join().is_err() {
            warn!("the metrics file's writer thread panicked");
        }
    }
}

/// Adds up what each link is about to be sent: chunks, replication, messages and the library's own
/// packets, sealed. The headers of UDP and IP, 28 bytes a packet, are not in it.
fn count_packet_bytes(
    mut file: ResMut<'_, MetricsFile>,
    mut links: Query<'_, '_, (Entity, &mut Link), With<ChunkStream>>,
) {
    for (link, mut packets) in &mut links {
        let sent = file.packet_bytes.entry(link).or_default();
        let queue = &mut packets.bypass_change_detection().send;
        // The queue can only be read by taking from it: each packet goes back to its end, so a
        // whole turn leaves the order as it was.
        for _ in 0..queue.len() {
            let Some(packet) = queue.pop() else {
                break;
            };
            *sent = sent.saturating_add(u64::try_from(packet.len()).unwrap_or(u64::MAX));
            queue.push(packet);
        }
    }
}

/// Every `interval_ticks` ticks: the interval's row, then a new interval.
fn write_interval(
    mut file: ResMut<'_, MetricsFile>,
    metrics: Res<'_, ServerMetrics>,
    histograms: Option<ResMut<'_, TickHistograms>>,
    streams: Query<'_, '_, (Entity, &ChunkStream)>,
) {
    file.ticks = file.ticks.saturating_add(1);
    if file.ticks < file.interval_ticks {
        return;
    }
    file.ticks = 0;
    let Some(mut histograms) = histograms else {
        return;
    };
    let links = LinkRows {
        chunk_bytes: file.link_bytes(&streams),
        packet_bytes: file.take_packet_bytes(&streams),
        view_missing: LinkSpread::of(
            streams
                .iter()
                .map(|(_, stream)| stream.view_missing_per_mille())
                .collect(),
        ),
    };
    let row = Row::Interval(Box::new(Interval::new(
        &metrics,
        histograms.interval(),
        file.elapsed(),
        file.dropped,
        links,
    )));
    histograms.reset_interval();
    file.send(row);
}

/// Queues the run's `end` row, if the server writes a metrics file (`shutdown::run`, when the
/// server stops).
pub(crate) fn write_end(world: &mut World) {
    let Some(histograms) = world.get_resource::<TickHistograms>() else {
        return;
    };
    let ticks = histograms.since_start().summary(TickPhase::Total).samples;
    let phases = phase_rows(histograms.since_start());
    let Some(mut file) = world.get_resource_mut::<MetricsFile>() else {
        return;
    };
    let row = Row::End(End {
        t_ms: millis(file.elapsed()),
        ticks,
        dropped_rows: file.dropped,
        memory: None,
        phases,
    });
    file.send(row);
}

/// The writer thread: one JSON object per line, flushed. Stops at the first error (logged
/// once): the tick then counts every row as dropped.
fn write_rows(rows: &Receiver<Row>, mut out: Box<dyn Write + Send>) {
    let mut memory = MemorySampler::new();
    for mut row in rows {
        // Sampled here, off the tick: when the row is written, a moment after its interval.
        match &mut row {
            Row::Interval(interval) => interval.memory = memory.sample(),
            Row::End(end) => end.memory = memory.sample(),
            Row::Header(_) => {}
        }
        if let Err(error) = write_row(&mut out, &row) {
            warn!(%error, "the metrics file cannot be written: no more rows this run");
            return;
        }
    }
}

fn write_row(out: &mut dyn Write, row: &Row) -> io::Result<()> {
    serde_json::to_writer(&mut *out, row).map_err(io::Error::other)?;
    out.write_all(b"\n")?;
    out.flush()
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn micros(duration: Duration) -> u64 {
    u64::try_from(duration.as_micros()).unwrap_or(u64::MAX)
}

/// One line of the file.
#[derive(Serialize, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Row {
    Header(Header),
    // Boxed: an interval row is several times the others (clippy::large_enum_variant); one
    // allocation per interval, never per tick. Serde writes a box as its content.
    Interval(Box<Interval>),
    End(End),
}

/// What a reader needs to compare runs: the format, the build, when, and the settings that
/// shape the load.
#[derive(Serialize, Debug)]
struct Header {
    format: u32,
    package_version: String,
    /// `debug` or `release` (`profiling` is a release build).
    build: &'static str,
    started_unix_ms: u64,
    pid: u32,
    logical_cpus: usize,
    tick_hz: u32,
    interval_ticks: u32,
    max_players: usize,
    streaming_radius: i32,
    streaming_half_height: i32,
    streaming_bytes_per_tick: usize,
}

impl Header {
    fn new(config: &ServerConfig) -> Self {
        Self {
            max_players: config.max_players.value,
            streaming_radius: config.streaming_radius.value,
            streaming_half_height: config.streaming_half_height.value,
            streaming_bytes_per_tick: config.streaming_bytes_per_tick.value,
            interval_ticks: config.metrics_interval_ticks(),
            ..Self::bare()
        }
    }

    /// The fields that come from the build and the machine.
    fn bare() -> Self {
        Self {
            format: FORMAT_VERSION,
            package_version: game_content::program_version(),
            build: if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            },
            started_unix_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, millis),
            pid: std::process::id(),
            logical_cpus: std::thread::available_parallelism().map_or(0, usize::from),
            tick_hz: TICK_HZ,
            interval_ticks: 0,
            max_players: 0,
            streaming_radius: 0,
            streaming_half_height: 0,
            streaming_bytes_per_tick: 0,
        }
    }
}

/// An interval's distributions over the connected links.
struct LinkRows {
    chunk_bytes: LinkSpread,
    packet_bytes: LinkSpread,
    view_missing: LinkSpread,
}

/// One interval: the counters at its end and its ticks' distributions.
#[derive(Serialize, Debug)]
struct Interval {
    /// Since the file was opened.
    t_ms: u64,
    /// The simulation tick.
    tick: u32,
    /// The world's clock, in game ticks.
    world_clock: u64,
    /// Server ticks since start.
    ticks: u64,
    clients: usize,
    chunks_loaded: usize,
    chunks_generating: usize,
    chunks_generated: u64,
    chunks_read: u64,
    chunk_loads_failed: u64,
    chunks_quarantined: u64,
    chunks_in_flight: usize,
    chunks_sent: u64,
    bytes_sent: u64,
    edits_accepted: u64,
    edits_rejected: u64,
    slow_ticks: u64,
    system_failures: u64,
    db_pending: usize,
    db_full_sends: u64,
    visible_pairs: usize,
    interest_received: usize,
    interest_shown: u64,
    interest_hidden: u64,
    interest_queued: usize,
    players_online: usize,
    players_joining: usize,
    joins_refused: u64,
    inputs_rejected: u64,
    edit_requests_dropped: u64,
    acks_dropped: u64,
    throttled_links: usize,
    blocks_broken: u64,
    block_updates_queued: usize,
    support_checks: u64,
    support_breaks: u64,
    support_candidates: usize,
    support_waiting: usize,
    support_held: usize,
    fluid_steps: u64,
    fluid_changes: u64,
    fluid_waiting: usize,
    fluid_borders_waiting: usize,
    fluid_borders_dropped: u64,
    scheduled_made: u64,
    scheduled_put_off: u64,
    scheduled_waiting: usize,
    collapses_made: u64,
    collapses_cells: u64,
    falls_made: u64,
    falls_cells: u64,
    falls_broken: u64,
    falls_put_off: u64,
    falls_refused: u64,
    falls_waiting: usize,
    pushes_made: u64,
    pushes_moved: u64,
    pushes_broken: u64,
    pushes_put_off: u64,
    pushes_refused: u64,
    pushes_forgotten: u64,
    pushes_waiting: usize,
    pushes_stopped: usize,
    responses_made: u64,
    responses_told: u64,
    responses_put_off: u64,
    responses_dropped: u64,
    responses_ended: u64,
    responses_waiting: usize,
    timed_made: u64,
    timed_caught_up: u64,
    timed_checks: u64,
    timed_put_off: u64,
    timed_dormant: u64,
    timed_waiting: usize,
    timed_checking: usize,
    spreads_made: u64,
    spreads_checks: u64,
    spreads_put_off: u64,
    spreads_dropped: u64,
    spreads_waiting: usize,
    spreads_checking: usize,
    far_tiles_built: u64,
    far_tiles_cached: usize,
    far_builds: usize,
    far_tiles_sent: u64,
    far_tile_bytes: u64,
    /// Chunk bytes each connected link was sent during the interval.
    chunk_bytes_per_link: LinkSpread,
    /// Bytes of all the packets each connected link was sent during the interval, without the
    /// headers of UDP and IP.
    packet_bytes_per_link: LinkSpread,
    /// The share of its view each connected link has not been sent, in per mille of its send
    /// order (nearest first) from the first missing chunk on.
    view_missing_per_link: LinkSpread,
    /// The process's memory when the row was written; `None` where `sysinfo` cannot read it.
    memory: Option<Memory>,
    /// Rows dropped since the file was opened (this one excluded).
    dropped_rows: u64,
    phases: BTreeMap<&'static str, PhaseRow>,
}

impl Interval {
    fn new(
        metrics: &ServerMetrics,
        interval: &PhaseHistograms,
        elapsed: Duration,
        dropped: u64,
        links: LinkRows,
    ) -> Self {
        Self {
            t_ms: millis(elapsed),
            tick: metrics.tick,
            world_clock: metrics.world_clock,
            ticks: metrics.ticks,
            clients: metrics.clients,
            chunks_loaded: metrics.chunks_loaded,
            chunks_generating: metrics.chunks_generating,
            chunks_generated: metrics.chunks_generated,
            chunks_read: metrics.chunks_read,
            chunk_loads_failed: metrics.chunk_loads_failed,
            chunks_quarantined: metrics.chunks_quarantined,
            chunks_in_flight: metrics.chunks_in_flight,
            chunks_sent: metrics.chunks_sent,
            bytes_sent: metrics.bytes_sent,
            edits_accepted: metrics.edits_accepted,
            edits_rejected: metrics.edits_rejected,
            slow_ticks: metrics.slow_ticks,
            system_failures: metrics.system_failures,
            db_pending: metrics.db_pending,
            db_full_sends: metrics.db_full_sends,
            visible_pairs: metrics.visible_pairs,
            interest_received: metrics.interest_received,
            interest_shown: metrics.interest_shown,
            interest_hidden: metrics.interest_hidden,
            interest_queued: metrics.interest_queued,
            players_online: metrics.players_online,
            players_joining: metrics.players_joining,
            joins_refused: metrics.joins_refused,
            inputs_rejected: metrics.inputs_rejected,
            edit_requests_dropped: metrics.edit_requests_dropped,
            acks_dropped: metrics.acks_dropped,
            throttled_links: metrics.throttled_links,
            blocks_broken: metrics.blocks_broken,
            block_updates_queued: metrics.block_updates_queued,
            support_checks: metrics.support_checks,
            support_breaks: metrics.support_breaks,
            support_candidates: metrics.support_candidates,
            support_waiting: metrics.support_waiting,
            support_held: metrics.support_held,
            fluid_steps: metrics.fluid_steps,
            fluid_changes: metrics.fluid_changes,
            fluid_waiting: metrics.fluid_waiting,
            fluid_borders_waiting: metrics.fluid_borders_waiting,
            fluid_borders_dropped: metrics.fluid_borders_dropped,
            scheduled_made: metrics.scheduled_made,
            scheduled_put_off: metrics.scheduled_put_off,
            scheduled_waiting: metrics.scheduled_waiting,
            collapses_made: metrics.collapses_made,
            collapses_cells: metrics.collapses_cells,
            falls_made: metrics.falls_made,
            falls_cells: metrics.falls_cells,
            falls_broken: metrics.falls_broken,
            falls_put_off: metrics.falls_put_off,
            falls_refused: metrics.falls_refused,
            falls_waiting: metrics.falls_waiting,
            pushes_made: metrics.pushes_made,
            pushes_moved: metrics.pushes_moved,
            pushes_broken: metrics.pushes_broken,
            pushes_put_off: metrics.pushes_put_off,
            pushes_refused: metrics.pushes_refused,
            pushes_forgotten: metrics.pushes_forgotten,
            pushes_waiting: metrics.pushes_waiting,
            pushes_stopped: metrics.pushes_stopped,
            responses_made: metrics.responses_made,
            responses_told: metrics.responses_told,
            responses_put_off: metrics.responses_put_off,
            responses_dropped: metrics.responses_dropped,
            responses_ended: metrics.responses_ended,
            responses_waiting: metrics.responses_waiting,
            timed_made: metrics.timed_made,
            timed_caught_up: metrics.timed_caught_up,
            timed_checks: metrics.timed_checks,
            timed_put_off: metrics.timed_put_off,
            timed_dormant: metrics.timed_dormant,
            timed_waiting: metrics.timed_waiting,
            timed_checking: metrics.timed_checking,
            spreads_made: metrics.spreads_made,
            spreads_checks: metrics.spreads_checks,
            spreads_put_off: metrics.spreads_put_off,
            spreads_dropped: metrics.spreads_dropped,
            spreads_waiting: metrics.spreads_waiting,
            spreads_checking: metrics.spreads_checking,
            far_tiles_built: metrics.far_tiles_built,
            far_tiles_cached: metrics.far_tiles_cached,
            far_builds: metrics.far_builds,
            far_tiles_sent: metrics.far_tiles_sent,
            far_tile_bytes: metrics.far_tile_bytes,
            chunk_bytes_per_link: links.chunk_bytes,
            packet_bytes_per_link: links.packet_bytes,
            view_missing_per_link: links.view_missing,
            memory: None,
            dropped_rows: dropped,
            phases: phase_rows(interval),
        }
    }
}

/// The whole run, written when the server stops.
#[derive(Serialize, Debug)]
struct End {
    t_ms: u64,
    ticks: u64,
    dropped_rows: u64,
    memory: Option<Memory>,
    phases: BTreeMap<&'static str, PhaseRow>,
}

/// A number's distribution over the connected links. Zero when no link is connected.
#[derive(Serialize, Debug, Default, PartialEq, Eq)]
struct LinkSpread {
    links: usize,
    p50: u64,
    p99: u64,
    max: u64,
}

impl LinkSpread {
    /// The distribution of `values`, one per link (nearest rank: the smallest value at least
    /// that share of the links reach).
    fn of(mut values: Vec<u64>) -> Self {
        values.sort_unstable();
        let sorted = values;
        // The value at nearest rank `per_mille` / 1000 of the links: index ceil(q * n) - 1.
        let rank = |per_mille: usize| -> u64 {
            let index = (per_mille * sorted.len()).div_ceil(1000).saturating_sub(1);
            sorted.get(index).copied().unwrap_or(0)
        };
        Self {
            links: sorted.len(),
            p50: rank(500),
            p99: rank(990),
            max: sorted.last().copied().unwrap_or(0),
        }
    }
}

/// The process's memory: what it holds in RAM (the working set, resident set on Linux), and what is
/// its own alone. On Windows that is the private commit (`PrivateUsage`), on Linux its anonymous
/// pages, in RAM or swapped out ([`private_bytes`]); elsewhere the virtual size, which says little.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
struct Memory {
    working_set_bytes: u64,
    private_bytes: u64,
}

/// Reads this process's memory, in the writer thread (a system call per row, off the tick).
struct MemorySampler {
    system: System,
    pid: Option<Pid>,
}

impl MemorySampler {
    fn new() -> Self {
        Self {
            system: System::new(),
            pid: sysinfo::get_current_pid().ok(),
        }
    }

    fn sample(&mut self) -> Option<Memory> {
        let pid = self.pid?;
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[pid]),
            true,
            ProcessRefreshKind::nothing().with_memory(),
        );
        let process = self.system.process(pid)?;
        // Linux gives `sysinfo` no such number: its virtual size counts every reserved address
        // (1.1 GiB for 80 MiB in RAM at start-up).
        let own = if cfg!(target_os = "linux") {
            private_bytes(&std::fs::read_to_string("/proc/self/status").ok()?)?
        } else {
            process.virtual_memory()
        };
        Some(Memory {
            working_set_bytes: process.memory(),
            private_bytes: own,
        })
    }
}

/// The anonymous memory a Linux process holds, in RAM (`RssAnon`) and swapped out (`VmSwap`), from
/// its `/proc/<pid>/status`.
fn private_bytes(status: &str) -> Option<u64> {
    let kib = |name: &str| -> Option<u64> {
        let line = status.lines().find_map(|line| line.strip_prefix(name))?;
        line.split_whitespace().next()?.parse().ok()
    };
    let pages = kib("RssAnon:")?.checked_add(kib("VmSwap:").unwrap_or(0))?;
    pages.checked_mul(1024)
}

/// One phase over a span of ticks, in microseconds.
#[derive(Serialize, Debug)]
struct PhaseRow {
    samples: u64,
    clamped: u64,
    p50_us: u64,
    p99_us: u64,
    p999_us: u64,
    max_us: u64,
    /// `[value, count]`, by increasing value: the histogram itself, to merge spans exactly.
    values: Vec<[u64; 2]>,
}

fn phase_rows(set: &PhaseHistograms) -> BTreeMap<&'static str, PhaseRow> {
    TickPhase::ALL
        .into_iter()
        .map(|phase| {
            let summary = set.summary(phase);
            let row = PhaseRow {
                samples: summary.samples,
                clamped: summary.clamped,
                p50_us: micros(summary.p50),
                p99_us: micros(summary.p99),
                p999_us: micros(summary.p999),
                max_us: micros(summary.max),
                values: set.recorded(phase),
            };
            (phase.name(), row)
        })
        .collect()
}
