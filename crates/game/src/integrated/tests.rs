//! The `game` assembly without a window: a headless client app (the client's core plugin, as
//! in `game_client/src/net/tests.rs`) and the integrated server on its own thread, both in
//! real time.

mod host;
mod lan;
mod lifetime;
mod solo;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use game_client::ClientCorePlugin;
use game_sim::{MoveAbilities, TICK_DURATION};
use lightyear::prelude::{Controlled, Predicted};

use super::{IntegratedServer, ServerSlot, WorldSettings, start};

/// Generous: world generation runs unoptimized in test builds. Below nextest's kill (120 s,
/// `.config/nextest.toml`), so a test that waits in vain says why instead of being killed.
const DEADLINE: Duration = Duration::from_secs(90);

/// A fresh worlds folder under the system's temporary folder, removed when dropped (after the
/// server, which holds its lock: declare it first). One per test: `cargo test` runs them on
/// threads of one process.
struct TempWorlds(PathBuf);

impl TempWorlds {
    fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("voxel-integrated-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }
}

impl Drop for TempWorlds {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The repository's content, as every world of these tests plays with it.
fn shipped_content(
    config: &game_server::ServerConfig,
) -> (game_voxel::BlockRegistry, game_server::PackWorldgen) {
    let packs = game_content::PackChoice::default();
    game_server::load_content(&config.content_dir.value, &packs).unwrap()
}

fn started(worlds: &TempWorlds) -> App {
    // Loopback: a test machine may have no LAN.
    started_on(worlds, std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))
}

/// [`started`], on a world that allows cheats if it is created now (step D5-5a).
fn started_with_cheats(worlds: &TempWorlds) -> App {
    started_with(
        worlds,
        std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
        true,
    )
}

/// [`started`], opening to LAN on `lan_ip`.
fn started_on(worlds: &TempWorlds, lan_ip: std::net::IpAddr) -> App {
    started_with(worlds, lan_ip, false)
}

/// [`started_on`], a new world allowing cheats or not.
fn started_with(worlds: &TempWorlds, lan_ip: std::net::IpAddr, allow_cheats: bool) -> App {
    let worlds_dir = worlds.0.display().to_string();
    let env = |name: &str| match name {
        "VOXEL_SEED" => Some("7".to_owned()),
        "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
        "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
        _ => None,
    };
    let mut config = game_server::ServerConfig::from_env(&env).unwrap().config;
    config.allow_cheats.value = allow_cheats;
    let contents = crate::contents::Contents::new(config.content_dir.value.clone());
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            super::plugin,
            crate::lan::client_plugin,
        ))
        // In a session from the start, as `build_app` (step M0-1).
        .insert_state(game_client::AppState::Session)
        .init_resource::<Assets<Mesh>>();
    let settings = WorldSettings {
        config,
        contents,
        existing_only: false,
        lan_ip: Some(lan_ip),
        consent: None,
    };
    let slot = start(client.world_mut(), settings).unwrap();
    client.insert_resource(TestSlot(slot));
    client.finish();
    client.cleanup();
    client
}

/// The slot `main` keeps, kept by the test client.
#[derive(Resource)]
struct TestSlot(ServerSlot);

/// What `main` would get once the client app returned.
fn finish(client: &App) -> anyhow::Result<()> {
    client.world().resource::<TestSlot>().0.finish()
}

/// The server thread's handle, taken out of the client app (`None` once collected).
fn take_server(client: &mut App) -> Option<IntegratedServer> {
    let world = client.world_mut();
    let entity = world
        .query_filtered::<Entity, With<IntegratedServer>>()
        .iter(world)
        .next()?;
    world.entity_mut(entity).take::<IntegratedServer>()
}

/// Stops the server thread and waits for it, as `main` did before step M0-3b.
fn stop(client: &mut App) -> anyhow::Result<()> {
    take_server(client).map_or(Ok(()), IntegratedServer::stop)
}

/// Updates `client` once per tick until `done`, or panics after [`DEADLINE`] with the state
/// the client is in and the notice it would show (why its session ended, if it did).
fn update_until(client: &mut App, mut done: impl FnMut(&mut App) -> bool) {
    let deadline = Instant::now() + DEADLINE;
    while !done(client) {
        assert!(
            Instant::now() < deadline,
            "not reached after {DEADLINE:?}: {:?}, notice {:?}",
            client
                .world()
                .resource::<State<game_client::AppState>>()
                .get(),
            client
                .world()
                .get_resource::<game_client::MenuNotice>()
                .map(|notice| notice.0.as_str()),
        );
        client.update();
        std::thread::sleep(TICK_DURATION);
    }
}

/// The local player's replicated abilities, once it exists.
fn local_abilities(app: &mut App) -> Option<MoveAbilities> {
    app.world_mut()
        .query_filtered::<&MoveAbilities, (With<Controlled>, With<Predicted>)>()
        .iter(app.world())
        .next()
        .copied()
}
