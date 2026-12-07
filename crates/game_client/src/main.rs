//! Bevy game client: cartoon voxel rendering, input, local player prediction,
//! interpolation of remote entities. The client never decides the world state.

mod content;
mod debug;
mod player;
mod terrain;

use bevy::prelude::*;
use game_sim::{Blocks, SimPlugin};

use player::camera::OrbitCamera;

// Placeholder: remove once the crate actually uses this dependency.
use game_net as _;

const SKY: Color = Color::srgb(0.55, 0.78, 0.95);

fn main() -> anyhow::Result<()> {
    let registry = content::load_core_registry()?;
    let world = terrain::demo_world::generate(4, &registry)?;
    App::new()
        .add_plugins((DefaultPlugins, SimPlugin))
        .insert_resource(Blocks(registry))
        // After SimPlugin, which inits an empty world.
        .insert_resource(world)
        .add_plugins((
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
