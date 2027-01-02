//! `/weather` headless: who may run it, what it takes as a weather, and that only what comes changes.

use crate::realm::MainState as _;
use game_persistence::IdentityProvider;
use game_protocol::{CommandFailure, CommandOutcome};

use super::super::{Issuer, ServerRights, plugin, run_as};
use super::*;

/// The first minutes of a new world under the shipped sky, its clock at 90.
fn server_app() -> App {
    let skies = game_content::test_support::shipped().skies;
    let rules = skies.world().map(|(_, rules)| rules);
    let weather = WorldWeather::first(rules, [3; 32]);
    let mut app = App::new();
    app.add_plugins(plugin)
        .init_resource::<crate::session::Sessions>()
        .init_resource::<ChunkSaves>()
        .insert_resource(WorldClock::at(90))
        .insert_main(weather)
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

/// The key and the arguments of what the owner is answered.
fn owner(app: &mut App, line: &str) -> (String, Vec<String>) {
    let outcome = run_by(app, IdentityProvider::LocalHost, line);
    let text = match &outcome {
        CommandOutcome::Done(text)
        | CommandOutcome::Failed {
            failure: CommandFailure::Refused(text),
            ..
        } => text,
        other @ CommandOutcome::Failed { .. } => panic!("{line}: {other:?}"),
    };
    let args = text.args.as_slice().iter();
    let args = args.map(|arg| arg.as_str().to_owned()).collect();
    (text.key.as_str().to_owned(), args)
}

fn weather_of(app: &App) -> WorldWeather {
    app.world().main_state::<WorldWeather>().unwrap().clone()
}

#[test]
fn a_weather_is_chosen_by_its_name_for_a_time_or_for_good() {
    let mut app = server_app();
    let (key, args) = owner(&mut app, "weather");
    assert_eq!(
        (&*key, &*args[0]),
        ("mossholm.weather.now", "mossholm_survival:clear")
    );
    let storm = "mossholm_survival:storm";
    for (line, key, args) in [
        ("weather set storm", "held", vec![storm]),
        ("weather", "held", vec![storm]),
        (
            "weather set mossholm_survival:storm 61",
            "asked",
            vec![storm, "2"],
        ),
    ] {
        let (said, with) = owner(&mut app, line);
        assert_eq!(said, format!("mossholm.weather.{key}"), "{line}");
        assert_eq!(with, args, "{line}");
    }
    assert!(app.world().resource::<ChunkSaves>().has_unsent());
    let (key, args) = owner(&mut app, "weather free");
    assert_eq!(
        (&*key, &*args[0]),
        ("mossholm.weather.now", "mossholm_survival:clear")
    );
}

#[test]
fn what_is_no_weather_changes_nothing() {
    let mut app = server_app();
    let before = weather_of(&app);
    for word in ["sunny", "\"\"", "survival:storm", ":storm"] {
        let (key, args) = owner(&mut app, &format!("weather set {word}"));
        assert_eq!(key, "mossholm.weather.unknown", "{word}");
        assert_eq!(args[1], "clear, overcast, rain, storm", "{word}");
    }
    assert_eq!(owner(&mut app, "weather set").0, "mossholm.weather.unknown");
    for line in [
        "weather set storm 0",
        "weather set storm 604801",
        "weather rain",
    ] {
        let outcome = run_by(&mut app, IdentityProvider::LocalHost, line);
        assert!(
            matches!(outcome, CommandOutcome::Failed { .. }),
            "{line}: {outcome:?}"
        );
    }
    assert_eq!(weather_of(&app), before);
    assert!(!app.world().resource::<ChunkSaves>().has_unsent());
}

/// Two packs with a weather of the same name: only its whole name says which.
#[test]
fn a_name_two_packs_share_is_said_whole() {
    let weather = |name: &str| (name.to_owned(), shipped_kind());
    let rules = SkyRules {
        weathers: vec![weather("a:storm"), weather("b:storm"), weather("b:wind")],
        ..SkyRules::default()
    };
    assert_eq!(named(&rules, "storm"), None);
    assert_eq!(named(&rules, "a:storm"), Some("a:storm"));
    assert_eq!(named(&rules, "wind"), Some("b:wind"));
}

fn shipped_kind() -> game_content::skies::WeatherRules {
    let skies = game_content::test_support::shipped().skies;
    skies.world().unwrap().1.weathers[0].1.clone()
}

#[test]
fn a_world_without_weather_has_none_to_choose() {
    let mut app = server_app();
    app.insert_main(WorldWeather::default());
    for line in ["weather", "weather set storm", "weather free"] {
        assert_eq!(owner(&mut app, line).0, "mossholm.weather.none", "{line}");
    }
    app.world_mut().remove_resource::<Skies>();
    assert_eq!(owner(&mut app, "weather").0, "mossholm.weather.none");
}

/// Refused like a command that does not exist, to a player as in a world without cheats.
#[test]
fn the_weather_is_chosen_only_with_the_right() {
    for (cheats, provider) in [
        (true, IdentityProvider::DevClient),
        (false, IdentityProvider::LocalHost),
    ] {
        let mut app = server_app();
        app.world_mut()
            .resource_mut::<ServerRights>()
            .cheats_allowed = cheats;
        let before = weather_of(&app);
        let outcome = run_by(&mut app, provider, "weather set storm");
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
        assert_eq!(weather_of(&app), before);
    }
}

#[test]
fn a_weather_that_cannot_be_saved_is_not_chosen() {
    let mut app = server_app();
    let before = weather_of(&app);
    app.world_mut().resource_mut::<ChunkSaves>().halt("test");
    assert_eq!(
        owner(&mut app, "weather set storm").0,
        "mossholm.saves.halted"
    );
    assert_eq!(weather_of(&app), before);
}

/// Two packs may name a weather alike, and a world may have more of them than a reply holds.
#[test]
fn the_weathers_are_listed_by_names_that_are_taken_back() {
    let rules_of = |names: &[String]| {
        let skies = game_content::test_support::shipped().skies;
        let (_, shipped) = skies.world().unwrap();
        let any = shipped.weathers[0].1.clone();
        SkyRules {
            weathers: (names.iter())
                .map(|name| (name.clone(), any.clone()))
                .collect(),
            ..SkyRules::default()
        }
    };
    let rules = rules_of(&["a:wet", "b:dry", "b:wet"].map(str::to_owned));
    assert_eq!(listed(&rules), "a:wet, dry, b:wet");
    assert_eq!(listed(&SkyRules::default()), "");
    let many: Vec<String> = (0..40).map(|number| format!("a:kind_{number}")).collect();
    let list = listed(&rules_of(&many));
    assert!(list.len() <= MAX_REPLY_ARG_BYTES, "{list}");
    let (said, more) = list.rsplit_once(", ").unwrap();
    assert_eq!(more, "...");
    assert!(
        said.split(", ")
            .all(|name| many.contains(&format!("a:{name}")))
    );
}
