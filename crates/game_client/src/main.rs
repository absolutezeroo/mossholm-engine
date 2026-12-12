//! Standalone network client: joins a server process over UDP (`connect_addr` of the
//! player's `client.ron`, or `VOXEL_CONNECT_ADDR`). Single player with an integrated server is
//! the `game` binary (ADR 0018).
//!
//! `game_client --print-config-template` writes the default `client.ron` to stdout and exits
//! (`cargo xtask config-template` uses it).

use std::io::Write as _;

use game_client::settings::{self, ClientSettings};
use game_client::{ServerConnection, ServerTarget, Transport, authentication, content};

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("--print-config-template") => {
            std::io::stdout().write_all(ClientSettings::template()?.as_bytes())?;
            return Ok(());
        }
        Some(other) => anyhow::bail!("unknown argument `{other}` (only --print-config-template)"),
    }

    // Before opening a window: an invalid environment variable or a build that cannot
    // authenticate stops here (a faulty `client.ron` value only resets itself, with a warning
    // logged below).
    let loaded = settings::load_standalone(&settings::process_env)?;
    let settings = loaded.settings;
    let target = ServerTarget::new(
        settings.connect_addr.value,
        settings.client_id.as_ref().map(|id| id.value),
    );
    let auth = authentication(&target)?;
    let content_dir = settings.content_dir.value.clone();
    // No registry: the server's arrives with the pre-game handshake (step N8-6).
    let textures = content::load_block_textures(&content_dir)?;
    let humanoid = content::load_humanoid(&content_dir)?;
    // Nothing to save on this side: Bevy's own Ctrl+C handler is enough.
    let mut app = game_client::build_app(
        settings,
        textures,
        humanoid,
        &content_dir,
        game_client::stop::StopRequests::Bevy,
    );
    // Logging is up once the app is built.
    loaded.report.log();
    // Straight into a session (the standalone client's title and auto-join: step M0-9).
    bevy::state::app::AppExtStates::insert_state(&mut app, game_client::AppState::Session)
        .insert_resource(ServerConnection {
            auth,
            transport: Transport::Udp(target.server),
        })
        .run();
    Ok(())
}
