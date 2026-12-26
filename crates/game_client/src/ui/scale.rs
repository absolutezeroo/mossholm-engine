//! The size of the interface: the player's choice (`InterfaceSettings::scale`) given to Bevy's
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

/// The size the interface takes in a window of `window` pixels, when the player asks for `wanted`.
fn scale_in(window: Vec2, wanted: f32) -> f32 {
    let most = (window / LEAST_ROOM).min_element().max(1.0);
    if wanted > 0.0 { wanted.min(most) } else { 1.0 }
}

fn follow_scale(
    settings: Res<'_, InterfaceSettings>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    scale: Option<ResMut<'_, UiScale>>,
) {
    let (Some(mut scale), Ok(window)) = (scale, windows.single()) else {
        return;
    };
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
        let full_hd = Vec2::new(1920.0, 1080.0);
        assert_eq!(scale_in(full_hd, 1.0), 1.0);
        assert_eq!(scale_in(full_hd, 0.5), 0.5);
        assert_eq!(scale_in(full_hd, 1.25), 1.25);
        assert_eq!(scale_in(full_hd, 3.0), 1.5);
        assert_eq!(scale_in(Vec2::new(3840.0, 2160.0), 3.0), 3.0);
        // A small window, or one that is minimized: as if nothing was asked.
        for small in [Vec2::new(640.0, 360.0), Vec2::ZERO] {
            assert_eq!(scale_in(small, 2.0), 1.0);
        }
        for wrong in [0.0, -1.0, f32::NAN] {
            assert_eq!(scale_in(full_hd, wrong), 1.0);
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
        assert_eq!(scale(&mut app), 1.0);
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
