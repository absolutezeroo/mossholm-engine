//! Chunk streaming: the interest cylinder, the window and the byte budget, view distance.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::*;
use game_net::MAX_UNCONFIRMED_UPDATES;
use game_protocol::{ChunkPayload, PreGameToClient, RefusalReason, WorldToClient};
use game_server::{
    ChunkGeneration, ChunkHolders, ChunkMessages, ChunkResidency, ChunkStream, Interest,
    SpawnPoint, StreamingLimits, TileStream, WorldLimits, message_cost,
};
use game_server::{MainState as _, RealmBlocks};
use game_sim::SimPos;
use game_voxel::{ChunkPos, ChunkStorage, LocalPos, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::connection::ConnectionSystems;
use lightyear::prelude::{Link, MessageRegistry, NetworkTarget, Replicate, ReplicationSender};
use lightyear::transport::plugin::TransportSystems;

use crate::support::{Net, NetOptions, PreGame, Received, TempDir, leave, session_player};

/// Every chunk of the cylinder, generated on demand beyond the spawn area, arrives once,
/// strictly nearest first (no view bonus: the plain order; the view-aware order is tested in
/// `streaming/order.rs` and `streaming/client_state.rs`), equal to the server's.
#[test]
fn client_receives_its_chunks_nearest_first_and_its_own_player() {
    let interest = Interest::new(4, 2).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            view_bonus: 0,
            // The symmetric cylinder these expectations are written for: the reach toward
            // the ground has its own test, `a_player_high_above_the_ground_receives_it`.
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    let centre = net.spawn_chunk();
    let expected: Vec<_> = Net::wanted(interest, centre).into_iter().collect();
    assert!(expected.len() > 13 * 5, "more than the spawn area");
    // The world messages but what a player is told of itself, of the hour and of the sky.
    let world_messages = |net: &Net| -> Vec<WorldToClient> {
        net.client
            .world()
            .resource::<Received>()
            .messages
            .iter()
            .filter(|message| {
                !matches!(
                    message,
                    WorldToClient::CommandNames { .. }
                        | WorldToClient::DayTime(_)
                        | WorldToClient::Weather(_)
                        | WorldToClient::Gauges(_)
                        | WorldToClient::EmotesOffered { .. }
                )
            })
            .cloned()
            .collect()
    };
    net.step_until(|net| world_messages(net).len() >= expected.len());

    let server_world = net
        .server
        .world()
        .main_state::<RealmBlocks>()
        .unwrap()
        .0
        .clone();
    let received = &world_messages(&net);
    assert_eq!(received.len(), expected.len(), "one message per chunk");
    let mut positions: Vec<ChunkPos> = Vec::new();
    for message in received {
        let WorldToClient::ChunkData { pos, payload, .. } = message else {
            panic!("unexpected {message:?}");
        };
        let chunk = match payload {
            ChunkPayload::Uniform(block) => ChunkStorage::Uniform(*block),
            ChunkPayload::Encoded(bytes) => {
                ChunkStorage::decode_compressed(bytes.as_bytes()).unwrap()
            }
        };
        assert!(
            LocalPos::all().all(|l| server_world.block(pos.block(l)) == Some(chunk.get(l))),
            "{pos:?} differs from the server's"
        );
        positions.push(*pos);
    }
    let distance = |pos: &ChunkPos| game_server::distance_squared(centre, *pos);
    assert!(
        positions.is_sorted_by_key(distance),
        "nearest first: {positions:?}"
    );
    positions.sort();
    assert_eq!(positions, expected, "every chunk of the cylinder, once");

    let player = net.own_player();
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    let players = net.server_players();
    let [(_, pos)] = players.as_slice() else {
        panic!("one player expected: {players:?}");
    };
    // Spawned standing on the surface: without input, it stays there.
    assert_eq!(pos.0, spawn);
    assert_eq!(net.client.world().get::<SimPos>(player), Some(pos));
}

/// INV-18: the client never names a chunk. The client -> server messages are the inputs and
/// `ClientIntent` (edit requests: a targeted block, never a chunk to send); a new
/// registration must be reviewed (ChunkAck: bounded, rate limited).
#[test]
fn no_message_lets_a_client_ask_for_a_chunk() {
    let net = Net::new();
    let registry = net.server.world().resource::<MessageRegistry>();
    let names: Vec<_> = (0..)
        .map_while(|id| registry.kind_map.kind(id))
        .filter_map(|kind| registry.kind_map.name(kind))
        .collect();
    assert_eq!(
        names,
        [
            // lightyear's own: clock sync, protocol check, replication metadata.
            "lightyear_sync::ping::message::Ping",
            "lightyear_sync::ping::message::Pong",
            "lightyear::protocol::ProtocolCheck",
            "lightyear_replication::metadata::SenderMetadata",
            // Server -> client only (`NetworkDirection::ServerToClient`).
            "game_protocol::world::WorldToClient",
            // Client -> server: movement inputs, validated by `validate_inputs` and
            // `authorize_controlled_targets`.
            "lightyear_inputs::input_message::InputMessage<lightyear_inputs_native::input_message::NativeStateSequence<game_net::input::MoveAction>>",
            // Client -> server: edit intents, validated by `game_server::edit`.
            "game_protocol::edit::ClientIntent",
            // Server -> client only: the pre-game handshake (protocol v9).
            "game_protocol::pre_game::PreGameToClient",
            // Client -> server: `RequestSnapshot` asks for the registry, once per session,
            // never for a chunk; `Ready` names a content hash. Both fixed-size (N8-2).
            "game_protocol::pre_game::PreGameToServer",
            // Server -> client only: the far view's tiles (ADR 0046), which the server alone
            // chooses; the client sends only a radius and acks (`ClientIntent`).
            "game_protocol::far::FarToClient",
            // Server -> client only: inventories and screens (ADR 0025). What a client asks of
            // them is a `ClientIntent` naming slots, sessions and indexes, never a chunk.
            "game_protocol::ui::UiToClient",
            // Server -> client only: the creatures near the player (ADR 0096), of chunks the client holds.
            "game_protocol::creatures::CreaturesToClient",
        ],
        "{names:#?}"
    );
}

/// ADR 0014: the window is never exceeded, an ack frees at most the chunks in flight
/// (the excess is counted and ignored), and a flood of acks in one frame is bounded.
#[test]
fn window_is_never_exceeded_and_excess_acks_are_ignored() {
    let limits = StreamingLimits {
        window: 4,
        // Counted, not throttled: this test is about the window.
        ack_abuse_threshold: 65_536,
        ..StreamingLimits::default()
    };
    let mut net = Net::with(NetOptions {
        limits,
        auto_ack: false,
        ..NetOptions::default()
    });
    net.steps(20);
    assert_eq!(net.received().1, 4, "4 chunks, then nothing without an ack");
    assert_eq!(net.stream().chunks().in_flight_len(), 4);

    net.ack(&[2]);
    net.steps(20);
    assert_eq!(net.received().1, 6, "2 slots freed, 2 more chunks");
    assert_eq!(net.stream().chunks().in_flight_len(), 4);

    // 4 in flight: 996 of this ack are excess. It cannot open the window wider.
    net.ack(&[1000]);
    net.steps(20);
    let stream = net.stream();
    assert_eq!(stream.excess_acks, 996);
    assert_eq!(stream.acked, 6);
    assert_eq!(net.received().1, 10);
    assert_eq!(stream.chunks().in_flight_len(), 4);

    // A flood of acks: at most a window of them is read per frame, every ack past the
    // chunks in flight is wasted, and the window still holds.
    net.ack(&[1; 50]);
    net.steps(20);
    let flooded = net.stream();
    assert_eq!(flooded.acked, 10);
    assert_eq!(
        (flooded.excess_acks - stream.excess_acks) + flooded.dropped_acks,
        46
    );
    assert!(flooded.dropped_acks > 0, "per-frame cap");
    assert_eq!(flooded.chunks().in_flight_len(), 4);
    assert_eq!(net.received().1, 14);
}

/// A client that says it has its chunks and asks for another view distance every tick, while its
/// packets acknowledge nothing: the server stops sending once lightyear holds a burst and half a
/// second of budget for it. Failed before: every tick's budget was added to what it held, for as
/// long as the client went on.
#[test]
fn a_client_whose_packets_confirm_nothing_stops_growing_the_servers_memory() {
    let interest = Interest::new(5, 1).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            window: 256,
            bytes_per_tick: 2_000,
            burst_bytes: 8_000,
            view_cooldown_ticks: 1,
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    let wanted = Net::wanted(interest, net.spawn_chunk());
    net.step_until(|net| net.received().0 == wanted);
    // From here the client's app stands still: its link is up, its packets confirm nothing. The
    // test does what its messages would (the server never knew the difference).
    let mut sent = Vec::new();
    for tick in 0..60 {
        let mut stream = net
            .server
            .world_mut()
            .get_mut::<ChunkStream>(net.link)
            .unwrap();
        let in_flight = u16::try_from(stream.chunks().in_flight_len()).unwrap();
        if in_flight > 0 {
            stream.ack(in_flight, 0);
        }
        // The far columns are unloaded, then sent again, from the server's cache.
        stream.request_view(if tick % 2 == 0 { 2 } else { 5 });
        net.server_step();
        sent.push(net.stream().sent_bytes);
    }
    assert!(!net.stream().throttled(), "nothing it said was abusive");
    assert_eq!(sent[40], sent[59], "the stream stopped: {sent:?}");
    let held = net.unconfirmed().total();
    let most = 8_000 + 15 * 2_000;
    assert!((most..2 * most).contains(&held), "{held}");
}

/// A client that only sends edits and commands, and confirms none of the answers: they are a few
/// bytes each, so lightyear's 65,536 message numbers would come round to messages it still holds
/// long before the bytes add up. The link is cut off half way. Failed before: only the bytes
/// counted, and nothing stopped the answers. It is refused like any other: its player leaves the
/// world, and nothing of the world is kept for it.
#[test]
fn a_flood_of_small_messages_never_confirmed_cuts_the_link_off() {
    let mut net = Net::with(NetOptions::near());
    net.step_until(|net| session_player(net).is_some());
    net.cut_off();
    net.steps(2);
    assert!(session_player(&mut net).is_none());
    // Nothing of the world any more: not even the chunks of a wider view.
    net.view(&[3]);
    for _ in 0..30 {
        net.step();
        assert_eq!(net.unconfirmed().span(), 0);
    }
    let link = net.server.world().entity(net.link);
    assert!(!link.contains::<ReplicationSender>());
    assert!(!link.contains::<ChunkStream>());
    assert!(!link.contains::<TileStream>());
}

/// A link cut off is refused: its client is told, which makes it leave (it may come back), its
/// player is saved where it was and its session ends, once, and the server lets the chunks around
/// it go. Failed before: the link kept its streams and nobody told the client, so that the server
/// generated and kept all of the view it asked for, for as long as the link stayed.
#[test]
fn a_link_cut_off_is_refused_and_the_server_lets_its_chunks_go() {
    use game_persistence::{DbSettings, IdentityKey, PlayerLookup, WorldDb};
    use game_server::ChunkSaves;
    use game_server::{SessionPlayer, Sessions};

    #[derive(Resource, Default)]
    struct Ended(u32);

    let dir = TempDir::new("cut-off");
    let db = WorldDb::open(&dir.path().join("world.sqlite"), DbSettings::default()).unwrap();
    let loads = db.player_loads.clone();
    let interest = Interest::new(4, 1).unwrap();
    let options = NetOptions {
        limits: StreamingLimits {
            interest,
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        world: WorldLimits {
            unload_delay_ticks: 15,
            ..WorldLimits::default()
        },
        // Only the leave saves the player.
        join: game_server::JoinLimits {
            save_interval_ticks: 18_000,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    };
    let (mut net, writer) = Net::with_database(db, options);
    net.server.init_resource::<Ended>().add_observer(
        |_: On<'_, '_, Remove<SessionPlayer>>, mut ended: ResMut<'_, Ended>| ended.0 += 1,
    );
    net.step_until(|net| session_player(net).is_some());
    let home = net.spawn_chunk();
    let wanted = Net::wanted(interest, home);
    net.step_until(|net| wanted.is_subset(&net.received().0));
    let around: Vec<_> = net
        .received()
        .0
        .into_iter()
        .filter(|&pos| {
            let residency = net.server.world().main_state::<ChunkResidency>().unwrap();
            !residency.is_pinned(pos)
        })
        .collect();
    assert!(!around.is_empty() && around.iter().all(|&pos| net.server_has(pos)));

    // One block aside: somewhere it was never saved.
    let (session, feet) = session_player(&mut net).unwrap();
    let aside = SubBlockPos::new(
        feet.0.x + SUB_BLOCK_UNITS,
        feet.0.y + SUB_BLOCK_UNITS,
        feet.0.z,
    );
    net.teleport(aside);
    net.cut_off();
    net.step_until(|net| {
        let received = &net.client.world().resource::<PreGame>().received;
        received.contains(&PreGameToClient::Refused(RefusalReason::Timeout))
    });
    assert!(session_player(&mut net).is_none());
    // All it can ask for is a wider view.
    net.view(&[32]);
    net.step_until(|net| around.iter().all(|&pos| !net.server_has(pos)));
    assert!(
        net.server
            .world()
            .main_state::<ChunkHolders>()
            .unwrap()
            .is_empty()
    );
    assert_eq!(net.server.world().resource::<Sessions>().online(), 0);
    assert_eq!(net.server.world().resource::<Ended>().0, 1);

    net.step_until(|net| {
        let saves = net.server.world().resource::<ChunkSaves>();
        !saves.is_player_unconfirmed(session.player)
    });
    let found = loads.load_blocking(IdentityKey::dev_client(1));
    let Ok(PlayerLookup::Found(stored)) = &found else {
        panic!("not saved: {found:?}");
    };
    assert_eq!(
        (stored.player, stored.session),
        (session.player, session.session)
    );
    assert_eq!(
        (stored.snapshot.pos.x, stored.snapshot.pos.z),
        (aside.x, aside.z)
    );
    drop(net);
    writer.shutdown().unwrap();
}

/// Client: what its game sends, acknowledgements included, never leaves.
fn lose_everything(mut links: Query<'_, '_, &mut Link>) {
    for mut link in &mut links {
        link.send.drain().for_each(drop);
    }
}

/// A client whose packets keep its link up and confirm nothing, while entities come and go: the
/// replication's messages are few and small, but lightyear keeps each of them and sends it again
/// for ever. Failed before: nothing counted them, and the link was never cut off.
#[test]
fn a_client_that_confirms_nothing_of_the_replication_is_cut_off() {
    let mut net = Net::with(NetOptions::near());
    net.step_until(|net| session_player(net).is_some());
    net.step_until(|net| {
        net.stream().chunks().queued_len() == 0
            && net.unconfirmed().span() == 0
            && net.unconfirmed().updates() == 0
    });
    // Netcode's own packets, which keep the link up, still go.
    net.client.add_systems(
        PostUpdate,
        lose_everything
            .after(TransportSystems::Send)
            .before(ConnectionSystems::Send),
    );
    let feet = SimPos(net.server.world().main_state::<SpawnPoint>().unwrap().0);
    let mut last = None;
    let mut come_and_go = |net: &mut Net| {
        let world = net.server.world_mut();
        if let Some(gone) = last.take() {
            world.despawn(gone);
        }
        let new = world.spawn((feet, Replicate::to_clients(NetworkTarget::All)));
        last = Some(new.id());
    };
    for _ in 0..MAX_UNCONFIRMED_UPDATES / 2 {
        come_and_go(&mut net);
        net.step();
    }
    assert!(!net.stream().cut_off(), "half way");
    net.step_until(|net| {
        come_and_go(net);
        net.stream().cut_off()
    });
    net.steps(2);
    assert!(session_player(&mut net).is_none());
    let link = net.server.world().entity(net.link);
    assert!(!link.contains::<ReplicationSender>());
    let held = net.unconfirmed().updates();
    for _ in 0..30 {
        come_and_go(&mut net);
        net.step();
    }
    assert_eq!(net.unconfirmed().updates(), held, "nothing more for it");
}

/// Server: the chunks some client holds, counted by a walk over every stream, are those
/// `ChunkHolders` gives. How many.
#[track_caller]
fn check_holders(net: &mut Net) -> usize {
    let world = net.server.world_mut();
    let mut walked: BTreeMap<ChunkPos, u32> = BTreeMap::new();
    for stream in world.query::<&ChunkStream>().iter(world) {
        for pos in stream.chunks().held().filter(|_| !stream.cut_off()) {
            *walked.entry(pos).or_default() += 1;
        }
    }
    let holders = world.main_state::<ChunkHolders>().unwrap();
    assert_eq!(holders.len(), walked.len());
    for (pos, count) in &walked {
        assert_eq!(holders.count(*pos), *count, "{pos:?}");
    }
    walked.len()
}

/// Audit 2, PERFORMANCE-05: the count of the clients that hold each chunk follows what is sent and
/// unloaded, whatever makes a chunk leave: a move, a teleport, another view distance, the link cut
/// off, the client gone.
#[test]
fn the_holders_of_each_chunk_are_what_a_walk_over_the_streams_finds() {
    /// Checked at each step, until the client has all of its new view.
    fn follow(net: &mut Net) {
        for _ in 0..5 {
            net.step();
            check_holders(net);
        }
        net.step_until(|net| check_holders(net) > 0 && net.stream().chunks().queued_len() == 0);
    }
    let mut options = NetOptions::near();
    options.limits.max_view_radius = Some(4);
    let mut net = Net::with(options);
    let home = net.spawn_chunk();
    net.step_until(|net| session_player(net).is_some());
    for away in [0, 1, 2, 12, 11] {
        net.hold_in(home.offset(away, 0, 0));
        follow(&mut net);
    }
    for radius in [4, 2] {
        net.view(&[radius]);
        follow(&mut net);
    }
    net.hold = None;
    leave(&mut net);
    net.step_until(|net| check_holders(net) == 0);

    let mut net = Net::with(NetOptions::near());
    net.step_until(|net| session_player(net).is_some() && check_holders(net) > 0);
    net.cut_off();
    assert_eq!(check_holders(&mut net), 0);
}

/// ADR 0014: moving away from the spawn streams the chunks generated on
/// demand around the new chunk and unloads what leaves the retained cylinder (R + 2), keeping
/// the rest (hysteresis); coming back streams the unloaded chunks again.
#[test]
fn crossing_chunks_streams_generated_chunks_and_unloads_with_hysteresis() {
    let interest = Interest::new(2, 1).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            window: 8,
            // The symmetric cylinder these expectations are written for: the reach toward
            // the ground has its own test, `a_player_high_above_the_ground_receives_it`.
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    let home = net.spawn_chunk();
    net.hold_in(home);
    let first = Net::wanted(interest, home);
    assert!(first.len() > 8, "several windows");
    net.step_until(|net| net.received().0 == first);

    // Four chunks east, beyond the spawn area: generated on demand and sent, the far side of
    // the old cylinder is unloaded, the near side is kept.
    let east = home.offset(4, 0, 0);
    assert!(!net.server_has(east), "not generated yet");
    net.hold_in(east);
    let retained = interest.retained();
    let kept: BTreeSet<_> = first
        .iter()
        .copied()
        .filter(|&pos| retained.contains(east, pos))
        .collect();
    assert!(!kept.is_empty() && kept.len() < first.len());
    assert!(
        kept.iter().any(|&pos| !interest.contains(east, pos)),
        "some kept only by the hysteresis"
    );
    let now_held: BTreeSet<_> = Net::wanted(interest, east).union(&kept).copied().collect();
    let unloaded = first.len() - kept.len();
    net.step_until(|net| net.received().0 == now_held);
    assert_eq!(net.client.world().resource::<Received>().unloads, unloaded);
    net.steps(10);
    assert_eq!(net.received().0, now_held, "nothing more");

    // Back home: the unloaded chunks are queued and sent again; the east side beyond the
    // retained cylinder is unloaded.
    let sent = net.received().1;
    net.hold_in(home);
    let back: BTreeSet<_> = first
        .union(
            &Net::wanted(interest, east)
                .into_iter()
                .filter(|&pos| retained.contains(home, pos))
                .collect(),
        )
        .copied()
        .collect();
    net.step_until(|net| net.received().0 == back);
    assert_eq!(net.received().1, sent + unloaded);
    let stream = net.stream();
    assert_eq!((stream.excess_acks, stream.dropped_acks), (0, 0));
}

/// ADR 0014 amendment of 2026-12-20 (the owner's report: the sea floor missing under a
/// flight): a player held far above the generated ground has its cylinder reach down to it,
/// through the server's real `stream_chunks`, sky and generator, and receives the ground's
/// chunk under it.
#[test]
fn a_player_high_above_the_ground_receives_it() {
    let interest = Interest::new(2, 1).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            window: 64,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    // Eight chunk columns east, far from everything sent at the spawn: first high up, until
    // the server knows the ground there.
    let far = net.spawn_chunk().offset(8, 0, 0);
    let ground_near = |net: &Net| {
        net.server
            .world()
            .main_state::<game_server::ServerSky>()
            .unwrap()
            .ground_near(far.x, far.z)
    };
    net.hold_in(far.offset(0, 10, 0));
    net.step_until(|net| ground_near(net).is_some());
    let ground = ground_near(&net).unwrap();
    // Six layers above that ground: a half-height of 1 draws only the player's layer.
    let high = ChunkPos::new(far.x, ground + 6, far.z);
    let floor = ChunkPos::new(far.x, ground, far.z);
    assert!(!interest.drawn().contains(high, floor));
    assert!(!net.received().0.contains(&floor), "not sent before");
    net.hold_in(high);
    net.step_until_or(
        |net| {
            let stream = net.stream();
            stream.chunks().centre() == Some(high)
                && stream.chunks().interest().below() == 8
                && net.received().0.contains(&floor)
        },
        |net| {
            let stream = net.stream();
            format!(
                "centre {:?}, below {}, queue {:?}",
                stream.chunks().centre(),
                stream.chunks().interest().below(),
                stream.chunks().queue_cursor()
            )
        },
    );
    assert!(
        net.stream()
            .chunks()
            .interest()
            .drawn()
            .contains(high, floor)
    );
}

/// A player walking east, chunk after chunk, receives the chunks generated ahead of
/// it, nearest first; the server drops the unmodified chunks no player wants after the delay
/// (never those the client still holds, nor the pinned spawn area).
#[test]
fn walking_away_generates_ahead_and_unloads_behind() {
    let interest = Interest::new(2, 1).unwrap();
    let delay = 15;
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            // The symmetric cylinder these expectations are written for: the reach toward
            // the ground has its own test, `a_player_high_above_the_ground_receives_it`.
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        world: WorldLimits {
            unload_delay_ticks: delay,
            ..WorldLimits::default()
        },
        ..NetOptions::default()
    });
    let home = net.spawn_chunk();
    let retained = interest.retained();
    let mut held = BTreeSet::new();
    for step in 0..=10 {
        let here = home.offset(step, 0, 0);
        net.hold_in(here);
        let wanted = Net::wanted(interest, here);
        net.step_until(|net| wanted.is_subset(&net.received().0));
        held = net.received().0;
        assert!(
            held.iter().all(|&pos| retained.contains(here, pos)),
            "the client holds only its retained cylinder"
        );
    }
    let generated = net.server.world().resource::<ChunkGeneration>().generated;
    assert!(
        generated >= 10 * 3 * 3,
        "a new slice of chunks per step: {generated}"
    );

    // Behind the player, beyond its retained cylinder and the spawn area: dropped once idle.
    let end = home.offset(10, 0, 0);
    let behind: Vec<_> = Net::wanted(interest, home)
        .into_iter()
        .filter(|&pos| !retained.contains(end, pos))
        .filter(|&pos| {
            !net.server
                .world()
                .main_state::<ChunkResidency>()
                .unwrap()
                .is_pinned(pos)
        })
        .chain((3..6).map(|x| home.offset(x, 0, 0)))
        .collect();
    net.step_until(|net| behind.iter().all(|&pos| !net.server_has(pos)));
    assert!(
        held.iter().all(|&pos| net.server_has(pos)),
        "what the client holds stays loaded"
    );
    assert!(net.server_has(home), "the spawn area is pinned");
    assert!(
        net.server
            .world()
            .main_state::<ChunkResidency>()
            .unwrap()
            .unloaded
            > 0
    );
}

/// A modified client acknowledges a full window every frame without reading anything: the
/// window no longer limits it, the server-side byte budget does (each tick sends at most the
/// budget plus one chunk of overdraft, and some ticks stop on the budget with room left in the
/// window), and its excess acks throttle the link to an eighth of the budget.
#[test]
fn a_client_acking_everything_instantly_gets_the_byte_budget_then_is_throttled() {
    // A small budget: compressed chunks (protocol v8) are a few hundred bytes each, and the
    // test world must outlast ten ticks of it.
    let (window, rate) = (8_u16, 1024_u64);
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest: Interest::DEFAULT,
            window: usize::from(window),
            bytes_per_tick: 1024,
            burst_bytes: 1024,
            ack_abuse_threshold: 40,
            ..StreamingLimits::default()
        },
        // No ack while connecting: at most a window is sent before the flood starts.
        auto_ack: false,
        ..NetOptions::default()
    });
    let costs: Vec<u64> = net
        .server
        .world()
        .main_state::<ChunkMessages>()
        .unwrap()
        .0
        .values()
        .map(|m| message_cost(m) as u64)
        .collect();
    let largest = *costs.iter().max().unwrap();
    assert!(
        costs.iter().sum::<u64>() > 10 * rate,
        "the world outlasts the budget"
    );
    net.client.world_mut().resource_mut::<Received>().flood_ack = Some(window);
    let mut before = net.stream();
    assert!(!before.throttled());
    let (mut budget_bound, mut throttled_bytes) = (0, 0);
    for _ in 0..120 {
        net.step();
        let after = net.stream();
        let sent = after.sent_bytes - before.sent_bytes;
        let budget = if before.throttled() { rate / 8 } else { rate };
        // At most the budget of one tick, plus one chunk of overdraft (never split).
        assert!(sent <= budget + largest, "{sent} > {budget} + {largest}");
        let chunks = after.chunks();
        assert!(chunks.in_flight_len() <= usize::from(window));
        // Stopped by the budget: the next chunk is generated, and there is room in the
        // window.
        let next_ready = chunks.next_queued().is_some_and(|pos| {
            net.server
                .world()
                .main_state::<ChunkMessages>()
                .unwrap()
                .revision(pos)
                .is_some()
        });
        if !after.throttled() && next_ready && chunks.in_flight_len() < usize::from(window) {
            budget_bound += 1;
        }
        if before.throttled() {
            throttled_bytes += sent;
        }
        before = after;
    }
    assert!(
        budget_bound > 0,
        "the budget, not the window, bounded a tick"
    );
    assert!(before.throttled(), "excess acks past the threshold");
    assert!(before.excess_acks + before.dropped_acks >= 40);
    assert!(
        throttled_bytes > 0,
        "a throttled link is slowed, not stopped"
    );
}

/// ADR 0014, amendment of 2026-12-10: a view distance request is capped by the server's
/// maximum and answered with the granted radius, then the link's cylinder follows it (generated
/// on demand); a request below the protocol's range is clamped, and shrinking unloads only
/// what leaves the new retained cylinder.
#[test]
fn a_view_distance_request_is_capped_clamped_answered_and_streamed() {
    let interest = Interest::new(2, 1).unwrap();
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest,
            max_view_radius: Some(5),
            view_cooldown_ticks: 1,
            // The symmetric cylinder these expectations are written for: the reach toward
            // the ground has its own test, `a_player_high_above_the_ground_receives_it`.
            ground_layers: 0,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    let home = net.spawn_chunk();
    net.hold_in(home);
    let first = Net::wanted(interest, home);
    net.step_until(|net| net.received().0 == first);
    assert_eq!(
        net.stream().view_radius(),
        2,
        "no request yet: streaming_radius"
    );

    // Asks for 9: the server's cap, 5, is granted and streamed.
    net.view(&[9]);
    net.step_until(|net| !net.view_answers().is_empty());
    assert_eq!(net.view_answers(), [5]);
    let large = Interest::new(5, 1).unwrap();
    let wide = Net::wanted(large, home);
    net.step_until(|net| net.received().0 == wide);
    assert_eq!(net.stream().clamped_view_requests, 0);

    // Asks for 0: clamped to 2. Only the chunks outside the new retained cylinder (R + 2)
    // are unloaded, before the answer on the same ordered channel.
    let unloads = net.client.world().resource::<Received>().unloads;
    net.view(&[0]);
    net.step_until(|net| net.view_answers().len() == 2);
    assert_eq!(net.view_answers(), [5, 2]);
    let kept: BTreeSet<_> = wide
        .iter()
        .copied()
        .filter(|&pos| interest.retained().contains(home, pos))
        .collect();
    assert!(kept.len() < wide.len());
    assert_eq!(net.received().0, kept, "unloads arrive before the answer");
    assert_eq!(
        net.client.world().resource::<Received>().unloads - unloads,
        wide.len() - kept.len()
    );
    let stream = net.stream();
    assert_eq!((stream.view_radius(), stream.clamped_view_requests), (2, 1));
    net.steps(10);
    assert_eq!(net.received().0, kept, "nothing more is sent");
}

/// A flood of view distance requests: the server applies one per cooldown, the latest pending
/// one, answers each applied request once, and counts the requests it replaced.
#[test]
fn view_distance_requests_are_rate_limited_and_the_latest_wins() {
    let cooldown = 10;
    let mut net = Net::with(NetOptions {
        limits: StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            max_view_radius: Some(4),
            view_cooldown_ticks: cooldown,
            ..StreamingLimits::default()
        },
        ..NetOptions::default()
    });
    // One frame: four requests, read together; the last one wins.
    net.view(&[3, 4, 2, 3]);
    net.step_until(|net| !net.view_answers().is_empty());
    net.steps(2);
    assert_eq!(net.view_answers(), [3]);
    let stream = net.stream();
    assert_eq!(
        (stream.view_requests, stream.superseded_view_requests),
        (4, 3)
    );
    // The next request waits for the cooldown: not applied in the next few ticks.
    net.view(&[4]);
    net.steps(5);
    assert_eq!(net.view_answers(), [3], "still cooling down");
    net.step_until(|net| net.view_answers().len() == 2);
    assert_eq!(net.view_answers(), [3, 4]);
    assert_eq!(net.stream().view_radius(), 4);
}
