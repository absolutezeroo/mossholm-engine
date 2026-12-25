//! Standalone network client: opens on the title (Multiplayer: a server's address, then Join);
//! with `connect_addr` set (the player's `client.ron` or `VOXEL_CONNECT_ADDR`) it joins that
//! server at once, as the development loop expects (step M0-9). Single player with an
//! integrated server is the `game` binary (ADR 0018).
//!
//! `game_client --print-config-template` writes the default `client.ron` to stdout and exits
//! (`cargo xtask config-template` uses it).

use std::io::Write as _;

use game_client::settings::{self, ClientSettings};
use game_client::{ServerConnection, ServerTarget, Transport, authentication, content};
use game_content::config::ConfigOrigin;

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--print-config-template") => {
            std::io::stdout().write_all(ClientSettings::template()?.as_bytes())?;
            return Ok(());
        }
        Some(other) => anyhow::bail!("unknown argument `{other}` (only --print-config-template)"),
    }

    // Before opening a window: an invalid environment variable, or an address set to join at
    // once by a build that cannot authenticate, stops here (a faulty `client.ron` value only
    // resets itself, with a warning logged below).
    let taken_over = settings::take_over_old_folders();
    let loaded = settings::load_standalone(&settings::process_env)?;
    let settings = loaded.settings;
    let auto_join = if settings.connect_addr.origin == ConfigOrigin::Default {
        None
    } else {
        let target = ServerTarget::new(
            settings.connect_addr.value,
            settings.client_id.as_ref().map(|id| id.value),
        );
        Some((authentication(&target)?, target.server))
    };
    let content_dir = settings.content_dir.value.clone();
    // No registry: the server's arrives with the pre-game handshake (step N8-6).
    let textures = content::load_block_textures(&content_dir)?;
    let player_characters = content::load_player_characters(&content_dir)?;
    let pack_options = content::load_pack_options(&content_dir)?;
    // Nothing to save on this side: Bevy's own Ctrl+C handler is enough.
    let mut app = game_client::build_app(
        settings,
        textures,
        player_characters,
        pack_options,
        &content_dir,
        game_client::stop::StopRequests::Bevy,
        |_| None,
    );
    // Logging is up once the app is built.
    bevy::log::info!("Mossholm client {}", game_content::program_version());
    taken_over.log();
    loaded.report.log();
    if let Some((auth, server)) = auto_join {
        // Straight into a session with the configured server.
        bevy::state::app::AppExtStates::insert_state(&mut app, game_client::AppState::Session)
            .insert_resource(ServerConnection {
                auth,
                transport: Transport::Udp(server),
            });
    }
    let failure = app.world().resource::<game_client::RenderFailure>().clone();
    let exit = app.run();
    if let Some(reason) = failure.reason() {
        anyhow::bail!("{reason}");
    }
    anyhow::ensure!(exit.is_success(), "the client exited with {exit:?}");
    Ok(())
}
