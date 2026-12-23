//! The game without a window (`remote.offscreen` in `client.ron`, ADR 0054): the same client,
//! drawing into an image, so that an agent plays and takes screenshots while someone else uses
//! the computer. Nothing opens on the screen and neither the focus nor the pointer is taken.
//!
//! What replaces winit:
//! - **the loop**: Bevy's `ScheduleRunnerPlugin`, at `remote.offscreen_fps`;
//! - **the window**: the primary `Window` entity stays, as data only. It says it is focused
//!   (Bevy's default) and nothing says otherwise, so the player's own code grabs its cursor and
//!   edits as in a real window: there is no other path for an agent;
//! - **the picture**: the player's camera draws into [`Offscreen`]'s image, which
//!   `game/screenshot` reads. The interface follows only a camera marked for it: without the
//!   mark, Bevy looks for one that draws to the primary window and shows no interface.

use std::time::Duration;

use bevy::app::{PluginGroupBuilder, ScheduleRunnerPlugin};
use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::window::WindowResolution;
use bevy::winit::WinitPlugin;

use super::RemoteSettings;

/// The image the game draws into. Absent when it has a window.
#[derive(Resource, Clone, Debug)]
pub struct Offscreen(pub Handle<Image>);

/// `platform` without a window on the screen: `window` becomes the settings' size.
pub fn platform(platform: PluginGroupBuilder, settings: &RemoteSettings) -> PluginGroupBuilder {
    let period = Duration::from_secs(1) / settings.offscreen_fps.max(1);
    platform
        .set(WindowPlugin {
            primary_window: Some(window(settings)),
            ..default()
        })
        .disable::<WinitPlugin>()
        .add(ScheduleRunnerPlugin::run_loop(period))
}

/// The window the game believes it has, as large as the image: the interface is laid out for
/// the one, the picture taken of the other.
fn window(settings: &RemoteSettings) -> Window {
    Window {
        resolution: WindowResolution::new(settings.offscreen_width, settings.offscreen_height),
        ..default()
    }
}

/// Makes the image, then points the player's camera at it (spawned in `Startup`).
pub fn plugin(app: &mut App) {
    let settings = app.world().resource::<RemoteSettings>();
    let mut image = Image::new_target_texture(
        settings.offscreen_width,
        settings.offscreen_height,
        TextureFormat::Bgra8UnormSrgb,
        None,
    );
    // Drawn and read on the graphics card only.
    image.asset_usage = RenderAssetUsages::RENDER_WORLD;
    let image = app.world_mut().resource_mut::<Assets<Image>>().add(image);
    app.insert_resource(Offscreen(image))
        .add_systems(PostStartup, draw_into_the_image);
}

fn draw_into_the_image(
    offscreen: Res<'_, Offscreen>,
    cameras: Query<'_, '_, Entity, With<Camera3d>>,
    mut commands: Commands<'_, '_>,
) {
    for camera in &cameras {
        commands.entity(camera).insert((
            RenderTarget::Image(offscreen.0.clone().into()),
            IsDefaultUiCamera,
        ));
    }
}

#[cfg(test)]
mod tests {
    use bevy::window::{ExitCondition, PrimaryWindow};

    use super::*;

    fn settings() -> RemoteSettings {
        RemoteSettings {
            offscreen: true,
            offscreen_width: 640,
            offscreen_height: 360,
            ..RemoteSettings::default()
        }
    }

    #[test]
    fn the_platform_has_no_window_loop_but_the_player_code_finds_its_window() {
        assert!(!platform(DefaultPlugins.build(), &settings()).enabled::<WinitPlugin>());
        let mut app = App::new();
        app.add_plugins(WindowPlugin {
            primary_window: Some(window(&settings())),
            exit_condition: ExitCondition::DontExit,
            ..default()
        });
        let world = app.world_mut();
        let window = world
            .query_filtered::<&Window, With<PrimaryWindow>>()
            .single(world)
            .unwrap();
        // What `player::camera::grab_cursor` asks before it takes the cursor.
        assert!(window.focused);
        assert_eq!((window.width(), window.height()), (640.0, 360.0));
    }

    #[test]
    fn the_player_camera_draws_the_world_and_the_interface_into_the_image() {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, AssetPlugin::default()))
            .init_asset::<Image>()
            .insert_resource(settings())
            .add_systems(Startup, |mut commands: Commands<'_, '_>| {
                commands.spawn(Camera3d::default());
            })
            .add_plugins(plugin);
        app.update();
        let image = app.world().resource::<Offscreen>().0.clone();
        let world = app.world_mut();
        let target = world
            .query_filtered::<&RenderTarget, (With<Camera3d>, With<IsDefaultUiCamera>)>()
            .single(world)
            .unwrap();
        assert_eq!(target.as_image(), Some(&image));
        let images = world.resource::<Assets<Image>>();
        assert_eq!(images.get(&image).unwrap().size(), UVec2::new(640, 360));
    }
}
