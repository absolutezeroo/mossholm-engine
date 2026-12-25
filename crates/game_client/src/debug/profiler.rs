//! The client's frames for the profiler (`game_profiler`, ADR 0077): each frame, its parts (one per
//! group of Bevy's main schedules, then what runs between two frames: the render thread's hand-over
//! and the debug channel) and the lengths of the queues. The rest is measured where the work is
//! done: `terrain::meshing`, `terrain::light`, `terrain::far`, `net::world_sync`.

use bevy::app::MainScheduleOrder;
use bevy::ecs::schedule::ScheduleLabel;
use bevy::prelude::*;
use game_profiler::{Measure, count, now};

use super::DebugSettings;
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

pub fn plugin(app: &mut App) {
    app.init_resource::<FrameClock>();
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

#[cfg(test)]
mod tests {
    use super::*;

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
