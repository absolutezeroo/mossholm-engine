//! `game_bots`: load-test bots against a server (ADR 0030). Configuration: `bots.ron` named by
//! `--config`, overridden by flags (`--server`, `--bots`, `--threads`, `--seed`, `--seconds`,
//! `--stats-file`); `--print-config-template` prints the commented default file, `--describe`
//! what the bots would play, in JSON (`scenario`), without connecting. Runs the bots
//! for the configured duration (`runner`), writes their stats rows if `stats_file` is set, and
//! logs a summary. A run whose threads fell behind the tick is reported as saturated: its
//! numbers measure this machine, not the server.

use std::sync::atomic::AtomicBool;

use bevy::log::LogPlugin;
use bevy::prelude::*;
use game_bots::config::{BotsConfig, CommandLine};
use game_bots::runner;
use game_bots::scenario::Scenario;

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
    if line.describe {
        let scenario = Scenario::new(&config).and_then(|s| serde_json::to_string(&s));
        let scenario = scenario.map_err(|e| e.to_string())?;
        #[expect(clippy::print_stdout, reason = "the command prints the description")]
        {
            println!("{scenario}");
        }
        return Ok(());
    }
    // The process-wide log subscriber, set by Bevy's `LogPlugin` (the bots' own apps have
    // none: one subscriber per process).
    let defaults = LogPlugin::default();
    App::new().add_plugins(LogPlugin {
        filter: format!("{}{}", defaults.filter, game_net::LIGHTYEAR_LOG_FILTER),
        ..defaults
    });
    let stats = if config.stats_file.value.is_empty() {
        None
    } else {
        Some(
            runner::open_stats(&config.stats_file.value)
                .map_err(|e| format!("{}: {e}", config.stats_file.value))?,
        )
    };
    info!(
        bots = config.bots.value,
        threads = config.threads.value,
        seconds = config.duration_secs.value,
        "bots starting"
    );
    let report = runner::run(&config, &AtomicBool::new(false), stats);
    info!(total = ?report.total, saturated = report.saturated, "bots done");
    if report.saturated {
        warn!(
            "the bots' threads fell behind the tick: these numbers measure this machine, not \
             the server (fewer bots per thread, more threads, or a second machine)"
        );
    }
    if report.thread_failures > 0 {
        return Err(format!("{} bot threads failed", report.thread_failures));
    }
    Ok(())
}
