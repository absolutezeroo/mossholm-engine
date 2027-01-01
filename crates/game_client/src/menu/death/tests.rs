//! The death screen headless: shown while the local player is dead and nothing else is over the world,
//! it says what the player died of, asks once to come back, and goes when the server says so.

use bevy::time::TimeUpdateStrategy;
use game_protocol::{ContentName, DeathLine, DeathPart};

use super::super::title::tests::{button, menu_app, press, texts};
use super::*;

#[derive(Resource, Default)]
struct Asked(u32);

/// In game, the local player there, a tenth of a second a frame.
fn game() -> (App, Entity) {
    let mut app = menu_app(true, None);
    app.init_resource::<Asked>()
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            100,
        )))
        .add_systems(
            Last,
            |mut asks: MessageReader<'_, '_, AskComeBack>, mut asked: ResMut<'_, Asked>| {
                asked.0 += u32::try_from(asks.read().count()).unwrap();
            },
        );
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    let player = (LocalPlayer, MoveAbilities::default());
    let player = app.world_mut().spawn(player).id();
    app.update();
    app.update();
    (app, player)
}

fn die(app: &mut App, player: Entity, dead: bool) {
    let mut abilities = app.world_mut().get_mut::<MoveAbilities>(player).unwrap();
    abilities.inert = dead;
    app.update();
}

fn shown(app: &mut App) -> bool {
    let world = app.world_mut();
    let mut screens = world.query_filtered::<(), With<DeathScreen>>();
    screens.iter(world).next().is_some()
}

fn says(app: &mut App, words: &str) -> bool {
    texts(app).iter().any(|text| text == words)
}

fn of(words: &str) -> Died {
    Died {
        words: Some(words.to_owned()),
        ..Died::default()
    }
}

/// What led to it, each thing with how much it took and when; the same two buttons here and on a server.
#[test]
fn it_says_what_led_to_it() {
    let (mut app, player) = game();
    let name = |name: &str| ContentName::new(name).unwrap();
    let harm = |harm: &str, taken, ago_s| DeathLine {
        what: DeathPart::Harm {
            harm: name(harm),
            taken,
        },
        ago_s,
    };
    let ended = DeathLine {
        what: DeathPart::Ended {
            status: name("m:thick_skin"),
        },
        ago_s: 9,
    };
    app.insert_resource(Died {
        words: None,
        lines: vec![
            harm("m:deep_cold", 6_000, 0),
            harm("m:fall", 2_500, 4),
            ended,
        ],
    });
    die(&mut app, player, true);
    for words in [
        "Deep cold",
        "-6",
        "just now",
        "Fall",
        "-2.5",
        "4 s ago",
        "Thick skin",
        "ended",
        "9 s ago",
        "Respawn",
        "Main menu",
    ] {
        assert!(says(&mut app, words), "{words}: {:?}", texts(&mut app));
    }
    assert!(button(&mut app, "quit-to-title").is_some());
}

#[test]
fn it_says_what_the_player_died_of_and_goes_when_the_player_is_back() {
    let (mut app, player) = game();
    assert!(!shown(&mut app));
    die(&mut app, player, true);
    assert!(shown(&mut app));
    assert!(says(&mut app, "You are dead."), "no words yet");
    // A key this client has a text for, then one it has not.
    app.insert_resource(of("mossholm.pause.title"));
    app.update();
    assert!(says(&mut app, "Paused"));
    app.insert_resource(of("m.nothing"));
    app.update();
    assert!(says(&mut app, "You are dead."));
    die(&mut app, player, false);
    assert!(!shown(&mut app));
    let died = app.world().resource::<Died>();
    assert!(died.words.is_none() && died.lines.is_empty());
    // Words that come before the death are kept for it.
    app.insert_resource(of("mossholm.pause.title"));
    app.update();
    die(&mut app, player, true);
    assert!(says(&mut app, "Paused"));
}

#[test]
fn coming_back_is_asked_once_and_not_by_the_click_of_the_death() {
    let (mut app, player) = game();
    die(&mut app, player, true);
    press(&mut app, "come-back");
    assert_eq!(app.world().resource::<Asked>().0, 0, "too soon");
    for _ in 0..6 {
        app.update();
    }
    press(&mut app, "come-back");
    press(&mut app, "come-back");
    assert_eq!(app.world().resource::<Asked>().0, 1);
    assert!(shown(&mut app), "until the server says it");
}

#[test]
fn the_pause_takes_its_place_for_a_while() {
    let (mut app, player) = game();
    die(&mut app, player, true);
    let pause = |app: &mut App, to| {
        app.world_mut().resource_mut::<NextState<Pause>>().set(to);
        app.update();
        app.update();
    };
    pause(&mut app, Pause::Paused);
    assert!(!shown(&mut app));
    assert!(button(&mut app, "resume").is_some());
    pause(&mut app, Pause::Running);
    assert!(shown(&mut app));
}
