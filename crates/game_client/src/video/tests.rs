//! The picture's settings applied to a window and a camera, without a screen.

use super::*;
use crate::video_options::ScreenSize;

fn app() -> (App, Entity, Entity) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::schedule::plugin, plugin))
        .init_resource::<FramepaceSettings>();
    let window = app
        .world_mut()
        .spawn((Window::default(), PrimaryWindow))
        .id();
    let camera = spawn_camera(&mut app);
    app.update();
    (app, window, camera)
}

fn spawn_camera(app: &mut App) -> Entity {
    app.world_mut()
        .spawn((Camera3d::default(), Projection::default(), Msaa::default()))
        .id()
}

fn change(app: &mut App, change: impl FnOnce(&mut VideoSettings)) {
    change(&mut app.world_mut().resource_mut::<VideoSettings>());
    app.update();
}

fn fov(app: &App, camera: Entity) -> f32 {
    match app.world().get::<Projection>(camera) {
        Some(Projection::Perspective(perspective)) => perspective.fov.to_degrees(),
        _ => panic!("not a perspective camera"),
    }
}

#[test]
fn the_field_of_view_is_applied_in_its_frame_and_to_later_cameras() {
    let (mut app, _, camera) = app();
    assert!((fov(&app, camera) - 70.0).abs() < 1e-3);
    change(&mut app, |video| video.fov_degrees = 90.0);
    assert!((fov(&app, camera) - 90.0).abs() < 1e-3);
    let later = spawn_camera(&mut app);
    app.update();
    assert!((fov(&app, later) - 90.0).abs() < 1e-3);
}

/// The samples of a pixel are the player's choice, 4 as before by default.
#[test]
fn the_anti_aliasing_is_applied_in_its_frame_and_to_later_cameras() {
    let (mut app, _, camera) = app();
    let samples = |app: &App, camera| app.world().get::<Msaa>(camera).unwrap().samples();
    assert_eq!(samples(&app, camera), 4);
    change(&mut app, |video| video.anti_aliasing = AntiAliasing::Off);
    assert_eq!(samples(&app, camera), 1);
    let later = spawn_camera(&mut app);
    app.update();
    assert_eq!(samples(&app, later), 1);
    change(&mut app, |video| {
        video.anti_aliasing = AntiAliasing::Samples4;
    });
    assert_eq!((samples(&app, camera), samples(&app, later)), (4, 4));
}

#[test]
fn the_window_follows_its_settings() {
    let (mut app, window, _) = app();
    let shown = |app: &App| {
        let window = app.world().get::<Window>(window).unwrap();
        (window.mode, window.present_mode)
    };
    assert_eq!(shown(&app), (WindowMode::Windowed, PresentMode::AutoVsync));
    change(&mut app, |video| {
        video.display_mode = DisplayMode::Fullscreen;
        video.vsync = false;
    });
    assert_eq!(
        shown(&app),
        (
            WindowMode::BorderlessFullscreen(MonitorSelection::Current),
            PresentMode::AutoNoVsync
        )
    );
}

#[test]
fn the_frame_cap_sets_the_limiter() {
    let (mut app, ..) = app();
    let limiter = |app: &App| app.world().resource::<FramepaceSettings>().limiter.clone();
    assert!(matches!(limiter(&app), Limiter::Off), "off by default");
    change(&mut app, |video| video.frame_cap = FrameCap::Display);
    assert!(matches!(limiter(&app), Limiter::Auto));
    change(&mut app, |video| {
        video.frame_cap = FrameCap::Custom;
        video.max_fps = 100;
    });
    assert!(matches!(limiter(&app), Limiter::Manual(frame) if frame == Duration::from_millis(10)));
    change(&mut app, |video| video.max_fps = 0);
    assert!(
        matches!(limiter(&app), Limiter::Manual(_)),
        "no division by zero"
    );
}

/// A window being made is on no screen: "the current one" would silently open it borderless.
#[test]
fn an_exclusive_window_opens_on_the_main_screen_then_takes_its_size() {
    use bevy::window::{VideoMode, VideoModeSelection};
    let video = VideoSettings {
        display_mode: DisplayMode::Exclusive,
        exclusive_size: ScreenSize(Some(UVec2::new(1280, 720))),
        ..default()
    };
    let first = first_window(&video, &WindowSettings::default());
    assert_eq!(first.title, crate::GAME_TITLE);
    assert_eq!(
        first.mode,
        WindowMode::Fullscreen(MonitorSelection::Primary, VideoModeSelection::Current)
    );
    let mode = VideoMode {
        physical_size: UVec2::new(1280, 720),
        bit_depth: 32,
        refresh_rate_millihertz: 60_000,
    };
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::schedule::plugin))
        .insert_resource(video)
        .add_plugins(plugin);
    app.world_mut().spawn(Monitor {
        name: None,
        physical_width: 1920,
        physical_height: 1080,
        physical_position: IVec2::ZERO,
        refresh_rate_millihertz: Some(60_000),
        scale_factor: 1.0,
        video_modes: vec![mode],
    });
    let window = app.world_mut().spawn((first, PrimaryWindow)).id();
    app.update();
    assert_eq!(
        app.world().get::<Window>(window).unwrap().mode,
        WindowMode::Fullscreen(
            MonitorSelection::Current,
            VideoModeSelection::Specific(mode)
        )
    );
}
