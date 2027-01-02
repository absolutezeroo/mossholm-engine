//! The pre-game handshake: nothing before `Ready`, the snapshot, refusals.

use game_content::assets::AssetManifest;
use game_net::{IntentChannel, PreGameChannel};
use game_protocol::{AssetSet, PreGameToClient, PreGameToServer, RefusalReason};
use game_server::MainState as _;
use game_server::{
    ContentSnapshot, IntentLimits, LinkPhase, PreGameViolations, Sessions, SpawnPoint,
};
use game_sim::SimPos;
use lightyear::prelude::{MessageSender, NetworkTarget, Replicate, Transport};
use lightyear::transport::channel::ChannelKind;

use crate::support::{Handshake, Net, NetOptions, PreGame, registry, session_player};

/// The server's phase of the test link.
fn link_phase(net: &Net) -> Option<LinkPhase> {
    net.server.world().get::<LinkPhase>(net.link).cloned()
}

/// A connected client gets the content announced and nothing else: no player is
/// created, nothing is replicated and no chunk is sent until it answers `Ready` with the
/// announced hash; then its player spawns and the chunks come. A view distance asked before
/// `Ready` is kept for the spawn.
#[test]
fn nothing_is_replicated_nor_streamed_before_ready() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    net.view(&[5]);
    net.steps(60);
    let content = net.server.world().resource::<ContentSnapshot>();
    let announced = content.hash();
    let packs = content.packs().clone();
    let ids: Vec<_> = packs.as_slice().iter().map(|id| id.as_str()).collect();
    assert_eq!(ids, ["mossholm", "mossholm_survival"]);
    assert_eq!(
        net.client.world().resource::<PreGame>().received,
        [PreGameToClient::Announce {
            content_hash: announced,
            packs,
            assets: None,
        }]
    );
    assert!(matches!(
        link_phase(&net),
        Some(LinkPhase::AwaitingContent {
            announced: true,
            snapshot_sent: false,
            ..
        })
    ));
    assert!(
        session_player(&mut net).is_none(),
        "no player before `Ready`"
    );
    assert!(net.server_players().is_empty());
    assert_eq!(net.received().1, 0, "no chunk before `Ready`");
    assert!(net.view_answers().is_empty());

    let client = net.client_entity;
    net.client
        .world_mut()
        .get_mut::<MessageSender<PreGameToServer>>(client)
        .unwrap()
        .send::<PreGameChannel>(PreGameToServer::Ready {
            content_hash: announced,
        });
    net.step_until(|net| session_player(net).is_some());
    assert_eq!(link_phase(&net), Some(LinkPhase::Ready));
    net.step_until(|net| net.received().1 > 0);
    net.step_until(|net| !net.view_answers().is_empty());
    assert_eq!(
        net.view_answers(),
        [5],
        "the view asked before `Ready` is granted"
    );
}

/// A client whose `Ready` names another content is refused (it disconnects
/// itself, #1812) and never gets a player.
#[test]
fn a_ready_with_another_content_is_refused() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::OtherContent,
        ..NetOptions::default()
    });
    net.step_until(|net| {
        net.client
            .world()
            .resource::<PreGame>()
            .received
            .contains(&PreGameToClient::Refused(RefusalReason::HashMismatch))
    });
    assert_eq!(
        link_phase(&net),
        Some(LinkPhase::Refused(RefusalReason::HashMismatch))
    );
    net.steps(30);
    assert!(session_player(&mut net).is_none());
    assert_eq!(net.received().1, 0);
}

/// The snapshot is sent once, on request, and is the server's registry: it
/// verifies against the announced hash. A second request is ignored and counted.
#[test]
fn the_snapshot_is_sent_once_on_request_and_verifies() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    let client = net.client_entity;
    for _ in 0..2 {
        net.client
            .world_mut()
            .get_mut::<MessageSender<PreGameToServer>>(client)
            .unwrap()
            .send::<PreGameChannel>(PreGameToServer::RequestSnapshot);
    }
    let snapshots = |net: &Net| {
        net.client
            .world()
            .resource::<PreGame>()
            .received
            .iter()
            .filter_map(|message| match message {
                PreGameToClient::Snapshot(snapshot) => Some(snapshot.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    net.step_until(|net| !snapshots(net).is_empty());
    net.steps(30);
    let received = snapshots(&net);
    assert_eq!(received.len(), 1, "one snapshot per session");
    assert_eq!(
        net.server.world().get::<PreGameViolations>(net.link),
        Some(&PreGameViolations(1))
    );
    let announced = net.server.world().resource::<ContentSnapshot>().hash();
    let snapshot = received.first().unwrap();
    let verified = game_content::snapshot::verify_snapshot(
        game_content::ContentHash(announced.0),
        snapshot.decompressed_len,
        snapshot.payload.as_bytes(),
    )
    .unwrap();
    // The snapshot carries no aliases.
    assert_eq!(verified.registry(), &registry().without_aliases());
}

/// Client: the replicated entities it holds (anything with a `SimPos`: players).
fn client_bodies(net: &mut Net) -> usize {
    net.client
        .world_mut()
        .query::<&SimPos>()
        .iter(net.client.world())
        .count()
}

/// A link replicates nothing before `Ready`, not even the other players
/// (an entity replicated to every client stands in for one here). Failed while every link got
/// its `ReplicationSender` when created.
#[test]
fn no_entity_is_replicated_to_a_link_before_ready() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    net.server
        .world_mut()
        .spawn((SimPos(spawn), Replicate::to_clients(NetworkTarget::All)));
    net.steps(60);
    assert_eq!(client_bodies(&mut net), 0, "replicated before `Ready`");

    let announced = net.server.world().resource::<ContentSnapshot>().hash();
    let client = net.client_entity;
    net.client
        .world_mut()
        .get_mut::<MessageSender<PreGameToServer>>(client)
        .unwrap()
        .send::<PreGameChannel>(PreGameToServer::Ready {
            content_hash: announced,
        });
    // Its own player and the other one.
    net.step_until(|net| client_bodies(net) == 2);
}

/// Client: sends `messages` on the pre-game channel.
fn send_pre_game(net: &mut Net, messages: &[PreGameToServer]) {
    let client = net.client_entity;
    let mut sender = net
        .client
        .world_mut()
        .get_mut::<MessageSender<PreGameToServer>>(client)
        .unwrap();
    for message in messages {
        sender.send::<PreGameChannel>(message.clone());
    }
}

/// Messages out of turn are counted and change nothing: a second `Ready`
/// starts no second join, a snapshot request after `Ready` gets no snapshot, and a refused
/// link stays refused whatever it sends next.
#[test]
fn out_of_turn_pre_game_messages_are_counted_and_change_nothing() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    let hash = net.server.world().resource::<ContentSnapshot>().hash();
    let ready = PreGameToServer::Ready { content_hash: hash };
    send_pre_game(
        &mut net,
        &[ready.clone(), ready, PreGameToServer::RequestSnapshot],
    );
    net.step_until(|net| session_player(net).is_some());
    net.steps(30);
    assert_eq!(
        net.server.world().get::<PreGameViolations>(net.link),
        Some(&PreGameViolations(2))
    );
    assert_eq!(net.server_players().len(), 1, "one join");
    assert_eq!(net.server.world().resource::<Sessions>().refused(), 0);
    let received = &net.client.world().resource::<PreGame>().received;
    assert!(
        !received
            .iter()
            .any(|message| matches!(message, PreGameToClient::Snapshot(_))),
        "no snapshot after `Ready`"
    );

    let mut refused = Net::with(NetOptions {
        handshake: Handshake::OtherContent,
        ..NetOptions::default()
    });
    refused
        .step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::HashMismatch)));
    send_pre_game(
        &mut refused,
        &[
            PreGameToServer::Ready { content_hash: hash },
            PreGameToServer::RequestSnapshot,
        ],
    );
    refused.steps(30);
    assert_eq!(
        link_phase(&refused),
        Some(LinkPhase::Refused(RefusalReason::HashMismatch))
    );
    assert!(session_player(&mut refused).is_none());
}

/// A client that never answers `Ready` is refused at the pre-game timeout.
#[test]
fn a_client_silent_past_the_pre_game_timeout_is_refused() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        join: game_server::JoinLimits {
            pre_game_timeout_ticks: 20,
            ..game_server::JoinLimits::default()
        },
        ..NetOptions::default()
    });
    // Not before its timeout: still awaiting two ticks before it.
    let Some(LinkPhase::AwaitingContent { since, .. }) = link_phase(&net) else {
        panic!("refused before its timeout");
    };
    let elapsed = |net: &Net| {
        net.server
            .world()
            .resource::<game_sim::Tick>()
            .0
            .wrapping_sub(since.0)
    };
    net.step_until(|net| elapsed(net) >= 18);
    assert!(elapsed(&net) < 20, "stepped past the timeout");
    assert!(
        matches!(link_phase(&net), Some(LinkPhase::AwaitingContent { .. })),
        "refused before its timeout"
    );
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Timeout)));
    net.step_until(|net| {
        net.client
            .world()
            .resource::<PreGame>()
            .received
            .contains(&PreGameToClient::Refused(RefusalReason::Timeout))
    });
    assert!(session_player(&mut net).is_none());
}

/// A playing client that sends pre-game messages out of turn up to the limit is
/// refused and quarantined: its player despawned (its session ended), its link no longer
/// edits, streams nor replicates.
#[test]
fn a_client_past_the_violation_limit_is_refused_and_quarantined() {
    use game_server::ChunkStream;

    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let limit = game_server::JoinLimits::default().pre_game_violation_limit;
    let tolerated = vec![PreGameToServer::RequestSnapshot; limit as usize - 1];
    send_pre_game(&mut net, &tolerated);
    net.step_until(|net| {
        net.server.world().get::<PreGameViolations>(net.link) == Some(&PreGameViolations(limit - 1))
    });
    net.steps(10);
    assert_eq!(
        link_phase(&net),
        Some(LinkPhase::Ready),
        "refused below the limit"
    );
    assert!(session_player(&mut net).is_some());
    send_pre_game(&mut net, &[PreGameToServer::RequestSnapshot]);
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Violation)));
    net.step_until(|net| session_player(net).is_none());
    assert!(net.server_players().is_empty());
    assert_eq!(net.server.world().resource::<Sessions>().online(), 0);
    let link = net.server.world().entity(net.link);
    assert!(!link.contains::<game_server::EditLimiter>());
    assert!(!link.contains::<ChunkStream>());
    assert!(!link.contains::<lightyear::prelude::ReplicationSender>());
    assert_eq!(
        net.server.world().get::<PreGameViolations>(net.link),
        Some(&PreGameViolations(limit))
    );
}

/// Steps until the link is refused for its violations, and its player gone.
fn step_until_refused(net: &mut Net) {
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Violation)));
    net.step_until(|net| session_player(net).is_none());
}

/// Audit 2, SERVEUR-02: a client that sends what nobody can read is refused, at the limit of the
/// pre-game's violations. Failed before: lightyear stopped at the first of them in each frame, and
/// kept all the others of the link.
#[test]
fn a_client_that_sends_unreadable_messages_is_refused() {
    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let limit = game_server::JoinLimits::default().pre_game_violation_limit;
    for frame in 1..=limit {
        assert_eq!(link_phase(&net), Some(LinkPhase::Ready), "frame {frame}");
        let transport = net
            .client
            .world()
            .get::<Transport>(net.client_entity)
            .unwrap();
        for _ in 0..3 {
            transport
                .send_erased(
                    ChannelKind::of::<IntentChannel>(),
                    vec![0xff; 9].into(),
                    1.0,
                )
                .unwrap();
        }
        // Each in a frame of its own on the server.
        net.steps(3);
    }
    step_until_refused(&mut net);
}

/// Audit 2, SERVEUR-07: a client that sends messages only the server sends is refused. Failed
/// before: nobody read them, and each frame of them was a `warn` of lightyear.
#[test]
fn a_client_that_sends_messages_of_the_server_is_refused() {
    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let client = net.client_entity;
    net.client
        .world_mut()
        .entity_mut(client)
        .insert(MessageSender::<PreGameToClient>::default());
    let limit = game_server::JoinLimits::default().pre_game_violation_limit;
    let mut sender = net
        .client
        .world_mut()
        .get_mut::<MessageSender<PreGameToClient>>(client)
        .unwrap();
    for _ in 0..limit {
        sender.send::<PreGameChannel>(PreGameToClient::Refused(RefusalReason::Timeout));
    }
    step_until_refused(&mut net);
}

/// Audit 2, SERVEUR-05: past `max_intents_per_frame`, a client's intents are dropped, and a client
/// that goes past it again and again is refused; a burst within it changes nothing. Failed
/// before: each one was read, however many.
#[test]
fn a_client_that_floods_intents_is_refused() {
    let mut net = Net::new();
    net.step_until(|net| session_player(net).is_some());
    let max = IntentLimits::default().max_per_frame;
    let violations = |net: &Net| {
        net.server
            .world()
            .get::<PreGameViolations>(net.link)
            .copied()
    };
    let received = net.stream().view_requests;
    net.view(&vec![5; max / 2]);
    net.steps(10);
    let read = net.stream().view_requests - received;
    assert_eq!(usize::try_from(read).unwrap(), max / 2, "all of them");
    assert_eq!(violations(&net), Some(PreGameViolations(0)));

    let limit = game_server::JoinLimits::default().pre_game_violation_limit;
    for _ in 0..limit {
        net.view(&vec![5; 2 * max]);
        net.steps(3);
    }
    step_until_refused(&mut net);
}

/// Without a world database a `Ready` spawns its player in the same frame,
/// through commands; violations that arrive with it refuse the link, and the player spawned
/// that frame is despawned too (it survived while the refusal looked for players itself).
#[test]
fn a_player_spawned_in_the_frame_of_its_refusal_is_despawned() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        ..NetOptions::default()
    });
    let hash = net.server.world().resource::<ContentSnapshot>().hash();
    let limit = game_server::JoinLimits::default().pre_game_violation_limit as usize;
    let mut burst = vec![PreGameToServer::Ready { content_hash: hash }];
    burst.extend(vec![PreGameToServer::RequestSnapshot; limit + 1]);
    send_pre_game(&mut net, &burst);
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Violation)));
    net.steps(10);
    assert!(session_player(&mut net).is_none());
    assert!(net.server_players().is_empty());
    assert_eq!(net.server.world().resource::<Sessions>().online(), 0);
}

/// A link refused while its player loads gets no player when the load
/// answers, and its identity is free again.
#[test]
fn a_link_refused_while_its_player_loads_gets_no_player() {
    let (mut net, manual) = Net::with_manual_player_loads(NetOptions::default());
    let load = loop {
        if let Some(load) = manual.next() {
            break load;
        }
        net.steps(1);
    };
    let limit = game_server::JoinLimits::default().pre_game_violation_limit as usize;
    send_pre_game(&mut net, &vec![PreGameToServer::RequestSnapshot; limit]);
    net.step_until(|net| link_phase(net) == Some(LinkPhase::Refused(RefusalReason::Violation)));
    load.answer(Ok(game_persistence::PlayerLookup::Absent));
    net.steps(30);
    assert!(session_player(&mut net).is_none());
    assert!(net.server_players().is_empty());
    let sessions = net.server.world().resource::<Sessions>();
    assert_eq!(sessions.online(), 0);
    assert_eq!(sessions.joining(), 0, "the identity is free again");
}

/// A server with files names their list; a client asks for it, then for files, gets them in
/// parts that hold what the list says, and joins. Each request is taken once.
#[test]
fn the_packs_files_are_sent_once_on_request_and_hold_what_the_list_says() {
    let mut net = Net::with(NetOptions {
        handshake: Handshake::Silent,
        served_files: true,
        ..NetOptions::default()
    });
    let received = |net: &Net| net.client.world().resource::<PreGame>().received.clone();
    let send = |net: &mut Net, message: PreGameToServer| {
        let client = net.client_entity;
        net.client
            .world_mut()
            .get_mut::<MessageSender<PreGameToServer>>(client)
            .unwrap()
            .send::<PreGameChannel>(message);
    };
    net.step_until(|net| !received(net).is_empty());
    let Some(PreGameToClient::Announce {
        content_hash,
        assets: Some(listed),
        ..
    }) = received(&net).first().cloned()
    else {
        panic!("{:?}", received(&net));
    };

    send(&mut net, PreGameToServer::RequestManifest);
    send(&mut net, PreGameToServer::RequestManifest);
    net.step_until(|net| received(net).len() > 1);
    let PreGameToClient::Manifest(bytes) = received(&net)[1].clone() else {
        panic!("{:?}", received(&net));
    };
    let manifest = AssetManifest::decode(bytes.as_bytes()).unwrap();
    assert_eq!(manifest.hash(), listed.0);
    let files: Vec<(String, usize)> = manifest
        .iter()
        .map(|(path, entry)| (path.to_owned(), entry.len as usize))
        .collect();

    let all = AssetSet::of(0..u16::try_from(files.len()).unwrap());
    send(&mut net, PreGameToServer::RequestAssets(all.clone()));
    send(&mut net, PreGameToServer::RequestAssets(all));
    let parts = |net: &Net| {
        let mut contents = vec![Vec::new(); files.len()];
        for message in received(net) {
            if let PreGameToClient::AssetPart {
                file,
                offset,
                bytes,
            } = message
            {
                let so_far: &mut Vec<u8> = &mut contents[usize::from(file)];
                assert_eq!(offset as usize, so_far.len());
                so_far.extend_from_slice(bytes.as_bytes());
            }
        }
        contents
    };
    net.step_until(|net| {
        parts(net)
            .iter()
            .zip(&files)
            .all(|(got, (_, len))| got.len() == *len)
    });
    for (contents, (path, _)) in parts(&net).iter().zip(&files) {
        manifest.check(path, contents).unwrap();
    }
    // Each file once, though asked twice; the second requests are counted.
    let lists = (received(&net).iter())
        .filter(|message| matches!(message, PreGameToClient::Manifest(_)))
        .count();
    assert_eq!(lists, 1);
    assert_eq!(
        net.server.world().get::<PreGameViolations>(net.link),
        Some(&PreGameViolations(2))
    );

    send(&mut net, PreGameToServer::Ready { content_hash });
    net.step_until(|net| session_player(net).is_some());
}
