//! LAN: the UDP opening, and guests identified by their connect token.

use std::net::{Ipv4Addr, SocketAddr};

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use game_net::{DEV_PRIVATE_KEY, NetClientPlugin, PROTOCOL_ID};
use game_protocol::{PreGameToClient, RefusalReason};
use game_server::{LinkIdentity, SessionPlayer};
use game_sim::{Blocks, LocalTickPlugin, SimPlugin};
use lightyear::prelude::client::{Client, Connect, NetcodeClient};
use lightyear::prelude::{Authentication, Connected, LinkOf, PeerAddr, ReplicationReceiver};

use crate::support::{
    DEADLINE, Net, NetOptions, PreGame, SERVER_ADDR, TempDir, leave, registry, session_player,
};

/// Step LAN-1 (ADR 0018 amendment of 2026-12-12): a server already started on its in-memory
/// host link (the integrated server) opens to UDP, and a second client joins it over UDP
/// while the host stays connected: netcode serves both transports at once. Read in the
/// lightyear 0.31.0 sources, proved here.
#[test]
fn a_started_server_opens_to_udp_and_serves_both_links() {
    use lightyear::prelude::endpoint::UdpLinkOfIO;
    use lightyear::prelude::server::NetcodeServer;
    use lightyear::prelude::{LocalAddr, UdpIo};

    let mut net = Net::new();
    let server_entity = {
        let world = net.server.world_mut();
        world
            .query_filtered::<Entity, With<NetcodeServer>>()
            .single(world)
            .unwrap()
    };
    let bound = game_server::lan::open_lan(
        net.server.world_mut(),
        server_entity,
        SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
    )
    .unwrap();
    assert_ne!(bound.port(), 0, "the OS picked a port");

    let mut guest = App::new();
    guest
        .add_plugins((MinimalPlugins, NetClientPlugin))
        .add_plugins(SimPlugin.build().disable::<LocalTickPlugin>())
        .insert_resource(Blocks(registry()));
    guest.finish();
    guest.cleanup();
    let auth = Authentication::Manual {
        server_addr: bound,
        client_id: 2,
        private_key: DEV_PRIVATE_KEY,
        protocol_id: PROTOCOL_ID,
    };
    let guest_entity = guest
        .world_mut()
        .spawn((
            Client,
            ReplicationReceiver,
            NetcodeClient::new(auth, default()).unwrap(),
            UdpIo::default(),
            LocalAddr(SocketAddr::new(
                std::net::IpAddr::V4(Ipv4Addr::LOCALHOST),
                0,
            )),
            PeerAddr(bound),
        ))
        .id();
    guest.world_mut().trigger(Connect {
        entity: guest_entity,
    });
    let deadline = std::time::Instant::now() + DEADLINE;
    while guest.world().get::<Connected>(guest_entity).is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "the UDP guest never connected"
        );
        net.step();
        guest.insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        guest.update();
    }
    // Past netcode's 3 s client timeout: both links are still served, the host's in memory
    // and the guest's over UDP (a server that stopped serving one would have dropped it).
    for _ in 0..150 {
        net.step();
        guest.insert_resource(TimeUpdateStrategy::ManualInstant(net.now));
        guest.update();
    }
    let udp_links = {
        let world = net.server.world_mut();
        world
            .query_filtered::<(), (With<LinkOf>, With<Connected>, With<UdpLinkOfIO>)>()
            .iter(world)
            .count()
    };
    assert_eq!(udp_links, 1, "the guest's link, over UDP");
    assert!(
        net.server.world().get::<Connected>(net.link).is_some(),
        "the host's link"
    );
    assert!(
        net.client
            .world()
            .get::<Connected>(net.client_entity)
            .is_some()
    );
    assert!(guest.world().get::<Connected>(guest_entity).is_some());
}

/// `open_lan` on a port another socket holds fails, leaves the server as it was (the host
/// still served), and a later opening on a free port works.
#[test]
fn a_failed_lan_opening_changes_nothing_and_can_be_retried() {
    use lightyear::prelude::server::{NetcodeServer, ServerUdpIo};

    let mut net = Net::new();
    // As `add_server_plugins` does: the bind's error is logged, never a panic.
    net.server.set_error_handler(bevy::ecs::error::warn);
    let server_entity = {
        let world = net.server.world_mut();
        world
            .query_filtered::<Entity, With<NetcodeServer>>()
            .single(world)
            .unwrap()
    };
    let taken = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let error = game_server::lan::open_lan(
        net.server.world_mut(),
        server_entity,
        taken.local_addr().unwrap(),
    )
    .unwrap_err();
    assert!(
        matches!(error, game_server::lan::LanError::Bind(_)),
        "{error}"
    );
    assert!(
        net.server
            .world()
            .get::<ServerUdpIo>(server_entity)
            .is_none()
    );
    net.steps(5);
    assert!(net.server.world().get::<Connected>(net.link).is_some());
    game_server::lan::open_lan(
        net.server.world_mut(),
        server_entity,
        SocketAddr::new(std::net::IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
    )
    .unwrap();
}

/// The identity the server recorded on the client's link, once it has one.
fn link_identity(net: &mut Net) -> Option<game_persistence::IdentityKey> {
    net.server
        .world()
        .get::<LinkIdentity>(net.link)
        .map(|id| id.0.clone())
}

/// Step LAN-2: on a server resolving LAN guests (the integrated server), a guest is the device
/// its connect token names; the same token on a dedicated server is still a development client
/// (anyone with the dev key mints those, user data included). Fails if the server ignores the
/// user data, or reads it without `LanIdentities`.
#[test]
fn a_lan_guest_is_the_device_its_token_names_on_the_integrated_server_only() {
    let device = game_protocol::DeviceId([7; 16]);
    let data = game_protocol::device_user_data(device);
    let mut lan = Net::with(NetOptions {
        client_id: 9,
        user_data: Some(data),
        lan_identities: true,
        ..NetOptions::default()
    });
    lan.step_until(|net| link_identity(net).is_some());
    assert_eq!(
        link_identity(&mut lan),
        Some(game_persistence::IdentityKey::lan_device([7; 16]))
    );
    let mut dedicated = Net::with(NetOptions {
        client_id: 9,
        user_data: Some(data),
        ..NetOptions::default()
    });
    dedicated.step_until(|net| link_identity(net).is_some());
    assert_eq!(
        link_identity(&mut dedicated),
        Some(game_persistence::IdentityKey::dev_client(9))
    );
}

/// Step LAN-2: a LAN guest whose token names no device gets no identity and no player, and is
/// told why (`NoIdentity`): it never waits for ever.
#[test]
fn a_lan_guest_whose_token_names_no_device_is_refused() {
    let mut net = Net::with(NetOptions {
        client_id: 9,
        user_data: Some([0; 256]),
        lan_identities: true,
        ..NetOptions::default()
    });
    net.step_until(|net| {
        net.client
            .world()
            .resource::<PreGame>()
            .received
            .contains(&PreGameToClient::Refused(RefusalReason::NoIdentity))
    });
    assert!(link_identity(&mut net).is_none());
    net.steps(10);
    let players = {
        let world = net.server.world_mut();
        world.query::<&SessionPlayer>().iter(world).count()
    };
    assert_eq!(players, 0);
}

/// Step LAN-2b, end to end: a token the host's token service hands out for the right code
/// connects to a netcode server holding the same key, and the guest is the device it asked
/// for. Fails if the service signs with another key or protocol id, names no device, or the
/// server reads another identity.
#[test]
fn a_token_from_the_token_service_joins_as_the_device_it_was_asked_for() {
    use std::io::{Read, Write};

    use game_server::lan::{TokenLimits, TokenListener, TokenService, TokenServiceConfig};

    let code = 123_456;
    let device = game_protocol::DeviceId([42; 16]);
    let listener = TokenListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
    let service = TokenService::start(
        listener,
        TokenServiceConfig {
            udp_address: SERVER_ADDR,
            key: DEV_PRIVATE_KEY,
            protocol_id: PROTOCOL_ID,
            access_code: code,
            limits: TokenLimits::default(),
        },
    )
    .unwrap();
    let mut stream = std::net::TcpStream::connect(service.address()).unwrap();
    let request =
        game_protocol::encode_request(&game_protocol::TokenRequest::new(code, device)).unwrap();
    let mut frame = u16::try_from(request.len()).unwrap().to_be_bytes().to_vec();
    frame.extend_from_slice(&request);
    stream.write_all(&frame).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    let Ok(game_protocol::TokenReply::Token(token)) =
        game_protocol::decode_reply(reply.get(2..).unwrap())
    else {
        panic!("no token");
    };
    let token = lightyear::netcode::ConnectToken::try_from_bytes(token.as_bytes()).unwrap();
    let mut net = Net::with(NetOptions {
        token: Some(token),
        lan_identities: true,
        ..NetOptions::default()
    });
    net.step_until(|net| link_identity(net).is_some());
    assert_eq!(
        link_identity(&mut net),
        Some(game_persistence::IdentityKey::lan_device([42; 16]))
    );
}

/// Step LAN-2c: on the integrated server a LAN guest is its device, whatever netcode client id
/// its token carries (the host's token service draws a new one for every token): the same
/// device gets its player back in its next session, another device gets another player. Fails
/// if the identity followed the client id (`dev_client`).
#[test]
fn a_lan_guest_gets_its_player_back_whatever_its_client_id() {
    use game_persistence::{DbSettings, WorldDb};
    use game_server::world::ChunkSaves;

    let temp = TempDir::new("lan-device-rejoin");
    let path = temp.path().join("world.sqlite");
    // Runs a server on the file with a LAN guest of `device` under `client_id`, until its
    // player is confirmed, lets it leave, waits for its saves and closes the database.
    let run = |client_id: u64, device: [u8; 16]| -> SessionPlayer {
        let db = WorldDb::open(&path, DbSettings::default()).unwrap();
        let options = NetOptions {
            client_id,
            user_data: Some(game_protocol::device_user_data(game_protocol::DeviceId(
                device,
            ))),
            lan_identities: true,
            ..NetOptions::default()
        };
        let (mut net, writer) = Net::with_database(db, options);
        net.step_until(|net| session_player(net).is_some());
        let (session, _) = session_player(&mut net).unwrap();
        let unconfirmed = |net: &Net| {
            net.server
                .world()
                .resource::<ChunkSaves>()
                .is_player_unconfirmed(session.player)
        };
        net.step_until(|net| !unconfirmed(net));
        leave(&mut net);
        net.step_until(|net| !unconfirmed(net));
        drop(net);
        writer.shutdown().unwrap();
        session
    };

    let first = run(9, [1; 16]);
    assert_eq!(first.session.get(), 1, "a new player");
    let again = run(10, [1; 16]);
    assert_eq!(
        again.player, first.player,
        "the same device, another client id"
    );
    assert_eq!(again.session.get(), 2, "its next session");
    let other = run(9, [2; 16]);
    assert_ne!(
        other.player, first.player,
        "another device, the same client id"
    );
}
