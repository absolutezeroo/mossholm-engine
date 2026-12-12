//! `game_bots`: load-test bots against a server (ADR 0030). Configuration: `bots.ron` named by
//! `--config`, overridden by flags (`--server`, `--bots`, `--threads`, `--seed`, `--seconds`,
//! `--stats-file`); `--print-config-template` prints the commented default file. Until the
//! runner (step LT-6) this runs the configuration's first bot only, with its profile, and
//! logs what it saw every five seconds.

use std::time::{Duration, Instant};

use bevy::log::LogPlugin;
use bevy::prelude::*;
use game_bots::behaviour::Behaviour;
use game_bots::config::{BotsConfig, CommandLine};
use game_bots::{BotStats, add_bot_plugins, connect, dev_authentication, udp_transport};
use game_sim::TICK_DURATION;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--print-config-template") {
        let template = BotsConfig::template().map_err(|e| e.to_string())?;
        // The template on stdout is the command's output.
        #[expect(clippy::print_stdout, reason = "the command prints the template")]
        {
            print!("{template}");
        }
        return Ok(());
    }
    let line = CommandLine::parse(args.into_iter())?;
    let text = match &line.config {
        Some(path) => Some((
            path.display().to_string(),
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?,
        )),
        None => None,
    };
    let config = BotsConfig::load(
        text.as_ref()
            .map(|(path, text)| (path.as_str(), text.as_str())),
        &line,
    )
    .map_err(|errors| errors.to_string())?;

    let mut app = App::new();
    app.add_plugins(LogPlugin::default());
    add_bot_plugins(&mut app);
    app.finish();
    app.cleanup();
    let (rng, profile) = config.bot(0);
    app.insert_resource(Behaviour::new(
        profile,
        rng,
        config.edit_interval_ticks.value,
    ));
    let server = config.server.value;
    connect(
        app.world_mut(),
        dev_authentication(server, config.id_of(0)),
        udp_transport(server),
    )
    .map_err(|e| format!("starting the bot: {e}"))?;
    // The address at `debug` only (never an address in `info`, PITFALLS 5).
    debug!(%server, "bot server");
    info!(id = config.id_of(0), ?profile, "bot connecting");
    let started = Instant::now();
    let duration = Duration::from_secs(u64::from(config.duration_secs.value));
    let mut next_log = started + Duration::from_secs(5);
    while started.elapsed() < duration {
        let tick = Instant::now();
        app.update();
        if Instant::now() >= next_log {
            info!(stats = ?app.world().resource::<BotStats>(), "bot");
            next_log += Duration::from_secs(5);
        }
        if let Some(rest) = TICK_DURATION.checked_sub(tick.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    info!(stats = ?app.world().resource::<BotStats>(), "bot done");
    Ok(())
}
