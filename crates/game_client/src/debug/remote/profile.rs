//! `game/profile`: the time each system (each `tracing` span) takes while recording, summed in
//! the game and read over the debug channel (`cargo xtask fly-bench --profile`,
//! `reports/Performance regression tooling.md`, stage 4). A Chrome trace of a flight at view
//! distance 32 wrote 1.8 GB yet held only its first 12.7 s: its JSON writer cannot keep up
//! with a frame's thousands of spans, and a killed game loses the rest. Here nothing is
//! written: a `tracing` layer ([`layer`], installed by `build_app` through
//! `LogPlugin::custom_layer`) adds each span's time to a table, only while recording.
//!
//! Bevy makes a span per system only with its `trace` feature: build with
//! `--features debug_remote,bevy/trace` (`--profile profiling`). Without it the table holds
//! only the few spans our code and the libraries make, and the answer says so.
//!
//! Parameters: `action` (`start`: clear the table and record; `stop`: stop and answer;
//! `status`), `top` (rows per group, default 40). `stop` answers the frames covered and, per
//! group (`systems` of the client, `server` systems of the integrated server, `other` spans:
//! schedules, the executor, render graph nodes, which contain the systems and are not added to
//! them), the rows sorted by time: label, ms per frame, calls per frame, mean and max µs.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bevy::diagnostic::FrameCount;
use bevy::log::BoxedLayer;
use bevy::log::tracing::{Subscriber, field, span};
use bevy::log::tracing_subscriber::{Layer, layer::Context, registry::LookupSpan};
use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{add_method, parse_params, to_result};

pub const METHOD: &str = "game/profile";

/// Rows per group by default.
const DEFAULT_TOP: usize = 40;

pub fn plugin(app: &mut App) {
    add_method(app, METHOD, profile);
}

/// The table the layer fills, shared with the [`Profiler`] resource.
#[derive(Debug, Default)]
pub struct ProfileState {
    recording: AtomicBool,
    table: Mutex<Table>,
}

#[derive(Debug, Default)]
struct Table {
    /// Per span label, its time.
    stats: HashMap<String, Stat>,
    /// The frame count and the clock when recording started.
    started: Option<(u32, Instant)>,
}

#[derive(Debug, Default, Clone, Copy)]
struct Stat {
    total_ns: u64,
    calls: u64,
    max_ns: u64,
}

impl ProfileState {
    fn table(&self) -> std::sync::MutexGuard<'_, Table> {
        // A panic while the table was held loses nothing worth stopping for.
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self, label: &str, elapsed_ns: u64) {
        let mut table = self.table();
        let stat = match table.stats.get_mut(label) {
            Some(stat) => stat,
            None => table.stats.entry(label.to_owned()).or_default(),
        };
        stat.total_ns += elapsed_ns;
        stat.calls += 1;
        stat.max_ns = stat.max_ns.max(elapsed_ns);
    }
}

/// The game's handle on the profile table.
#[derive(Resource, Clone, Debug)]
pub struct Profiler(pub Arc<ProfileState>);

/// The layer `build_app` gives `LogPlugin::custom_layer`; inserts the [`Profiler`] sharing its
/// table.
pub fn layer(app: &mut App) -> Option<BoxedLayer> {
    let state = Arc::new(ProfileState::default());
    app.insert_resource(Profiler(Arc::clone(&state)));
    Some(Box::new(SpanTimer { state }))
}

/// Times spans: label each one when it is created, time each entry while recording.
pub struct SpanTimer {
    pub state: Arc<ProfileState>,
}

/// A span's label: its name, and its `name` field when it has one (`system: game_client::…`).
struct Label(String);

/// When the span was entered, one per entry still open (a span may be entered on several
/// threads at once: each exit takes the latest).
struct Entered(Vec<Instant>);

impl<S> Layer<S> for SpanTimer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &span::Attributes<'_>, id: &span::Id, ctx: Context<'_, S>) {
        let mut name = NameField(None);
        attrs.record(&mut name);
        let label = match name.0 {
            Some(value) => format!("{}: {value}", attrs.metadata().name()),
            None => attrs.metadata().name().to_owned(),
        };
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().replace(Label(label));
        }
    }

    fn on_enter(&self, id: &span::Id, ctx: Context<'_, S>) {
        if !self.state.recording.load(Ordering::Relaxed) {
            return;
        }
        if let Some(span) = ctx.span(id) {
            let mut extensions = span.extensions_mut();
            match extensions.get_mut::<Entered>() {
                Some(entered) => entered.0.push(Instant::now()),
                None => extensions.insert(Entered(vec![Instant::now()])),
            }
        }
    }

    fn on_exit(&self, id: &span::Id, ctx: Context<'_, S>) {
        if !self.state.recording.load(Ordering::Relaxed) {
            return;
        }
        let Some(span) = ctx.span(id) else {
            return;
        };
        let mut extensions = span.extensions_mut();
        let Some(start) = extensions.get_mut::<Entered>().and_then(|e| e.0.pop()) else {
            // Entered before recording started.
            return;
        };
        let elapsed = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        if let Some(Label(label)) = extensions.get_mut::<Label>() {
            self.state.add(label, elapsed);
        }
    }
}

/// Reads a span's `name` field (a system span's system).
struct NameField(Option<String>);

impl field::Visit for NameField {
    fn record_str(&mut self, field: &field::Field, value: &str) {
        if field.name() == "name" {
            self.0 = Some(value.to_owned());
        }
    }

    fn record_debug(&mut self, field: &field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "name" && self.0.is_none() {
            self.0 = Some(format!("{value:?}").trim_matches('"').to_owned());
        }
    }
}

#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Start,
    Stop,
    #[default]
    Status,
}

#[derive(Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct Params {
    #[serde(default)]
    pub action: Action,
    pub top: Option<usize>,
}

#[derive(thiserror::Error, Debug, Clone, PartialEq)]
pub enum ProfileError {
    #[error("this app has no profiler (it installs one with its log layer)")]
    NoProfiler,
    #[error("not recording: call `start` first")]
    NotRecording,
}

impl From<ProfileError> for BrpError {
    fn from(error: ProfileError) -> Self {
        BrpError::internal(error)
    }
}

/// One span label's time over the recording.
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Row {
    pub label: String,
    pub ms_per_frame: f64,
    pub calls_per_frame: f64,
    pub mean_us: f64,
    pub max_us: f64,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Report {
    pub frames: u32,
    pub seconds: f64,
    /// Whether Bevy's per-system spans were seen (its `trace` feature).
    pub system_spans: bool,
    pub systems: Vec<Row>,
    pub server: Vec<Row>,
    pub other: Vec<Row>,
}

#[derive(Serialize, Debug)]
struct Status {
    recording: bool,
    labels: usize,
}

fn profile(
    In(params): In<Option<Value>>,
    profiler: Option<Res<'_, Profiler>>,
    frames: Option<Res<'_, FrameCount>>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    let state = &profiler.ok_or(ProfileError::NoProfiler)?.0;
    let frame = frames.map_or(0, |f| f.0);
    match params.action {
        Action::Start => {
            {
                let mut table = state.table();
                table.stats.clear();
                table.started = Some((frame, Instant::now()));
            }
            state.recording.store(true, Ordering::Relaxed);
            to_result(&Status {
                recording: true,
                labels: 0,
            })
        }
        Action::Status => to_result(&Status {
            recording: state.recording.load(Ordering::Relaxed),
            labels: state.table().stats.len(),
        }),
        Action::Stop => {
            if !state.recording.swap(false, Ordering::Relaxed) {
                return Err(ProfileError::NotRecording.into());
            }
            let table = state.table();
            let (start_frame, start) = table.started.unwrap_or((frame, Instant::now()));
            to_result(&report(
                &table.stats,
                frame.wrapping_sub(start_frame),
                start.elapsed().as_secs_f64(),
                params.top.unwrap_or(DEFAULT_TOP),
            ))
        }
    }
}

/// The table as rows per group, each sorted by time and cut to `top`.
fn report(stats: &HashMap<String, Stat>, frames: u32, seconds: f64, top: usize) -> Report {
    let per_frame = f64::from(frames.max(1));
    let mut groups: [Vec<Row>; 3] = Default::default();
    for (label, stat) in stats {
        let row = Row {
            label: label.clone(),
            ms_per_frame: stat.total_ns as f64 / 1e6 / per_frame,
            calls_per_frame: stat.calls as f64 / per_frame,
            mean_us: stat.total_ns as f64 / 1e3 / stat.calls.max(1) as f64,
            max_us: stat.max_ns as f64 / 1e3,
        };
        let group = match label.strip_prefix("system: ") {
            Some(system) if system.contains("game_server::") => 1,
            Some(_) => 0,
            None => 2,
        };
        if let Some(rows) = groups.get_mut(group) {
            rows.push(row);
        }
    }
    let system_spans = !groups[0].is_empty() || !groups[1].is_empty();
    let [systems, server, other] = groups.map(|mut rows| {
        rows.sort_by(|a, b| {
            b.ms_per_frame
                .total_cmp(&a.ms_per_frame)
                .then_with(|| a.label.cmp(&b.label))
        });
        rows.truncate(top);
        rows
    });
    Report {
        frames,
        seconds,
        system_spans,
        systems,
        server,
        other,
    }
}

#[cfg(test)]
mod tests {
    use bevy::log::tracing::{self, subscriber};
    use bevy::log::tracing_subscriber::{Registry, layer::SubscriberExt};

    use super::*;

    fn timed(state: &Arc<ProfileState>, work: impl FnOnce()) {
        let subscriber = Registry::default().with(SpanTimer {
            state: Arc::clone(state),
        });
        subscriber::with_default(subscriber, work);
    }

    fn busy(micros: u64) {
        let start = Instant::now();
        while start.elapsed().as_micros() < u128::from(micros) {
            std::hint::spin_loop();
        }
    }

    /// Spans are labelled by name and `name` field, timed only while recording, and nested
    /// spans each get their own time.
    #[test]
    fn spans_are_timed_by_label_only_while_recording() {
        let state = Arc::new(ProfileState::default());
        timed(&state, || {
            let system = tracing::info_span!("system", name = "game_client::terrain::mesh");
            let server = tracing::info_span!("system", name = "game_server::tick");
            let schedule = tracing::info_span!("schedule", name = "Update");
            // Idle: nothing recorded.
            system.in_scope(|| busy(100));
            assert!(state.table().stats.is_empty());
            state.recording.store(true, Ordering::Relaxed);
            for _ in 0..3 {
                schedule.in_scope(|| {
                    system.in_scope(|| busy(200));
                    server.in_scope(|| busy(50));
                });
            }
            state.recording.store(false, Ordering::Relaxed);
            system.in_scope(|| busy(100));
        });
        let report = report(&state.table().stats, 3, 0.01, 10);
        assert!(report.system_spans);
        let [mesh] = report.systems.as_slice() else {
            panic!("{report:?}");
        };
        assert_eq!(mesh.label, "system: game_client::terrain::mesh");
        assert_eq!(mesh.calls_per_frame, 1.0);
        assert!(mesh.mean_us >= 200.0, "{mesh:?}");
        assert!(mesh.max_us >= mesh.mean_us);
        assert_eq!(report.server[0].label, "system: game_server::tick");
        let schedule = &report.other[0];
        assert_eq!(schedule.label, "schedule: Update");
        assert!(schedule.mean_us >= mesh.mean_us + report.server[0].mean_us);
    }

    #[test]
    fn rows_are_sorted_and_cut() {
        let stats: HashMap<String, Stat> = (1..=5_u64)
            .map(|i| {
                (
                    format!("system: s{i}"),
                    Stat {
                        total_ns: i * 1_000_000,
                        calls: i,
                        max_ns: 1_000_000,
                    },
                )
            })
            .collect();
        let report = report(&stats, 2, 1.0, 3);
        let labels: Vec<&str> = report.systems.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["system: s5", "system: s4", "system: s3"]);
        assert_eq!(report.systems[0].ms_per_frame, 2.5);
        assert_eq!(report.systems[0].calls_per_frame, 2.5);
        assert!(report.other.is_empty() && report.server.is_empty());
        let none = super::report(&HashMap::new(), 0, 0.0, 3);
        assert!(!none.system_spans);
    }

    #[test]
    fn the_method_starts_and_stops() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, super::super::methods_plugin));
        let state = Arc::new(ProfileState::default());
        app.insert_resource(Profiler(Arc::clone(&state)));
        let call = |app: &mut App, params: Value| {
            let id = app
                .world()
                .resource::<bevy_remote::RemoteMethods>()
                .get(METHOD)
                .copied();
            let Some(bevy_remote::RemoteMethodSystemId::Instant(id)) = id else {
                panic!("no {METHOD}");
            };
            app.world_mut()
                .run_system_with(id, Some(params))
                .expect("runs")
        };
        let stopped = call(&mut app, serde_json::json!({"action": "stop"}));
        assert!(stopped.is_err(), "stop before start");
        call(&mut app, serde_json::json!({"action": "start"})).expect("start");
        assert!(state.recording.load(Ordering::Relaxed));
        state.add("system: a", 2_000_000);
        let answer = call(&mut app, serde_json::json!({"action": "stop", "top": 5})).expect("stop");
        assert!(!state.recording.load(Ordering::Relaxed));
        assert_eq!(answer["systems"][0]["label"], "system: a");
        assert_eq!(answer["system_spans"], true);
        assert!(call(&mut app, serde_json::json!({"action": "pause"})).is_err());
    }
}
