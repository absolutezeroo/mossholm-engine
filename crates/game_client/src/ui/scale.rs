//! The window baseline times the player preference, applied through Bevy’s
//! [`UiScale`], which every node, text and widget follows.
//!
//! A size that would leave too little room for the menus gives way until the window is large
//! enough: the player can always reach the option again. How little is each menu's own to say
//! ([`LeastRoom`]): one made before menus could say it keeps the room it was made for.
//! The screens of the packs count in whole window pixels, so they choose theirs from it
//! (`screens::view::scale_for`).
//!
//! The words may be larger than the rest (`interface.text_scale`): the size of every text the player reads is a
//! [`text_size`], which follows Bevy's [`RemSize`]. Nothing is built again when it changes. The F3 tools' are not.
//! A menu then asks for as much more room, and its rules count the room as if the words were of their usual size
//! (`ui::responsive`): what stands in a window stands in it with larger words.

use bevy::prelude::*;
use bevy::text::{DEFAULT_REM_SIZE_PX, RemSize};
use bevy::window::PrimaryWindow;
use game_content::screens::{LEAST_ROOM, RoomSize, USUAL_ROOM};

use crate::schedule::ClientSet;
use crate::texts::InterfaceSettings;

/// The automatic scale never goes under this: a text of 15 stays 12 pixels high. A menu answers to the
/// room it is left with instead (`ui::responsive`).
const LEAST_AUTOMATIC: f32 = 0.8;

/// The size of words that are `pixels` high for a player who chose no larger text.
pub(crate) fn text_size(pixels: f32) -> FontSize {
    FontSize::Rem(pixels / DEFAULT_REM_SIZE_PX)
}

/// The pixels of a size made by [`text_size`]; `None` for any other.
pub(crate) fn pixels(size: FontSize) -> Option<f32> {
    match size {
        FontSize::Rem(size) => Some(size * DEFAULT_REM_SIZE_PX),
        _ => None,
    }
}

/// How much larger than they were made the words are now.
pub(crate) fn of_words(size: Option<&RemSize>) -> f32 {
    size.map_or(1.0, |size| size.0 / DEFAULT_REM_SIZE_PX)
}

/// On the root of a menu: the least room it stands in, in the interface's pixels.
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub(crate) struct LeastRoom(Vec2);

impl LeastRoom {
    /// What a menu's look says, or the room of one that says nothing.
    pub(crate) fn of(said: Option<RoomSize>) -> Self {
        Self(size(said.unwrap_or(USUAL_ROOM)))
    }
}

fn size(room: RoomSize) -> Vec2 {
    Vec2::new(f32::from(room.width), f32::from(room.height))
}

/// The scale of a window for a player who chose none: 1 from 720p through 900p, 0.8 at least under
/// that, and above it growing with the shorter normalized axis. Logical dimensions, so that the
/// system's own scaling is applied only once.
pub(crate) fn automatic(window: Vec2) -> f32 {
    let fit = (window / size(USUAL_ROOM)).min_element();
    let most = (window / size(LEAST_ROOM)).min_element();
    fit.min(1.0).max(fit * 0.8).max(LEAST_AUTOMATIC).min(most)
}

/// The scale of `window` for a player's choice `wanted`, at most what leaves `least`.
fn scale_in(window: Vec2, wanted: f32, least: Vec2) -> f32 {
    if !window.is_finite() || window.min_element() <= 0.0 {
        return 1.0;
    }
    let factor = if wanted.is_finite() && wanted > 0.0 {
        wanted
    } else {
        1.0
    };
    (automatic(window) * factor).min((window / least).min_element())
}

/// How much larger the player asks the words to be.
fn words_factor(settings: &InterfaceSettings) -> f32 {
    let factor = settings.text_scale;
    if factor.is_finite() && factor > 0.0 {
        factor
    } else {
        1.0
    }
}

fn follow_scale(
    settings: Res<'_, InterfaceSettings>,
    windows: Query<'_, '_, &Window, With<PrimaryWindow>>,
    menus: Query<'_, '_, &LeastRoom>,
    scale: Option<ResMut<'_, UiScale>>,
) {
    let (Some(mut scale), Ok(window)) = (scale, windows.single()) else {
        return;
    };
    if window.size().min_element() <= 0.0 {
        return;
    }
    let least = menus
        .iter()
        .fold(size(LEAST_ROOM), |least, menu| least.max(menu.0));
    let least = least * words_factor(&settings).max(1.0);
    let wanted = scale_in(window.size(), settings.scale, least);
    if scale.0 != wanted {
        scale.0 = wanted;
    }
}

fn follow_words(settings: Res<'_, InterfaceSettings>, size: Option<ResMut<'_, RemSize>>) {
    if let Some(mut size) = size {
        size.set_if_neq(RemSize(DEFAULT_REM_SIZE_PX * words_factor(&settings)));
    }
}

pub fn plugin(app: &mut App) {
    app.init_resource::<InterfaceSettings>().add_systems(
        Update,
        (follow_scale, follow_words).in_set(ClientSet::Controls),
    );
}

#[cfg(test)]
mod tests {
    use bevy::window::WindowResolution;

    use super::*;

    #[test]
    fn the_menus_always_have_room() {
        let (least, usual) = (size(LEAST_ROOM), size(USUAL_ROOM));
        for (w, h, expected) in [
            // Under 640 x 360 the least room comes first.
            (320.0, 240.0, 0.4),
            (640.0, 360.0, 0.8),
            (960.0, 540.0, 0.8),
            (1024.0, 768.0, 0.8),
            (1280.0, 360.0, 0.8),
            (800.0, 900.0, 0.8),
            (1280.0, 720.0, 1.0),
            (1366.0, 768.0, 1.0),
            (1920.0, 1080.0, 1.2),
            (2560.0, 1080.0, 1.2),
            (2560.0, 1440.0, 1.6),
            (3440.0, 1440.0, 1.6),
            (5120.0, 1440.0, 1.6),
            (3840.0, 2160.0, 2.4),
        ] {
            let window = Vec2::new(w, h);
            assert!((scale_in(window, 1.0, least) - expected).abs() < 0.0001);
            assert!((automatic(window) - expected).abs() < 0.0001);
            for wanted in [0.5, 1.0, 1.25, 2.0, 3.0] {
                for room in [least, usual] {
                    let left = window / scale_in(window, wanted, room);
                    assert!((left + Vec2::splat(0.01)).cmpge(room).all());
                }
            }
        }
        let full_hd = Vec2::new(1920.0, 1080.0);
        assert_eq!(scale_in(full_hd, 0.5, least), 0.6);
        assert_eq!(scale_in(full_hd, 1.25, usual), 1.5);
        assert_eq!(scale_in(full_hd, 3.0, usual), 1.5);
        assert_eq!(scale_in(full_hd, 3.0, least), 2.4);
        assert_eq!(scale_in(Vec2::ZERO, 1.0, least), 1.0);
        for wrong in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(scale_in(full_hd, wrong, least), 1.2);
        }
    }

    /// A menu that does not say in how little it stands is drawn as before, however small the window,
    /// and only while it is there.
    #[test]
    fn a_menu_that_says_nothing_keeps_the_room_it_was_made_for() {
        let mut app = App::new();
        app.init_resource::<UiScale>().add_plugins(plugin);
        app.world_mut().spawn((
            PrimaryWindow,
            Window {
                resolution: WindowResolution::new(640, 360),
                ..default()
            },
        ));
        let scale = |app: &mut App| {
            app.update();
            app.world().resource::<UiScale>().0
        };
        let own = LeastRoom::of(Some(LEAST_ROOM));
        app.world_mut().spawn(own);
        assert_eq!(scale(&mut app), 0.8);
        let old = app.world_mut().spawn(LeastRoom::of(None)).id();
        assert_eq!(scale(&mut app), 0.5);
        app.world_mut().despawn(old);
        assert_eq!(scale(&mut app), 0.8);
    }

    /// The words alone are larger, and what is no size of words is left as it is.
    #[test]
    fn the_words_follow_their_own_setting() {
        let mut app = App::new();
        app.init_resource::<RemSize>().add_plugins(plugin);
        let height = |app: &mut App, size: FontSize| {
            app.update();
            size.eval(Vec2::ZERO, *app.world().resource::<RemSize>())
        };
        let near = |found: f32, expected: f32| assert!((found - expected).abs() < 0.001);
        near(height(&mut app, text_size(15.0)), 15.0);
        near(pixels(text_size(15.0)).unwrap(), 15.0);
        app.world_mut()
            .resource_mut::<InterfaceSettings>()
            .text_scale = 1.5;
        near(height(&mut app, text_size(15.0)), 22.5);
        near(height(&mut app, FontSize::Px(12.0)), 12.0);
        near(of_words(app.world().get_resource()), 1.5);
        app.world_mut()
            .resource_mut::<InterfaceSettings>()
            .text_scale = f32::NAN;
        near(height(&mut app, text_size(15.0)), 15.0);
    }

    /// In a window that has just the room of a menu, its words stay as they were and the rest makes them room. In a large
    /// one the rest does not change.
    #[test]
    fn a_menu_asks_for_more_room_with_larger_words() {
        for (width, height, usual, larger) in [(640, 360, 0.8, 0.8 / 1.5), (1920, 1080, 1.2, 1.2)] {
            let mut app = App::new();
            app.init_resource::<UiScale>().add_plugins(plugin);
            let resolution = WindowResolution::new(width, height);
            let window = Window {
                resolution,
                ..default()
            };
            app.world_mut().spawn((PrimaryWindow, window));
            for (text_scale, expected) in [(1.0, usual), (1.5, larger)] {
                app.world_mut()
                    .resource_mut::<InterfaceSettings>()
                    .text_scale = text_scale;
                app.update();
                let found: f32 = app.world().resource::<UiScale>().0;
                assert!((found - expected).abs() < 0.0001, "{width}: {found}");
            }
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
        app.world_mut().resource_mut::<InterfaceSettings>().scale = 3.0;
        assert_eq!(scale(&mut app), 3.2);
        let resize = |app: &mut App, width, height| {
            let mut window = app.world_mut().get_mut::<Window>(window).unwrap();
            window.resolution.set(width, height);
        };
        resize(&mut app, 1920.0, 1080.0);
        assert_eq!(scale(&mut app), 2.4);
        resize(&mut app, 2560.0, 1440.0);
        assert_eq!(scale(&mut app), 3.2);
    }
}
