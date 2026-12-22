//! The choice of a video mode among a screen's.

use super::*;

fn mode(x: u32, y: u32, hertz: u32, bit_depth: u16) -> VideoMode {
    VideoMode {
        physical_size: UVec2::new(x, y),
        bit_depth,
        refresh_rate_millihertz: hertz * 1000,
    }
}

/// Now at 2560x1440, 60 Hz.
fn screen() -> Monitor {
    Monitor {
        name: Some("one".to_owned()),
        physical_width: 2560,
        physical_height: 1440,
        physical_position: IVec2::ZERO,
        refresh_rate_millihertz: Some(60_000),
        scale_factor: 1.0,
        video_modes: vec![
            mode(1280, 720, 60, 32),
            mode(2560, 1440, 144, 32),
            mode(1280, 720, 144, 32),
            mode(1280, 720, 240, 16),
            mode(2560, 1440, 60, 32),
        ],
    }
}

fn app() -> App {
    let mut app = App::new();
    app.init_resource::<Screens>()
        .add_systems(Update, follow_screens);
    app.world_mut().spawn(screen());
    app.update();
    app
}

fn chosen(app: &App, size: &str) -> VideoModeSelection {
    let size = ScreenSize::try_from(size.to_owned()).unwrap();
    app.world().resource::<Screens>().mode_for(size)
}

#[test]
fn a_size_is_read_back_from_its_text() {
    for size in [ScreenSize(None), ScreenSize(Some(UVec2::new(1920, 1080)))] {
        assert_eq!(ScreenSize::try_from(String::from(size)), Ok(size));
    }
    for bad in ["", "1920", "0x0", "-1x5", "1920x1080x2"] {
        assert!(ScreenSize::try_from(bad.to_owned()).is_err(), "{bad}");
    }
}

#[test]
fn a_size_is_offered_once_and_shown_at_its_best_rate() {
    let app = app();
    assert_eq!(
        app.world().resource::<Screens>().sizes(),
        [UVec2::new(2560, 1440), UVec2::new(1280, 720)]
    );
    assert_eq!(
        chosen(&app, "1280x720"),
        VideoModeSelection::Specific(mode(1280, 720, 144, 32))
    );
    let own = VideoModeSelection::Specific(mode(2560, 1440, 60, 32));
    assert_eq!(chosen(&app, "auto"), own);
    assert_eq!(chosen(&app, "800x600"), own, "not this screen's");
}

/// The system may name the screen anew after the game changed its mode: "auto" must still go
/// back to the mode of before.
#[test]
fn the_screens_own_mode_is_the_first_seen() {
    let mut app = app();
    let first = app
        .world_mut()
        .query_filtered::<Entity, With<Monitor>>()
        .single(app.world())
        .unwrap();
    app.world_mut().despawn(first);
    app.world_mut().spawn(Monitor {
        physical_width: 1280,
        physical_height: 720,
        refresh_rate_millihertz: Some(144_000),
        ..screen()
    });
    app.update();
    assert_eq!(
        chosen(&app, "auto"),
        VideoModeSelection::Specific(mode(2560, 1440, 60, 32))
    );
}

#[test]
fn without_a_known_screen_the_system_chooses() {
    assert_eq!(
        Screens::default().mode_for(ScreenSize(None)),
        VideoModeSelection::Current
    );
}
