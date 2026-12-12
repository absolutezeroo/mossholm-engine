//! The player's executable. Single player today: the windowed client on the main thread and
//! an integrated server on its own thread, linked in memory (ADR 0018). The dedicated server
//! (`game_server`) and the standalone network client (`game_client`) stay separate binaries.

mod integrated;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bevy::log::{info, warn};

fn exit_at_title(
    notice: Option<bevy::prelude::Res<'_, game_client::MenuNotice>>,
    mut exit: bevy::prelude::MessageWriter<'_, bevy::prelude::AppExit>,
) {
    exit.write(if notice.is_some() {
        bevy::prelude::AppExit::error()
    } else {
        bevy::prelude::AppExit::Success
    });
}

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
    let content = game_server::load_core_pack(&content_dir)?;
    // The client app first: it sets up logging for both apps (the server app has no
    // `LogPlugin`), and Bevy's task pools are process-wide, so its settings apply to both.
    let textures = game_client::content::load_block_textures(&content_dir)?;
    let humanoid = game_client::content::load_humanoid(&content_dir)?;
    let mut client = game_client::build_app(
        client_settings.settings,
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
    // The server thread opens the world (a world another game holds, or one created with other
    // settings, brings the player back to the title with the reason), generates, runs, saves
    // and closes it (ADR 0018 amendment of 2026-12-12, step M0-3a).
    client.add_plugins(integrated::plugin);
    let server = integrated::start(&mut client, integrated::WorldSettings { config, content })?;
    // ponytail: no title screen before step M0-4: reaching the title (the world could not
    // start, the session ended) closes the game, with an error when there is a reason.
    client.add_systems(
        bevy::prelude::OnEnter(game_client::AppState::Title),
        exit_at_title,
    );
    // Returns when the window closes (or after an `AppExit`).
    let exit = client.run();
    // The server thread is joined by then (collected on leaving, or when the client app was
    // dropped); if a runner kept the app alive, this stops and joins it. Joined, it closed the
    // world. Its error (a world that could not open) first.
    server.finish()?;
    anyhow::ensure!(exit.is_success(), "the client exited with {exit:?}");
    Ok(())
}
