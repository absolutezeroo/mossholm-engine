//! The window baseline times the player preference, applied through Bevy’s
//! [`UiScale`], which every node, text and widget follows.
//!
//! A size that would leave too little room for the menus gives way until the window is large
//! enough: the player can always reach the option again. The screens of the packs count in whole
//! window pixels, so they choose theirs from it (`screens::view::scale_for`).

use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::schedule::ClientSet;
use crate::texts::InterfaceSettings;

/// The least room the menus are left with when the interface is enlarged, in their own pixels: the
/// window they are made and tested for.
const LEAST_ROOM: Vec2 = Vec2::new(1280.0, 720.0);

/// Keep the 720p design at 1x through 900p. Above that, grow with the shorter
/// normalized axis. Use logical dimensions so OS scaling is applied only once.
pub(crate) fn baseline(window: Vec2) -> f32 {
    let fit = (window / LEAST_ROOM).min_element();
    fit.min(1.0).max(fit * 0.8)
}

fn scale_in(window: Vec2, wanted: f32) -> f32 {
    if !window.is_finite() || window.min_element() <= 0.0 {
        return 1.0;
    }
    let factor = if wanted.is_finite() && wanted > 0.0 {
        wanted
    } else {
        1.0
    };
    let fit = (window / LEAST_ROOM).min_element();
    (baseline(window) * factor).min(fit)
}

fn follow_scale(
    settings: Res<'_, InterfaceSettings>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    scale: Option<ResMut<'_, UiScale>>,
) {
    let (Some(mut scale), Ok(window)) = (scale, windows.single()) else {
        return;
    };
    if window.size().min_element() <= 0.0 {
        return;
    }
    let wanted = scale_in(window.size(), settings.scale);
    if scale.0 != wanted {
        scale.0 = wanted;
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<InterfaceSettings>()
        .add_systems(Update, follow_scale.in_set(ClientSet::Controls));
}

#[cfg(test)]
mod tests {
    use bevy::window::WindowResolution;

    use super::*;

    #[test]
    fn the_menus_always_have_room() {
        for (w, h, expected) in [
            (640.0, 360.0, 0.5),
            (1024.0, 768.0, 0.8),
            (1280.0, 720.0, 1.0),
            (1366.0, 768.0, 1.0),
            (1920.0, 1080.0, 1.2),
            (2560.0, 1440.0, 1.6),
            (3440.0, 1440.0, 1.6),
            (5120.0, 1440.0, 1.6),
            (3840.0, 2160.0, 2.4),
        ] {
            let window = Vec2::new(w, h);
            assert!((scale_in(window, 1.0) - expected).abs() < 0.0001);
            for wanted in [0.5, 1.0, 1.25, 2.0, 3.0] {
                let room = window / scale_in(window, wanted);
                assert!((room + Vec2::splat(0.01)).cmpge(LEAST_ROOM).all());
            }
        }
        let full_hd = Vec2::new(1920.0, 1080.0);
        assert_eq!(scale_in(full_hd, 0.5), 0.6);
        assert_eq!(scale_in(full_hd, 1.25), 1.5);
        assert_eq!(scale_in(full_hd, 3.0), 1.5);
        assert_eq!(scale_in(Vec2::ZERO, 1.0), 1.0);
        for wrong in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(scale_in(full_hd, wrong), 1.2);
        }
    }

    #[test]
    fn the_interface_follows_the_setting_and_the_window() {
        let mut app = App::new();
        app.init_resource::<UiScale>().add_plugins(plugin);
        let window = app
            .world_mut()
            .spawn((
                PrimaryWindow,
                Window {
                    resolution: WindowResolution::new(2560, 1440),
                    ..default()
                },
            ))
            .id();
        let scale = |app: &mut App| {
            app.update();
            app.world().resource::<UiScale>().0
        };
        assert_eq!(scale(&mut app), 1.6);
        app.world_mut().resource_mut::<InterfaceSettings>().scale = 2.0;
        assert_eq!(scale(&mut app), 2.0);
        let resize = |app: &mut App, width, height| {
            let mut window = app.world_mut().get_mut::<Window>(window).unwrap();
            window.resolution.set(width, height);
        };
        resize(&mut app, 1920.0, 1080.0);
        assert_eq!(scale(&mut app), 1.5);
        resize(&mut app, 2560.0, 1440.0);
        assert_eq!(scale(&mut app), 2.0);
    }
}
