//! The question headless, on a clock of the test's own.

use bevy::time::TimeUpdateStrategy;

use super::*;
use crate::settings::{SettingsStore, store_for_tests};
use crate::ui::test_support::{add_widgets, named};

/// Four seconds a frame.
fn app(first: DisplayMode) -> App {
    let (store, _) = store_for_tests(Vec::new());
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(4)));
    add_widgets(&mut app);
    app.insert_resource(VideoSettings {
        display_mode: first,
        ..VideoSettings::default()
    })
    .insert_resource(store)
    .add_plugins(plugin);
    app.update();
    app.update();
    app
}

fn choose(app: &mut App, mode: DisplayMode) {
    let value = FieldValue::Text(mode.name().to_owned());
    change_setting(app.world_mut(), DISPLAY_MODE, Some(value), Save::Now).unwrap();
    app.update();
}

fn mode(app: &App) -> DisplayMode {
    app.world().resource::<VideoSettings>().display_mode
}

fn asks(app: &mut App) -> bool {
    let world = app.world_mut();
    world.query::<&Question>().iter(world).count() > 0
}

fn answer(app: &mut App, name: &str) {
    let entity = named(app, name);
    app.world_mut().trigger(Activate { entity });
    app.update();
}

#[test]
fn without_an_answer_the_mode_before_comes_back() {
    let mut app = app(DisplayMode::Windowed);
    choose(&mut app, DisplayMode::Fullscreen);
    assert!(!asks(&mut app), "borderless is safe");
    choose(&mut app, DisplayMode::Exclusive);
    assert!(asks(&mut app));
    app.update();
    assert_eq!(mode(&app), DisplayMode::Exclusive, "not at once");
    for _ in 0..4 {
        app.update();
    }
    assert_eq!(mode(&app), DisplayMode::Fullscreen);
    assert!(!asks(&mut app));
    let saved = app
        .world()
        .resource::<SettingsStore>()
        .own_value(DISPLAY_MODE);
    assert_eq!(saved, Some(FieldValue::Text("fullscreen".to_owned())));
}

#[test]
fn an_answer_ends_the_question() {
    let mut app = app(DisplayMode::Windowed);
    choose(&mut app, DisplayMode::Exclusive);
    answer(&mut app, "keep-display");
    assert!(!asks(&mut app));
    for _ in 0..6 {
        app.update();
    }
    assert_eq!(mode(&app), DisplayMode::Exclusive);
    choose(&mut app, DisplayMode::Windowed);
    choose(&mut app, DisplayMode::Exclusive);
    answer(&mut app, "revert-display");
    assert_eq!(mode(&app), DisplayMode::Windowed);
    assert!(!asks(&mut app));
}

#[test]
fn the_mode_of_the_file_asks_nothing() {
    let mut app = app(DisplayMode::Exclusive);
    assert!(!asks(&mut app));
}
