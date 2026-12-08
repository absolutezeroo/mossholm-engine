//! Standalone network client: joins a server process over UDP (`VOXEL_SERVER_ADDR`). Single
//! player with an integrated server is the `game` binary (ADR 0018).

use game_client::{ServerConnection, ServerTarget, Transport, authentication, content};

fn main() -> anyhow::Result<()> {
    // Before opening a window: a bad setting or a build that cannot authenticate stops here.
    // A set but non-Unicode variable reads as "", which no setting accepts: never a silent
    // fallback to the default.
    let target = ServerTarget::from_env(|name| match std::env::var(name) {
        Err(std::env::VarError::NotPresent) => None,
        value => Some(value.unwrap_or_default()),
    })?;
    let auth = authentication(&target)?;
    let content_dir = content::content_dir();
    let registry = content::load_core_registry()?;
    let textures = content::load_block_textures(&content_dir, &registry)?;
    let humanoid = content::load_humanoid(&content_dir)?;
    game_client::build_app(registry, textures, humanoid, &content_dir)
        .insert_resource(ServerConnection {
            auth,
            transport: Transport::Udp(target.server),
        })
        .run();
    Ok(())
}
