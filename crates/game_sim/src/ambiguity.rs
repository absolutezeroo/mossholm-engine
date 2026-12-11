//! Schedule ambiguities: two systems of one schedule that touch the same data (one of them
//! writing it) with no order between them, so which runs first changes from one build or run
//! to the next. Bevy finds them when it builds a schedule, but only reports them when asked
//! (`ScheduleBuildSettings::ambiguity_detection`, `Ignore` by default).
//!
//! [`ambiguities`] asks for them on every schedule of an app and keeps the pairs that involve
//! our own systems: the server's test calls it on its real plugins (the client's will, once
//! its app builds without a GPU), so a new system that races another fails a test instead of
//! a game. Pairs between library systems
//! alone (Bevy, lightyear) are theirs to order.

use bevy::ecs::schedule::{
    AmbiguousSystemConflictsWarning, LogLevel, ScheduleBuildError, ScheduleBuildSettings,
    ScheduleBuildWarning, Schedules,
};
use bevy::prelude::*;

/// Two systems of `schedule` with no order between them, and the data they both touch.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ambiguity {
    pub schedule: String,
    /// Full type paths (`game_server::intents::handle_intents`), in Bevy's order.
    pub systems: [String; 2],
    /// Components and resources in conflict; empty for a conflict on the whole `World`.
    pub data: Vec<String>,
}

impl std::fmt::Display for Ambiguity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [a, b] = &self.systems;
        let data = if self.data.is_empty() {
            String::from("the whole World")
        } else {
            self.data.join(", ")
        };
        write!(f, "{}: {a} <-> {b}, on {data}", self.schedule)
    }
}

/// Builds every schedule of `app` with ambiguity detection on and returns, sorted, the
/// ambiguities in which at least one system's full name names one of `ours` (crate name
/// prefixes such as `"game_"`; see [`names_ours`]). `Err` lists the schedules that fail to
/// build for another reason (an ordering cycle): the app would not run either. It is also
/// `Err` when the build has no
/// system names (Bevy's `debug` feature off, which today lightyear turns on): every pair would
/// look foreign and pass unseen.
///
/// Call it on an app built for the test only, after [`App::finish`] and [`App::cleanup`] and
/// **before its first update**: Bevy builds a schedule once, and a built one is not looked at
/// again (it is reported in `Err`). A schedule with an ambiguity is left unbuilt, so the app
/// cannot run afterwards.
pub fn ambiguities(app: &mut App, ours: &[&str]) -> Result<Vec<Ambiguity>, String> {
    let world = app.world_mut();
    let labels: Vec<_> = world
        .resource::<Schedules>()
        .iter()
        .map(|(_, schedule)| schedule.label())
        .collect();
    let mut found = Vec::new();
    let mut failures = Vec::new();
    for label in labels {
        let schedule_name = format!("{label:?}");
        let _ = world.try_schedule_scope(label, |world, schedule| {
            schedule.set_build_settings(ScheduleBuildSettings {
                ambiguity_detection: LogLevel::Error,
                // Full paths: the crate is what tells ours from a library's.
                use_shortnames: false,
                ..schedule.get_build_settings()
            });
            match schedule.initialize(world) {
                // Built before this call: its ambiguities were never computed with full names.
                Ok(None) if !schedule.graph().systems.is_empty() => failures.push(format!(
                    "{schedule_name}: already built (call this before the first update)"
                )),
                Ok(_) => {}
                Err(ScheduleBuildError::Elevated(ScheduleBuildWarning::Ambiguity(
                    AmbiguousSystemConflictsWarning(conflicts),
                ))) => {
                    for (a, b, data) in conflicts.to_string(schedule.graph(), world.components()) {
                        if a.contains(NAMES_DISABLED) || b.contains(NAMES_DISABLED) {
                            failures.push(format!(
                                "{schedule_name}: system names unavailable (enable Bevy's \n                                 `debug` feature for this test)"
                            ));
                            break;
                        }
                        if names_ours(&a, ours) || names_ours(&b, ours) {
                            found.push(Ambiguity {
                                schedule: schedule_name.clone(),
                                systems: [a, b],
                                data: data.iter().map(ToString::to_string).collect(),
                            });
                        }
                    }
                }
                Err(error) => failures.push(format!(
                    "{schedule_name}: {}",
                    error.to_string(schedule.graph(), world)
                )),
            }
        });
    }
    if !failures.is_empty() {
        failures.sort();
        return Err(failures.join("\n"));
    }
    // `Schedules` is a hash map: sorted, so a failure lists the same pairs every run.
    found.sort();
    Ok(found)
}

/// The start of the name Bevy gives every system when its `debug` feature is off
/// (`bevy_utils` 0.20.1, `debug_info.rs`).
const NAMES_DISABLED: &str = "<Enable the debug feature";

/// Whether a full system name is one of `ours`: any path in it, not only its start, since a
/// combined system is `Pipe(a, b)` and a closure in a trait impl
/// `<game_x::T as bevy_app::Plugin>::build::{{closure}}`. Generic arguments do not count: a
/// library system instantiated with our type (`lightyear_inputs::…::receive<game_net::…>`) is
/// the library's to order.
fn names_ours(name: &str, ours: &[&str]) -> bool {
    without_generic_arguments(name)
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':'))
        .any(|path| ours.iter().any(|prefix| path.starts_with(prefix)))
}

/// `name` without its generic argument lists: a `<` right after an identifier opens one, up
/// to its matching `>`. A `<` elsewhere opens a qualified path (`<T as Trait>`), kept.
fn without_generic_arguments(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut depth = 0usize;
    let mut previous = ' ';
    for c in name.chars() {
        match c {
            '<' if depth > 0 || previous.is_ascii_alphanumeric() || previous == '_' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            _ => out.push(c),
        }
        previous = c;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_app::test_registry;
    use crate::{Blocks, SimPlugin};

    #[derive(Resource, Default)]
    struct Shared;

    fn reads(_: Res<'_, Shared>) {}
    fn writes(_: ResMut<'_, Shared>) {}

    fn finished(mut app: App) -> App {
        app.finish();
        app.cleanup();
        app
    }

    #[test]
    fn the_simulation_has_no_ambiguity() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, SimPlugin))
            .insert_resource(Blocks(test_registry().clone()));
        let found = ambiguities(&mut finished(app), &["game_"]).unwrap();
        assert!(found.is_empty(), "{found:#?}");
    }

    #[test]
    fn an_unordered_reader_and_writer_are_found_and_an_ordered_pair_is_not() {
        let mut app = App::new();
        app.init_resource::<Shared>()
            .add_systems(Update, (reads, writes))
            .add_systems(PostUpdate, (reads, writes).chain());
        let found = ambiguities(&mut finished(app), &["game_sim"]).unwrap();
        assert_eq!(found.len(), 1, "{found:#?}");
        let ambiguity = &found[0];
        assert_eq!(ambiguity.schedule, "Update");
        let mut systems = ambiguity.systems.clone();
        systems.sort();
        assert_eq!(
            systems,
            [
                "game_sim::ambiguity::tests::reads",
                "game_sim::ambiguity::tests::writes"
            ]
        );
        assert_eq!(ambiguity.data, ["game_sim::ambiguity::tests::Shared"]);
        assert!(
            ambiguity
                .to_string()
                .starts_with("Update: game_sim::ambiguity::tests::")
        );
    }

    #[test]
    fn a_schedule_already_built_is_reported() {
        let mut app = App::new();
        app.init_resource::<Shared>().add_systems(Update, reads);
        let mut app = finished(app);
        app.update();
        let error = ambiguities(&mut app, &["game_"]).unwrap_err();
        assert!(error.contains("Update: already built"), "{error}");
    }

    #[test]
    fn a_name_is_ours_wherever_our_path_appears_in_it() {
        let ours = ["game_"];
        assert!(names_ours("game_server::intents::handle_intents", &ours));
        assert!(names_ours(
            "Pipe(game_client::a::edit, game_client::a::predict)",
            &ours
        ));
        assert!(names_ours(
            "<game_net::NetServerPlugin as bevy_app::plugin::Plugin>::build::{{closure}}",
            &ours
        ));
        // Our type as a generic argument of a library system: the library's.
        assert!(!names_ours(
            "lightyear_inputs::client::receive<lightyear_inputs_native::Seq<game_net::input::MoveAction>>",
            &ours
        ));
        assert!(names_ours(
            "game_server::a::poll<lightyear_link::Link>",
            &ours
        ));
        assert!(!names_ours("lightyear_link::receive", &ours));
        // A path that only contains the prefix further in is not ours.
        assert!(!names_ours("my_game_server::x", &ours));
    }

    #[test]
    fn pairs_of_other_crates_are_left_out() {
        let mut app = App::new();
        app.init_resource::<Shared>()
            .add_systems(Update, (reads, writes));
        let found = ambiguities(&mut finished(app), &["lightyear"]).unwrap();
        assert!(found.is_empty(), "{found:#?}");
    }
}
