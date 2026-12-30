//! The window's place without a window of the system: the component as `bevy_winit` leaves it.

use bevy::time::TimeUpdateStrategy;

use super::*;
use crate::settings::store_for_tests;
use crate::video_options::{DisplayMode, VideoSettings};

fn screen(at: IVec2) -> Monitor {
    Monitor {
        name: None,
        physical_width: 1920,
        physical_height: 1080,
        physical_position: at,
        refresh_rate_millihertz: None,
        scale_factor: 1.0,
        video_modes: Vec::new(),
    }
}

/// A frame lasts 300 ms: a place is settled two frames after it is first seen.
fn app(window: Window, screens: &[Monitor]) -> App {
    let (store, _) = store_for_tests(Vec::new());
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::schedule::plugin))
        .insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
            300,
        )))
        .insert_resource(store)
        .add_plugins(crate::video::plugin);
    for screen in screens {
        app.world_mut().spawn(screen.clone());
    }
    app.world_mut().spawn((window, PrimaryWindow));
    settle(&mut app);
    app
}

fn settle(app: &mut App) {
    for _ in 0..4 {
        app.update();
    }
}

fn change(app: &mut App, change: impl FnOnce(&mut Window)) {
    let world = app.world_mut();
    let mut windows = world.query_filtered::<&mut Window, With<PrimaryWindow>>();
    change(&mut windows.single_mut(world).unwrap());
}

fn position(app: &mut App) -> WindowPosition {
    let world = app.world_mut();
    let mut windows = world.query_filtered::<&Window, With<PrimaryWindow>>();
    windows.single(world).unwrap().position
}

/// What the file says of the window's `field`.
fn saved(app: &App, field: &'static str) -> Option<FieldValue> {
    app.world()
        .resource::<SettingsStore>()
        .own_value(SettingKey::new("window", field))
}

#[test]
fn a_place_is_read_back_from_its_text() {
    for place in [WindowPlace(None), WindowPlace(Some(IVec2::new(-1920, 40)))] {
        assert_eq!(WindowPlace::try_from(String::from(place)), Ok(place));
    }
    for bad in ["", "12", "a,b", "1,2,3", "99999999999,0"] {
        assert!(WindowPlace::try_from(bad.to_owned()).is_err(), "{bad}");
    }
}

#[test]
fn a_moved_window_is_saved_once_it_is_still() {
    let mut app = app(Window::default(), &[]);
    assert_eq!(saved(&app, "width"), None, "where it opened is no change");
    change(&mut app, |window| {
        window.resolution.set(900.0, 600.0);
        window.position = WindowPosition::At(IVec2::new(30, 40));
    });
    app.update();
    app.update();
    assert_eq!(saved(&app, "width"), None, "still moving");
    settle(&mut app);
    assert_eq!(saved(&app, "width"), Some(FieldValue::Int(900)));
    assert_eq!(saved(&app, "height"), Some(FieldValue::Int(600)));
    assert_eq!(
        saved(&app, "position"),
        Some(FieldValue::Text("30,40".to_owned()))
    );
}

#[test]
fn nothing_is_saved_when_the_player_does_not_want_it() {
    let mut app = app(Window::default(), &[]);
    app.world_mut().resource_mut::<WindowSettings>().remember = false;
    change(&mut app, |window| window.resolution.set(900.0, 600.0));
    settle(&mut app);
    assert_eq!(saved(&app, "width"), None);
}

/// The size over a whole screen, and the zero size of a minimized window, are not the window's.
#[test]
fn only_a_windowed_size_is_remembered() {
    let mut app = app(Window::default(), &[]);
    app.world_mut().resource_mut::<VideoSettings>().display_mode = DisplayMode::Fullscreen;
    app.update();
    change(&mut app, |window| window.resolution.set(1920.0, 1080.0));
    settle(&mut app);
    assert_eq!(saved(&app, "width"), None);

    let window = Window::default();
    assert_eq!(placement(&window, false, true), None);
    assert_eq!(placement(&window, true, false), Some(Placement::Maximized));
    let mut empty = Window::default();
    empty.resolution.set_physical_resolution(0, 0);
    assert_eq!(placement(&empty, false, false), None);
}

#[test]
fn a_maximized_window_keeps_the_size_of_before() {
    let mut app = app(Window::default(), &[]);
    save(app.world_mut(), Placement::Maximized);
    assert_eq!(saved(&app, "maximized"), Some(FieldValue::Bool(true)));
    assert_eq!(saved(&app, "width"), None);
}

#[test]
fn a_place_on_no_screen_gives_way_to_the_main_one() {
    let at = |x, y| Window {
        position: WindowPosition::At(IVec2::new(x, y)),
        ..default()
    };
    let screens = [screen(IVec2::ZERO), screen(IVec2::new(-1920, 0))];
    let middle = WindowPosition::Centered(MonitorSelection::Primary);
    for (window, found) in [
        (at(-1800, 50), None),
        (at(3000, 50), Some(middle)),
        // Its title bar is above every screen: nothing to drag it by.
        (at(100, -200), Some(middle)),
        // A sliver on the right edge.
        (at(1900, 50), Some(middle)),
    ] {
        let wanted = found.unwrap_or(window.position);
        let mut app = app(window, &screens);
        assert_eq!(position(&mut app), wanted);
    }
}

/// Opened over the whole screen, the window has no size of its own to go back to.
#[test]
fn leaving_the_first_fullscreen_gives_the_remembered_place() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::schedule::plugin))
        .insert_resource(VideoSettings {
            display_mode: DisplayMode::Fullscreen,
            ..default()
        })
        .insert_resource(WindowSettings {
            width: 900,
            height: 600,
            position: WindowPlace(Some(IVec2::new(30, 40))),
            ..default()
        })
        .add_plugins(crate::video::plugin);
    app.world_mut().spawn(screen(IVec2::ZERO));
    let window = crate::video::first_window(
        app.world().resource::<VideoSettings>(),
        app.world().resource::<WindowSettings>(),
    );
    app.world_mut().spawn((window, PrimaryWindow));
    app.update();
    change(&mut app, |window| {
        window.resolution.set(1920.0, 1080.0);
        window.position = WindowPosition::At(IVec2::ZERO);
    });
    let switch = |app: &mut App, mode| {
        app.world_mut().resource_mut::<VideoSettings>().display_mode = mode;
        app.update();
    };
    switch(&mut app, DisplayMode::Windowed);
    assert_eq!(position(&mut app), WindowPosition::At(IVec2::new(30, 40)));
    change(&mut app, |window| {
        assert!((window.width() - 900.0).abs() < f32::EPSILON);
        window.position = WindowPosition::At(IVec2::new(70, 80));
    });
    // From then on the system puts the window back itself.
    switch(&mut app, DisplayMode::Fullscreen);
    switch(&mut app, DisplayMode::Windowed);
    assert_eq!(position(&mut app), WindowPosition::At(IVec2::new(70, 80)));
}
