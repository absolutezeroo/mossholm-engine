//! `game/telemetry`: time series as JSON Lines, for an agent to read with `tail`, `jq` or
//! Python. `{"action": "start", "interval_ms"?: 250}` creates
//! `<capture_dir>/telemetry-<unix ms>.jsonl` and returns its path; `{"action": "stop"}` ends
//! it; `{"action": "status"}` tells whether one is running.
//!
//! One line per interval ([`TelemetryLine`]): frame time stats over the interval and each
//! frame time (for percentiles), every `DiagnosticsStore` value sorted by path, and the
//! `game/status` snapshot. Lines go through
//! a bounded channel to a writer thread that serializes and flushes each one: the frame never
//! waits on the disk. A full queue drops the line and counts it (`dropped`).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;

use bevy::{
    diagnostic::DiagnosticsStore, diagnostic::FrameCount, diagnostic::update_frame_count,
    prelude::*,
};
use bevy_remote::{BrpError, BrpResult};
use crossbeam_channel::{Receiver, Sender, TrySendError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::status::StatusJson;
use super::{RemoteSettings, add_method, invalid_params, parse_params, to_result};
use crate::debug::capture::unix_millis;
use crate::debug::status::StatusSource;

pub const METHOD: &str = "game/telemetry";
/// Accepted sample intervals. Not tunables: sanity bounds of the parameter.
pub const MIN_INTERVAL_MS: u32 = 10;
pub const MAX_INTERVAL_MS: u32 = 60_000;

pub fn plugin(app: &mut App) {
    app.add_systems(
        Last,
        sample
            .run_if(resource_exists::<TelemetrySession>)
            // The number of the frame that ends, not the next one's.
            .before(update_frame_count),
    );
    add_method(app, METHOD, telemetry);
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Start,
    Stop,
    Status,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Params {
    pub action: Action,
    pub interval_ms: Option<u32>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum TelemetryError {
    #[error("`interval_ms` must be within {MIN_INTERVAL_MS}..={MAX_INTERVAL_MS}")]
    Interval,
    #[error("`interval_ms` is only for `start`")]
    IntervalWithoutStart,
    #[error("telemetry is already being written to {0}; stop it first")]
    AlreadyRunning(String),
    #[error("telemetry is not running")]
    NotRunning,
    #[error("cannot start telemetry: {0}")]
    Io(String),
}

impl From<TelemetryError> for BrpError {
    fn from(error: TelemetryError) -> Self {
        match error {
            TelemetryError::Io(_) => BrpError::internal(error),
            _ => invalid_params(error),
        }
    }
}

/// Frame time over one interval, in ms (`Time<Real>` deltas, one per frame).
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Default)]
pub struct FrameTimeStats {
    pub mean: f64,
    pub min: f64,
    pub max: f64,
}

/// One JSONL line.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct TelemetryLine {
    /// Milliseconds since telemetry started.
    pub t_ms: u64,
    /// Bevy's frame counter.
    pub frame: u32,
    /// Frames in this interval.
    pub frames: u32,
    pub frame_time_ms: FrameTimeStats,
    /// Each frame time of the interval in ms (to the µs), oldest first, for percentiles
    /// offline; at most `RemoteSettings::telemetry_max_frame_times` (fewer than `frames` only
    /// past that cap).
    pub frame_times_ms: Vec<f64>,
    /// Lines dropped so far because the writer queue was full.
    pub dropped: u64,
    /// Every diagnostic's latest value, by path (`fps`, `frame_time`, `client/...`, lightyear's
    /// `replication.prediction.*`...). A `BTreeMap`, so the keys are sorted.
    pub diagnostics: BTreeMap<String, f64>,
    pub status: StatusJson,
}

/// Running telemetry. Removing it closes the channel: the writer thread writes what is
/// queued and ends.
#[derive(Resource, Debug)]
pub struct TelemetrySession {
    path: PathBuf,
    sender: Sender<TelemetryLine>,
    interval: Duration,
    /// `Time<Real>::elapsed` at the start and at the last sample.
    started: Duration,
    last_sample: Duration,
    samples: u64,
    dropped: u64,
    frames: FrameAccumulator,
}

/// Frame times since the last sample.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct FrameAccumulator {
    count: u32,
    sum: f64,
    min: f64,
    max: f64,
    /// Each frame time, rounded to the microsecond, up to `max_times`.
    times: Vec<f64>,
    max_times: usize,
}

/// What [`FrameAccumulator::take`] hands over for one interval.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameInterval {
    pub frames: u32,
    pub stats: FrameTimeStats,
    /// The first `max_times` frame times of the interval (all of them below the cap).
    pub times: Vec<f64>,
}

impl FrameAccumulator {
    /// Keeps at most `max_times` individual frame times per interval (the stats cover every
    /// frame).
    pub fn new(max_times: usize) -> Self {
        Self {
            max_times,
            ..Self::default()
        }
    }

    pub fn push(&mut self, ms: f64) {
        if self.count == 0 {
            self.min = ms;
            self.max = ms;
        } else {
            self.min = self.min.min(ms);
            self.max = self.max.max(ms);
        }
        self.count = self.count.saturating_add(1);
        self.sum += ms;
        if self.times.len() < self.max_times {
            self.times.push((ms * 1000.0).round() / 1000.0);
        }
    }

    /// The interval so far, and a reset for the next one.
    pub fn take(&mut self) -> FrameInterval {
        let stats = if self.count == 0 {
            FrameTimeStats::default()
        } else {
            FrameTimeStats {
                mean: self.sum / f64::from(self.count),
                min: self.min,
                max: self.max,
            }
        };
        let taken = std::mem::replace(self, Self::new(self.max_times));
        FrameInterval {
            frames: taken.count,
            stats,
            times: taken.times,
        }
    }
}

/// Starts the writer thread: one JSON object per line, flushed at once (a reader sees every
/// complete line, even if the game is killed). Ends when every sender is dropped, returning
/// the number of lines written.
pub fn spawn_writer(
    file: File,
    lines: Receiver<TelemetryLine>,
) -> io::Result<JoinHandle<io::Result<u64>>> {
    std::thread::Builder::new()
        .name("telemetry-writer".to_owned())
        .spawn(move || {
            let mut out = BufWriter::new(file);
            let mut written = 0;
            for line in lines {
                serde_json::to_writer(&mut out, &line)?;
                out.write_all(b"\n")?;
                out.flush()?;
                written += 1;
            }
            Ok(written)
        })
}

/// What happened to a line handed to the writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    Queued,
    /// The queue was full: the line is lost.
    Dropped,
    /// The writer thread is gone (write error).
    WriterGone,
}

/// Hands a line to the writer without ever blocking.
pub fn send(sender: &Sender<TelemetryLine>, line: TelemetryLine) -> Sent {
    match sender.try_send(line) {
        Ok(()) => Sent::Queued,
        Err(TrySendError::Full(_)) => Sent::Dropped,
        Err(TrySendError::Disconnected(_)) => Sent::WriterGone,
    }
}

/// Every diagnostic's latest value, sorted by path.
pub fn diagnostic_values(store: &DiagnosticsStore) -> BTreeMap<String, f64> {
    store
        .iter()
        .filter_map(|d| Some((d.path().as_str().to_owned(), d.value()?)))
        .collect()
}

fn duration_ms(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn sample(
    time: Res<'_, Time<Real>>,
    frame: Res<'_, FrameCount>,
    diagnostics: Res<'_, DiagnosticsStore>,
    source: StatusSource<'_, '_>,
    mut session: ResMut<'_, TelemetrySession>,
    mut commands: Commands<'_, '_>,
) {
    session.frames.push(time.delta_secs_f64() * 1000.0);
    let now = time.elapsed();
    if now.saturating_sub(session.last_sample) < session.interval {
        return;
    }
    session.last_sample = now;
    let interval = session.frames.take();
    let line = TelemetryLine {
        t_ms: duration_ms(now.saturating_sub(session.started)),
        frame: frame.0,
        frames: interval.frames,
        frame_time_ms: interval.stats,
        frame_times_ms: interval.times,
        dropped: session.dropped,
        diagnostics: diagnostic_values(&diagnostics),
        status: StatusJson::from(&source.gather()),
    };
    match send(&session.sender, line) {
        Sent::Queued => session.samples += 1,
        Sent::Dropped => session.dropped += 1,
        Sent::WriterGone => {
            warn!(
                "debug remote: the telemetry writer for {} stopped; telemetry ended",
                session.path.display()
            );
            commands.remove_resource::<TelemetrySession>();
        }
    }
}

#[derive(Serialize, Debug, PartialEq, Eq)]
struct Answer {
    running: bool,
    path: Option<PathBuf>,
    interval_ms: Option<u64>,
    samples: u64,
    dropped: u64,
}

impl Answer {
    fn of(session: &TelemetrySession, running: bool) -> Self {
        Self {
            running,
            path: Some(session.path.clone()),
            interval_ms: Some(duration_ms(session.interval)),
            samples: session.samples,
            dropped: session.dropped,
        }
    }
}

/// Creates the file and starts its writer.
fn open(dir: &Path, queue: usize) -> Result<(PathBuf, Sender<TelemetryLine>), TelemetryError> {
    let io = |error: io::Error| TelemetryError::Io(error.to_string());
    std::fs::create_dir_all(dir).map_err(io)?;
    let path =
        std::path::absolute(dir.join(format!("telemetry-{}.jsonl", unix_millis()))).map_err(io)?;
    let file = File::create(&path).map_err(io)?;
    let (sender, receiver) = crossbeam_channel::bounded(queue.max(1));
    // The handle is not kept: the thread ends by itself once the session drops its sender.
    spawn_writer(file, receiver).map_err(io)?;
    Ok((path, sender))
}

fn telemetry(
    In(params): In<Option<Value>>,
    settings: Res<'_, RemoteSettings>,
    time: Res<'_, Time<Real>>,
    session: Option<Res<'_, TelemetrySession>>,
    mut commands: Commands<'_, '_>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    if params.interval_ms.is_some() && params.action != Action::Start {
        return Err(TelemetryError::IntervalWithoutStart.into());
    }
    let answer = match (params.action, session) {
        (Action::Start, Some(session)) => {
            return Err(TelemetryError::AlreadyRunning(session.path.display().to_string()).into());
        }
        (Action::Start, None) => {
            let interval_ms = params.interval_ms.unwrap_or(settings.telemetry_interval_ms);
            if !(MIN_INTERVAL_MS..=MAX_INTERVAL_MS).contains(&interval_ms) {
                return Err(TelemetryError::Interval.into());
            }
            let (path, sender) = open(&settings.capture_dir, settings.telemetry_queue)?;
            info!("debug remote: telemetry written to {}", path.display());
            let now = time.elapsed();
            let session = TelemetrySession {
                path,
                sender,
                interval: Duration::from_millis(u64::from(interval_ms)),
                started: now,
                last_sample: now,
                samples: 0,
                dropped: 0,
                frames: FrameAccumulator::new(settings.telemetry_max_frame_times),
            };
            let answer = Answer::of(&session, true);
            commands.insert_resource(session);
            answer
        }
        (Action::Stop, Some(session)) => {
            commands.remove_resource::<TelemetrySession>();
            Answer::of(&session, false)
        }
        (Action::Stop, None) => return Err(TelemetryError::NotRunning.into()),
        (Action::Status, Some(session)) => Answer::of(&session, true),
        (Action::Status, None) => Answer {
            running: false,
            path: None,
            interval_ms: None,
            samples: 0,
            dropped: 0,
        },
    };
    to_result(&answer)
}

#[cfg(test)]
mod tests {
    use bevy::diagnostic::{
        Diagnostic, DiagnosticPath, Diagnostics, DiagnosticsPlugin, RegisterDiagnostic,
    };
    use serde_json::json;

    use super::*;
    use crate::debug::status::tests::status_app;
    use crate::debug::status::{ConnectionState, DebugStatus, MeshQueueStatus, ViewDistanceStatus};

    fn temp_dir(test: &str) -> PathBuf {
        std::env::temp_dir().join(format!("voxel-telemetry-{test}-{}", std::process::id()))
    }

    fn line(t_ms: u64) -> TelemetryLine {
        let status = DebugStatus {
            fps: None,
            frame_time_ms: None,
            renderer: None,
            player: None,
            facing_yaw: None,
            free_camera: None,
            target: None,
            target_name: None,
            holding: None,
            inventory: crate::debug::status::InventoryStatus::default(),
            chunks_loaded: 0,
            chunks_meshed: 0,
            view_distance: ViewDistanceStatus {
                requested: 8,
                granted: None,
                effective: 8,
            },
            far_view: crate::debug::status::FarViewStatus::default(),
            mesh_queue: MeshQueueStatus::default(),
            tick: 5,
            sky: None,
            weather: None,
            connection: ConnectionState::Connecting,
            rtt: None,
            jitter: None,
            server: None,
            inspector: crate::debug::inspector::InspectorStatus::default(),
            triangles: None,
        };
        TelemetryLine {
            t_ms,
            frame: 10,
            frames: 15,
            frame_time_ms: FrameTimeStats {
                mean: 16.0,
                min: 15.0,
                max: 20.0,
            },
            frame_times_ms: vec![15.0, 20.0, 16.5],
            dropped: 0,
            // Inserted out of order: written sorted.
            diagnostics: [("z/last", 1.0), ("a/first", 2.0)]
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
            status: StatusJson::from(&status),
        }
    }

    #[test]
    fn the_writer_thread_writes_one_json_object_per_line() {
        let dir = temp_dir("writer");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.jsonl");
        let (sender, receiver) = crossbeam_channel::bounded(4);
        let writer = spawn_writer(File::create(&path).unwrap(), receiver).unwrap();
        assert_eq!(send(&sender, line(0)), Sent::Queued);
        assert_eq!(send(&sender, line(250)), Sent::Queued);
        drop(sender);
        assert_eq!(writer.join().unwrap().unwrap(), 2);

        let text = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(text.ends_with('\n'));
        // Sorted keys: `a/first` comes before `z/last` in the text itself.
        assert!(lines[0].find("a/first").unwrap() < lines[0].find("z/last").unwrap());
        let first: Value = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(first["t_ms"], json!(0));
        assert_eq!(first["frames"], json!(15));
        assert_eq!(
            first["frame_time_ms"],
            json!({"mean": 16.0, "min": 15.0, "max": 20.0})
        );
        assert_eq!(first["frame_times_ms"], json!([15.0, 20.0, 16.5]));
        assert_eq!(first["diagnostics"], json!({"a/first": 2.0, "z/last": 1.0}));
        assert_eq!(first["status"]["tick"], json!(5));
        assert_eq!(first["status"]["connection"], json!("connecting"));
        let second: Value = serde_json::from_str(lines[1]).unwrap();
        assert_eq!(second["t_ms"], json!(250));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_full_queue_drops_instead_of_blocking() {
        let (sender, receiver) = crossbeam_channel::bounded(1);
        assert_eq!(send(&sender, line(0)), Sent::Queued);
        assert_eq!(send(&sender, line(1)), Sent::Dropped);
        drop(receiver);
        assert_eq!(send(&sender, line(2)), Sent::WriterGone);
    }

    #[test]
    fn frame_times_are_summarized_per_interval() {
        let mut frames = FrameAccumulator::new(8);
        assert_eq!(
            frames.take(),
            FrameInterval {
                frames: 0,
                stats: FrameTimeStats::default(),
                times: vec![]
            }
        );
        for ms in [16.0, 10.0, 22.000_4] {
            frames.push(ms);
        }
        let interval = frames.take();
        assert_eq!(interval.frames, 3);
        assert_eq!(interval.stats.min, 10.0);
        assert_eq!(interval.stats.max, 22.000_4);
        assert!((interval.stats.mean - 16.000_133).abs() < 1e-5);
        // Each frame, to the microsecond.
        assert_eq!(interval.times, [16.0, 10.0, 22.0]);
        assert_eq!(frames.take().frames, 0);
    }

    #[test]
    fn individual_frame_times_are_capped_but_stats_cover_every_frame() {
        let mut frames = FrameAccumulator::new(2);
        for ms in [1.0, 2.0, 3.0, 30.0] {
            frames.push(ms);
        }
        let interval = frames.take();
        assert_eq!(interval.frames, 4);
        assert_eq!(interval.times, [1.0, 2.0]);
        assert_eq!(interval.stats.max, 30.0);
        // The cap survives the reset.
        frames.push(5.0);
        frames.push(6.0);
        frames.push(7.0);
        assert_eq!(frames.take().times, [5.0, 6.0]);
    }

    #[test]
    fn diagnostics_are_read_sorted_by_path() {
        const B: DiagnosticPath = DiagnosticPath::const_new("test/b");
        const A: DiagnosticPath = DiagnosticPath::const_new("test/a");
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, DiagnosticsPlugin))
            .register_diagnostic(Diagnostic::new(B))
            .register_diagnostic(Diagnostic::new(A))
            .add_systems(Update, |mut d: Diagnostics<'_, '_>| {
                d.add_measurement(&B, || 2.0);
                d.add_measurement(&A, || 1.0);
            });
        app.update();
        let values = diagnostic_values(app.world().resource::<DiagnosticsStore>());
        let keys: Vec<&str> = values.keys().map(String::as_str).collect();
        assert_eq!(keys, ["test/a", "test/b"]);
        assert_eq!(values["test/a"], 1.0);
    }

    #[test]
    fn start_status_stop_through_the_method() {
        let dir = temp_dir("method");
        let mut app = status_app();
        app.insert_resource(RemoteSettings {
            capture_dir: dir.clone(),
            ..RemoteSettings::default()
        })
        .add_systems(Last, sample.run_if(resource_exists::<TelemetrySession>));
        let id = app.world_mut().register_system(telemetry);
        let call = |app: &mut App, params: Value| {
            app.world_mut().run_system_with(id, Some(params)).unwrap()
        };

        let error = call(&mut app, json!({"action": "start", "interval_ms": 5})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
        let error = call(&mut app, json!({"action": "stop"})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);
        let error = call(&mut app, json!({"action": "pause"})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);

        let started = call(&mut app, json!({"action": "start", "interval_ms": 10})).unwrap();
        assert_eq!(started["running"], json!(true));
        let path = PathBuf::from(started["path"].as_str().unwrap());
        assert!(path.starts_with(std::path::absolute(&dir).unwrap()));
        let error = call(&mut app, json!({"action": "start"})).unwrap_err();
        assert_eq!(error.code, bevy_remote::error_codes::INVALID_PARAMS);

        // Real time: run frames until a few samples were taken.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while app.world().resource::<TelemetrySession>().samples < 3 {
            assert!(std::time::Instant::now() < deadline, "no telemetry sample");
            app.update();
            std::thread::sleep(Duration::from_millis(5));
        }
        let stopped = call(&mut app, json!({"action": "stop"})).unwrap();
        assert_eq!(stopped["running"], json!(false));
        assert!(stopped["samples"].as_u64().unwrap() >= 3);
        assert!(!app.world().contains_resource::<TelemetrySession>());
        let status = call(&mut app, json!({"action": "status"})).unwrap();
        assert_eq!(status["running"], json!(false));

        // The writer drains and ends on its own once the sender is dropped.
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            let text = std::fs::read_to_string(&path).unwrap();
            if text.lines().count() >= 3 {
                for line in text.lines() {
                    let value: Value = serde_json::from_str(line).unwrap();
                    assert!(value["diagnostics"].is_object());
                    let times = value["frame_times_ms"].as_array().unwrap();
                    assert_eq!(times.len() as u64, value["frames"].as_u64().unwrap());
                    assert!(value["status"]["tick"].is_number());
                }
                break;
            }
            assert!(std::time::Instant::now() < deadline, "lines not written");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
