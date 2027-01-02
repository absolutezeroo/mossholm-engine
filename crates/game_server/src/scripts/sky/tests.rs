//! The hour and the weather as scripts change and hear them, under the shipped sky.

use crate::realm::{MainMut, MainState as _};
use bevy::ecs::system::{RunSystemOnce as _, SystemId};

use super::*;
use crate::world::WorldClock;

const STORM: &str = "mossholm_survival:storm";
const CLOCK: u64 = 90;

#[derive(Clone, Copy)]
enum Ask {
    Nothing,
    Hour(f64),
    Rate(f64),
    Weather(&'static str, Option<f64>),
    Free,
}

struct Looked {
    told: Vec<Event>,
    done: Result<(), String>,
    view: SkyView,
}

fn look(
    In(ask): In<Ask>,
    mut sky: Sky<'_, '_>,
    mut saves: ResMut<'_, ChunkSaves>,
    clock: Res<'_, WorldClock>,
) -> Looked {
    let now = clock.ticks();
    let told = sky.news(now).into_iter().flatten().collect();
    let done = match ask {
        Ask::Nothing => Ok(()),
        Ask::Hour(hour) => sky.set_hour(RealmId::MAIN, hour, now, &mut saves),
        Ask::Rate(times) => sky.set_rate(RealmId::MAIN, times, now, &mut saves),
        Ask::Weather(name, seconds) => {
            sky.set_weather(RealmId::MAIN, (name, seconds), now, &mut saves)
        }
        Ask::Free => sky.free_weather(RealmId::MAIN, now, &mut saves),
    };
    let view = sky.view(RealmId::MAIN, now);
    Looked { told, done, view }
}

/// A new world, its clock at [`CLOCK`], and the system that looks: registered, so that what it
/// was told stays between runs.
fn app() -> (App, SystemId<In<Ask>, Looked>) {
    let skies = game_content::test_support::shipped().skies;
    let rules = skies.world().map(|(_, rules)| rules);
    let weather = WorldWeather::first(rules, [3; 32]);
    let day = WorldDay::first(rules, CLOCK);
    let mut app = App::new();
    app.init_resource::<ChunkSaves>()
        .insert_resource(WorldClock::at(CLOCK))
        .insert_main(weather)
        .insert_main(day)
        .insert_resource(Skies(skies));
    let id = app.world_mut().register_system(look);
    (app, id)
}

fn run(app: &mut App, id: SystemId<In<Ask>, Looked>, ask: Ask) -> Looked {
    app.world_mut()
        .run_system_with(id, ask)
        .expect("the system runs")
}

#[test]
fn what_a_script_changes_is_read_at_once_and_told_to_nobody() {
    let (mut app, id) = app();
    let first = run(&mut app, id, Ask::Hour(18.5));
    assert_eq!(first.told.len(), 0, "nothing as the server starts");
    assert_eq!(first.done, Ok(()));
    assert!(
        (first.view.hour - 18.5).abs() < 0.001,
        "{}",
        first.view.hour
    );
    assert_eq!(first.view.day, 1);
    let asked = run(&mut app, id, Ask::Weather(STORM, Some(60.0)));
    assert_eq!(asked.told.len(), 0);
    assert_eq!(asked.done, Ok(()));
    assert_eq!(asked.view.weather.as_deref(), Some(STORM));
    assert_eq!(asked.view.weather_left, Some(60.0));
    assert_eq!(run(&mut app, id, Ask::Nothing).told.len(), 0);
    let freed = run(&mut app, id, Ask::Free);
    assert_eq!((freed.told.len(), freed.done), (0, Ok(())));
    assert_ne!(freed.view.weather.as_deref(), Some(STORM));
    assert_eq!(run(&mut app, id, Ask::Nothing).told.len(), 0);
}

#[test]
fn what_others_change_is_told_once() {
    let (mut app, id) = app();
    run(&mut app, id, Ask::Nothing);
    let others = |mut weather: MainMut<'_, '_, WorldWeather>,
                  mut day: MainMut<'_, '_, WorldDay>,
                  mut saves: ResMut<'_, ChunkSaves>| {
        let asked = weather.force(Some((STORM, None)), CLOCK, (RealmId::MAIN, &mut saves));
        assert!(asked.is_ok());
        let night = day.anchor().forward_to(CLOCK, 20 * HOUR);
        assert!(day.change(night, RealmId::MAIN, &mut saves));
    };
    app.world_mut().run_system_once(others).unwrap();
    let told = run(&mut app, id, Ask::Nothing).told;
    assert!(
        matches!(
            told.as_slice(),
            [Event::TimePart(part), Event::WeatherChanged(weather)]
                if part.part == "night" && weather.weather == STORM
        ),
        "{told:?}"
    );
    assert_eq!(run(&mut app, id, Ask::Nothing).told.len(), 0);
}

#[test]
fn what_is_no_hour_no_rate_and_no_weather_changes_nothing() {
    let (mut app, id) = app();
    for ask in [
        Ask::Hour(24.0),
        Ask::Hour(-1.0),
        Ask::Hour(f64::NAN),
        Ask::Rate(101.0),
        Ask::Rate(-1.0),
        Ask::Rate(f64::INFINITY),
        Ask::Weather("storm", None),
        Ask::Weather(STORM, Some(0.5)),
        Ask::Weather(STORM, Some(f64::NAN)),
        Ask::Weather(STORM, Some(1e9)),
    ] {
        assert!(run(&mut app, id, ask).done.is_err());
    }
    // Nothing forced: freeing writes nothing either.
    assert_eq!(run(&mut app, id, Ask::Free).done, Ok(()));
    assert!(!app.world().resource::<ChunkSaves>().has_unsent());
}

#[test]
fn a_weather_asked_again_and_again_for_good_is_remembered_once() {
    let (mut app, id) = app();
    for tick in 0..2 * MAX_FORCED as u64 {
        app.insert_resource(WorldClock::at(CLOCK + tick));
        assert_eq!(run(&mut app, id, Ask::Weather(STORM, None)).done, Ok(()));
    }
    app.insert_resource(WorldClock::at(CLOCK + 3 * MAX_FORCED as u64));
    let other = Ask::Weather("mossholm_survival:rain", None);
    assert_eq!(run(&mut app, id, other).done, Ok(()));
}

/// A realm under another sky than the world's has the weathers of that one: here one that says nothing.
#[test]
fn the_sky_of_a_realm_is_its_own() {
    let (mut app, _) = app();
    let number = RealmId::new(3).expect("a number");
    let world = app.world_mut();
    let day = world.main_state::<WorldDay>().cloned().expect("a day");
    let weather = world.main_state::<WorldWeather>().cloned().expect("one");
    let realm = crate::realm::open_realm(world, number);
    let under_none = RealmSky(Some(u16::MAX));
    world.entity_mut(realm).insert((day, weather, under_none));
    let asks = move |mut sky: Sky<'_, '_>, mut saves: ResMut<'_, ChunkSaves>| {
        let weathers = [RealmId::MAIN, number].map(|realm| sky.view(realm, CLOCK).weather);
        let set = sky.set_weather(number, (STORM, None), CLOCK, &mut saves);
        (weathers, set)
    };
    let ([here, there], set) = world.run_system_once(asks).expect("it runs");
    assert!(here.is_some());
    assert_eq!(there, None);
    assert_eq!(set, Err("the sky has no weather".to_owned()));
}
