//! Bevy game client: cartoon voxel rendering, input, local player prediction,
//! interpolation of remote entities. The client never decides the world state.

mod character;
mod content;
mod debug;
mod net;
mod player;
mod terrain;

use bevy::prelude::*;
use game_net::NetClientPlugin;
use game_sim::{Blocks, LocalTickPlugin, SimPlugin};

use net::connection::{ServerConnection, ServerTarget, authentication};
use player::camera::OrbitCamera;

const SKY: Color = Color::srgb(0.55, 0.78, 0.95);

fn main() -> anyhow::Result<()> {
    // Before opening a window: a bad setting or a build that cannot authenticate stops here.
    // A set but non-Unicode variable reads as "", which no setting accepts: never a silent
    // fallback to the default.
    let target = ServerTarget::from_env(|name| match std::env::var(name) {
        Err(std::env::VarError::NotPresent) => None,
        value => Some(value.unwrap_or_default()),
    })?;
    let auth = authentication(&target)?;
    let registry = content::load_core_registry()?;
    // Characters: models load through the asset server, rooted at the content dir.
    let humanoid = content::load_humanoid()?;
    let asset_root = AssetPlugin {
        file_path: content::content_dir().to_string_lossy().into_owned(),
        ..default()
    };
    App::new()
        // lightyear owns the tick: game_sim's own clock is off (game_net's wiring order).
        .add_plugins((DefaultPlugins.set(asset_root), NetClientPlugin))
        .add_plugins(character::CharacterPlugin(humanoid))
        .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
        // ponytail: the local core pack until the server sends its registry (steps N7, N8).
        .insert_resource(Blocks(registry))
        .insert_resource(ServerConnection { target, auth })
        .add_plugins((
            net::plugin,
            terrain::chunks::plugin,
            terrain::meshing::plugin,
            player::plugin,
            debug::plugin,
        ))
        .insert_resource(ClearColor(SKY))
        .insert_resource(GlobalAmbientLight {
            color: Color::WHITE,
            brightness: 600.0,
            ..default()
        })
        .add_systems(Startup, spawn_camera_and_light)
        .run();
    Ok(())
}

fn spawn_camera_and_light(mut commands: Commands<'_, '_>) {
    commands.spawn((
        Camera3d::default(),
        // Placed every frame by `camera::follow_target`.
        OrbitCamera::default(),
        DistanceFog {
            color: SKY,
            falloff: FogFalloff::Linear {
                start: 90.0,
                end: 250.0,
            },
            ..default()
        },
    ));
    commands.spawn((
        DirectionalLight {
            illuminance: 8_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(0.0, 0.0, 0.0).looking_to(Vec3::new(-0.4, -1.0, -0.6), Vec3::Y),
    ));
}
