//! The question headless, on a clock of the test's own.

use bevy::time::TimeUpdateStrategy;

use super::*;
use crate::fields::FieldValue;
use crate::settings::{SettingsStore, WrittenFiles, store_for_tests};
use crate::ui::test_support::{add_widgets, named};

/// The files the store wrote.
#[derive(Resource)]
struct Files(WrittenFiles);

/// Four seconds a frame.
fn app(first: DisplayMode) -> App {
    let (store, written) = store_for_tests(Vec::new());
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_secs(4)));
    add_widgets(&mut app);
    app.insert_resource(VideoSettings {
        display_mode: first,
        ..VideoSettings::default()
    })
    .insert_resource(store)
    .insert_resource(Files(written))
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

fn choose_size(app: &mut App, size: &str) {
    let value = FieldValue::Text(size.to_owned());
    change_setting(app.world_mut(), EXCLUSIVE_SIZE, Some(value), Save::Now).unwrap();
    app.update();
}

fn size(app: &App) -> String {
    app.world()
        .resource::<VideoSettings>()
        .exclusive_size
        .into()
}

/// A size may show nothing just as the mode may; going back to a confirmed one asks nothing.
#[test]
fn a_new_exclusive_size_is_asked_about_too() {
    let mut app = app(DisplayMode::Windowed);
    choose_size(&mut app, "1920x1080");
    assert!(!asks(&mut app), "a window is safe");
    choose(&mut app, DisplayMode::Exclusive);
    answer(&mut app, "keep-display");
    choose_size(&mut app, "800x600");
    assert!(asks(&mut app));
    // Changed again before an answer: still the confirmed one to go back to.
    choose_size(&mut app, "640x480");
    answer(&mut app, "revert-display");
    app.update();
    assert_eq!(size(&app), "1920x1080");
    assert_eq!(mode(&app), DisplayMode::Exclusive);
    assert!(!asks(&mut app));
}

/// `client.ron` as a player who kills the game now would find it.
fn file(app: &mut App) -> String {
    let mut store = app.world_mut().resource_mut::<SettingsStore>();
    assert!(store.flush(Duration::from_secs(5)));
    let files = app.world().resource::<Files>().0.lock().unwrap();
    files.last().cloned().unwrap_or_default()
}

/// A black screen ended by killing the game never comes back at the next start: until "Keep",
/// every save holds the display of before.
#[test]
fn an_exclusive_display_reaches_the_file_only_once_kept() {
    let mut app = app(DisplayMode::Windowed);
    choose(&mut app, DisplayMode::Fullscreen);
    let fullscreen = "        display_mode: \"fullscreen\",";
    assert!(file(&mut app).contains(fullscreen), "safe: at once");

    choose(&mut app, DisplayMode::Exclusive);
    choose_size(&mut app, "800x600");
    assert_eq!(mode(&app), DisplayMode::Exclusive, "applied");
    // Something else is saved while the question is asked.
    let vsync = SettingKey::new("video", "vsync");
    let off = Some(FieldValue::Bool(false));
    change_setting(app.world_mut(), vsync, off, Save::Now).unwrap();
    let text = file(&mut app);
    assert!(text.contains("        vsync: false,"), "{text}");
    assert!(text.contains(fullscreen), "{text}");
    assert!(!text.contains("800x600"), "{text}");

    answer(&mut app, "keep-display");
    let text = file(&mut app);
    assert!(
        text.contains("        display_mode: \"exclusive\","),
        "{text}"
    );
    assert!(
        text.contains("        exclusive_size: \"800x600\","),
        "{text}"
    );

    // Refused: the file never held it.
    choose_size(&mut app, "640x480");
    answer(&mut app, "revert-display");
    app.update();
    let written = app.world().resource::<Files>().0.lock().unwrap();
    assert!(written.iter().all(|text| !text.contains("640x480")));
}
