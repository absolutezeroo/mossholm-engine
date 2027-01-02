//! `/time` headless: who may run it, what it reads as an hour, and that it only goes forward.

use crate::realm::MainState as _;
use game_persistence::IdentityProvider;
use game_protocol::{CommandFailure, CommandOutcome};

use super::super::{Issuer, ServerRights, plugin, run_as};
use super::*;

/// Half past seven on the first day of a new world under the shipped sky, the world's clock at 90.
fn server_app() -> App {
    let skies = game_content::test_support::shipped().skies;
    let clock = WorldClock::at(90);
    let rules = skies.world().map(|(_, rules)| rules);
    let day = WorldDay::first(rules, clock.ticks());
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<crate::session::Sessions>()
        .init_resource::<ChunkSaves>()
        .insert_resource(clock)
        .insert_main(day)
        .insert_resource(Skies(skies));
    app.world_mut()
        .resource_mut::<ServerRights>()
        .cheats_allowed = true;
    app
}

fn run_by(app: &mut App, provider: IdentityProvider, line: &str) -> CommandOutcome {
    let rights = app.world().resource::<ServerRights>().rights_of(provider);
    run_as(app.world_mut(), Issuer::Console, &rights, line, 256)
}

fn owner(app: &mut App, line: &str) -> CommandOutcome {
    run_by(app, IdentityProvider::LocalHost, line)
}

/// The key and the arguments of an answer.
fn reply(outcome: &CommandOutcome) -> (&str, Vec<&str>) {
    let text = match outcome {
        CommandOutcome::Done(text)
        | CommandOutcome::Failed {
            failure: CommandFailure::Refused(text),
            ..
        } => text,
        other @ CommandOutcome::Failed { .. } => panic!("{other:?}"),
    };
    let args = text.args.as_slice().iter().map(|arg| arg.as_str());
    (text.key.as_str(), args.collect())
}

fn now(hour: &'static str, day: &'static str) -> (&'static str, Vec<&'static str>) {
    ("mossholm.time.now", vec![hour, day])
}

#[test]
fn the_hour_is_said_and_set_always_forward() {
    let mut app = server_app();
    for (line, hour, day) in [
        ("time", "07:30", "1"),
        ("time set 12", "12:00", "1"),
        // It is that hour.
        ("time set 12", "12:00", "1"),
        ("time set 7:30", "07:30", "2"),
        ("time set 18.5", "18:30", "2"),
        ("time set 18:20", "18:20", "3"),
        ("time set night", "19:30", "3"),
        // Midnight is in the night, and the day's number goes up with its first part.
        ("time set 0", "00:00", "3"),
        ("time skip", "05:00", "4"),
        ("time skip", "07:30", "4"),
    ] {
        let outcome = owner(&mut app, line);
        assert_eq!(reply(&outcome), now(hour, day), "{line}");
    }
    // The world's own clock did not move.
    assert_eq!(app.world().resource::<WorldClock>().ticks(), 90);
    assert!(app.world().resource::<ChunkSaves>().has_unsent());
}

#[test]
fn the_hours_pass_faster_or_stand_still() {
    let mut app = server_app();
    assert_eq!(
        reply(&owner(&mut app, "time rate 2.5")),
        ("mossholm.time.rate", vec!["2.5"])
    );
    assert_eq!(
        app.world().main_state::<WorldDay>().unwrap().anchor().rate,
        NORMAL_RATE * 5 / 2
    );
    for line in ["time freeze", "time rate 0", "time"] {
        assert_eq!(
            reply(&owner(&mut app, line)),
            ("mossholm.time.stopped", vec!["07:30", "1"]),
            "{line}"
        );
    }
    // Later, it is still that hour; and started again it goes on from there.
    app.insert_resource(WorldClock::at(1_000_000));
    assert_eq!(reply(&owner(&mut app, "time")).1, ["07:30", "1"]);
    owner(&mut app, "time rate 1");
    assert_eq!(reply(&owner(&mut app, "time")), now("07:30", "1"));
}

#[test]
fn what_is_no_hour_nor_rate_changes_nothing() {
    let mut app = server_app();
    let before = app.world().main_state::<WorldDay>().unwrap().clone();
    for value in [
        "", "24", "24:00", "-1", "7:60", "7:", ":30", "noonish", "1.2345", "1.", "99999999",
        "7:3:0",
    ] {
        let outcome = owner(&mut app, &format!("time set \"{value}\""));
        assert_eq!(reply(&outcome).0, "mossholm.time.not_an_hour", "{value}");
    }
    for value in ["", "-1", "101", "100.001", "fast", "4294967296"] {
        let outcome = owner(&mut app, &format!("time rate \"{value}\""));
        assert_eq!(reply(&outcome).0, "mossholm.time.not_a_rate", "{value}");
    }
    assert_eq!(app.world().main_state::<WorldDay>().unwrap(), &before);
    assert!(!app.world().resource::<ChunkSaves>().has_unsent());
}

#[test]
fn a_world_without_a_sky_has_no_hour_to_set() {
    let mut app = server_app();
    app.insert_main(WorldDay::default());
    let stopped = ("mossholm.time.stopped", vec!["12:00", "1"]);
    assert_eq!(reply(&owner(&mut app, "time")), stopped);
    let outcome = owner(&mut app, "time skip");
    assert_eq!(reply(&outcome).0, "mossholm.time.fixed");
}

/// Refused like a command that does not exist, to a player as in a world without cheats.
#[test]
fn the_hour_is_set_only_with_the_right() {
    for (cheats, provider) in [
        (true, IdentityProvider::DevClient),
        (false, IdentityProvider::LocalHost),
    ] {
        let mut app = server_app();
        app.world_mut()
            .resource_mut::<ServerRights>()
            .cheats_allowed = cheats;
        let before = app.world().main_state::<WorldDay>().unwrap().clone();
        let outcome = run_by(&mut app, provider, "time set 0");
        assert!(
            matches!(
                outcome,
                CommandOutcome::Failed {
                    failure: CommandFailure::UnknownCommand,
                    ..
                }
            ),
            "{outcome:?}"
        );
        assert_eq!(app.world().main_state::<WorldDay>().unwrap(), &before);
    }
}

#[test]
fn an_hour_that_cannot_be_saved_is_not_set() {
    let mut app = server_app();
    app.world_mut().resource_mut::<ChunkSaves>().halt("test");
    let outcome = owner(&mut app, "time set night");
    assert_eq!(reply(&outcome).0, "mossholm.saves.halted");
    assert_eq!(reply(&owner(&mut app, "time")), now("07:30", "1"));
}
