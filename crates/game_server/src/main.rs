//! Dedicated server binary: configuration, content, the world folder (opened or created, and
//! locked) and its database (block ids, content hash), world generation, UDP + netcode, then
//! the tick loop (`game_server::run`, then its bounded final save); after it, the database is
//! flushed and closed and the world unlocked. Lines typed on its stdin run as the owner (the
//! operator console, `game_server::commands::start_operator_console`). The
//! steps shared with the `game` binary's integrated server are in the library (`startup.rs`).
//!
//! `game_server --print-config-template` writes the default `server.ron` to stdout and exits
//! (`cargo xtask config-template` uses it). `--remove-missing-content=<token>` consents to
//! removing a world's missing content (ADR 0037): the server refuses to open such a world
//! without it and prints the token of exactly the blocks it would remove.
//! `--regenerate-spawn-chunks=<token>` consents the same way to generating again the chunks
//! around the spawn point that are saved but cannot be read, and `--accept-new-land=<token>` to going
//! on with this build's land in a world an older generator made. In a `load_test` build,
//! `--scatter-players=<count>,<blocks>,<first client id>` first saves that many development
//! players in a world without any, that far from each other.

use std::io::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context as _;
use bevy::log::LogPlugin;
// Not the prelude glob: its `Context` extension trait clashes with `anyhow::Context`.
use bevy::log::{info, warn};
use bevy::prelude::{App, AppExit, default};
use game_net::PROTOCOL_ID;
use game_server::{Exposure, ServerConfig, env, log_writer};
use lightyear::prelude::server::{NetcodeConfig, ServerUdpIo};
use lightyear::prelude::{Linked, LocalAddr};

fn main() -> anyhow::Result<()> {
    // `--remove-missing-content=<token>`, `--regenerate-spawn-chunks=<token>` (ADR 0037) and
    // `--accept-new-land=<token>` (ADR 0020) are actions, never settings: the command line only,
    // bound to the exact missing blocks, unreadable chunks or versions the token was printed for.
    let mut consent = None;
    let mut regenerate = None;
    let mut new_land = None;
    #[cfg(feature = "load_test")]
    let mut scatter = None;
    for argument in std::env::args_os().skip(1) {
        // `args` would panic on an argument that is not Unicode (INV-03).
        let Some(argument) = argument.to_str().map(str::to_owned) else {
            anyhow::bail!("an argument is not valid Unicode: {}", argument.display());
        };
        if argument == "--print-config-template" {
            std::io::stdout().write_all(ServerConfig::template()?.as_bytes())?;
            return Ok(());
        }
        #[cfg(feature = "load_test")]
        if let Some(asked) = argument.strip_prefix("--scatter-players=") {
            scatter = Some(parse_scatter(asked).with_context(|| format!("argument `{argument}`"))?);
            continue;
        }
        let (consents, token) = match argument.split_once('=') {
            Some(("--remove-missing-content", token)) => (&mut consent, token),
            Some(("--regenerate-spawn-chunks", token)) => (&mut regenerate, token),
            Some(("--accept-new-land", token)) => (&mut new_land, token),
            _ => anyhow::bail!(
                "unknown argument `{argument}` (only --print-config-template, \
                 --remove-missing-content=<token>, --regenerate-spawn-chunks=<token> and \
                 --accept-new-land=<token>)"
            ),
        };
        let token = game_content::missing::ConsentToken::parse(token)
            .with_context(|| format!("argument `{argument}`"))?;
        *consents = Some(token);
    }

    // Before logging: the log filter is a setting. An invalid configuration stops here with
    // every error listed (anyhow prints them).
    let loaded = game_server::load_dedicated(&game_server::process_env)?;
    let config = loaded.config;

    // The log is written by its own thread (INV-09). Declared before everything that logs:
    // dropped last, it waits for the last lines, and an error `main` returns is printed after.
    let _log = log_writer::start().context("starting the log's thread")?;
    let mut app = App::new();
    // First, so that everything below logs.
    app.add_plugins(LogPlugin {
        filter: log_writer::filter(&config.log_filter.value),
        fmt_layer: log_writer::fmt_layer,
        ..default()
    });
    info!("Mossholm server {}", game_content::program_version());
    // Stop requests (Ctrl+C, the console closed, SIGTERM) raise the flag `run` checks after
    // every tick: the world is saved before the process ends. After logging, so
    // they are logged.
    let stop = Arc::new(AtomicBool::new(false));
    game_server::signals::listen({
        let stop = Arc::clone(&stop);
        move || stop.store(true, Ordering::Relaxed)
    })?;
    for warning in &loaded.warnings {
        warn!("{warning}");
    }
    info!("server configuration:\n{config}");
    if config.exposure() != Exposure::Loopback {
        warn!(
            addr = %config.bind_addr.value,
            exposure = ?config.exposure(),
            "allow_lan: server reachable from the local network. lightyear 0.31.0 lets any \
             connected client exhaust memory (barrier X1, INV-20): never forward this port or \
             expose it beyond a trusted LAN"
        );
    }
    if config.identities_are_forgeable() {
        warn!(
            "netcode: public development key on the local network: anyone on it can mint \
             connect tokens and join as any player, so no role above the default one and no \
             granted capability counts here, stored ones included (set {} or {})",
            env::NETCODE_KEY,
            env::NETCODE_KEY_FILE
        );
    } else if config.is_dev_key() {
        info!(
            "netcode: development key (set {} or {} for another key)",
            env::NETCODE_KEY,
            env::NETCODE_KEY_FILE
        );
    }
    // Until LAN devices and accounts exist, a network client is identified by its
    // netcode client id, which anyone holding the key can put in a token.
    warn!(
        "players are identified by their netcode client id (development identities): anyone \
         holding the netcode key can claim any player's id, and play and save as them; only \
         run this server for trusted players"
    );
    #[cfg(feature = "load_test")]
    warn!(
        ceiling = game_server::LOAD_TEST_MAX_PLAYERS,
        "load test build (ADR 0030): max_players may go past what a shipped server allows; \
         never ship or expose this binary"
    );
    game_server::add_server_plugins(&mut app, &config);
    // `metrics_file` (ADR 0030): opened now, a file that cannot be written stops the start.
    game_server::start_metrics_file(&mut app, &config)?;

    // ADR 0039 and ADR 0072: the engine pack, the world's game pack, the add-on packs it
    // plays with and what they depend on.
    let packs = game_server::packs_to_load(&config)?;
    let (content, worldgen) = game_server::load_content(&config.content_dir.value, &packs)?;
    game_server::log_packs(&worldgen.packs);
    for (pack, why) in &worldgen.packs.left_out {
        warn!("the pack `{pack}` of the content folder is not loaded: {why}");
    }
    // The player character looks are resolved against (ADR 0043 amendment).
    if let Some(looks) = game_server::load_player_looks(
        &config.content_dir.value,
        &worldgen.pack,
        &worldgen.packs.ids,
    )? {
        app.insert_resource(looks);
    }
    // Before anything reads the seed: the world's own, from its `world.ron`. Locked until
    // `closer` is closed, after the app.
    let opened = game_server::open_world(&config, &content, &worldgen)?;
    // Then its database: the world's own block ids (ADR 0009). From here an error (`?`)
    // still flushes the database and unlocks the world (`WorldCloser`'s `Drop`).
    // Missing content (ADR 0037) checked first: without consent such a world does not open
    // and nothing is written to it; with it, backed up then removed.
    let game_server::OpenedStore { mut world, closer } =
        game_server::missing_content::open_world_store(
            &config,
            opened,
            &content,
            consent.as_ref(),
        )?;
    game_server::log_world(&world);
    game_server::insert_world_rules(&mut app, world.rules());
    game_server::insert_initial_admins(&mut app, &config, world.rules());
    #[cfg(feature = "load_test")]
    if let Some((count, spacing, first_client)) = scatter {
        game_server::scatter_players(&mut world, count, spacing, first_client)?;
        info!(count, spacing, "players saved far from each other");
    }
    let consents = game_server::StartConsents {
        regenerate: regenerate.as_ref(),
        new_land: new_land.as_ref(),
    };
    let spawn = game_server::generate_world(&config, &mut world, consents)?;
    game_server::insert_world_registry(
        &mut app,
        world.registry,
        world.items,
        &world.bodies,
        world.screens,
        world.skies,
        &world.gauges,
        world.recipes,
        world.modes,
        &world.packs,
    )
    .context("building the registry snapshot clients receive")?;
    app.insert_resource(
        game_server::ServedAssets::read(&config.content_dir.value, &world.packs)
            .context("reading the packs' files clients receive")?,
    );
    game_server::follow_content_change(&mut app, &world.report);
    game_server::insert_content_rules(&mut app, world.content_rules);
    game_server::insert_emotes(&mut app, world.emotes);
    game_server::insert_creatures(&mut app, &world.creatures);
    game_server::insert_spawns(&mut app, &world.creatures, &world.worldgen, world.meta.seed);
    game_server::insert_loot(&mut app, &world.loot, &world.worldgen);
    game_server::insert_scripts(&mut app, &world.scripts, &world.mod_data);
    game_server::watch_scripts(&mut app, &config.content_dir.value, &world.packs);
    app.insert_resource(world.database)
        .insert_resource(world.clock)
        .insert_resource(world.day)
        .insert_resource(world.weather)
        .insert_resource(world.players_harm)
        .insert_resource(world.loads)
        .insert_resource(world.player_loads)
        .insert_resource(world.player_ids)
        .insert_resource(world.item_ids)
        .insert_resource(world.lying)
        .insert_resource(world.owed)
        .insert_resource(world.creatures_there);
    spawn.insert_into(&mut app);
    app.finish();
    app.cleanup();

    let addr = config.bind_addr.value;
    // INV-20 once more on the exact address bound, whatever happened to `config` since
    // `load` (its fields are public).
    game_server::check_exposure(addr.ip(), config.allow_lan.value)?;
    let server = game_server::start_netcode(
        &mut app,
        NetcodeConfig {
            protocol_id: PROTOCOL_ID,
            private_key: config.netcode_key(),
            // `max_players` (at most `MAX_PLAYERS`) bounds the per-connection state (chunk
            // stream, limiters). lightyear's default is 256.
            max_clients: config.max_players.value,
            ..default()
        },
        (LocalAddr(addr), ServerUdpIo),
    );
    // The bind runs in an observer: its error went to the error handler.
    let bound = app.world().get::<LocalAddr>(server).map_or(addr, |a| a.0);
    anyhow::ensure!(
        app.world().get::<Linked>(server).is_some(),
        "could not bind UDP {addr} (see the error above)"
    );
    info!(%bound, protocol_id = PROTOCOL_ID, "server listening");
    // The operator console (ADR 0031): the lines typed on stdin run as the owner.
    // Its thread is never joined; a server without a terminal (stdin at `/dev/null`) reads
    // the end of its input at once and the server runs on without it.
    match game_server::start_operator_console(config.command_limits().max_bytes) {
        Ok(console) => {
            app.insert_resource(console);
            info!("operator console: type commands here, as the owner (/help lists them)");
        }
        Err(error) => warn!(%error, "operator console: its thread did not start; no console"),
    }

    let outcome = game_server::run(app, &stop, config.shutdown_settings());
    // The app (and its side of the database) is gone: the writer serves what is queued,
    // checkpoints and stops, then the world is unlocked.
    closer.close()?;
    info!("world closed");
    anyhow::ensure!(
        outcome.save.saved,
        "the final save did not complete ({} request(s) failed; see the log): {}",
        outcome.save.failed_requests,
        outcome.save.next_start()
    );
    match outcome.exit {
        Some(AppExit::Error(code)) => anyhow::bail!("the server stopped with error code {code}"),
        Some(AppExit::Success) | None => Ok(()),
    }
}

/// `<count>,<blocks>,<first client id>`.
#[cfg(feature = "load_test")]
fn parse_scatter(asked: &str) -> anyhow::Result<(usize, i32, u64)> {
    let mut parts = asked.split(',');
    let mut next = || parts.next().context("<count>,<blocks>,<first client id>");
    let parsed = (next()?.parse()?, next()?.parse()?, next()?.parse()?);
    anyhow::ensure!(parts.next().is_none(), "three numbers only");
    Ok(parsed)
}
