//! The `game` assembly without a window: a headless client app (the client's core plugin, as
//! in `game_client/src/net/tests.rs`) and the integrated server on its own thread, both in
//! real time.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use bevy::diagnostic::DiagnosticsStore;
use bevy::prelude::*;
use game_client::ClientCorePlugin;
use game_client::GrantedViewDistance;
use game_client::server_metrics::{self, LatestServerMetrics};
use game_client::settings::ViewDistance;
use game_sim::{FLY_SPEED_MAX, MoveAbilities, TICK_DURATION, VoxelWorld};
use lightyear::prelude::{Controlled, Predicted};

use super::{
    BiomeNames, IntegratedServer, ServerMetrics, ServerSlot, WorldSettings, metrics_sample, start,
};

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
    let content = game_server::load_content(&config.content_dir.value, None).unwrap();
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
        content,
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

#[test]
fn the_client_joins_the_integrated_server_and_stop_joins_its_thread() {
    let worlds = TempWorlds::new("join");
    let mut client = started(&worlds);
    let local_players = |app: &mut App| {
        app.world_mut()
            .query_filtered::<(), (With<Controlled>, With<Predicted>)>()
            .iter(app.world())
            .count()
    };
    update_until(&mut client, |app| {
        app.world()
            .resource::<VoxelWorld>()
            .chunk_positions()
            .count()
            > 0
            && local_players(app) == 1
    });
    stop(&mut client).unwrap();
}

/// A stall longer than netcode's 3 s timeout (a loaded machine, a dragged window, the computer
/// asleep) never costs a single player their session: the client stops updating for 4 s, so
/// neither side hears the other, then still plays. The server's timeout of the client is the one
/// that fires first without the fix; both come from the same connect token. Several of these
/// tests hung at random on a loaded machine before it (2026-12-22): the session had ended.
#[test]
fn a_stall_longer_than_the_network_timeout_keeps_the_session() {
    let worlds = TempWorlds::new("stall");
    let mut client = started(&worlds);
    update_until(&mut client, |app| local_abilities(app).is_some());
    std::thread::sleep(Duration::from_secs(4));
    // Enough frames for a disconnection to arrive and end the session.
    for _ in 0..60 {
        client.update();
        std::thread::sleep(TICK_DURATION);
    }
    assert_eq!(
        *client
            .world()
            .resource::<State<game_client::AppState>>()
            .get(),
        game_client::AppState::Session
    );
    assert!(local_abilities(&mut client).is_some());
    stop(&mut client).unwrap();
}

/// The local player's replicated abilities, once it exists.
fn local_abilities(app: &mut App) -> Option<MoveAbilities> {
    app.world_mut()
        .query_filtered::<&MoveAbilities, (With<Controlled>, With<Predicted>)>()
        .iter(app.world())
        .next()
        .copied()
}

/// ADR 0026: the integrated server's host is the owner, which holds `mossholm.fly` at every fly
/// speed level (amendment of 2026-12-09; step D5-5d, the roles decide), and the ability reaches
/// the client's predicted player, without `allow_flight`, in a world that allows cheats (step
/// D5-5a). Fails without the `insert_world_rules` call (a server that never read its world's
/// rules grants no cheat).
#[test]
fn the_host_player_may_fly() {
    let worlds = TempWorlds::new("fly");
    let mut client = started_with_cheats(&worlds);
    update_until(&mut client, |app| local_abilities(app).is_some());
    assert_eq!(
        local_abilities(&mut client),
        Some(MoveAbilities {
            fly: true,
            max_fly_speed: FLY_SPEED_MAX,
            // The owner holds every capability, `mossholm.noclip` included (step D5-8b).
            noclip: true,
        })
    );
    stop(&mut client).unwrap();
}

/// ADR 0014, amendment of 2026-12-10: with the default configuration, the integrated server
/// grants a view distance of 24 to a client asking for 24: its cap is the code ceiling, not
/// the default `streaming_radius` of 8. The answer is the radius its stream now uses
/// (`ChunkStream::apply_view_request`); that the stream follows it is tested in `game_server`
/// (`tests/connection/`) and `game_client` (`net/tests/streaming.rs`), without generating
/// a radius of 24 in a debug build here.
#[test]
fn the_integrated_server_grants_the_requested_view_distance() {
    let worlds = TempWorlds::new("view");
    let mut client = started(&worlds);
    client.insert_resource(ViewDistance::from_clamped(24));
    let granted = |app: &mut App| app.world().resource::<GrantedViewDistance>().0;
    update_until(&mut client, |app| granted(app).is_some());
    assert_eq!(granted(&mut client), Some(24));
    stop(&mut client).unwrap();
}

/// Step D4: the server thread publishes every tick's metrics, the client reads them into
/// `LatestServerMetrics` and the `server/...` diagnostics, and the connected player shows as
/// one client, with the name of the biome under its feet (the debug overlay's `Biome:` line).
#[test]
fn the_integrated_server_publishes_its_tick_metrics() {
    let worlds = TempWorlds::new("metrics");
    let mut client = started(&worlds);
    let latest = |app: &mut App| app.world().resource::<LatestServerMetrics>().0.clone();
    update_until(&mut client, |app| {
        latest(app).is_some_and(|m| m.clients == 1 && m.biome.is_some())
    });
    let sample = latest(&mut client).expect("published");
    assert!(sample.ticks >= 1);
    assert!(sample.slowest.total > Duration::ZERO);
    assert!(sample.chunks_loaded > 0, "the spawn area");
    let biome = sample.biome.expect("the host's biome");
    assert!(
        biome.contains(':'),
        "a biome's full name, as worldgen.ron writes it: {biome}"
    );
    let store = client.world().resource::<DiagnosticsStore>();
    assert!(
        store
            .get(&server_metrics::TICK_MS)
            .and_then(|d| d.value())
            .is_some()
    );
    stop(&mut client).unwrap();
}

#[test]
fn stop_during_world_generation_joins_the_thread() {
    let worlds = TempWorlds::new("stop");
    let mut client = started(&worlds);
    stop(&mut client).unwrap();
}

/// The world stays locked until the server stops and its database is closed (a second game on
/// the same world is refused), then a new start opens the same world: its seed, not the
/// configuration's, and its block table, unchanged.
#[test]
fn the_world_is_locked_while_the_server_runs_and_reopens_after() {
    let worlds = TempWorlds::new("relock");
    let mut client = started(&worlds);
    // The server thread opens the world (step M0-3a): it holds it once it reported its start.
    update_until(&mut client, |app| {
        !app.world().contains_resource::<super::PendingConnection>()
    });
    assert!(
        !client
            .world()
            .contains_resource::<game_client::MenuNotice>(),
        "the server failed to start"
    );
    let config = |seed: Option<&str>| {
        let worlds_dir = worlds.0.display().to_string();
        let seed = seed.map(str::to_owned);
        let env = move |name: &str| match name {
            "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
            "VOXEL_SEED" => seed.clone(),
            _ => None,
        };
        game_server::ServerConfig::from_env(&env).unwrap().config
    };
    let (registry, worldgen) =
        game_server::load_content(&config(None).content_dir.value, None).unwrap();
    let error = game_server::open_world(&config(None), &registry, &worldgen).unwrap_err();
    assert!(
        matches!(error, game_server::WorldFolderError::Locked { .. }),
        "{error:?}"
    );
    stop(&mut client).unwrap();
    let reopened = game_server::open_world(&config(None), &registry, &worldgen).unwrap();
    assert!(!reopened.created);
    assert_eq!(reopened.meta.seed, 7);
    let store = game_server::open_world_database(&config(None), reopened, &registry).unwrap();
    assert!(!store.world.report.created);
    assert!(store.world.report.new_blocks.is_empty());
    assert_eq!(store.world.report.content, game_server::ContentChange::Same);
    assert_eq!(store.world.registry, registry);
    drop(store.world);
    store.closer.close().unwrap();
    // Another seed asked for explicitly: refused, never a silent new world.
    let error = game_server::open_world(&config(Some("8")), &registry, &worldgen).unwrap_err();
    assert!(
        matches!(error, game_server::WorldFolderError::Refused { .. }),
        "{error:?}"
    );
}

/// The client app panicking drops the server without `stop`: the thread is still stopped and
/// joined before the world is closed (never a running server on an unlocked world, whose
/// database writes would be lost), then the world reopens.
#[test]
fn dropping_the_server_without_stop_joins_its_thread_before_closing_the_world() {
    let worlds = TempWorlds::new("drop");
    let mut client = started(&worlds);
    // `run_server` holds the other count (its stop flag) until the thread ends.
    let server = take_server(&mut client).unwrap();
    let stop = std::sync::Arc::clone(&server.slot.0.stop);
    drop(server);
    assert!(stop.load(std::sync::atomic::Ordering::Relaxed));
    // This test's clone and the slot `main` keeps: the thread's own clone went with it.
    assert_eq!(
        std::sync::Arc::strong_count(&stop),
        2,
        "server thread still running"
    );
    let worlds_dir = worlds.0.display().to_string();
    let env = |name: &str| (name == "VOXEL_WORLDS_DIR").then(|| worlds_dir.clone());
    let config = game_server::ServerConfig::from_env(&env).unwrap().config;
    let (registry, worldgen) = game_server::load_content(&config.content_dir.value, None).unwrap();
    let reopened = game_server::open_world(&config, &registry, &worldgen).unwrap();
    assert!(!reopened.created);
}

/// Holds the fly button of a local player whose last tick flew.
fn keep_flying(
    mut players: Query<
        '_,
        '_,
        (&game_sim::MoveState, &mut game_net::MoveActionState),
        With<game_net::LocalInputMarker>,
    >,
) {
    for (state, mut action) in &mut players {
        if state.flying() {
            action.0 = game_net::MoveAction(game_protocol::MoveInput {
                yaw: 0,
                buttons: game_protocol::MoveInput::FLY,
                fly_speed: 0,
                modes: 0,
            });
        }
    }
}

/// Step S4c-8, end to end with the real world database: the host flies up and the server
/// stops (its leave save records the flight); started again on the same world, its player
/// comes back where it was, still flying (restored by the server, replicated to the client's
/// predicted player), not on the ground.
#[test]
fn a_player_saved_flying_comes_back_flying() {
    use game_net::{LocalInputMarker, MoveAction, MoveActionState};
    use game_protocol::MoveInput;
    use game_sim::{MoveState, SimPos};

    let worlds = TempWorlds::new("fly-restore");
    let local = |app: &mut App| {
        app.world_mut()
            .query_filtered::<(&SimPos, &MoveState), (With<Controlled>, With<Predicted>)>()
            .iter(app.world())
            .next()
            .map(|(pos, state)| (pos.0, *state))
    };
    // The headless client has no camera, so it writes no input: hold one by hand.
    let hold = |app: &mut App, buttons: u8| {
        let world = app.world_mut();
        let mut inputs = world.query_filtered::<&mut MoveActionState, With<LocalInputMarker>>();
        for mut action in inputs.iter_mut(world) {
            action.0 = MoveAction(MoveInput {
                yaw: 0,
                buttons,
                fly_speed: 0,
                modes: 0,
            });
        }
    };

    let mut client = started_with_cheats(&worlds);
    update_until(&mut client, |app| local(app).is_some());
    let ground = local(&mut client).unwrap().0;
    // Fly up, then hover, a block above what is asked at the end, since the server may have saved
    // the player up to a block from where the client last saw it. Up again if the client comes
    // down: on a busy machine the server hears a part of the climb late, and corrects it.
    let high = ground.y + 7 * game_voxel::SUB_BLOCK_UNITS;
    let mut hovering = 0;
    update_until(&mut client, |app| {
        let up = local(app).is_some_and(|(pos, state)| state.flying() && pos.y > high);
        let climbing = if up { 0 } else { MoveInput::JUMP };
        hold(app, MoveInput::FLY | climbing);
        hovering = if up { hovering + 1 } else { 0 };
        hovering > 30
    });
    let (left_at, state) = local(&mut client).unwrap();
    assert!(state.flying());
    stop(&mut client).unwrap();
    drop(client);

    let mut client = started_with_cheats(&worlds);
    // As the game's own input does (`seed_fly_toggle`): a player that appears flying keeps asking
    // to fly from its first tick. Without it, a busy machine that simulates a tick before the
    // look below sees it fall. It never makes a player fly that was not restored so.
    client.add_systems(
        FixedPreUpdate,
        keep_flying
            .in_set(game_net::WriteMoveInput)
            .run_if(not(lightyear::prelude::is_in_rollback)),
    );
    update_until(&mut client, |app| local(app).is_some());
    let (back_at, state) = local(&mut client).unwrap();
    assert!(state.flying(), "restored flying");
    // Hovering, the height barely changed between the last tick seen and the save.
    assert!(
        (back_at.y - left_at.y).abs() < game_voxel::SUB_BLOCK_UNITS,
        "{back_at:?} against {left_at:?}"
    );
    assert!(
        back_at.y > ground.y + 6 * game_voxel::SUB_BLOCK_UNITS,
        "not on the ground"
    );
    stop(&mut client).unwrap();
}

/// Step M0-3a: the server thread opens the world, so a world another game holds no longer
/// stops the process before the window: the client goes back to the title with the reason
/// (`MenuNotice`) and never connects. Failed before (audit A75): the game, closed normally hours
/// later, still ended with that error and its exit code.
#[test]
fn a_world_another_game_holds_brings_the_client_back_to_the_title() {
    let worlds = TempWorlds::new("held");
    let worlds_dir = worlds.0.display().to_string();
    let env = |name: &str| (name == "VOXEL_WORLDS_DIR").then(|| worlds_dir.clone());
    let config = game_server::ServerConfig::from_env(&env).unwrap().config;
    let (registry, worldgen) = game_server::load_content(&config.content_dir.value, None).unwrap();
    let _held = game_server::open_world(&config, &registry, &worldgen).unwrap();

    let mut client = started(&worlds);
    update_until(&mut client, |app| {
        *app.world().resource::<State<game_client::AppState>>().get()
            == game_client::AppState::Title
    });
    let notice = client.world().resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("already open"), "{notice:?}");
    assert!(
        !client
            .world()
            .contains_resource::<game_client::ServerConnection>()
    );
    assert_eq!(clients(&mut client), 0, "never connected");
    // Collected on leaving, never joined by hand: told, it is no error of the game's.
    assert!(
        take_server(&mut client).is_none(),
        "the thread is collected"
    );
    finish(&client).unwrap();
}

/// The window closed on a world that cannot open: no title told it, so `main` ends with it.
#[test]
fn an_error_no_title_showed_is_the_games() {
    let worlds = TempWorlds::new("untold");
    let worlds_dir = worlds.0.display().to_string();
    let env = |name: &str| (name == "VOXEL_WORLDS_DIR").then(|| worlds_dir.clone());
    let config = game_server::ServerConfig::from_env(&env).unwrap().config;
    let (registry, worldgen) = game_server::load_content(&config.content_dir.value, None).unwrap();
    let _held = game_server::open_world(&config, &registry, &worldgen).unwrap();

    let client = started(&worlds);
    let slot = client.world().resource::<TestSlot>().0.clone();
    drop(client);
    let error = slot.finish().unwrap_err();
    assert!(format!("{error:#}").contains("already open"), "{error:#}");
}

/// The client entities (`connect` consumes `ServerConnection` when it spawns one).
fn clients(app: &mut App) -> usize {
    let world = app.world_mut();
    world
        .query_filtered::<(), With<lightyear::prelude::client::Client>>()
        .iter(world)
        .count()
}

/// Step M0-3a: a failure once the world is locked (here its database is unreadable) still
/// closes and unlocks it: the client goes back to the title with the reason, and the world
/// opens again.
#[test]
fn a_damaged_world_database_brings_the_client_back_and_unlocks_the_world() {
    let worlds = TempWorlds::new("damaged");
    // A world created by a first run, then its database replaced by garbage.
    let mut client = started(&worlds);
    update_until(&mut client, |app| {
        !app.world().contains_resource::<super::PendingConnection>()
    });
    stop(&mut client).unwrap();
    let folder = worlds.0.join("default");
    for stale in ["world.sqlite-wal", "world.sqlite-shm"] {
        let _ = std::fs::remove_file(folder.join(stale));
    }
    std::fs::write(folder.join("world.sqlite"), [0x5a_u8; 4096]).unwrap();

    let mut client = started(&worlds);
    update_until(&mut client, |app| {
        *app.world().resource::<State<game_client::AppState>>().get()
            == game_client::AppState::Title
    });
    assert!(
        client
            .world()
            .contains_resource::<game_client::MenuNotice>()
    );
    assert_eq!(clients(&mut client), 0, "never connected");
    assert!(
        take_server(&mut client).is_none(),
        "the thread is collected"
    );
    finish(&client).unwrap();
    // Unlocked: the folder opens again (its seed and settings unchanged).
    let worlds_dir = worlds.0.display().to_string();
    let env = |name: &str| match name {
        "VOXEL_SEED" => Some("7".to_owned()),
        "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
        _ => None,
    };
    let config = game_server::ServerConfig::from_env(&env).unwrap().config;
    let (registry, worldgen) = game_server::load_content(&config.content_dir.value, None).unwrap();
    game_server::open_world(&config, &registry, &worldgen).unwrap();
}

/// Step M0-3b: leaving the session stops the integrated server at runtime. The client waits
/// in `Leaving` while the thread saves and closes the world, polling it (the frames go on:
/// a blocking join would collect it in the frame that entered `Leaving`), then reaches the
/// title with no notice; the world is closed and unlocked.
#[test]
fn leaving_the_session_stops_the_server_without_blocking_and_unlocks_the_world() {
    let worlds = TempWorlds::new("leave");
    let mut client = started(&worlds);
    update_until(&mut client, |app| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    });
    assert!(
        client
            .world()
            .contains_resource::<game_client::LocalWorld>(),
        "the pause menu saves and quits"
    );
    client.world_mut().trigger(game_client::LeaveSession);
    let state = |app: &App| *app.world().resource::<State<game_client::AppState>>().get();
    let mut polled_while_saving = false;
    update_until(&mut client, |app| {
        if state(app) == game_client::AppState::Leaving {
            let world = app.world_mut();
            polled_while_saving |= world
                .query_filtered::<(), With<IntegratedServer>>()
                .iter(world)
                .next()
                .is_some();
        }
        state(app) == game_client::AppState::Title
    });
    assert!(polled_while_saving, "the thread was joined, not polled");
    assert!(
        take_server(&mut client).is_none(),
        "the thread is collected"
    );
    assert!(
        !client
            .world()
            .contains_resource::<game_client::LocalWorld>(),
        "removed with the session"
    );
    assert!(
        !client
            .world()
            .contains_resource::<game_client::MenuNotice>()
    );
    finish(&client).unwrap();
    let worlds_dir = worlds.0.display().to_string();
    let env = |name: &str| match name {
        "VOXEL_SEED" => Some("7".to_owned()),
        "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
        _ => None,
    };
    let config = game_server::ServerConfig::from_env(&env).unwrap().config;
    let (registry, worldgen) = game_server::load_content(&config.content_dir.value, None).unwrap();
    game_server::open_world(&config, &registry, &worldgen).unwrap();
}

/// The world under `worlds` opens: it is closed and unlocked.
fn reopens(worlds: &TempWorlds) {
    let worlds_dir = worlds.0.display().to_string();
    let env = |name: &str| match name {
        "VOXEL_SEED" => Some("7".to_owned()),
        "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
        _ => None,
    };
    let config = game_server::ServerConfig::from_env(&env).unwrap().config;
    let (registry, worldgen) = game_server::load_content(&config.content_dir.value, None).unwrap();
    game_server::open_world(&config, &registry, &worldgen).unwrap();
}

fn reaches_title(client: &mut App) {
    update_until(client, |app| {
        *app.world().resource::<State<game_client::AppState>>().get()
            == game_client::AppState::Title
    });
    assert!(take_server(client).is_none(), "the thread is collected");
}

/// Step M0-3b: a session left while the server still opens and generates its world stops it
/// through the real path (`stop_servers`, then `collect_servers`): the title is reached once
/// the world is saved and closed, without a notice, and the client never connects.
#[test]
fn leaving_before_the_server_started_stops_it_and_unlocks_the_world() {
    let worlds = TempWorlds::new("early");
    let mut client = started(&worlds);
    client.world_mut().trigger(game_client::LeaveSession);
    reaches_title(&mut client);
    assert!(
        !client
            .world()
            .contains_resource::<game_client::MenuNotice>()
    );
    assert_eq!(clients(&mut client), 0, "never connected");
    finish(&client).unwrap();
    reopens(&worlds);
}

/// Step M0-3b: a server thread that ends during the session (here it stops by itself) ends
/// the session with a notice, never silently (ADR 0028), and nothing waits for it.
#[test]
fn a_server_ending_during_the_session_ends_it_with_a_notice() {
    let worlds = TempWorlds::new("ended");
    let mut client = started(&worlds);
    update_until(&mut client, |app| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    });
    client.world().resource::<TestSlot>().0.request_stop();
    reaches_title(&mut client);
    // The server's disconnection reaches the client before its thread ends: that is the
    // notice (the first reason wins).
    let notice = client.world().resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("disconnected"), "{notice:?}");
    finish(&client).unwrap();
    reopens(&worlds);
}

/// Steps M0-4 and M0-6, the whole loop the menus drive, through the Solo adapter: an empty
/// folder lists no world, Create makes one that lists with its display name, Play starts it
/// and plays, leaving saves it
/// and returns to the title, Play again plays the same world (reopened: it was closed and
/// unlocked), and Delete removes it from the disk and the list. The screens' buttons only
/// trigger these `SoloRequest`s.
#[test]
fn the_solo_adapter_lists_plays_twice_and_deletes_a_world() {
    let worlds = TempWorlds::new("title");
    let worlds_dir = worlds.0.display().to_string();
    let content = game_server::load_content(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
        None,
    )
    .unwrap();
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            super::plugin,
            crate::solo::plugin,
        ))
        .init_resource::<Assets<Mesh>>()
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(crate::solo::SoloWorld {
            config: Box::new(move || {
                let env = |name: &str| match name {
                    "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
                    "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
                    _ => None,
                };
                Ok(game_server::ServerConfig::from_env(&env)?.config)
            }),
            content,
            worlds_dir: worlds.0.clone(),
        });
    client.finish();
    client.cleanup();
    let state = |app: &App| *app.world().resource::<State<game_client::AppState>>().get();
    let in_game = |app: &mut App| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    };
    let listed = |app: &mut App| {
        let list = app.world().resource::<game_client::WorldList>();
        (list.loaded && !list.busy).then(|| list.worlds.clone())
    };
    client.update();
    assert_eq!(state(&client), game_client::AppState::Title);
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| listed(app).is_some());
    assert!(listed(&mut client).unwrap().is_empty());
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Create {
            name: "Mon Monde".to_owned(),
            seed: Some(7),
            allow_cheats: false,
        });
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| !worlds.is_empty())
    });
    let worlds_listed = listed(&mut client).unwrap();
    let id = worlds_listed[0].id.clone();
    assert_eq!(id, "mon-monde");
    assert_eq!(worlds_listed.len(), 1);
    assert_eq!(worlds_listed[0].name, "Mon Monde");
    assert_eq!(worlds_listed[0].status, game_client::WorldStatus::Ready);

    for round in 0..2 {
        client
            .world_mut()
            .trigger(game_client::SoloRequest::Play(id.clone()));
        update_until(&mut client, in_game);
        client.world_mut().trigger(game_client::LeaveSession);
        update_until(&mut client, |app| {
            state(app) == game_client::AppState::Title
        });
        assert!(
            !client
                .world()
                .contains_resource::<game_client::MenuNotice>(),
            "round {round}"
        );
        assert!(take_server(&mut client).is_none(), "round {round}");
    }
    client
        .world()
        .resource::<super::ServerSlots>()
        .finish()
        .unwrap();

    client
        .world_mut()
        .trigger(game_client::SoloRequest::Delete(id.clone()));
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| worlds.is_empty())
    });
    assert!(
        client
            .world()
            .resource::<game_client::WorldList>()
            .error
            .is_none()
    );
    assert!(!worlds.0.join(&id).exists());
}

/// A client with the Solo adapter over `worlds`, its menu screens' state added (the menus
/// themselves are windowed), on the Solo screen; `config` fails when `failing`.
fn solo_client(worlds: &TempWorlds, failing: bool) -> App {
    let worlds_dir = worlds.0.display().to_string();
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            super::plugin,
            crate::solo::plugin,
            crate::lan::client_plugin,
        ))
        .add_sub_state::<game_client::MenuScreen>()
        .init_resource::<Assets<Mesh>>()
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(crate::solo::SoloWorld {
            config: Box::new(move || {
                anyhow::ensure!(!failing, "the server configuration is broken");
                let env = |name: &str| match name {
                    "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
                    "VOXEL_WORLDS_DIR" => Some(worlds_dir.clone()),
                    _ => None,
                };
                Ok(game_server::ServerConfig::from_env(&env)?.config)
            }),
            content: game_server::load_content(
                std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
                None,
            )
            .unwrap(),
            worlds_dir: worlds.0.clone(),
        });
    client.finish();
    client.cleanup();
    client.update();
    client
        .world_mut()
        .resource_mut::<NextState<game_client::MenuScreen>>()
        .set(game_client::MenuScreen::Solo);
    client.update();
    client
}

fn on_main_screen_with_a_notice(app: &mut App) -> bool {
    app.world()
        .get_resource::<State<game_client::MenuScreen>>()
        .is_some_and(|screen| *screen.get() == game_client::MenuScreen::Main)
        && app.world().contains_resource::<game_client::MenuNotice>()
}

/// Review of M0-6: a Play of a world deleted since the list was shown is refused and makes
/// nothing (it was made again, empty, before), and the player is back on the main screen
/// with the reason (it stayed on a greyed-out list before, its reason unseen).
#[test]
fn playing_a_deleted_world_creates_nothing_and_shows_why() {
    let worlds = TempWorlds::new("gone");
    let mut client = solo_client(&worlds, false);
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Play("gone".to_owned()));
    update_until(&mut client, on_main_screen_with_a_notice);
    let notice = client.world().resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("no world"), "{notice:?}");
    assert!(!worlds.0.join("gone").exists(), "nothing made again");
}

/// Plays a world that does not exist, and waits until its server thread has failed.
fn play_until_the_thread_failed(world: &mut World) {
    let solo = world.resource::<crate::solo::SoloWorld>();
    let (config, content) = ((solo.config)(), solo.content.clone());
    super::play(world, config, content, None);
    let slots = world.resource::<super::ServerSlots>().clone();
    let deadline = Instant::now() + DEADLINE;
    while !slots.0.lock().unwrap().iter().all(ServerSlot::is_finished) {
        assert!(Instant::now() < deadline, "the thread did not fail");
        std::thread::yield_now();
    }
}

/// Failed before: a server that failed within the frame of Play took the title to `Leaving`
/// without a session. Nothing its start had inserted was forgotten, and a game joined next on
/// the network offered to open that world to LAN and to save it.
#[test]
fn a_server_failing_in_the_frame_of_play_leaves_nothing_behind() {
    let worlds = TempWorlds::new("atonce");
    let mut client = solo_client(&worlds, false);
    client.add_systems(
        Update,
        play_until_the_thread_failed
            .run_if(run_once)
            .before(super::connect_when_started),
    );
    update_until(&mut client, on_main_screen_with_a_notice);
    let world = client.world();
    let notice = world.resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("no world"), "{notice:?}");
    assert!(!world.contains_resource::<game_client::LocalWorld>());
    assert!(!world.contains_resource::<crate::lan::LanClient>());
    assert!(!world.contains_resource::<super::PendingConnection>());
}

#[test]
fn a_play_failing_before_its_thread_shows_why_on_the_main_screen() {
    let worlds = TempWorlds::new("brokencfg");
    let mut client = solo_client(&worlds, true);
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Play("any".to_owned()));
    update_until(&mut client, on_main_screen_with_a_notice);
    let notice = client.world().resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("broken"), "{notice:?}");
    assert_eq!(
        *client
            .world()
            .resource::<State<game_client::AppState>>()
            .get(),
        game_client::AppState::Title
    );
}

/// Step LAN-1: in game, "Open to LAN" makes the server thread open its started netcode server
/// to UDP (on loopback here: a test machine may have no LAN), the client shows the address,
/// the port is really bound, and the status is closed again once the session ends.
#[test]
fn open_to_lan_binds_the_servers_udp_port_and_closes_with_the_session() {
    let worlds = TempWorlds::new("lan");
    let mut client = started(&worlds);
    update_until(&mut client, |app| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    });
    client.world_mut().trigger(game_client::OpenLan);
    assert_eq!(
        *client.world().resource::<game_client::LanStatus>(),
        game_client::LanStatus::Opening
    );
    update_until(&mut client, |app| {
        matches!(
            *app.world().resource::<game_client::LanStatus>(),
            game_client::LanStatus::Open { .. }
        )
    });
    let game_client::LanStatus::Open { address, code } =
        client.world().resource::<game_client::LanStatus>().clone()
    else {
        unreachable!()
    };
    assert!(address.ip().is_loopback());
    assert!(code <= game_protocol::MAX_ACCESS_CODE);
    assert!(
        std::net::UdpSocket::bind(address).is_err(),
        "the server holds UDP {address}"
    );
    assert!(
        std::net::TcpListener::bind(address).is_err(),
        "the token service holds TCP {address}"
    );
    // Asked again: nothing more (already open).
    client.world_mut().trigger(game_client::OpenLan);
    client.world_mut().trigger(game_client::LeaveSession);
    update_until(&mut client, |app| {
        *app.world().resource::<State<game_client::AppState>>().get()
            == game_client::AppState::Title
    });
    assert_eq!(
        *client.world().resource::<game_client::LanStatus>(),
        game_client::LanStatus::Closed
    );
    finish(&client).unwrap();
    // The world closed: both ports are free again (the token service stopped with it).
    assert!(std::net::UdpSocket::bind(address).is_ok());
    assert!(std::net::TcpListener::bind(address).is_ok());
}

/// Asks the host's token service at `address` for a token, as a guest typing `code` does.
fn invitation(
    address: std::net::SocketAddr,
    code: u32,
    device: [u8; 16],
) -> game_protocol::TokenReply {
    use std::io::{Read, Write};

    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let request = game_protocol::encode_request(&game_protocol::TokenRequest::new(
        code,
        game_protocol::DeviceId(device),
    ))
    .unwrap();
    let mut frame = u16::try_from(request.len()).unwrap().to_be_bytes().to_vec();
    frame.extend_from_slice(&request);
    stream.write_all(&frame).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    game_protocol::decode_reply(reply.get(2..).unwrap()).unwrap()
}

/// Steps LAN-1 and LAN-2: once the world is open to LAN, a guest asks the host's token service
/// with the code the host shows, gets a token (a wrong code gets none) and joins the
/// integrated server over UDP next to the host: the netcode server serves both transports,
/// `LanGate` lets the guest through and the server resolves it as the device it asked for.
/// Fails without the gate's opening, without the token service, or with a token the session's
/// key did not sign.
#[test]
fn a_guest_joins_over_udp_once_the_world_is_open_to_lan() {
    use lightyear::prelude::Authentication;

    let worlds = TempWorlds::new("guest");
    let mut host = started(&worlds);
    let in_game = |app: &mut App| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    };
    update_until(&mut host, in_game);
    host.world_mut().trigger(game_client::OpenLan);
    update_until(&mut host, |app| {
        matches!(
            *app.world().resource::<game_client::LanStatus>(),
            game_client::LanStatus::Open { .. }
        )
    });
    let game_client::LanStatus::Open { address, code } =
        host.world().resource::<game_client::LanStatus>().clone()
    else {
        unreachable!()
    };
    let wrong = (code + 1) % (game_protocol::MAX_ACCESS_CODE + 1);
    assert_eq!(
        invitation(address, wrong, [5; 16]),
        game_protocol::TokenReply::Refused(game_protocol::TokenRefusal::WrongCode)
    );
    let game_protocol::TokenReply::Token(token) = invitation(address, code, [5; 16]) else {
        panic!("the right code gets no token");
    };
    let token = lightyear::netcode::ConnectToken::try_from_bytes(token.as_bytes()).unwrap();
    // A guest app connecting with `token`.
    let guest_app = |token| {
        let mut guest = App::new();
        guest
            .add_plugins((MinimalPlugins, ClientCorePlugin))
            .insert_state(game_client::AppState::Session)
            .init_resource::<Assets<Mesh>>()
            .insert_resource(game_client::ServerConnection {
                auth: Authentication::Token(token),
                transport: game_client::Transport::Udp(address),
            });
        guest.finish();
        guest.cleanup();
        guest
    };
    let token_for = |device: [u8; 16]| {
        let game_protocol::TokenReply::Token(token) = invitation(address, code, device) else {
            panic!("the right code gets no token");
        };
        lightyear::netcode::ConnectToken::try_from_bytes(token.as_bytes()).unwrap()
    };
    let mut guest = guest_app(token);
    let local_players = |app: &mut App| {
        app.world_mut()
            .query_filtered::<(), (With<Controlled>, With<Predicted>)>()
            .iter(app.world())
            .count()
    };
    let deadline = Instant::now() + DEADLINE;
    while local_players(&mut guest) == 0 {
        assert!(Instant::now() < deadline, "the guest never played");
        host.update();
        guest.update();
        std::thread::sleep(TICK_DURATION);
    }
    update_until(&mut host, |app| {
        app.world()
            .resource::<LatestServerMetrics>()
            .0
            .as_ref()
            .is_some_and(|sample| sample.clients == 2)
    });

    // The server knows guests by their device (`LanIdentities`): a second token for the same
    // device, under another client id, gets no second player (that device is online); another
    // device plays. As development clients, both would have played.
    let mut same_device = guest_app(token_for([5; 16]));
    let mut other_device = guest_app(token_for([6; 16]));
    let deadline = Instant::now() + DEADLINE;
    while local_players(&mut other_device) == 0 {
        assert!(Instant::now() < deadline, "another device never played");
        for app in [&mut host, &mut guest, &mut same_device, &mut other_device] {
            app.update();
        }
        std::thread::sleep(TICK_DURATION);
    }
    for _ in 0..30 {
        for app in [&mut host, &mut guest, &mut same_device, &mut other_device] {
            app.update();
        }
        std::thread::sleep(TICK_DURATION);
    }
    assert_eq!(local_players(&mut same_device), 0, "one player per device");
    finish(&host).unwrap();
}

/// Step LAN-3, end to end on a real network (ignored: it needs one; run with `cargo nextest
/// run -p game --run-ignored only announced`): a world opened to LAN on this machine's LAN
/// address is heard by a guest's discovery listener under its display name, at the port its
/// pause menu shows.
#[test]
#[ignore = "needs a local network"]
fn a_world_open_to_lan_is_announced_and_heard_by_guests() {
    let lan_ip = game_server::lan::lan_ip().unwrap();
    let worlds = TempWorlds::new("announced");
    let mut host = started_on(&worlds, lan_ip);
    update_until(&mut host, |app| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    });
    let mut guest = game_client::LanWorlds::listen(game_protocol::DISCOVERY_PORT);
    assert_eq!(guest.error, None);
    host.world_mut().trigger(game_client::OpenLan);
    update_until(&mut host, |app| {
        matches!(
            *app.world().resource::<game_client::LanStatus>(),
            game_client::LanStatus::Open { .. }
        )
    });
    let game_client::LanStatus::Open { address, .. } =
        host.world().resource::<game_client::LanStatus>().clone()
    else {
        unreachable!()
    };
    let started = Instant::now();
    let heard = loop {
        assert!(started.elapsed() < Duration::from_secs(5), "never heard");
        guest.poll(started.elapsed(), Duration::from_secs(60));
        if let Some((_, world)) = guest.worlds().find(|(heard, _)| **heard == address) {
            break world.name.clone();
        }
        host.update();
        std::thread::sleep(TICK_DURATION);
    };
    // The default world's display name is its folder's.
    assert_eq!(heard.as_deref(), Some("default"));
    finish(&host).unwrap();
}

/// Step D5-5a (ADR 0031): in a world created without cheats the host does not fly, although
/// it is the owner (`mossholm.fly` is a cheat, removed from everyone's rights there, step D5-5d).
#[test]
fn the_host_of_a_world_without_cheats_may_not_fly() {
    let worlds = TempWorlds::new("no-cheats");
    let mut client = started(&worlds);
    update_until(&mut client, |app| local_abilities(app).is_some());
    assert_eq!(local_abilities(&mut client), Some(MoveAbilities::default()));
    stop(&mut client).unwrap();
}

/// The shipped content folder copied under `dir` (the server's files only: the engine pack's
/// `pack.ron` and `blocks/`, the game pack's `pack.ron`, `worldgen.ron`, `blocks/` and
/// `block_tags/`), plus a
/// block `mossholm_survival:zzz` of a pack the next start lacks.
fn content_with_an_extra_block(dir: &std::path::Path) -> std::path::PathBuf {
    let shipped = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let content = dir.join("content");
    let copy_pack = |id: &str, files: &[&str]| {
        let (from, to) = (shipped.join(id), content.join(id));
        for file in files {
            std::fs::create_dir_all(&to).unwrap();
            std::fs::copy(from.join(file), to.join(file)).unwrap();
        }
        // Its definition folders (`block_tags/`: ADR 0040), those it has.
        for folder in ["blocks", "block_tags"] {
            let Ok(entries) = std::fs::read_dir(from.join(folder)) else {
                continue;
            };
            std::fs::create_dir_all(to.join(folder)).unwrap();
            for entry in entries {
                let entry = entry.unwrap();
                std::fs::copy(entry.path(), to.join(folder).join(entry.file_name())).unwrap();
            }
        }
        to
    };
    copy_pack(game_content::ENGINE_PACK_ID, &["pack.ron"]);
    // The game pack (`game_content`'s test support is not a dependency here).
    let game = copy_pack("mossholm_survival", &["pack.ron", "worldgen.ron"]);
    std::fs::write(game.join("blocks").join("zzz.ron"), "(color: (1, 2, 3))").unwrap();
    content
}

/// ADR 0037 through the Solo adapter: a world played with a block its pack no longer has is
/// listed as missing content, with the server's token; a plain Play is refused with the
/// reason on the title and nothing written; Play with the panel's token backs the world up,
/// removes the block and plays; the world is then listed as ready.
#[test]
fn a_world_missing_content_plays_only_with_the_panels_token() {
    let worlds = TempWorlds::new("missing");
    std::fs::create_dir_all(&worlds.0).unwrap();
    let extra = content_with_an_extra_block(&worlds.0);
    let with_extra = game_server::load_content(&extra, None).unwrap();
    let core = game_server::load_content(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
        None,
    )
    .unwrap();
    let worlds_dir = worlds.0.join("worlds");
    let solo = |content| {
        let dir = worlds_dir.display().to_string();
        crate::solo::SoloWorld {
            config: Box::new(move || {
                let env = |name: &str| match name {
                    "VOXEL_SPAWN_PREGEN_RADIUS" => Some("1".to_owned()),
                    "VOXEL_WORLDS_DIR" => Some(dir.clone()),
                    _ => None,
                };
                Ok(game_server::ServerConfig::from_env(&env)?.config)
            }),
            content,
            worlds_dir: worlds_dir.clone(),
        }
    };
    let mut client = App::new();
    client
        .add_plugins((
            MinimalPlugins,
            ClientCorePlugin,
            super::plugin,
            crate::solo::plugin,
        ))
        .init_resource::<Assets<Mesh>>()
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(solo(with_extra));
    client.finish();
    client.cleanup();
    let state = |app: &App| *app.world().resource::<State<game_client::AppState>>().get();
    let in_game = |app: &mut App| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    };
    let listed = |app: &mut App| {
        let list = app.world().resource::<game_client::WorldList>();
        (list.loaded && !list.busy).then(|| list.worlds.clone())
    };
    let play_and_leave = |client: &mut App, request: game_client::SoloRequest| {
        client.world_mut().trigger(request);
        update_until(client, in_game);
        client.world_mut().trigger(game_client::LeaveSession);
        update_until(client, |app| state(app) == game_client::AppState::Title);
        assert!(take_server(client).is_none());
    };
    client.update();
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Create {
            name: "Modded".to_owned(),
            seed: Some(3),
            allow_cheats: false,
        });
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| !worlds.is_empty())
    });
    play_and_leave(
        &mut client,
        game_client::SoloRequest::Play("modded".to_owned()),
    );

    // The pack lost: listed as missing content.
    client.insert_resource(solo(core));
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| {
            matches!(
                worlds[0].status,
                game_client::WorldStatus::MissingContent(_)
            )
        })
    });
    let game_client::WorldStatus::MissingContent(missing) =
        listed(&mut client).unwrap()[0].status.clone()
    else {
        unreachable!()
    };
    assert_eq!(missing.blocks, ["mossholm_survival:zzz"]);
    let database = worlds_dir.join("modded").join("world.sqlite");
    let before = std::fs::read(&database).unwrap();

    // A plain Play: refused, the reason on the title, nothing written.
    client
        .world_mut()
        .remove_resource::<game_client::MenuNotice>();
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Play("modded".to_owned()));
    update_until(&mut client, |app| {
        state(app) == game_client::AppState::Title
            && app.world().contains_resource::<game_client::MenuNotice>()
    });
    let notice = client.world().resource::<game_client::MenuNotice>();
    assert!(notice.0.contains("mossholm_survival:zzz"), "{notice:?}");
    update_until(&mut client, |app| take_server(app).is_none());
    assert_eq!(std::fs::read(&database).unwrap(), before, "nothing written");
    assert!(!worlds_dir.join("modded").join("backups").exists());

    // With the panel's token: backed up, removed, played.
    play_and_leave(
        &mut client,
        game_client::SoloRequest::PlayRemovingMissing {
            id: "modded".to_owned(),
            token: missing.token.clone(),
        },
    );
    assert_eq!(
        std::fs::read_dir(worlds_dir.join("modded").join("backups"))
            .unwrap()
            .count(),
        1
    );
    client
        .world_mut()
        .trigger(game_client::SoloRequest::Refresh);
    update_until(&mut client, |app| {
        listed(app).is_some_and(|worlds| worlds[0].status == game_client::WorldStatus::Ready)
    });
    // The plain Play's refusal was told on the title: the game itself ends well.
    client
        .world()
        .resource::<super::ServerSlots>()
        .finish()
        .unwrap();
}

/// The debug overlay names the biomes the server gives by index, a cave's in its own table.
#[test]
fn the_hosts_biomes_are_named_from_the_worlds_settings() {
    let names = BiomeNames {
        surface: vec!["ns:a".to_owned(), "ns:b".to_owned()],
        caves: vec!["ns:c".to_owned()],
    };
    let sample = |surface, cave| {
        let mut metrics = ServerMetrics::default();
        (metrics.host_biomes.surface, metrics.host_biomes.cave) = (surface, cave);
        let sample = metrics_sample(&metrics, &names);
        (sample.biome, sample.cave_biome)
    };
    let name = |name: &str| Some(name.to_owned());
    assert_eq!(sample(Some(1), Some(0)), (name("ns:b"), name("ns:c")));
    assert_eq!(sample(Some(0), None), (name("ns:a"), None));
    assert_eq!(sample(None, Some(9)), (None, None));
}
