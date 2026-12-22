//! The picture's settings applied to a window and a camera, without a screen.

use super::*;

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
        .spawn((Camera3d::default(), Projection::default()))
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
