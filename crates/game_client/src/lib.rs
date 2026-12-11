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
pub mod settings;
pub mod stop;
mod terrain;
mod toon;

/// What `benches/grass.rs` measures (the blade generation): not an API, nothing else may use
/// it. A bench is a separate crate, so the type it drives must be reachable from outside.
#[doc(hidden)]
pub mod bench {
    pub use crate::terrain::grass::bench::MeadowBench;
}

use std::path::Path;

use bevy::prelude::*;
use game_content::CharacterDef;
use game_net::NetClientPlugin;
use game_sim::{Blocks, LocalTickPlugin, SimPlugin};
use game_voxel::BlockRegistry;

/// The local agent debug channel (ADR 0027): the `game` binary adds its integrated server's
/// methods with `debug_remote::add_method` (step D4).
#[cfg(feature = "debug_remote")]
pub use debug::remote as debug_remote;
/// The integrated server's metrics, shown by this client in single player (step D4): the
/// `game` binary makes the mailbox, publishes from its server thread and calls
/// `server_metrics::show_server_metrics`.
pub use debug::server_metrics;
pub use net::connection::{ServerConnection, ServerTarget, Transport, authentication};
use player::camera::OrbitCamera;
pub use settings::{ClientSettings, ViewDistance};
use terrain::chunks::Appearances;
pub use terrain::textures::BlockTextures;

const SKY: Color = Color::srgb(0.55, 0.78, 0.95);

/// The client minus the platform: network, prediction, chunk storage and meshing. No window,
/// input, camera or debug UI, so a headless app (`MinimalPlugins`) can run it. Needs the
/// [`Blocks`] resource and `Assets<Mesh>` (from `DefaultPlugins`, or `init_resource`
/// headless). Chunk meshes get no material headless, and every block shows the missing
/// texture unless block appearances are inserted (the windowed app does).
/// Connects once a [`ServerConnection`] resource is inserted.
pub struct ClientCorePlugin;

impl Plugin for ClientCorePlugin {
    fn build(&self, app: &mut App) {
        // The default unless `ClientSettings::insert_into` put the player's value first.
        app.init_resource::<ViewDistance>();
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
/// `textures` ([`content::load_block_textures`]) must be resolved against `registry`.
/// `settings` (the player's `client.ron`, [`settings`]) are inserted before any plugin is
/// built, so the plugins keep them. `stop_requests` says who turns Ctrl+C and a closed console
/// into `AppExit` ([`stop`]).
pub fn build_app(
    settings: ClientSettings,
    registry: BlockRegistry,
    textures: BlockTextures,
    humanoid: CharacterDef,
    content_dir: &Path,
    stop_requests: stop::StopRequests,
) -> App {
    let mut app = App::new();
    settings.insert_into(&mut app);
    app.add_plugins((
        stop::default_plugins(DefaultPlugins.set(asset_plugin(content_dir)), &stop_requests),
        ClientCorePlugin,
    ))
        .add_plugins(character::CharacterPlugin(humanoid))
        // ponytail: the local core pack until the server sends its registry (steps N7, N8).
        .insert_resource(Blocks(registry))
        .insert_resource(Appearances::new(textures.appearances.clone()))
        .insert_resource(textures)
        .add_plugins((
            terrain::material::plugin,
            terrain::culling::plugin,
            terrain::slabs::plugin,
            terrain::grass::plugin,
            toon::plugin,
        ))
        .add_plugins((player::plugin, debug::plugin))
        .insert_resource(ClearColor(SKY))
        .insert_resource(GlobalAmbientLight {
            color: Color::WHITE,
            brightness: 600.0,
            ..default()
        })
        .add_systems(Startup, spawn_camera_and_light);
    stop::plugin(&mut app, stop_requests);
    app
}

/// The asset server rooted at `content_dir`, made absolute: `std::fs` resolves a relative
/// path against the working directory, Bevy's `FileAssetReader` (bevy_asset 0.20.1) against
/// `BEVY_ASSET_ROOT`, else the `CARGO_MANIFEST_DIR` that `cargo run` sets, else the
/// executable's folder. An absolute path replaces that base (`Path::join`).
fn asset_plugin(content_dir: &Path) -> AssetPlugin {
    // `absolute` fails only on an empty path, which then stays Bevy's base folder.
    let content_dir = std::path::absolute(content_dir).unwrap_or_else(|_| content_dir.into());
    AssetPlugin {
        file_path: content_dir.to_string_lossy().into_owned(),
        ..default()
    }
}

fn spawn_camera_and_light(mut commands: Commands<'_, '_>) {
    commands.spawn((
        Camera3d::default(),
        // Placed every frame by `camera::follow_target`.
        OrbitCamera::default(),
        // The view that gets the toon outlines (F3+O).
        toon::ToonView,
        // Its distances follow the view distance the server grants (`toon::fog`).
        DistanceFog {
            color: SKY,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A relative `content_dir` (`VOXEL_CONTENT_DIR=content`) roots the asset server where
    /// `std::fs` read the blocks, the working directory, not Bevy's base folder.
    #[test]
    fn a_relative_content_dir_roots_the_asset_server_in_the_working_directory() {
        let plugin = asset_plugin(Path::new("relative_content"));
        let expected = std::env::current_dir().unwrap().join("relative_content");
        assert_eq!(Path::new(&plugin.file_path), expected);
    }
}
