//! One bot against a server, for a quick look (ADR 0030, step LT-4): `game_bots [--server
//! ADDRESS] [--id N] [--seconds S]` connects as the development client `N` (default 1) to
//! `ADDRESS` (default `127.0.0.1:5000`) with the development key, plays for `S` seconds
//! (default 60, standing still), and logs what it saw every five seconds. Many bots, their
//! behaviours and their configuration file come with steps LT-5 and LT-6.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bevy::log::LogPlugin;
use bevy::prelude::*;
use game_bots::{
    BotStats, add_bot_plugins, connect, dev_authentication, is_local_address, udp_transport,
};
use game_sim::TICK_DURATION;

/// The command line, validated.
struct Args {
    server: SocketAddr,
    id: u64,
    seconds: u64,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut parsed = Args {
        server: SocketAddr::from(([127, 0, 0, 1], 5000)),
        id: 1,
        seconds: 60,
    };
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--server" => {
                parsed.server = value
                    .parse()
                    .map_err(|e| format!("--server {value}: {e}"))?;
            }
            "--id" => parsed.id = value.parse().map_err(|e| format!("--id {value}: {e}"))?,
            "--seconds" => {
                parsed.seconds = value
                    .parse()
                    .map_err(|e| format!("--seconds {value}: {e}"))?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok(parsed)
}

fn main() -> Result<(), String> {
    let args = parse(std::env::args().skip(1))?;
    if !is_local_address(args.server) {
        return Err("bots only connect to this machine or a private network (INV-20)".into());
    }
    let mut app = App::new();
    app.add_plugins(LogPlugin::default());
    add_bot_plugins(&mut app);
    app.finish();
    app.cleanup();
    connect(
        app.world_mut(),
        dev_authentication(args.server, args.id),
        udp_transport(args.server),
    )
    .map_err(|e| format!("starting the bot: {e}"))?;
    // The address at `debug` only (never an address in `info`, PITFALLS 5).
    debug!(server = %args.server, "bot server");
    info!(id = args.id, "bot connecting");
    let started = Instant::now();
    let mut next_log = started + Duration::from_secs(5);
    while started.elapsed() < Duration::from_secs(args.seconds) {
        let tick = Instant::now();
        app.update();
        if Instant::now() >= next_log {
            let stats = app.world().resource::<BotStats>();
            info!(?stats, "bot");
            next_log += Duration::from_secs(5);
        }
        if let Some(rest) = TICK_DURATION.checked_sub(tick.elapsed()) {
            std::thread::sleep(rest);
        }
    }
    info!(stats = ?app.world().resource::<BotStats>(), "bot done");
    Ok(())
}
