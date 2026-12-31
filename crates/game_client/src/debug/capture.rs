//! The profiler's recordings of the game being played (`game_profiler`, ADR 0077), started and stopped
//! by F3+P or by the debug channel (`remote::capture`). In single player they hold the integrated
//! server too: one process, one clock. Each is written to two files of `RemoteSettings::capture_dir`:
//!
//! - `capture-<unix ms>.pftrace`, the timeline: open it in `ui.perfetto.dev` (the file stays on the
//!   machine), or ask it questions with `cargo xtask profile`;
//! - `capture-<unix ms>.txt`, the summary, to read first.
//!
//! They are written on a thread of their own. A capture holds the names of the code's own measures,
//! durations and chunk positions: no name, address nor text of a player. Chunk positions do tell
//! where the player went.
//!
//! A line at the top of the screen says that one is being recorded, whoever started it, then where it
//! was written.

use std::io;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Duration;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_profiler::Capture;
use game_profiler::capture::{self, AlreadyRecording, running_for};
use serde::Serialize;

use crate::debug_options::chord::key_label;
use crate::debug_options::remote_settings::RemoteSettings;
use crate::debug_options::{DebugAction, DebugSettings};
use crate::terrain::meshing::{MeshThreads, MeshingSettings};
use crate::terrain::places::WorkPlaces;
use crate::video_options::view_distance::ViewDistance;

#[derive(thiserror::Error, Debug, Clone, PartialEq, Eq)]
pub enum CaptureError {
    #[error("the profiler is off: set `debug.profiler` in the client's settings, then start again")]
    Off,
    #[error(transparent)]
    AlreadyRecording(#[from] AlreadyRecording),
    #[error("the last capture is still being written")]
    StillWriting,
    #[error("no capture is being recorded: start one first")]
    NotRecording,
    #[error("the capture cannot be written: {0}")]
    NotWritten(String),
}

impl From<io::Error> for CaptureError {
    fn from(error: io::Error) -> Self {
        Self::NotWritten(error.to_string())
    }
}

/// The last capture stopped, and the thread that writes it.
#[derive(Resource, Default)]
pub struct LastCapture {
    files: Option<Files>,
    writing: Option<JoinHandle<io::Result<()>>>,
    error: Option<String>,
}

/// Where a capture is written.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub trace: PathBuf,
    pub summary: PathBuf,
}

/// What a capture says of the game it is of.
#[derive(SystemParam)]
pub struct About<'w> {
    view: Option<Res<'w, ViewDistance>>,
    meshing: Option<Res<'w, MeshingSettings>>,
}

impl About<'_> {
    fn lines(&self) -> Vec<(&'static str, String)> {
        let build = if cfg!(debug_assertions) {
            "debug"
        } else {
            "optimised"
        };
        let mut lines = vec![("build", build.to_owned())];
        if let Some(view) = &self.view {
            lines.push(("view distance", view.clamped().to_string()));
        }
        if let Some(meshing) = &self.meshing {
            let threads = MeshThreads::wanted(meshing);
            lines.push(("mesh threads", threads.to_string()));
            let places = WorkPlaces::wanted(meshing);
            lines.push(("background places", places.to_string()));
        }
        lines
    }
}

impl LastCapture {
    /// Starts recording.
    pub fn start(settings: &RemoteSettings) -> Result<(), CaptureError> {
        if !game_profiler::is_on() {
            return Err(CaptureError::Off);
        }
        Ok(capture::start(settings.capture_events)?)
    }

    /// Stops recording, and has what was recorded written on a thread of its own.
    pub fn stop(
        &mut self,
        settings: &RemoteSettings,
        about: &About<'_>,
    ) -> Result<(), CaptureError> {
        // Before the capture is taken: it would be lost.
        if self.writing.is_some() {
            return Err(CaptureError::StillWriting);
        }
        let capture = capture::stop().ok_or(CaptureError::NotRecording)?;
        Ok(self.write(capture, &settings.capture_dir, about.lines())?)
    }

    /// Learns how the writing went, if it ended. True when it just did.
    pub fn refresh(&mut self) -> bool {
        let Some(writing) = self.writing.take_if(|writing| writing.is_finished()) else {
            return false;
        };
        self.error = match writing.join() {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.to_string()),
            Err(_) => Some("the thread writing the capture panicked".to_owned()),
        };
        true
    }

    /// Where the last capture stopped is written.
    pub fn files(&self) -> Option<&Files> {
        self.files.as_ref()
    }

    /// Whether its files are whole.
    pub fn is_written(&self) -> bool {
        self.files.is_some() && self.writing.is_none() && self.error.is_none()
    }

    /// Why they could not be written.
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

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

/// Now, in the files' names.
pub fn unix_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// What the last capture came to, and until when it is told ([`Time<Real>`]'s clock).
#[derive(Resource, Default)]
struct Told {
    text: String,
    until: Duration,
}

/// The line that tells it.
#[derive(Component)]
struct Notice;

pub fn plugin(app: &mut App) {
    app.init_resource::<LastCapture>()
        .init_resource::<RemoteSettings>()
        .init_resource::<Told>()
        .add_systems(Startup, spawn_notice)
        .add_systems(
            Update,
            (toggle, tell)
                .chain()
                .in_set(crate::schedule::ClientSet::Debug)
                // The graphs and the overlay, in that order, write texts of their own.
                .after(super::overlay::update_text),
        );
}

fn spawn_notice(mut commands: Commands<'_, '_>, settings: Res<'_, DebugSettings>) {
    commands.spawn((
        Notice,
        Text::new(""),
        TextFont {
            font_size: FontSize::Px(settings.overlay_font_size),
            ..default()
        },
        TextColor(Color::WHITE),
        BackgroundColor(settings.overlay_background),
        Node {
            position_type: PositionType::Absolute,
            top: px(4),
            right: px(4),
            padding: UiRect::all(px(6)),
            ..default()
        },
        Visibility::Hidden,
    ));
}

/// F3+P: starts a capture, or stops the one being recorded.
fn toggle(
    mut actions: MessageReader<'_, '_, DebugAction>,
    settings: Res<'_, RemoteSettings>,
    about: About<'_>,
    shown: Res<'_, DebugSettings>,
    time: Res<'_, Time<Real>>,
    mut last: ResMut<'_, LastCapture>,
    mut told: ResMut<'_, Told>,
) {
    let asked = |action: &&DebugAction| **action == DebugAction::Capture;
    if actions.read().filter(asked).count() == 0 {
        return;
    }
    last.refresh();
    let done = if running_for().is_some() {
        last.stop(&settings, &about)
    } else {
        LastCapture::start(&settings)
    };
    if let Err(error) = done {
        warn!(%error, "capture");
        *told = Told {
            text: format!("Capture: {error}"),
            until: time.elapsed() + shown.capture_notice,
        };
    }
}

/// Keeps the line up to date: a capture being recorded, being written, then where it is.
fn tell(
    settings: Res<'_, DebugSettings>,
    time: Res<'_, Time<Real>>,
    mut last: ResMut<'_, LastCapture>,
    mut told: ResMut<'_, Told>,
    mut notices: Query<'_, '_, (&mut Text, &mut Visibility), With<Notice>>,
) {
    // Not through `DerefMut` each frame: nothing else would learn of a real change.
    if last.writing.is_some() && last.refresh() {
        let text = match last.files().filter(|_| last.is_written()) {
            Some(files) => format!("Capture written: {}", files.summary.display()),
            None => format!("Capture not written: {}", last.error().unwrap_or_default()),
        };
        info!("{text}");
        let until = time.elapsed() + settings.capture_notice;
        *told = Told { text, until };
    }
    let text = if let Some(nanos) = running_for() {
        let keys = settings
            .chords
            .iter()
            .find(|(_, action)| *action == DebugAction::Capture)
            .map(|&(key, _)| {
                let (modifier, key) = (key_label(settings.modifier), key_label(key));
                format!(", {modifier}+{key} to stop")
            })
            .unwrap_or_default();
        format!("Capture: {} s{keys}", nanos / 1_000_000_000)
    } else if last.writing.is_some() {
        "Writing the capture...".to_owned()
    } else if time.elapsed() < told.until {
        told.text.clone()
    } else {
        String::new()
    };
    for (mut line, mut visibility) in &mut notices {
        let wanted = if text.is_empty() {
            Visibility::Hidden
        } else {
            Visibility::Inherited
        };
        visibility.set_if_neq(wanted);
        if line.0 != text {
            line.0.clone_from(&text);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn notice(app: &mut App) -> (String, Visibility) {
        let mut notices = app
            .world_mut()
            .query_filtered::<(&Text, &Visibility), With<Notice>>();
        let (text, visibility) = notices.single(app.world()).expect("one line");
        (text.0.clone(), *visibility)
    }

    fn press(app: &mut App) -> (String, Visibility) {
        app.world_mut().write_message(DebugAction::Capture);
        app.update();
        notice(app)
    }

    /// The key starts a recording, says so, stops it, and tells the file once it is there.
    #[test]
    fn the_key_records_then_tells_where_it_was_written() {
        let folder = std::env::temp_dir().join(format!("mossholm-key-{}", std::process::id()));
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<DebugSettings>()
            .add_message::<DebugAction>()
            .insert_resource(RemoteSettings {
                capture_dir: folder.clone(),
                ..default()
            });
        crate::schedule::plugin(&mut app);
        plugin(&mut app);
        game_profiler::set_on(false);
        app.update();
        assert_eq!(notice(&mut app), (String::new(), Visibility::Hidden));
        let (off, shown) = press(&mut app);
        assert!(off.contains("the profiler is off"), "{off}");
        assert_eq!(shown, Visibility::Inherited);

        game_profiler::set_on(true);
        let (recording, _) = press(&mut app);
        assert_eq!(recording, "Capture: 0 s, F3+P to stop");
        press(&mut app);
        let since = Instant::now();
        loop {
            let (text, _) = notice(&mut app);
            if text.starts_with("Capture written: ") {
                break;
            }
            assert!(since.elapsed() < Duration::from_secs(10), "{text}");
            std::thread::sleep(Duration::from_millis(5));
            app.update();
        }
        let files = app.world().resource::<LastCapture>().files().cloned();
        assert!(files.is_some_and(|files| files.trace.is_file() && files.summary.is_file()));
        app.world_mut().resource_mut::<Told>().until = Duration::ZERO;
        app.update();
        assert_eq!(notice(&mut app).1, Visibility::Hidden);
        std::fs::remove_dir_all(folder).expect("removed");
    }
}
