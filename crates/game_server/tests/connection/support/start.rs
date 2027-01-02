//! The two apps of [`Net`], built and linked in memory.

use game_server::MainState as _;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use bevy::platform::time::Instant;
use bevy::prelude::*;
use game_content::recipes::RecipeTable;
use game_net::{DEV_PRIVATE_KEY, NetClientPlugin, PROTOCOL_ID};
use game_server::{
    ContentRules, EditLimits, HostLink, PlayerIds, ServerPlugin, ServerRights, ServerWorld,
    TileGenerator,
};
use game_sim::{Blocks, LocalTickPlugin, SimPlugin};
use game_worldgen::WorldGenerator;
use lightyear::crossbeam::CrossbeamIo;
use lightyear::prelude::client::{Client, Connect, LocalTimelineSync, NetcodeClient};
use lightyear::prelude::server::NetcodeConfig;
use lightyear::prelude::{
    Authentication, Connected, Link, LinkOf, Linked, PeerAddr, PingConfig, PingManager,
    ReplicationReceiver,
};

use super::{
    CreaturesReceived, FarReceived, Net, NetOptions, PREGEN_RADIUS, PreGame, Received, SERVER_ADDR,
    answer_pre_game, drain_creatures, drain_far_messages, drain_world_messages, registry, worldgen,
};

impl Net {
    /// A started server with a small generated world and one connected, synchronized client
    /// that acknowledges every chunk it receives.
    pub(crate) fn new() -> Self {
        Self::with(NetOptions::default())
    }

    /// Same, with these `options`.
    pub(crate) fn with(options: NetOptions) -> Self {
        Self::build(options, None, None)
    }

    /// Same, without a world database but with player loads the test answers by hand: the client
    /// connects, and its join waits for the answer.
    pub(crate) fn with_manual_player_loads(
        options: NetOptions,
    ) -> (Self, game_persistence::ManualPlayerLoads) {
        let (loads, manual) = game_persistence::manual_player_loads(16);
        (Self::build(options, None, Some(loads)), manual)
    }

    /// Same, on the world database `db`: the spawn area and every chunk
    /// acquired later are loaded from it first; edits are saved in it.
    pub(crate) fn with_database(
        db: game_persistence::WorldDb,
        options: NetOptions,
    ) -> (Self, game_persistence::WriterThread) {
        let game_persistence::WorldDb {
            client,
            loads,
            player_loads,
            writer,
            info,
        } = db;
        let players = (player_loads, PlayerIds::starting_at(info.next_player));
        (
            Self::build(options, Some((client, loads, players)), None),
            writer,
        )
    }

    pub(crate) fn build(
        options: NetOptions,
        database: Option<(
            game_persistence::DbClient,
            game_persistence::ChunkLoads,
            (game_persistence::PlayerLoads, PlayerIds),
        )>,
        manual_player_loads: Option<game_persistence::PlayerLoads>,
    ) -> Self {
        let NetOptions {
            limits,
            world,
            flight,
            allow_cheats,
            host_link,
            join,
            auto_ack,
            client_id,
            handshake,
            user_data,
            token,
            lan_identities,
            far,
            tiles,
            served_files,
            container_rules,
            recipes,
        } = options;
        let now = Instant::now();
        let registry = registry();
        let recipes = recipes.unwrap_or_else(game_content::test_support::shipped_recipes);

        let mut server = App::new();
        server.add_plugins((MinimalPlugins, ServerPlugin));
        server.insert_resource(join);
        // What is tested here is not the inventory: the tests that are about it take this away.
        server.init_resource::<game_server::AsksNoInventory>();
        // Breaks come at once, mined or not: what is tested here is not the time (the edit
        // tests and the client's `net::tests::edits::mining` do).
        server.insert_resource(EditLimits {
            mining_tolerance_ticks: u32::MAX,
            ..EditLimits::default()
        });
        // The registry first: the spawn area's sky reads its blockers from it.
        let shipped = game_content::test_support::shipped();
        let screens = game_server::PackScreens {
            inventory: shipped.screens.number_of("mossholm_survival:inventory"),
            defs: shipped.screens,
        };
        let sky = shipped.skies.world().map(|(_, rules)| rules);
        let day = game_server::WorldDay::first(sky, 0);
        server.insert_main(day);
        server.insert_main(game_server::WorldWeather::first(sky, super::WEATHER_SECRET));
        game_server::insert_world_registry(
            &mut server,
            registry.clone(),
            shipped.items,
            &Default::default(),
            screens,
            shipped.skies,
            &shipped.gauges,
            recipes.clone(),
            shipped.modes,
            &["mossholm".to_owned(), "mossholm_survival".to_owned()],
        )
        .unwrap();
        // Before the world, as in the binaries: its chunks are looked at by these rules as they come.
        let rules = container_rules.then(|| std::sync::Arc::new(rules_of_containers(&recipes)));
        if let Some(rules) = &rules {
            game_server::insert_content_rules(&mut server, rules.clone());
        }
        if served_files {
            server.insert_resource(
                game_server::ServedAssets::read(
                    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content")),
                    &["mossholm".to_owned(), "mossholm_survival".to_owned()],
                )
                .unwrap(),
            );
        }
        let generator = WorldGenerator::with_fluids(
            super::WORLD_SEED,
            &worldgen(&registry),
            &registry,
            &game_content::test_support::shipped_fluids(),
        )
        .unwrap();
        match database {
            Some((mut client, loads, (player_loads, player_ids))) => {
                let clock = game_server::WorldClock::saved(&mut client).unwrap();
                let item_ids = game_server::ItemIds::reserve(&mut client).unwrap();
                let main = loads
                    .load_realm_blocking(game_persistence::RealmId::MAIN)
                    .unwrap();
                let lying = main.lying.into_iter().map(game_persistence::ChunkKey::pos);
                server.insert_main(game_server::Lying::stored_in(lying));
                // Those that are kept, before the spawn area says which chunks came. None comes by
                // itself: a test makes its own.
                let creatures = game_content::test_support::shipped_creatures();
                // Their bodies, and still the engine's for the players: the clients here know no other.
                let bodies = (shipped.bodies.iter())
                    .map(|(name, body)| (name.to_owned(), *body))
                    .collect();
                let bodies = game_content::bodies::PackBodies::new(bodies, None).unwrap();
                server.insert_resource(game_sim::Bodies::of_packs(&bodies).unwrap());
                game_server::insert_creatures(&mut server, &creatures);
                let there = game_server::Creatures::stored_as(main.creatures, clock);
                server.insert_main(there);
                let mut saved = game_server::SavedBlocks::of(std::sync::Arc::new(registry.clone()));
                if let Some(rules) = rules {
                    saved = saved.with_rules(rules);
                }
                ServerWorld::open(generator, PREGEN_RADIUS, &loads, &saved)
                    .unwrap()
                    .insert_into(&mut server);
                server
                    .insert_resource(clock)
                    .insert_resource(game_server::WorldDatabase(client))
                    .insert_resource(game_server::WorldLoads(loads))
                    .insert_resource(game_server::WorldPlayerLoads(player_loads))
                    .insert_resource(player_ids)
                    .insert_resource(item_ids);
            }
            None => {
                ServerWorld::new(generator, PREGEN_RADIUS)
                    .unwrap()
                    .insert_into(&mut server);
                server.insert_resource(game_server::ItemIds::default());
                if let Some(loads) = manual_player_loads {
                    server
                        .insert_resource(game_server::WorldPlayerLoads(loads))
                        .insert_resource(PlayerIds::default());
                }
            }
        }
        if lan_identities {
            server.insert_resource(game_server::LanIdentities);
        }
        server.insert_resource(limits).insert_resource(world);
        // The far view as `generate_world` wires it: a tile generator of its own.
        let tiles = tiles.unwrap_or_else(|| {
            let registry = server.world().resource::<Blocks>().0.clone();
            let generator = WorldGenerator::with_fluids(
                super::WORLD_SEED,
                &worldgen(&registry),
                &registry,
                &game_content::test_support::shipped_fluids(),
            )
            .unwrap();
            TileGenerator::new(std::sync::Arc::new(generator))
        });
        server.insert_resource(far).insert_main(tiles);
        game_server::insert_default_role_flight(&mut server, flight);
        server
            .world_mut()
            .resource_mut::<ServerRights>()
            .cheats_allowed = allow_cheats;
        server.finish();
        server.cleanup();
        server
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        // As the binaries start it; no transport: the link below is spawned by hand.
        let server_entity = game_server::start_netcode(
            &mut server,
            NetcodeConfig {
                protocol_id: PROTOCOL_ID,
                private_key: DEV_PRIVATE_KEY,
                // Crossbeam has no socket address to check tokens against.
                server_addr_check: false,
                ..default()
            },
            (),
        );

        let mut client = App::new();
        client
            .add_plugins((MinimalPlugins, NetClientPlugin))
            .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
            .insert_resource(Blocks(registry))
            .insert_resource(Received {
                auto_ack,
                ..default()
            })
            .insert_resource(PreGame {
                handshake,
                received: Vec::new(),
            })
            .init_resource::<CreaturesReceived>()
            .insert_resource(FarReceived {
                auto_ack: true,
                ..default()
            })
            .add_systems(
                Update,
                (
                    drain_world_messages,
                    answer_pre_game,
                    drain_far_messages,
                    drain_creatures,
                ),
            );
        client.finish();
        client.cleanup();
        // `CrossbeamIo::new_pair`, with a spare sender to the client (`_keep_open`).
        let (to_client, client_rx) = crossbeam_channel::unbounded();
        let (to_server, server_rx) = crossbeam_channel::unbounded();
        let keep_open = to_client.clone();
        let client_io = CrossbeamIo::new(to_server, client_rx);
        let server_io = CrossbeamIo::new(to_client, server_rx);
        let auth = match (token, user_data) {
            (Some(token), _) => Authentication::Token(token),
            (None, None) => Authentication::Manual {
                server_addr: SERVER_ADDR,
                client_id,
                private_key: DEV_PRIVATE_KEY,
                protocol_id: PROTOCOL_ID,
            },
            // As the host's token service mints them.
            (None, Some(data)) => Authentication::Token(
                lightyear::netcode::ConnectToken::build(
                    SERVER_ADDR,
                    PROTOCOL_ID,
                    client_id,
                    DEV_PRIVATE_KEY,
                )
                .user_data(data)
                .generate()
                .unwrap(),
            ),
        };
        let ping = || {
            // Ping every frame: the clock syncs in a few steps.
            PingManager::new(PingConfig {
                ping_interval: Duration::ZERO,
            })
        };
        let client_entity = client
            .world_mut()
            .spawn((
                Client,
                ping(),
                ReplicationReceiver,
                NetcodeClient::new(auth, default()).unwrap(),
                client_io,
            ))
            .id();
        // What the UDP endpoint spawns for a new remote address. No `ReplicationSender`: the
        // server's `Add<LinkOf>` observer must insert it.
        let link = server
            .world_mut()
            .spawn((
                LinkOf {
                    endpoint: server_entity,
                },
                Link::default(),
                PeerAddr(SocketAddr::new(
                    std::net::IpAddr::V4(Ipv4Addr::LOCALHOST),
                    6000,
                )),
                Linked,
                server_io,
                ping(),
            ))
            .id();
        if host_link {
            server.world_mut().entity_mut(link).insert(HostLink);
        }
        client
            .world_mut()
            .resource_mut::<Time<Real>>()
            .update_with_instant(now);
        client.world_mut().trigger(Connect {
            entity: client_entity,
        });

        let mut net = Self {
            server,
            client,
            client_entity,
            link,
            now,
            hold: None,
            _keep_open: Box::new(keep_open),
        };
        net.step_until(|net| {
            net.client
                .world()
                .get::<Connected>(net.client_entity)
                .is_some()
                && net.server.world().get::<Connected>(net.link).is_some()
                && net
                    .client
                    .world()
                    .resource::<LocalTimelineSync>()
                    .is_synced()
        });
        net
    }
}

/// The shipped packs' rules of the blocks that hold stacks, open a screen or move stacks, and of what their slots take.
fn rules_of_containers(recipes: &RecipeTable) -> ContentRules {
    let mut shipped = game_content::test_support::shipped();
    let tags = game_content::test_support::shipped_item_tags(&shipped);
    shipped.rules.movers = game_content::blocks::load_moved(&shipped, &tags).unwrap();
    shipped.rules.slots =
        game_content::slot_rules::load_slot_rules(&shipped, &tags, recipes).unwrap();
    let all = ContentRules::new(&shipped.rules, &shipped.registry, Default::default());
    ContentRules {
        containers: all.containers,
        opens: all.opens,
        works: all.works,
        movers: all.movers,
        ..ContentRules::default()
    }
}
