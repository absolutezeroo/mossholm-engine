//! The player's executable. Single player today: the windowed client on the main thread and
//! an integrated server on its own thread, linked in memory (ADR 0018). The dedicated server
//! (`game_server`) and the standalone network client (`game_client`) stay separate binaries.

mod contents;
mod folder;
mod integrated;
mod lan;
mod log_file;
mod solo;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context as _;
use bevy::log::{info, warn};
use game_content::{ContentError, blocks::PackChoice};
use game_server::log_writer;

fn main() -> anyhow::Result<()> {
    // Stop requests from the system (Ctrl+C, the console closed) from the very start: they
    // close the client app like the window does, then the integrated server saves the world
    // (Bevy's own Ctrl+C handler is off, `game_client::stop`). Windows sends no
    // logoff or shutdown event to a process with a window: the journal covers those.
    let stop = Arc::new(AtomicBool::new(false));
    let listening = game_server::signals::listen({
        let stop = Arc::clone(&stop);
        move || {
            stop.store(true, Ordering::Relaxed);
            // Wakes a sleeping window loop (bevy_winit registers itself there). Called once
            // only: a second call quits the process at once.
            bevy::app::TerminalCtrlCHandlerPlugin::gracefully_exit();
        }
    });
    // Then the folders an older game left under their old name, before anything opens a file in
    // them.
    let taken_over = game_client::settings::take_over_old_folders();
    // Then the log file, so that whatever stops the game from here is in it: a player who
    // started it by a double click has no console left to read. Dropped last, it waits for the
    // last lines.
    let log_file = game_client::settings::data_dir().map(|dir| log_file::start(&dir.join("logs")));
    // Its first line, whatever stops the game next: which build a player's log comes from.
    let version = game_content::program_version();
    log_writer::note(&format!("Mossholm {version}"));
    let result = listening
        .map_err(anyhow::Error::from)
        .and_then(|()| run(stop, log_file.as_ref(), &taken_over));
    if let Err(error) = &result {
        log_writer::note(&format!("the game stopped on an error: {error:#}"));
    }
    result
}

/// The game, from its configuration to its last window; `log_file` is `None` without a home
/// folder.
fn run(
    stop: Arc<AtomicBool>,
    log_file: Option<&std::io::Result<log_file::LogFile>>,
    taken_over: &game_client::settings::TakenOver,
) -> anyhow::Result<()> {
    // The server's configuration: defaults and `VOXEL_*` overrides, plus the file named by
    // `VOXEL_SERVER_CONFIG` if any (solo needs no file).
    let loaded = game_server::load_integrated(&game_server::process_env)?;
    let mut config = loaded.config;
    // The worlds are in the player's data folder (`%APPDATA%\mossholm\worlds` on
    // Windows), unless `server.ron` or `VOXEL_WORLDS_DIR` names another; the working
    // directory's `worlds/` without a home folder.
    let data_worlds = game_client::settings::data_dir().map(|dir| dir.join("worlds"));
    if let Some(dir) = &data_worlds {
        config.default_worlds_dir(dir.clone());
    }
    let worlds_dir = config.worlds_dir.value.clone();
    // The player's settings (`client.ron` in the user config folder, created if missing; a
    // faulty value resets itself with a warning). The connection variables are ignored: the
    // server is joined in memory.
    let client_settings =
        game_client::settings::load_integrated(&game_client::settings::process_env)?;
    // Read once, for both sides, from the server's `content_dir` (the client's models too).
    let content_dir = config.content_dir.value.clone();
    // The packs there are (ADR 0072): each world plays with its own, chosen in the New world form.
    // The game offered first is `game_pack` of the server configuration, else the only game pack:
    // it is loaded now, so that a mistake in its files stops the game before its window. With
    // several and no preference, each is loaded when a world needs it.
    let packs = game_server::installed_packs(&content_dir)?;
    let modes = game_server::installed_modes(&content_dir, &packs);
    let contents = contents::Contents::new(content_dir.clone());
    let game = match game_content::blocks::choose_game(&packs, config.requested_game_pack()) {
        Ok(game) => Some(game.id.clone()),
        Err(ContentError::SeveralGamePacks(_)) => None,
        Err(error) => {
            return Err(error)
                .with_context(|| format!("choosing the game pack of {}", content_dir.display()));
        }
    };
    let own = PackChoice {
        game: game.clone(),
        ..PackChoice::default()
    };
    let content = game.is_some().then(|| contents.of(&own)).transpose()?;
    // The client app first: it sets up logging for both apps (the server app has no
    // `LogPlugin`), and Bevy's task pools are process-wide, so its settings apply to both.
    let textures = game_client::content::load_block_textures(&content_dir)?;
    let player_characters = game_client::content::load_player_characters(&content_dir)?;
    let pack_options = game_client::settings::load_pack_options(&content_dir)?;
    let mut client = game_client::build_app(
        client_settings.settings,
        textures,
        player_characters,
        pack_options,
        &content_dir,
        game_client::stop::StopRequests::Flag(stop),
        log_writer::file_layer,
    );
    match log_file {
        Some(Ok(file)) => info!(path = %file.path.display(), "this run's log file"),
        // The game plays without it.
        Some(Err(error)) => warn!(%error, "no log file: the console alone has the log"),
        None => warn!("no log file: this user has no data folder"),
    }
    taken_over.log();
    client_settings.report.log();
    // What the packs' looks say that their blocks have not. A wrong block file stopped the game
    // above: there is no world without its blocks. A wrong look is a warning: the block is there
    // and is drawn, and this program also joins other people's servers, which one line of a pack
    // must not close to the player (ADR 0012, decision D11).
    if let Some(content) = &content
        && let Some(mut looks) = client
            .world_mut()
            .get_resource_mut::<game_client::LookFiles>()
    {
        looks.tell_own(&content.0, &content.1.pack);
    }
    for (pack, why) in contents::never_offered(&packs) {
        warn!("no world can have the pack `{pack}` of the content folder: {why}");
    }
    for warning in &loaded.warnings {
        warn!("{warning}");
    }
    info!("integrated server configuration:\n{config}");
    info!(worlds = %worlds_dir.display(), "single-player worlds folder");
    // The game opens on the title screen; Solo lists the worlds folder (`solo`), and Play starts
    // the server thread, which opens the world (a world another
    // game holds, or one created with other settings, brings the player back to the title
    // with the reason), generates, runs, saves and closes it (ADR 0018 amendment of
    // 2026-12-12).
    client
        .add_plugins((
            integrated::plugin,
            solo::plugin,
            folder::plugin,
            lan::client_plugin,
        ))
        .insert_resource(game_client::SoloAvailable)
        .insert_resource(contents::installed_games(&packs, &modes, game.as_deref()))
        .insert_resource(solo::SoloWorld {
            // The same layers again: defaults, `VOXEL_*`, the file named by
            // `VOXEL_SERVER_CONFIG` (their warnings were logged above), the data folder.
            config: Box::new(move || {
                let mut config = game_server::load_integrated(&game_server::process_env)?.config;
                if let Some(dir) = &data_worlds {
                    config.default_worlds_dir(dir.clone());
                }
                Ok(config)
            }),
            contents,
            worlds_dir,
        });
    let servers = client.world().resource::<integrated::ServerSlots>().clone();
    let failure = client
        .world()
        .resource::<game_client::RenderFailure>()
        .clone();
    // Returns when the window closes (or after an `AppExit`).
    let exit = client.run();
    // The server thread is joined by then (collected on leaving, or when the client app was
    // dropped); if a runner kept the app alive, this stops and joins it. Joined, it closed the
    // world. Its error first (a last save that failed): the title told the others.
    servers.finish()?;
    if let Some(reason) = failure.reason() {
        anyhow::bail!("{reason}");
    }
    anyhow::ensure!(exit.is_success(), "the client exited with {exit:?}");
    Ok(())
}
