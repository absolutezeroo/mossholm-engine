//! Bevy game client: voxel rendering (ADR 0044's plain shading), input, local player prediction;
//! the other players drawn a little in the past, between the states received. The client never
//! decides the world state.
//!
//! The binary `game_client` (standalone network client) and the `game` binary (client plus
//! integrated server, ADR 0018) both assemble the app from here.

mod app_state;
mod block_textures;
mod cells;
mod character;
mod console;
pub mod content;
mod cooldowns;
mod coords;
mod creatures;
mod critters;
mod debug;
mod debug_options;
mod emotes;
mod fields;
mod flying;
mod happened;
mod hud;
mod input;
mod lan;
mod local_player;
mod looks;
mod lying;
mod menu;
mod messages;
mod net;
mod particle_options;
mod particles;
mod player;
mod previews;
mod scene_light;
mod schedule;
mod screens;
mod search;
mod server_content;
mod session;
pub mod settings;
mod shading;
mod skies;
mod sounds;
mod statuses;
pub mod stop;
mod terrain;
#[cfg(test)]
mod test_app;
pub mod texts;
mod turns;
mod ui;
mod units;
mod video;
mod video_options;
mod world_picture;

use std::path::Path;

use crate::content::PlayerCharacters;
use bevy::app::PluginGroupBuilder;
use bevy::log::{BoxedLayer, LogPlugin};
use bevy::prelude::*;
use bevy::render::RenderPlugin;
use game_net::NetClientPlugin;
use game_sim::{LocalTickPlugin, SimPlugin};

/// The client's top-level state: title menu, session, leaving (ADR 0028).
pub use app_state::AppState;
pub use block_textures::BlockTextures;
pub use block_textures::look_files::LookFiles;
/// Why the block aimed at did what it did, for the same inspector: the `game` binary publishes it.
pub use debug::block_reports;
/// The local agent debug channel (ADR 0027): the `game` binary adds its integrated server's
/// methods with `debug_remote::add_method`.
#[cfg(feature = "debug_remote")]
pub use debug::remote as debug_remote;
/// The integrated server's metrics, shown by this client in single player: the
/// `game` binary makes the mailbox, publishes from its server thread and calls
/// `server_metrics::show_server_metrics`.
pub use debug::server_metrics;
/// Leaving a session and the reset that ends it (ADR 0028).
/// Open to LAN on the client side.
pub use lan::{LanStatus, OpenLan};
/// The title screen's requests (ADR 0028).
pub use menu::{
    AddOnChoice, CAN_JOIN, DamagedSummary, GameChoice, InstalledGames, JoinDefaults, MenuScreen,
    MissingSummary, ModeChoice, NewLandSummary, SoloAvailable, SoloRequest, TitleAction, UiField,
    WorldEntry, WorldList, WorldStatus, last_played_text, missing_panel_text, parse_address,
    read_form,
};
/// What just happened, for the player to read.
pub use messages::{PlayerMessage, Tell};
/// The client's phase with the server.
pub use net::ClientPhase;
pub use net::connection::{ServerConnection, ServerTarget, Transport, authentication};
pub use net::discovery::LanWorlds;
/// The integrated server's decisions on the host's edits, for the block inspector (single
/// player): the `game` binary publishes them.
pub use net::edit_decisions;
/// The view distance the server granted (single player's tests read it).
pub use net::view_distance::GrantedViewDistance;
use player::camera::OrbitCamera;
/// The pictures of the worlds: the `game` binary reads those wanted.
pub use previews::{
    MAX_PREVIEW_SIDE, PreviewKey, PreviewPicture, PreviewStamp, WorldPreviews,
    decode as decode_preview,
};
/// Inserted by the `game` binary when its integrated server plays the session.
pub use session::LocalWorld;
pub use session::{LeaveSession, LeavingWork, MenuNotice, SessionReset, notify};
pub use settings::ClientSettings;
/// The places of the process: the `game` binary gives them to its server too (ADR 0089).
pub use terrain::places::WorkPlaces;
/// What is told to the player, worded in their language when it is shown (ADR 0073).
pub use texts::Said;
/// Why the renderer failed, for the binary that ran the app.
pub use video::failure::RenderFailure;
/// Where this client leaves the picture of the world the `game` binary's server plays.
pub use world_picture::WorldPicture;

/// What the player reads on the title, the loading screen and the window.
const GAME_TITLE: &str = "Mossholm";
const SKY: Color = Color::srgb(0.55, 0.78, 0.95);

/// The client minus the platform: network, prediction, chunk storage and meshing. No window,
/// input, camera or debug UI, so a headless app (`MinimalPlugins`) can run it. Needs
/// `Assets<Mesh>` (from `DefaultPlugins`, or `init_resource` headless); the block registry is
/// the server's, installed as `game_sim::Blocks` by the pre-game handshake. Chunk meshes get no
/// material headless, and every block shows the missing
/// texture unless block appearances are inserted (the windowed app does).
/// Connects once a [`ServerConnection`] resource is inserted.
pub struct ClientCorePlugin;

impl Plugin for ClientCorePlugin {
    fn build(&self, app: &mut App) {
        // lightyear's link clock calibrates once per process on first use (up to 200 ms of
        // busy loop): here, while the app is built, rather than in the frame of the first
        // connection (`game_net::calibrate_transport_clock`).
        game_net::calibrate_transport_clock();
        // The default unless `ClientSettings::insert_into` put the player's value first.
        app.init_resource::<settings::ViewDistance>();
        // lightyear owns the tick: game_sim's own clock is off (game_net's wiring order).
        app.add_plugins(NetClientPlugin)
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .add_plugins((
                schedule::plugin,
                app_state::plugin,
                lan::plugin,
                session::plugin,
                world_picture::leave_with_the_session,
                net::plugin,
                server_content::plugin,
                terrain::chunks::plugin,
                terrain::light::plugin,
                terrain::meshing::plugin,
                terrain::moving::plugin,
                terrain::fall::plugin,
                terrain::far::plugin,
                skies::plugin,
                settings::plugin,
            ));
    }
}

/// Another output for the process's log, beside the console's (the `game` binary's log file).
pub type LogLayer = fn(&mut App) -> Option<BoxedLayer>;

/// The [`LogLayer`] of [`build_app`], for [`log_layers`]: `LogPlugin` takes a plain function,
/// which captures nothing.
#[derive(Resource)]
struct ExtraLogLayer(LogLayer);

/// The layers `LogPlugin` adds to the console's.
fn log_layers(app: &mut App) -> Option<BoxedLayer> {
    let mut layers: Vec<BoxedLayer> = Vec::new();
    let extra = app
        .world()
        .get_resource::<ExtraLogLayer>()
        .map(|extra| extra.0);
    layers.extend(extra.and_then(|layer| layer(app)));
    // Per-system time for `game/profile` (debug channel only).
    #[cfg(feature = "debug_remote")]
    layers.extend(debug::remote::profile::layer(app));
    // Never an empty list: it would turn the whole log off (no layer interested in any level).
    if layers.is_empty() {
        return None;
    }
    Some(Box::new(layers))
}

/// The windowed client: `DefaultPlugins` (logging included), [`ClientCorePlugin`], input,
/// camera, characters and debug UI. It connects once the caller inserts a [`ServerConnection`].
/// `content_dir` is the folder the content was read from: the asset server (character
/// models) is rooted there, so blocks and models always come from the same packs.
/// `textures` ([`content::load_block_textures`]): the local pack's textures and appearance
/// files, resolved against the server's registry when the handshake installs it.
/// `pack_options` ([`settings::load_pack_options`]): the settings and actions the packs add.
/// `settings` (the player's `client.ron`, [`settings`]) are inserted before any plugin is
/// built, so the plugins keep them. `stop_requests` says who turns Ctrl+C and a closed console
/// into `AppExit` ([`stop`]). `log_layer` is another output for the log (`|_| None`: none).
/// The caller keeps a clone of the app's [`RenderFailure`] and ends with its reason.
pub fn build_app(
    settings: ClientSettings,
    textures: BlockTextures,
    player_characters: PlayerCharacters,
    pack_options: settings::PackOptions,
    content_dir: &Path,
    stop_requests: stop::StopRequests,
    log_layer: LogLayer,
) -> App {
    // A server's files are kept beside the player's worlds (ADR 0012).
    let server_files = settings::data_dir().map(|dir| dir.join("server-files"));
    let sessions = server_files.as_ref().map(|dir| dir.join("sessions"));
    let platform = DefaultPlugins
        .set(asset_plugin(content_dir))
        .set(RenderPlugin {
            render_creation: video::renderer::settings(
                settings.sections.video.renderer,
                terrain::slabs::block_mib(&settings.sections.meshing),
            )
            .into(),
            ..default()
        })
        // Opened as the settings say, not changed a frame later.
        .set(WindowPlugin {
            primary_window: Some(video::first_window(
                &settings.sections.video,
                &settings.sections.window,
            )),
            ..default()
        })
        .set(LogPlugin {
            // Bevy's filter (it ends with a comma), then the network library's: the `game`
            // binary's integrated server logs through this app.
            // A server's recordings may have their decoder say a line a page.
            filter: format!(
                "{}{},symphonia=error",
                bevy::log::DEFAULT_FILTER,
                game_net::LIGHTYEAR_LOG_FILTER
            ),
            custom_layer: log_layers,
            ..default()
        })
        .add_before::<LogPlugin>(move |app: &mut App| {
            app.insert_resource(ExtraLogLayer(log_layer));
        })
        // The sounds are played by `sounds::engine`: this would open the card a second time.
        .disable::<bevy::audio::AudioPlugin>()
        // Where a server's screen pictures are read from: registered before the asset server.
        .add_before::<AssetPlugin>(server_content::SessionPictures(sessions));
    let settings_notice = settings.notice.clone();
    #[cfg(feature = "debug_remote")]
    let platform = if settings.sections.remote.offscreen {
        debug::remote::offscreen::platform(platform, &settings.sections.remote)
    } else {
        platform
    };
    let mut app = assemble(
        settings,
        textures,
        player_characters,
        pack_options,
        platform,
        stop_requests,
    );
    // As the server's (`add_server_plugins`): a system, command or observer that fails or panics
    // is an error in the log, with its name, each time it does, and the game goes on; Bevy's own
    // handler closes it. In the renderer's world too. Not in `assemble`: a test must fail.
    app.set_error_handler(bevy::ecs::error::error);
    // The words of the packs (ADR 0073), before anything is told below; read once more on F3+L.
    texts::install(&mut app, content_dir);
    ui::theme::install(&mut app, content_dir);
    skies::looks::install(&mut app, content_dir);
    particles::looks::install(&mut app, content_dir);
    sounds::looks::install(&mut app, content_dir);
    statuses::looks::install(&mut app, content_dir);
    creatures::looks::install(&mut app, content_dir);
    critters::files::install(&mut app, content_dir);
    screens::catalogue::files::install(&mut app, content_dir);
    looks::install(&mut app, content_dir);
    if let Some(notice) = settings_notice {
        session::tell_at_start(&mut app, &notice);
    }
    // Here, not in `assemble`: a test must not read nor remove the player's own note.
    let failure = RenderFailure::kept_in(settings::data_dir());
    if let Some(note) = failure.take_note() {
        warn!("the last run ended on a failure of the renderer: {note}");
        session::tell_at_start(&mut app, &[note.into()]);
    }
    app.insert_resource(failure);
    // The screen preview and the language files are read again from there.
    app.insert_resource(content::ContentDir(content_dir.to_path_buf()));
    app.insert_resource(net::ServerFiles {
        program: content_dir.to_path_buf(),
        store: server_files,
    });
    app
}

/// [`build_app`] over the caller's `platform` plugins: the schedule tests assemble the same
/// client without a window nor a GPU.
fn assemble(
    settings: ClientSettings,
    textures: BlockTextures,
    player_characters: PlayerCharacters,
    pack_options: settings::PackOptions,
    platform: PluginGroupBuilder,
    stop_requests: stop::StopRequests,
) -> App {
    let mut app = App::new();
    terrain::replace_textures(app.world_mut(), textures);
    // The game computes light on its own thread (ADR 0042 amendment of 2026-12-21); headless
    // apps keep the default, inline in the frame.
    app.insert_resource(terrain::light::LightMode::Thread);
    // The Multiplayer screen's starting point.
    app.insert_resource(menu::JoinDefaults {
        address: settings.connect_addr.value,
        client_id: settings.client_id.as_ref().map(|id| id.value),
        device_folder: settings::data_dir(),
        discovery_port: game_protocol::DISCOVERY_PORT,
    });
    app.insert_resource(input::action::ActionList::with_packs(&pack_options.actions));
    settings
        .with_packs(pack_options.settings)
        .insert_into(&mut app);
    app.add_plugins((
        stop::default_plugins(platform, &stop_requests),
        ClientCorePlugin,
    ))
    .add_plugins(character::CharacterPlugin(player_characters))
    .add_plugins((
        terrain::material::plugin,
        terrain::culling::plugin,
        terrain::covered::plugin,
        terrain::facing::plugin,
        terrain::blended_jobs::plugin,
        terrain::sight::plugin,
        terrain::slabs::plugin,
        terrain::fall::view_plugin,
        terrain::far::view_plugin,
        shading::plugin,
        scene_light::plugin,
        skies::view_plugin,
        happened::plugin,
        particles::plugin,
        lying::plugin,
    ))
    .add_plugins((
        sounds::plugin,
        flying::plugin,
        creatures::plugin,
        player::plugin,
        debug::plugin,
        ui::plugin,
        menu::plugin,
        hud::plugin,
        statuses::plugin,
        console::plugin,
        video::plugin,
        screens::plugin,
        emotes::plugin,
        texts::plugin,
        world_picture::plugin,
    ))
    .add_plugins(critters::plugin)
    .insert_resource(ClearColor(SKY))
    .add_systems(Startup, spawn_camera);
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

/// The nearest the player's camera draws, in blocks: near enough for the player's own arms, drawn small
/// in front of its eyes (`character::animation::first_person`). The depth is a float counted from the far
/// end: a nearer plane costs no precision far away.
pub(crate) const NEAR_PLANE: f32 = 0.04;

/// The player's camera. No light entity: the shading lights every surface by its face, its AO
/// and the voxel light alone (ADR 0044: no sun, no cast shadow); no tonemapping, so an albedo
/// reaches the screen as authored.
fn spawn_camera(mut commands: Commands<'_, '_>) {
    commands.spawn((
        Camera3d::default(),
        Projection::Perspective(PerspectiveProjection {
            near: NEAR_PLANE,
            near_clip_plane: Vec4::new(0.0, 0.0, -1.0, -NEAR_PLANE),
            ..default()
        }),
        bevy::render::view::Tonemapping::None,
        // Dithering is part of the tonemapping: without it Bevy warns that it does nothing.
        bevy::render::view::DebandDither::Disabled,
        shading::no_clusters::GRID,
        // Placed every frame by `camera::follow_target`.
        OrbitCamera::default(),
        // Its distances follow the view distance the server grants (`scene_light::fog`).
        DistanceFog {
            color: SKY,
            ..default()
        },
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bevy's `Camera3d` asks for dithering, which it warns about without tonemapping.
    #[test]
    fn the_camera_asks_for_no_dithering_without_tonemapping() {
        use bevy::render::view::{DebandDither, Tonemapping};
        let mut app = App::new();
        app.add_systems(Startup, spawn_camera).update();
        let world = app.world_mut();
        let mut cameras = world.query::<(&Tonemapping, &DebandDither)>();
        let (tonemapping, dither) = cameras.single(world).unwrap();
        assert_eq!(*tonemapping, Tonemapping::None);
        assert_eq!(*dither, DebandDither::Disabled);
        // Bevy cuts by the second of the two when they disagree.
        let mut projections = world.query::<&Projection>();
        let Projection::Perspective(perspective) = projections.single(world).unwrap() else {
            panic!("the player's camera is a perspective");
        };
        assert_eq!(perspective.near, NEAR_PLANE);
        assert_eq!(perspective.near_clip_plane.w, -NEAR_PLANE);
    }

    /// Bevy's own grid is thousands of cells, written whole each frame for lights we have none of.
    #[test]
    fn the_camera_asks_for_one_cell_of_lights() {
        use bevy::light::cluster::ClusterConfig;
        let mut app = App::new();
        app.add_systems(Startup, spawn_camera).update();
        let world = app.world_mut();
        let mut grids = world.query_filtered::<&ClusterConfig, With<Camera3d>>();
        assert!(matches!(grids.single(world), Ok(ClusterConfig::Single)));
    }

    /// A relative `content_dir` (`VOXEL_CONTENT_DIR=content`) roots the asset server where
    /// `std::fs` read the blocks, the working directory, not Bevy's base folder.
    #[test]
    fn a_relative_content_dir_roots_the_asset_server_in_the_working_directory() {
        let plugin = asset_plugin(Path::new("relative_content"));
        let expected = std::env::current_dir().unwrap().join("relative_content");
        assert_eq!(Path::new(&plugin.file_path), expected);
    }
}
