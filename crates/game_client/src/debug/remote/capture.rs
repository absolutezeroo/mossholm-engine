//! `game/capture`: the profiler's recording between two moments (`crate::debug::capture`, ADR 0077):
//! `{"action": "start"}`, then `{"action": "stop"}`, which answers the two files it is being written
//! to; `{"action": "status"}` answers `written` once they are whole. F3+P does the same from the
//! keyboard.

use bevy::prelude::*;
use bevy_remote::{BrpError, BrpResult};
use game_profiler::capture::running_for;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{RemoteSettings, add_method, parse_params, to_result};
use crate::debug::capture::{About, CaptureError, Files, LastCapture};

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

impl From<CaptureError> for BrpError {
    fn from(error: CaptureError) -> Self {
        BrpError::internal(error)
    }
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

fn answer(last: &LastCapture) -> BrpResult {
    let running = running_for();
    to_result(&Answer {
        recording: running.is_some(),
        seconds: running.map(|nanos| nanos as f64 / 1e9),
        files: last.files(),
        written: last.is_written(),
        error: last.error(),
    })
}

fn capture(
    In(params): In<Option<Value>>,
    settings: Res<'_, RemoteSettings>,
    about: About<'_>,
    mut last: ResMut<'_, LastCapture>,
) -> BrpResult {
    let params: Params = parse_params(params)?;
    last.refresh();
    match params.action {
        Action::Status => {}
        Action::Start => LastCapture::start(&settings)?,
        Action::Stop => last.stop(&settings, &about)?,
    }
    answer(&last)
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
