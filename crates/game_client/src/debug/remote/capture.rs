//! `game/capture`: the profiler's recording between two moments (`game_profiler`, ADR 0077):
//! `{"action": "start"}`, then `{"action": "stop"}`, which answers the two files it is being written
//! to, in `RemoteSettings::capture_dir`:
//!
//! - `capture-<unix ms>.pftrace`, the timeline: open it in `ui.perfetto.dev` (the file stays on the
//!   machine), or ask it questions with `cargo xtask profile`;
//! - `capture-<unix ms>.txt`, the summary, to read first.
//!
//! They are written on a thread of their own; `{"action": "status"}` answers `written` once they are
//! whole. A capture holds the names of the code's own measures, durations and chunk positions: no
//! name, address nor text of a player. Chunk positions do tell where the player went.

use std::io;
use std::path::PathBuf;
use std::thread::JoinHandle;

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use game_profiler::Capture;
use game_profiler::capture::{AlreadyRecording, running_for, start, stop};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::screenshot::unix_millis;
use super::{RemoteSettings, add_method, parse_params, to_result};
use crate::settings::ViewDistance;
use crate::terrain::meshing::{MeshThreads, MeshingSettings};

pub const METHOD: &str = "game/capture";

pub fn plugin(app: &mut App) {
    app.init_resource::<LastCapture>();
    add_method(app, METHOD, capture);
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
}

#[derive(thiserror::Error, Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureError {
    #[error("the profiler is off: set `debug.profiler` in the client's settings")]
    Off,
    #[error(transparent)]
    AlreadyRecording(#[from] AlreadyRecording),
    #[error("the last capture is still being written")]
    StillWriting,
    #[error("no capture is being recorded: call `start` first")]
    NotRecording,
}

impl From<CaptureError> for BrpError {
    fn from(error: CaptureError) -> Self {
        BrpError::internal(error)
    }
}

/// The last capture stopped, and the thread that writes it.
#[derive(Resource, Default)]
struct LastCapture {
    files: Option<Files>,
    writing: Option<JoinHandle<io::Result<()>>>,
    error: Option<String>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
struct Files {
    trace: PathBuf,
    summary: PathBuf,
}

#[derive(Serialize, Debug, PartialEq)]
struct Answer<'a> {
    recording: bool,
    /// Since when the capture being recorded runs.
    seconds: Option<f64>,
    /// The last capture stopped.
    files: Option<&'a Files>,
    /// Whether its files are whole.
    written: bool,
    /// Why they could not be written.
    error: Option<&'a str>,
}

impl LastCapture {
    /// Learns how the writing went, if it ended.
    fn refresh(&mut self) {
        if let Some(writing) = self.writing.take_if(|writing| writing.is_finished()) {
            self.error = match writing.join() {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error.to_string()),
                Err(_) => Some("the thread writing the capture panicked".to_owned()),
            };
        }
    }

    fn answer(&self) -> BrpResult {
        let running = running_for();
        to_result(&Answer {
            recording: running.is_some(),
            seconds: running.map(|nanos| nanos as f64 / 1e9),
            files: self.files.as_ref(),
            written: self.files.is_some() && self.writing.is_none() && self.error.is_none(),
            error: self.error.as_deref(),
        })
    }

    /// Writes `capture` on a thread of its own.
    fn write(
        &mut self,
        capture: Capture,
        folder: &std::path::Path,
        about: Vec<(&'static str, String)>,
    ) -> io::Result<()> {
        let folder = std::path::absolute(folder)?;
        let name = format!("capture-{}", unix_millis());
        let files = Files {
            trace: folder.join(format!("{name}.pftrace")),
            summary: folder.join(format!("{name}.txt")),
        };
        self.files = Some(files.clone());
        self.error = None;
        let work = move || {
            std::fs::create_dir_all(&folder)?;
            let mut summary = String::new();
            for (name, value) in &about {
                summary.push_str(&format!("{name}: {value}\n"));
            }
            summary.push_str(&capture.report());
            std::fs::write(&files.summary, summary)?;
            std::fs::write(&files.trace, capture.to_perfetto(&about))
        };
        let thread = std::thread::Builder::new().name("capture-writer".to_owned());
        self.writing = Some(thread.spawn(work)?);
        Ok(())
    }
}

fn capture(
    In(params): In<Option<Value>>,
    settings: Res<'_, RemoteSettings>,
    view: Option<Res<'_, ViewDistance>>,
    meshing: Option<Res<'_, MeshingSettings>>,
    mut last: ResMut<'_, LastCapture>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    last.refresh();
    match params.action {
        Action::Status => {}
        Action::Start => {
            if !game_profiler::is_on() {
                return Err(CaptureError::Off.into());
            }
            start(settings.capture_events).map_err(CaptureError::from)?;
        }
        Action::Stop => {
            // Before the capture is taken: it would be lost.
            if last.writing.is_some() {
                return Err(CaptureError::StillWriting.into());
            }
            let capture = stop().ok_or(CaptureError::NotRecording)?;
            let build = if cfg!(debug_assertions) {
                "debug"
            } else {
                "optimised"
            };
            let mut about = vec![("build", build.to_owned())];
            if let Some(view) = view {
                about.push(("view distance", view.clamped().to_string()));
            }
            if let Some(meshing) = meshing {
                let threads = MeshThreads::wanted(&meshing);
                about.push(("mesh threads", threads.to_string()));
            }
            last.write(capture, &settings.capture_dir, about)
                .map_err(BrpError::internal)?;
        }
    }
    last.answer()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use bevy_remote::{RemoteMethodSystemId, RemoteMethods};
    use serde_json::json;

    use super::*;

    fn call(app: &mut App, action: &str) -> BrpResult {
        let methods = app.world().resource::<RemoteMethods>();
        let Some(&RemoteMethodSystemId::Instant(id)) = methods.get(METHOD) else {
            panic!("no {METHOD}");
        };
        app.world_mut()
            .run_system_with(id, Some(json!({ "action": action })))
            .expect("runs")
    }

    #[test]
    fn a_capture_is_started_stopped_and_written() {
        static WORK: game_profiler::Measure = game_profiler::Measure::new("test.remote.work");
        let folder =
            std::env::temp_dir().join(format!("mossholm-capture-test-{}", std::process::id()));
        let mut app = App::new();
        app.insert_resource(RemoteSettings {
            capture_dir: folder.clone(),
            ..default()
        })
        .add_plugins((MinimalPlugins, super::super::methods_plugin));

        game_profiler::set_on(false);
        assert!(call(&mut app, "start").is_err(), "the profiler is off");
        game_profiler::set_on(true);
        assert!(call(&mut app, "stop").is_err(), "nothing to stop");
        let started = call(&mut app, "start").expect("starts");
        assert_eq!(started["recording"], json!(true));
        assert!(call(&mut app, "start").is_err(), "one at a time");
        drop(WORK.scope());
        let stopped = call(&mut app, "stop").expect("stops");
        assert_eq!(stopped["recording"], json!(false));

        let since = Instant::now();
        let written = loop {
            let status = call(&mut app, "status").expect("answers");
            if status["written"] == json!(true) {
                break status;
            }
            assert_eq!(status["error"], Value::Null);
            assert!(since.elapsed() < Duration::from_secs(10), "{status}");
            std::thread::sleep(Duration::from_millis(5));
        };
        let read = |file: &str| {
            let path = written["files"][file].as_str().expect("a path").to_owned();
            std::fs::read(path).expect("written")
        };
        let summary = String::from_utf8(read("summary")).expect("text");
        assert!(summary.starts_with("build: "), "{summary}");
        assert!(summary.contains("test.remote.work"), "{summary}");
        assert!(!read("trace").is_empty());
        std::fs::remove_dir_all(folder).expect("removed");
    }
}
