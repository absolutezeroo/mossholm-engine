//! The player's executable. Single player today: the windowed client on the main thread and
//! an integrated server on its own thread, linked in memory (ADR 0018). The dedicated server
//! (`game_server`) and the standalone network client (`game_client`) stay separate binaries.

mod integrated;

use game_server::{DEFAULT_RADIUS, DEFAULT_SEED};

fn main() -> anyhow::Result<()> {
    // Read once, for both sides.
    let (registry, worldgen) = game_server::load_core_pack()?;
    // The client app first: it sets up logging for both apps (the server app has no
    // `LogPlugin`), and Bevy's task pools are process-wide, so its settings apply to both.
    let humanoid = game_client::content::load_humanoid()?;
    let mut client = game_client::build_app(registry.clone(), humanoid);
    let server = integrated::start(
        &mut client,
        integrated::WorldSettings {
            seed: DEFAULT_SEED,
            radius: DEFAULT_RADIUS,
            registry,
            worldgen,
        },
    )?;
    // Returns when the window closes (or after an `AppExit`).
    let exit = client.run();
    server.stop()?;
    anyhow::ensure!(exit.is_success(), "the client exited with {exit:?}");
    Ok(())
}
