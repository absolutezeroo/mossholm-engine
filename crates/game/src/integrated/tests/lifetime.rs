//! The server thread from its start to its end: joined, stopped at any moment, failing, and the
//! world locked for as long as it holds it.

use std::time::Duration;

use bevy::prelude::*;
use game_sim::{TICK_DURATION, VoxelWorld};
use lightyear::prelude::{Controlled, Predicted};

use super::{
    TempWorlds, TestSlot, finish, local_abilities, started, stop, take_server, update_until,
};
use crate::integrated::IntegratedServer;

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
        !app.world()
            .contains_resource::<crate::integrated::PendingConnection>()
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
        !app.world()
            .contains_resource::<crate::integrated::PendingConnection>()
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
