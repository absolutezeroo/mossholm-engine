//! The client's frames for the profiler (`game_profiler`, ADR 0077): each frame, its parts (one per
//! group of Bevy's main schedules, then what runs between two frames: the render thread's hand-over
//! and the debug channel), the systems of the client and of its render app, the passes of the graphics
//! card and the lengths of the queues. The rest is measured where the work is
//! done: `terrain::meshing`, `terrain::light`, `terrain::far`, `net::world_sync`.

use std::collections::HashMap;
use std::time::Instant;

use bevy::app::MainScheduleOrder;
use bevy::diagnostic::DiagnosticsStore;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;
use bevy::render::RenderApp;
use game_profiler::{Measure, count, now};

use crate::debug_options::DebugSettings;
use crate::net::WorldInbox;
use crate::terrain::light::LightWorker;
use crate::terrain::meshing::MeshQueue;

const TRACK: &str = "client frames";
static FRAME: Measure = Measure::turn_of(TRACK, "client frame");
/// The parts of a frame, in order.
static PARTS: [Measure; 6] = [
    Measure::on_track(TRACK, "frame.receive"),
    Measure::on_track(TRACK, "frame.fixed"),
    Measure::on_track(TRACK, "frame.update"),
    Measure::on_track(TRACK, "frame.post_update"),
    Measure::on_track(TRACK, "frame.last"),
    Measure::on_track(TRACK, "frame.between"),
];

/// The schedule run where part number `.0` of the frame begins. Schedules of their own, because no
/// system can ask to run before all the others of one.
#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Begins(usize);

/// The frame being measured.
#[derive(Resource, Default)]
struct FrameClock {
    /// When it began; 0 before the first.
    began: u64,
    /// The part it is in, and since when.
    part: usize,
    since: u64,
}

impl FrameClock {
    /// Part `next` of a frame begins at `at`, which ends the one before; the first begins a frame.
    fn begin(&mut self, next: usize, at: u64) {
        if self.since > 0
            && let Some(part) = PARTS.get(self.part)
        {
            part.record(self.since, at);
        }
        (self.part, self.since) = (next, at);
        if next == 0 {
            if self.began > 0 {
                FRAME.record(self.began, at);
            }
            self.began = at;
        }
    }
}

/// Times the systems (`game_profiler_bevy`) of an app whose profiler is on when it starts. In
/// `finish`: every plugin has added its systems, and the render app has not left for its thread.
struct SystemTimes;

impl Plugin for SystemTimes {
    fn build(&self, _: &mut App) {}

    fn finish(&self, app: &mut App) {
        let settings = app.world().get_resource::<DebugSettings>();
        if !settings.is_some_and(|settings| settings.profiler) {
            return;
        }
        let mut timed = game_profiler_bevy::measure_systems(app.world_mut(), "client");
        if let Some(render) = app.get_sub_app_mut(RenderApp) {
            timed += game_profiler_bevy::measure_systems(render.world_mut(), "render");
        }
        debug!(timed, "systems timed by the profiler");
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<FrameClock>().add_plugins(SystemTimes);
    for part in 0..PARTS.len() {
        app.add_systems(Begins(part), move |mut clock: ResMut<'_, FrameClock>| {
            clock.begin(part, now());
        });
    }
    let mut order = app.world_mut().resource_mut::<MainScheduleOrder>();
    order.insert_before(First, Begins(0));
    order.insert_before(RunFixedMainLoop, Begins(1));
    order.insert_before(Update, Begins(2));
    order.insert_before(PostUpdate, Begins(3));
    order.insert_before(Last, Begins(4));
    order.insert_after(Last, Begins(5));
    app.add_systems(
        Update,
        (
            switch.run_if(resource_changed::<DebugSettings>),
            count_queues,
            tell_passes,
        )
            .in_set(crate::schedule::ClientSet::Debug),
    );
}

/// The scopes follow [`DebugSettings::profiler`], at start-up and when it changes.
fn switch(settings: Res<'_, DebugSettings>) {
    game_profiler::set_on(settings.profiler);
}

/// The lengths of the queues a chunk goes through, as curves of the captures.
fn count_queues(
    inbox: Option<Res<'_, WorldInbox>>,
    light: Option<Res<'_, LightWorker>>,
    queue: Option<Res<'_, MeshQueue>>,
) {
    if game_profiler::capture::running_for().is_none() {
        return;
    }
    if let Some(inbox) = inbox {
        count("messages to apply", inbox.waiting() as f64);
    }
    if let Some(light) = light {
        count("chunks waiting for light", light.awaiting_len() as f64);
    }
    if let Some(queue) = queue {
        let (ready, in_flight, finished) = queue.counts();
        count("chunks waiting for neighbours", queue.waiting_len() as f64);
        count("chunks to mesh", ready as f64);
        count("meshes in flight", in_flight as f64);
        count("meshes to upload", finished as f64);
    }
}

/// The time of each pass on the graphics card ([`DebugSettings::gpu_timings`]), as Bevy learns it, a
/// few frames late: how long each took, not when.
fn tell_passes(
    store: Option<Res<'_, DiagnosticsStore>>,
    mut known: Local<'_, HashMap<String, (&'static Measure, Option<Instant>)>>,
) {
    let Some(store) = store.filter(|_| game_profiler::capture::running_for().is_some()) else {
        return;
    };
    for diagnostic in store.iter() {
        let path = diagnostic.path().as_str();
        let Some(pass) = pass_of(path) else {
            continue;
        };
        let Some(last) = diagnostic.measurement() else {
            continue;
        };
        if !known.contains_key(path) {
            known.insert(path.to_owned(), (Measure::of_pass(pass), None));
        }
        if let Some((measure, told)) = known.get_mut(path)
            && *told != Some(last.time)
        {
            *told = Some(last.time);
            // In milliseconds; one that is not a number becomes 0.
            measure.lasted((last.value * 1e6) as u64);
        }
    }
}

/// The pass a diagnostic is the graphics card's time of.
fn pass_of(path: &str) -> Option<&str> {
    path.strip_prefix("render/")?.strip_suffix("/elapsed_gpu")
}

#[cfg(test)]
mod tests {
    use bevy::diagnostic::{Diagnostic, DiagnosticMeasurement, DiagnosticPath};

    use super::*;

    #[test]
    fn only_the_cards_times_are_passes() {
        assert_eq!(
            pass_of("render/main_opaque_pass_3d/elapsed_gpu"),
            Some("main_opaque_pass_3d")
        );
        assert_eq!(pass_of("render/main_opaque_pass_3d/elapsed_cpu"), None);
        assert_eq!(pass_of("client/frame_time"), None);
    }

    /// A measurement of the card is told once, however many frames it stays the last.
    #[test]
    fn a_pass_is_told_once_for_each_measurement() {
        let path = DiagnosticPath::new("render/test_profiler_pass/elapsed_gpu");
        let mut app = App::new();
        let mut store = DiagnosticsStore::default();
        store.add(Diagnostic::new(path.clone()));
        app.insert_resource(store).add_systems(Update, tell_passes);
        let measured = |app: &mut App, value: f64| {
            let mut store = app.world_mut().resource_mut::<DiagnosticsStore>();
            let time = Instant::now();
            let measurement = DiagnosticMeasurement { time, value };
            store.get_mut(&path).unwrap().add_measurement(measurement);
        };
        let times = || Measure::of_pass("test_profiler_pass").snapshot();
        measured(&mut app, 2.0);
        game_profiler::set_on(true);
        // Another test of this process may hold the capture: it is only waited for.
        let since = Instant::now();
        while game_profiler::capture::start(16).is_err() {
            assert!(since.elapsed().as_secs() < 10);
            std::thread::yield_now();
        }
        app.update();
        app.update();
        measured(&mut app, 3.0);
        app.update();
        let _ = game_profiler::capture::stop();
        assert_eq!((times().count(), times().total()), (2, 5_000_000));
    }

    #[test]
    fn each_frame_is_measured_with_its_parts() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .init_resource::<DebugSettings>();
        crate::schedule::plugin(&mut app);
        plugin(&mut app);
        app.world_mut().resource_mut::<DebugSettings>().profiler = true;
        app.update();
        let before = FRAME.snapshot();
        let parts = PARTS.each_ref().map(Measure::snapshot);
        for _ in 0..3 {
            app.update();
        }
        let frames = FRAME.snapshot().since(&before);
        assert_eq!(frames.count(), 3);
        for (part, before) in PARTS.iter().zip(&parts) {
            assert_eq!(part.snapshot().since(before).count(), 3, "{}", part.name());
        }
        app.world_mut().resource_mut::<DebugSettings>().profiler = false;
        app.update();
        let after = FRAME.snapshot();
        app.update();
        assert_eq!(FRAME.snapshot().count(), after.count(), "off");
    }
}
