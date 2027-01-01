//! Every system of a Bevy app timed by `game_profiler`, in the ordinary build (ADR 0077).
//!
//! [`measure_systems`] replaces each system of a world's schedules by a copy of itself that opens a
//! scope around its run. It must be called once everything is added and before the first update.
//! Bevy's own `trace` feature does the same, but needs a build of its own.
//!
//! What it does not see, and what a capture then shows as time no system took: commands being
//! applied between systems, run conditions, observers, and the systems of a schedule added or first
//! run elsewhere. Systems run side by side: their times do not add up to the frame's.
//!
//! In Rust terms: Bevy keeps a system as a boxed trait object, and [`AdapterSystem`] is its public
//! wrapper, generic over what runs before and after. All else a schedule asks of a system (its
//! name, what it reads, its sets) goes through to the one inside, so the order does not change.

#![warn(clippy::too_many_arguments)]

use std::any::TypeId;

use bevy::ecs::schedule::{ApplyDeferred, Schedules, SystemWithAccess};
use bevy::ecs::system::{Adapt, AdapterSystem, RunSystemError, System, SystemIn, SystemInput};
use bevy::prelude::World;
use game_profiler::Measure;

/// What runs around a system.
struct Timed(&'static Measure);

impl<S: System> Adapt<S> for Timed {
    type In = S::In;
    type Out = S::Out;

    fn adapt(
        &mut self,
        input: <Self::In as SystemInput>::Inner<'_>,
        run_system: impl FnOnce(SystemIn<'_, S>) -> Result<S::Out, RunSystemError>,
    ) -> Result<S::Out, RunSystemError> {
        let _scope = self.0.scope();
        run_system(input)
    }
}

/// Times the systems of every schedule `world` holds that has not run yet, each named after its
/// function with `app` before it ("server", "render"). Answers how many.
pub fn measure_systems(world: &mut World, app: &'static str) -> usize {
    let Some(mut schedules) = world.get_resource_mut::<Schedules>() else {
        return 0;
    };
    let mut timed = 0;
    for (_, schedule) in schedules.iter_mut() {
        // Bevy holds what the systems of one that ran read and write: a wrapper put around them now
        // would not have it.
        if schedule.systems().is_ok() {
            continue;
        }
        let systems = &mut schedule.graph_mut().systems;
        let keys: Vec<_> = systems.iter().map(|(key, ..)| key).collect();
        for key in keys {
            let Some(place) = systems.get_mut(key) else {
                continue;
            };
            // The executor knows this one by its type, and runs it itself.
            if place.system_type() == TypeId::of::<ApplyDeferred>() {
                continue;
            }
            let name = place.name();
            let measure = Measure::of_system(&format!("{app} {name}"));
            // Moved out through a placeholder: the wrapper owns the system.
            let bare = SystemWithAccess::new(Box::new(ApplyDeferred));
            let system = std::mem::replace(place, bare);
            let wrapped = AdapterSystem::new(Timed(measure), system, name);
            *place = SystemWithAccess::new(Box::new(wrapped));
            timed += 1;
        }
    }
    timed
}

#[cfg(test)]
mod tests {
    use bevy::ecs::schedule::{IntoScheduleConfigs, Schedule, ScheduleLabel};
    use bevy::ecs::system::{Commands, Res, ResMut};
    use bevy::prelude::{Resource, resource_exists};

    use super::*;

    #[derive(ScheduleLabel, Clone, Debug, PartialEq, Eq, Hash)]
    struct Turn;

    #[derive(Resource, Default)]
    struct Log(Vec<&'static str>);

    #[derive(Resource)]
    struct Late;

    #[derive(Resource)]
    struct Never;

    fn first(mut log: ResMut<'_, Log>, mut commands: Commands<'_, '_>) {
        log.0.push("first");
        commands.insert_resource(Late);
    }

    /// Reads what `first` asked for by a command: Bevy applies it in between.
    fn second(mut log: ResMut<'_, Log>, _late: Res<'_, Late>) {
        log.0.push("second");
    }

    fn alone(world: &mut World) {
        world.resource_mut::<Log>().0.push("alone");
    }

    fn not_run(mut log: ResMut<'_, Log>) {
        log.0.push("not run");
    }

    fn world() -> World {
        let mut world = World::new();
        world.init_resource::<Log>();
        let mut schedules = Schedules::new();
        schedules.insert(Schedule::new(Turn));
        schedules.add_systems(
            Turn,
            // Written out of order: only the constraints put them right.
            (
                alone.after(second),
                second.after(first),
                not_run.run_if(resource_exists::<Never>),
                first,
            ),
        );
        world.insert_resource(schedules);
        world
    }

    fn runs(name: &str) -> u64 {
        Measure::of_system(&format!("test {}::{name}", module_path!()))
            .snapshot()
            .count()
    }

    /// The order, the commands, the conditions and the exclusive systems are Bevy's: a wrapped
    /// schedule does what the bare one does, and each run is counted.
    #[test]
    fn a_schedule_whose_systems_are_timed_runs_as_before() {
        let mut bare = world();
        bare.run_schedule(Turn);
        let mut timed = world();
        assert_eq!(measure_systems(&mut timed, "test"), 4);
        game_profiler::set_on(true);
        game_profiler::capture::start(1_000).unwrap();
        timed.run_schedule(Turn);
        timed.run_schedule(Turn);
        let _ = game_profiler::capture::stop();
        assert_eq!(bare.resource::<Log>().0, ["first", "second", "alone"]);
        let twice = ["first", "second", "alone", "first", "second", "alone"];
        assert_eq!(timed.resource::<Log>().0, twice);
        assert_eq!(
            ["first", "second", "alone", "not_run"].map(runs),
            [2, 2, 2, 0]
        );
        assert_eq!(measure_systems(&mut timed, "test"), 0, "it ran already");
        assert_eq!(measure_systems(&mut World::new(), "test"), 0);
    }
}
