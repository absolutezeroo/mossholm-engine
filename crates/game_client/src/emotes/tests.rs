//! The wheel headless: what the mouse picks, what letting go asks, and what closes it.

use bevy::input::mouse::MouseScrollPixelsPerLine;
use game_net::EmotePlayed;

use super::*;
use crate::app_state::AppState;
use crate::character::shipped_clips;
use crate::player::input_gate::Pause;

const KEY: KeyCode = KeyCode::KeyB;

#[derive(Resource, Default)]
struct Asked(Vec<Option<EmoteName>>);

fn record(mut asks: MessageReader<'_, '_, AskEmote>, mut asked: ResMut<'_, Asked>) {
    asked.0.extend(asks.read().map(|ask| ask.0.clone()));
}

/// A player in game, with the shipped looks.
fn game() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::app_state::plugin))
        .add_sub_state::<ClientPhase>()
        .add_sub_state::<Pause>()
        .init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<AccumulatedMouseMotion>()
        .init_resource::<AccumulatedMouseScroll>()
        .init_resource::<MouseScrollPixelsPerLine>()
        .init_resource::<Asked>()
        .insert_resource(CharacterKit {
            scene: Handle::default(),
            clips: Some(shipped_clips()),
            material: Handle::default(),
            others: std::collections::BTreeMap::new(),
        })
        .add_plugins((crate::schedule::plugin, plugin))
        .add_systems(Last, record);
    // The actions' systems (`crate::input`) are made there.
    app.finish();
    let own = (LocalPlayer, PlayerEmote::default());
    app.world_mut().spawn(own);
    (app.world_mut().resource_mut::<NextState<AppState>>()).set(AppState::Session);
    app.update();
    (app.world_mut().resource_mut::<NextState<ClientPhase>>()).set(ClientPhase::InGame);
    app.update();
    app
}

fn hold(app: &mut App, held: bool) {
    let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
    // As Bevy's `InputPlugin` does each frame: a key just pressed counts as down.
    keys.clear();
    if held {
        keys.press(KEY);
    } else {
        keys.release(KEY);
    }
    app.update();
}

/// Moves the mouse for a frame.
fn point(app: &mut App, delta: Vec2) {
    app.insert_resource(AccumulatedMouseMotion { delta });
    app.update();
    app.insert_resource(AccumulatedMouseMotion::default());
}

fn wheel(app: &mut App) -> Option<(EmoteWheel, Picked)> {
    let world = app.world_mut();
    (world.query::<(&EmoteWheel, &Picked)>().iter(world).next())
        .map(|(wheel, picked)| (wheel.clone(), *picked))
}

fn asked(app: &App) -> &[Option<EmoteName>] {
    &app.world().resource::<Asked>().0
}

/// The words written on the wheel.
fn words(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    (world.query::<&Text>().iter(world))
        .map(|text| text.0.clone())
        .collect()
}

const UP: Vec2 = Vec2::new(0.0, -100.0);

#[test]
fn letting_go_asks_for_what_the_mouse_points_at() {
    let mut app = game();
    hold(&mut app, true);
    let (shown, picked) = wheel(&mut app).unwrap();
    assert_eq!(picked, Picked::default(), "nothing yet");
    let names: Vec<_> = shipped_clips().emotes().map(EmoteName::new).collect();
    assert_eq!(shown.entries, names);
    point(&mut app, UP);
    assert_eq!(wheel(&mut app).unwrap().1.place, Some(0));
    let words = words(&mut app);
    // Without the pack's own words, an emote's name.
    assert_eq!(words.len(), names.len() + 1, "{words:?}");
    let stem = names[0].as_ref().unwrap().as_str().split(':').nth(1);
    assert!(words.iter().any(|word| Some(word.as_str()) == stem));
    assert!(asked(&app).is_empty());
    hold(&mut app, false);
    app.update();
    assert!(wheel(&mut app).is_none());
    assert_eq!(asked(&app), [names[0].clone()]);
}

#[test]
fn letting_go_near_the_centre_asks_for_nothing() {
    let mut app = game();
    hold(&mut app, true);
    point(&mut app, UP);
    // Back to the centre.
    point(&mut app, -UP);
    hold(&mut app, false);
    app.update();
    assert!(wheel(&mut app).is_none());
    assert!(asked(&app).is_empty());
}

#[test]
fn what_plays_can_be_stopped() {
    let mut app = game();
    let played = EmotePlayed {
        emote: EmoteName::new("a:b").unwrap(),
        since: 0,
        still: false,
    };
    let world = app.world_mut();
    (world.query::<&mut PlayerEmote>().single_mut(world).unwrap()).played = Some(played);
    hold(&mut app, true);
    point(&mut app, UP);
    hold(&mut app, false);
    app.update();
    assert_eq!(asked(&app), [None]);
}

/// The pause takes the keys: the wheel goes, and letting go later does nothing.
#[test]
fn a_menu_closes_the_wheel_without_asking() {
    let mut app = game();
    hold(&mut app, true);
    point(&mut app, UP);
    (app.world_mut().resource_mut::<NextState<Pause>>()).set(Pause::Paused);
    app.update();
    app.update();
    assert!(wheel(&mut app).is_none());
    hold(&mut app, false);
    hold(&mut app, true);
    assert!(wheel(&mut app).is_none(), "not over a menu");
    assert!(asked(&app).is_empty());
}

/// Leaving the window releases every key: that is not letting go.
#[test]
fn leaving_the_window_closes_the_wheel_without_asking() {
    let mut app = game();
    hold(&mut app, true);
    point(&mut app, UP);
    app.world_mut().write_message(KeyboardFocusLost);
    hold(&mut app, false);
    app.update();
    assert!(wheel(&mut app).is_none());
    assert!(asked(&app).is_empty());
}

#[test]
fn a_mod_s_offer_is_all_the_wheel_shows_in_its_order() {
    let mut app = game();
    let clips = shipped_clips();
    let mut looks = clips.emotes().filter_map(EmoteName::new);
    let (first, second) = (looks.next().unwrap(), looks.next().unwrap());
    let unknown = EmoteName::new("a:b").unwrap();
    app.world_mut().resource_mut::<OfferedEmotes>().0 =
        Some(vec![second.clone(), unknown, first.clone()]);
    hold(&mut app, true);
    let (shown, _) = wheel(&mut app).unwrap();
    assert_eq!(shown.entries, [Some(second), Some(first)]);
}

#[test]
fn a_look_without_emotes_shows_no_wheel() {
    let mut app = game();
    app.world_mut().resource_mut::<CharacterKit>().clips = None;
    hold(&mut app, true);
    assert!(wheel(&mut app).is_none());
}

fn of(count: usize) -> EmoteWheel {
    EmoteWheel {
        entries: (0..count)
            .map(|one| EmoteName::new(&format!("a:e{one}")))
            .collect(),
        pointer: Vec2::ZERO,
    }
}

/// Each place is picked by pointing at where it is drawn, on every page, however far the mouse went.
#[test]
fn each_place_is_picked_where_it_is_drawn() {
    for count in 1..=2 * PER_PAGE + 1 {
        let mut wheel = of(count);
        let mut seen = 0;
        for page in 0..wheel.pages() {
            let places = wheel.page(page).len();
            assert!((1..=PER_PAGE).contains(&places));
            for place in 0..places {
                wheel.pointer = Vec2::ZERO;
                wheel.point(way_to(place, places) * 50.0);
                assert_eq!(wheel.place(page), Some(place), "{place} of {places}");
                let picked = Picked {
                    page,
                    place: Some(place),
                };
                assert!(wheel.picked(picked).is_some());
                seen += 1;
            }
        }
        assert_eq!(seen, count);
    }
    assert_eq!(of(0).place(0), None);
    assert_eq!(of(3).place(7), None);
}
