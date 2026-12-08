//! Bevy game client: cartoon voxel rendering, input, local player prediction,
//! interpolation of remote entities. The client never decides the world state.
//!
//! The binary `game_client` (standalone network client) and the `game` binary (client plus
//! integrated server, ADR 0018) both assemble the app from here.

mod character;
pub mod content;
mod debug;
pub mod net;
mod player;
mod terrain;

use std::path::Path;

use bevy::prelude::*;
use game_content::CharacterDef;
use game_net::NetClientPlugin;
use game_sim::{Blocks, LocalTickPlugin, SimPlugin};
use game_voxel::BlockRegistry;

pub use net::connection::{ServerConnection, ServerTarget, Transport, authentication};
use player::camera::OrbitCamera;

const SKY: Color = Color::srgb(0.55, 0.78, 0.95);

/// The client minus the platform: network, prediction, chunk storage and meshing. No window,
/// input, camera or debug UI, so a headless app (`MinimalPlugins`) can run it. Needs the
/// [`Blocks`] resource and `Assets<Mesh>` / `Assets<StandardMaterial>` (from `DefaultPlugins`,
/// or `init_resource` headless). Connects once a [`ServerConnection`] resource is inserted.
pub struct ClientCorePlugin;

impl Plugin for ClientCorePlugin {
    fn build(&self, app: &mut App) {
        // lightyear owns the tick: game_sim's own clock is off (game_net's wiring order).
        app.add_plugins(NetClientPlugin)
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .add_plugins((
                net::plugin,
                terrain::chunks::plugin,
                terrain::meshing::plugin,
            ));
    }
}

/// The windowed client: `DefaultPlugins` (logging included), [`ClientCorePlugin`], input,
/// camera, characters and debug UI. It connects once the caller inserts a [`ServerConnection`].
/// `content_dir` is the folder the content was read from: the asset server (character
/// models) is rooted there, so blocks and models always come from the same packs.
pub fn build_app(registry: BlockRegistry, humanoid: CharacterDef, content_dir: &Path) -> App {
    // Absolute: Bevy resolves a relative asset root against the executable's (or the cargo
    // manifest's) folder, `std::fs` against the working directory.
    let content_dir = std::path::absolute(content_dir).unwrap_or_else(|_| content_dir.into());
    let asset_root = AssetPlugin {
        file_path: content_dir.to_string_lossy().into_owned(),
        ..default()
    };
    let mut app = App::new();
    app.add_plugins((DefaultPlugins.set(asset_root), ClientCorePlugin))
        .add_plugins(character::CharacterPlugin(humanoid))
        // ponytail: the local core pack until the server sends its registry (steps N7, N8).
        .insert_resource(Blocks(registry))
        .add_plugins((player::plugin, debug::plugin))
        .insert_resource(ClearColor(SKY))
        .insert_resource(GlobalAmbientLight {
            color: Color::WHITE,
            brightness: 600.0,
            ..default()
        })
        .add_systems(Startup, spawn_camera_and_light);
    app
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
