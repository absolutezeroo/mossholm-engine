//! The player's executable. Single player today: the windowed client on the main thread and
//! an integrated server on its own thread, linked in memory (ADR 0018). The dedicated server
//! (`game_server`) and the standalone network client (`game_client`) stay separate binaries.

mod integrated;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::log::{info, warn};

fn main() -> anyhow::Result<()> {
    // Stop requests from the system (Ctrl+C, the console closed) from the very start: they
    // close the client app like the window does, then the integrated server saves the world
    // (step S4b-8; Bevy's own Ctrl+C handler is off, `game_client::stop`). Windows sends no
    // logoff or shutdown event to a process with a window: the journal covers those.
    let stop = Arc::new(AtomicBool::new(false));
    game_server::signals::listen({
        let stop = Arc::clone(&stop);
        move || {
            stop.store(true, Ordering::Relaxed);
            // Wakes a sleeping window loop (bevy_winit registers itself there). Called once
            // only: a second call quits the process at once.
            bevy::app::TerminalCtrlCHandlerPlugin::gracefully_exit();
        }
    })?;
    // The server's configuration: defaults and `VOXEL_*` overrides, plus the file named by
    // `VOXEL_SERVER_CONFIG` if any (solo needs no file).
    let loaded = game_server::load_integrated(&game_server::process_env)?;
    // ponytail: the worlds folder is `worlds/` in the working directory (the server's code
    // default). The client settings (step C5) put `client.ron` in the user config folder but
    // chose no data folder for worlds: once one is chosen, pass it here with
    // `config.default_worlds_dir(...)`, which keeps `server.ron` and `VOXEL_WORLDS_DIR` first.
    let config = loaded.config;
    // The player's settings (`client.ron` in the user config folder, created if missing; a
    // faulty value resets itself with a warning). The connection variables are ignored: the
    // server is joined in memory.
    let client_settings =
        game_client::settings::load_integrated(&game_client::settings::process_env)?;
    // Read once, for both sides, from the server's `content_dir` (the client's models too).
    let content_dir = config.content_dir.value.clone();
    let (content, worldgen) = game_server::load_core_pack(&content_dir)?;
    // The world first, before the window: a world another process holds, or one created with
    // other settings, stops the start here with every reason listed.
    let opened = game_server::open_world(&config, &content, &worldgen)?;
    // Then its database, still before the client app: the world's block ids come from its own
    // name table (ADR 0009), and the client must be built with the same registry as the
    // server. From here an error (`?`) still closes the database and unlocks the world.
    let store = game_server::open_world_database(&config, opened, &content)?;
    let registry = store.world.registry.clone();
    // The client app first: it sets up logging for both apps (the server app has no
    // `LogPlugin`), and Bevy's task pools are process-wide, so its settings apply to both.
    let textures = game_client::content::load_block_textures(&content_dir, &registry)?;
    let humanoid = game_client::content::load_humanoid(&content_dir)?;
    let mut client = game_client::build_app(
        client_settings.settings,
        registry,
        textures,
        humanoid,
        &content_dir,
        game_client::stop::StopRequests::Flag(stop),
    );
    client_settings.report.log();
    for warning in &loaded.warnings {
        warn!("{warning}");
    }
    info!("integrated server configuration:\n{config}");
    game_server::log_world(&store.world);
    let server = integrated::start(&mut client, integrated::WorldSettings { config, store })?;
    // Returns when the window closes (or after an `AppExit`).
    let exit = client.run();
    // The server thread, then the world's database and lock.
    server.stop()?;
    anyhow::ensure!(exit.is_success(), "the client exited with {exit:?}");
    Ok(())
}
