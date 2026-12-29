//! The server's thread: its world opened, run, saved and closed, its progress told on a channel.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use anyhow::Context as _;
use bevy::ecs::schedule::{Schedules, SingleThreadedExecutor};
use bevy::log::{error, info};
use bevy::prelude::{App, AppExit, IntoScheduleConfigs as _, Update, default};
use crossbeam_channel::Sender;
use game_client::server_metrics::ServerMetricsPublisher;
use game_net::PROTOCOL_ID;
use game_server::{
    HostLink, LoadedWorld, OpenedStore, ServerConfig, StartConsents, WorldFolderError,
};
use lightyear::prelude::server::NetcodeConfig;
use lightyear::prelude::{Link, LinkOf, LinkStart};

use super::metrics::{BiomeNames, block_report, host_decision, metrics_sample};
use super::{Consent, LOCAL_CLIENT_ID, ThreadLinks, WorldSettings};
use crate::contents::Contents;
use crate::lan::{LanGate, LanServer, close_lan_on_stop, serve_lan_commands};

/// What the server thread tells the client before it plays.
pub(super) enum Progress {
    /// The netcode server is started: the client may connect.
    Started,
    /// Opening, generating or starting failed (the message, every cause on one line).
    Failed(String),
}

/// Server side: the thread's end of the progress channel. Never blocks the server for the
/// client: the channel holds one message, `Started` is the first, and `Failed` is sent only
/// when `Started` was not (after it, the client no longer reads the channel; the client app
/// outlives the server, and a blocking send would never return).
struct ProgressSender {
    sender: Sender<Progress>,
    started: bool,
}

impl ProgressSender {
    fn started(&mut self) {
        self.started = true;
        // The client may already be gone (window closed during generation).
        let _ = self.sender.try_send(Progress::Started);
    }

    fn failed(&self, reason: String) {
        if !self.started {
            // The client may already be gone (window closed).
            let _ = self.sender.try_send(Progress::Failed(reason));
        }
    }
}

/// The server thread: opens the world, runs the dedicated server's app on an in-memory link
/// instead of a socket, then closes the world, whatever happened in between. A failure is
/// also sent to the client (`Progress::Failed`): before the netcode server started, nothing
/// else would tell it.
pub(super) fn run_server(
    WorldSettings {
        config,
        contents,
        existing_only,
        lan_ip,
        consent,
    }: WorldSettings,
    links: ThreadLinks,
    stop: Arc<AtomicBool>,
    progress: Sender<Progress>,
    metrics: ServerMetricsPublisher,
) -> anyhow::Result<()> {
    info!("integrated server thread started");
    let mut progress = ProgressSender {
        sender: progress,
        started: false,
    };
    let result = open_and_run(
        config,
        existing_only,
        lan_ip,
        consent.as_ref(),
        &contents,
        links,
        &stop,
        &mut progress,
        metrics,
    );
    if let Err(error) = &result {
        progress.failed(format!("{error:#}"));
    }
    result
}

/// Loads the world's packs, opens it (a world another game holds, or one created with other settings, is
/// refused with every reason), runs it, then closes it: its database flushed and closed, its
/// lock released, even when running failed.
#[expect(
    clippy::too_many_arguments,
    reason = "the thread's own inputs, moved in once; a struct would only rename them"
)]
fn open_and_run(
    config: ServerConfig,
    existing_only: bool,
    lan_ip: Option<IpAddr>,
    consent: Option<&Consent>,
    contents: &Contents,
    links: ThreadLinks,
    stop: &AtomicBool,
    progress: &mut ProgressSender,
    metrics: ServerMetricsPublisher,
) -> anyhow::Result<()> {
    if existing_only {
        // Before its packs are asked for: a world that is gone has none to name.
        let dir = config.worlds_dir.value.join(&config.world_name.value);
        if !dir.join(game_server::WORLD_FILE).is_file() {
            let name = config.world_name.value.clone();
            return Err(WorldFolderError::NoSuchWorld { name, dir }.into());
        }
    }
    let packs = game_server::packs_to_load(&config)?;
    let content = if consent.and_then(Consent::to_remove).is_some() {
        contents.read_now(&packs)?
    } else {
        contents.to_play(&packs)?
    };
    let (content, worldgen) = &*content;
    game_server::log_packs(&worldgen.packs);
    let opened = if existing_only {
        game_server::open_existing_world(&config, content, worldgen)?
    } else {
        game_server::open_world(&config, content, worldgen)?
    };
    // The name LAN discovery announces.
    let world_name =
        game_server::world_store::display_name_or(&opened.meta.name, &config.world_name.value)
            .to_owned();
    // Missing content (ADR 0037): opened only with the token of the Solo screen's panel;
    // without it the title says why, and nothing is written to the world.
    let OpenedStore { world, closer } = game_server::missing_content::open_world_store(
        &config,
        opened,
        content,
        consent.and_then(Consent::to_remove),
    )?;
    game_server::log_world(&world);
    let picture = links.picture.clone();
    let ran = run_world(
        config,
        world,
        world_name,
        consent.map(Consent::to_start).unwrap_or_default(),
        links,
        lan_ip,
        stop,
        progress,
        metrics,
    );
    // Whatever picture has come by then, of a world that was saved: one still on its way is not
    // waited for, and one that cannot be kept changes nothing of what is returned.
    let saved = ran.is_ok();
    let closed = closer
        .close_with(|| picture.take().filter(|_| saved))
        .context("closing the world's database");
    if let (Err(_), Err(error)) = (&ran, &closed) {
        // Only the first error is returned: the other one is logged.
        error!("integrated server: {error:#}");
    }
    ran.and(closed)
}

/// The world opened: its spawn area generated, the server app built and run until `stop`,
/// then its final save.
#[expect(
    clippy::too_many_arguments,
    reason = "the thread's state, moved in once: each argument is a separate piece of it"
)]
fn run_world(
    config: ServerConfig,
    mut world: LoadedWorld,
    world_name: String,
    consents: StartConsents<'_>,
    links: ThreadLinks,
    lan_ip: Option<IpAddr>,
    stop: &AtomicBool,
    progress: &mut ProgressSender,
    mut metrics: ServerMetricsPublisher,
) -> anyhow::Result<()> {
    let spawn = game_server::generate_world(&config, &mut world, consents)?;
    let rules = world.rules();

    let mut app = App::new();
    // The host is the owner (its link is marked `HostLink`): it flies at every speed level
    // whatever `allow_flight` and `max_fly_speed` say, in a world that allows cheats (ADR 0026
    // folded into ADR 0031's roles; `insert_world_rules` below).
    game_server::add_server_plugins(&mut app, &config)
        // The player's view distance is capped by the code ceiling, not by the default
        // `streaming_radius` (ADR 0014, amendment of 2026-12-10), like Minecraft's single
        // player; an explicitly configured `streaming_radius` still caps it.
        .insert_resource(config.integrated_streaming_limits())
        // Likewise the far view (ADR 0046): up to the protocol's 128 chunks unless
        // `far_view_radius` is set.
        .insert_resource(config.integrated_far_limits())
        // Fewer automatic generation threads: the client shares the machine.
        .insert_resource(config.integrated_world_limits())
        // And one count of what runs at once for both (ADR 0089).
        .insert_resource(game_server::WorkPlaces(links.places.0))
        .insert_resource(world.database)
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
        .insert_resource(world.creatures_there)
        // Guests are the devices their tokens name: every token of this server
        // comes from its own token service, signed with the per-session key. Never on a
        // dedicated server, whose tokens anyone with the dev key mints.
        .insert_resource(game_server::LanIdentities);
    game_server::insert_world_rules(&mut app, rules);
    // The player character looks are resolved against (ADR 0043 amendment): the world's game.
    if let Some(looks) = game_server::load_player_looks(
        &config.content_dir.value,
        &world.meta.game_pack,
        &world.packs,
    )? {
        app.insert_resource(looks);
    }
    // `admins` is the dedicated server's (ADR 0031): this host is the owner, and one
    // server.ron serves every world of the data folder.
    if !config.initial_admins().is_empty() {
        bevy::log::warn!("admins in server.ron is for a dedicated server: ignored here");
    }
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
    .context("building the registry snapshot the client receives")?;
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
    let biome_names = BiomeNames::new(&world.worldgen);
    // Never blocks the tick: a latest-wins mailbox (INV-09).
    game_server::publish_metrics(&mut app, move |snapshot| {
        metrics.publish(metrics_sample(snapshot, &biome_names));
    });
    // The host's edit decisions go to its block inspector; a guest's
    // `seq`s are its own, never shown here. Never blocks the tick either.
    let mut edit_decisions = links.edit_decisions;
    game_server::publish_edit_decisions(&mut app, move |decision| {
        if decision.host {
            edit_decisions.publish(host_decision(decision));
        }
    });
    // So does what is said of the block it aims at.
    let (mut block_wanted, block_reports) = (links.block_wanted, links.block_reports);
    game_server::publish_block_reports(
        &mut app,
        move || block_wanted.read(),
        move |report| block_reports.publish(block_report(report)),
    );
    spawn.insert_into(&mut app);
    app.finish();
    app.cleanup();
    let server = game_server::start_netcode(
        &mut app,
        NetcodeConfig {
            protocol_id: PROTOCOL_ID,
            private_key: links.key,
            // Crossbeam has no socket address to check tokens against; the per-session key is
            // this server's alone (ADR 0018 amendment of 2026-12-12).
            server_addr_check: false,
            // LAN-ready at creation: netcode fixes its size when the server is created, so
            // room for the guests is made now; `LanGate` lets none in until LAN opens.
            max_clients: config.integrated_max_clients(),
            connection_request_handler: Some(Arc::new(LanGate {
                host: LOCAL_CLIENT_ID,
                open: Arc::clone(&links.lan_gate),
            })),
            ..default()
        },
        (),
    );
    // The server-side mirror of the client's link (lightyear_crossbeam's documented setup):
    // a UDP server would spawn it when a new address writes to its socket. Marked as the
    // host's: the world's `local_host` player, whatever its client id; no UDP
    // link can carry the marker.
    let world = app.world_mut();
    let mirror = world
        .spawn((
            LinkOf { endpoint: server },
            Link::default(),
            links.link,
            HostLink,
        ))
        .id();
    world.trigger(LinkStart { entity: mirror });
    world.flush();
    // "Open to LAN" on request.
    world.insert_resource(LanServer {
        commands: links.lan_commands,
        replies: links.lan_replies,
        gate: links.lan_gate,
        server,
        port: config.lan_port(),
        ip: lan_ip,
        key: links.key,
        limits: config.token_limits(),
        udp: None,
        invitations: None,
        announcer: None,
        world_name,
        announce_interval: config.lan_announce_interval(),
    });
    // Never while stopping: nothing lets players in then (`game_server::shutdown`).
    app.add_systems(
        Update,
        (
            serve_lan_commands.run_if(game_server::running),
            close_lan_on_stop.run_if(bevy::prelude::resource_added::<game_server::Stopping>),
        ),
    );

    stay_on_this_thread(&mut app);
    progress.started();
    info!("integrated server started");
    // The dedicated server's loop and final save; `stop` is raised by `stop_servers` (entering
    // `Leaving`) or by the slot's join (window closed), checked after every tick.
    let outcome = game_server::run(app, stop, config.shutdown_settings());
    info!(exit = ?outcome.exit, saved = outcome.save.saved, "integrated server stopped");
    anyhow::ensure!(
        outcome.save.saved,
        "the final save did not complete ({} request(s) failed): {}",
        outcome.save.failed_requests,
        outcome.save.next_start()
    );
    if let Some(AppExit::Error(code)) = outcome.exit {
        anyhow::bail!("the integrated server stopped with error code {code}");
    }
    Ok(())
}

/// Has the systems of `app` run one after another on the thread that updates it, never on the pool
/// Bevy keeps for the whole program: the client draws with that one. A thread of the client that
/// waits there for some small work of its own takes whatever comes next meanwhile, and a system of
/// the server is a whole tick's work: the frame then waited for it, 26 ms at worst. The server
/// loses nothing by it, nearly all of its tick being one system.
fn stay_on_this_thread(app: &mut App) {
    if let Some(mut schedules) = app.world_mut().get_resource_mut::<Schedules>() {
        for (_, schedule) in schedules.iter_mut() {
            schedule.set_executor(SingleThreadedExecutor::new());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread::{ThreadId, current};

    use bevy::prelude::{MinimalPlugins, Res, Resource};
    use crossbeam_channel::unbounded;

    use super::*;

    #[derive(Resource)]
    struct Ran(Sender<ThreadId>);

    /// None of the server's systems runs on a thread the client may be waiting on. Failed before:
    /// those that may run together went to the shared pool.
    #[test]
    fn the_servers_systems_stay_on_its_thread() {
        let (sender, ran) = unbounded();
        let mut app = App::new();
        app.add_plugins(MinimalPlugins).insert_resource(Ran(sender));
        for _ in 0..16 {
            app.add_systems(Update, |ran: Res<'_, Ran>| {
                ran.0.send(current().id()).unwrap();
            });
        }
        stay_on_this_thread(&mut app);
        for _ in 0..4 {
            app.update();
        }
        let threads: Vec<ThreadId> = ran.try_iter().collect();
        assert_eq!(threads.len(), 64);
        assert!(threads.iter().all(|&thread| thread == current().id()));
    }
}
