//! A world open to the local network: its port, the invitation a guest asks for, the guest in the
//! world, and the announcement.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use game_client::ClientCorePlugin;
use game_client::server_metrics::LatestServerMetrics;
use game_sim::TICK_DURATION;
use lightyear::prelude::{Controlled, Predicted};

use super::{DEADLINE, TempWorlds, finish, started, started_on, update_until};

/// Step LAN-1: in game, "Open to LAN" makes the server thread open its started netcode server
/// to UDP (on loopback here: a test machine may have no LAN), the client shows the address,
/// the port is really bound, and the status is closed again once the session ends.
#[test]
fn open_to_lan_binds_the_servers_udp_port_and_closes_with_the_session() {
    let worlds = TempWorlds::new("lan");
    let mut client = started(&worlds);
    update_until(&mut client, |app| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    });
    client.world_mut().trigger(game_client::OpenLan);
    assert_eq!(
        *client.world().resource::<game_client::LanStatus>(),
        game_client::LanStatus::Opening
    );
    update_until(&mut client, |app| {
        matches!(
            *app.world().resource::<game_client::LanStatus>(),
            game_client::LanStatus::Open { .. }
        )
    });
    let game_client::LanStatus::Open { address, code } =
        client.world().resource::<game_client::LanStatus>().clone()
    else {
        unreachable!()
    };
    assert!(address.ip().is_loopback());
    assert!(code <= game_protocol::MAX_ACCESS_CODE);
    assert!(
        std::net::UdpSocket::bind(address).is_err(),
        "the server holds UDP {address}"
    );
    assert!(
        std::net::TcpListener::bind(address).is_err(),
        "the token service holds TCP {address}"
    );
    // Asked again: nothing more (already open).
    client.world_mut().trigger(game_client::OpenLan);
    client.world_mut().trigger(game_client::LeaveSession);
    update_until(&mut client, |app| {
        *app.world().resource::<State<game_client::AppState>>().get()
            == game_client::AppState::Title
    });
    assert_eq!(
        *client.world().resource::<game_client::LanStatus>(),
        game_client::LanStatus::Closed
    );
    finish(&client).unwrap();
    // The world closed: both ports are free again (the token service stopped with it).
    assert!(std::net::UdpSocket::bind(address).is_ok());
    assert!(std::net::TcpListener::bind(address).is_ok());
}

/// Asks the host's token service at `address` for a token, as a guest typing `code` does.
fn invitation(
    address: std::net::SocketAddr,
    code: u32,
    device: [u8; 16],
) -> game_protocol::TokenReply {
    use std::io::{Read, Write};

    let mut stream = std::net::TcpStream::connect(address).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let request = game_protocol::encode_request(&game_protocol::TokenRequest::new(
        code,
        game_protocol::DeviceId(device),
    ))
    .unwrap();
    let mut frame = u16::try_from(request.len()).unwrap().to_be_bytes().to_vec();
    frame.extend_from_slice(&request);
    stream.write_all(&frame).unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).unwrap();
    game_protocol::decode_reply(reply.get(2..).unwrap()).unwrap()
}

/// Steps LAN-1 and LAN-2: once the world is open to LAN, a guest asks the host's token service
/// with the code the host shows, gets a token (a wrong code gets none) and joins the
/// integrated server over UDP next to the host: the netcode server serves both transports,
/// `LanGate` lets the guest through and the server resolves it as the device it asked for.
/// Fails without the gate's opening, without the token service, or with a token the session's
/// key did not sign.
#[test]
fn a_guest_joins_over_udp_once_the_world_is_open_to_lan() {
    use lightyear::prelude::Authentication;

    let worlds = TempWorlds::new("guest");
    let mut host = started(&worlds);
    let in_game = |app: &mut App| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    };
    update_until(&mut host, in_game);
    host.world_mut().trigger(game_client::OpenLan);
    update_until(&mut host, |app| {
        matches!(
            *app.world().resource::<game_client::LanStatus>(),
            game_client::LanStatus::Open { .. }
        )
    });
    let game_client::LanStatus::Open { address, code } =
        host.world().resource::<game_client::LanStatus>().clone()
    else {
        unreachable!()
    };
    let wrong = (code + 1) % (game_protocol::MAX_ACCESS_CODE + 1);
    assert_eq!(
        invitation(address, wrong, [5; 16]),
        game_protocol::TokenReply::Refused(game_protocol::TokenRefusal::WrongCode)
    );
    let game_protocol::TokenReply::Token(token) = invitation(address, code, [5; 16]) else {
        panic!("the right code gets no token");
    };
    let token = lightyear::netcode::ConnectToken::try_from_bytes(token.as_bytes()).unwrap();
    // A guest app connecting with `token`.
    let guest_app = |token| {
        let mut guest = App::new();
        guest
            .add_plugins((MinimalPlugins, ClientCorePlugin))
            .insert_state(game_client::AppState::Session)
            .init_resource::<Assets<Mesh>>()
            .insert_resource(game_client::ServerConnection {
                auth: Authentication::Token(token),
                transport: game_client::Transport::Udp(address),
            });
        guest.finish();
        guest.cleanup();
        guest
    };
    let token_for = |device: [u8; 16]| {
        let game_protocol::TokenReply::Token(token) = invitation(address, code, device) else {
            panic!("the right code gets no token");
        };
        lightyear::netcode::ConnectToken::try_from_bytes(token.as_bytes()).unwrap()
    };
    let mut guest = guest_app(token);
    let local_players = |app: &mut App| {
        app.world_mut()
            .query_filtered::<(), (With<Controlled>, With<Predicted>)>()
            .iter(app.world())
            .count()
    };
    let deadline = Instant::now() + DEADLINE;
    while local_players(&mut guest) == 0 {
        assert!(Instant::now() < deadline, "the guest never played");
        host.update();
        guest.update();
        std::thread::sleep(TICK_DURATION);
    }
    update_until(&mut host, |app| {
        app.world()
            .resource::<LatestServerMetrics>()
            .0
            .as_ref()
            .is_some_and(|sample| sample.clients == 2)
    });

    // The server knows guests by their device (`LanIdentities`): a second token for the same
    // device, under another client id, gets no second player (that device is online); another
    // device plays. As development clients, both would have played.
    let mut same_device = guest_app(token_for([5; 16]));
    let mut other_device = guest_app(token_for([6; 16]));
    let deadline = Instant::now() + DEADLINE;
    while local_players(&mut other_device) == 0 {
        assert!(Instant::now() < deadline, "another device never played");
        for app in [&mut host, &mut guest, &mut same_device, &mut other_device] {
            app.update();
        }
        std::thread::sleep(TICK_DURATION);
    }
    for _ in 0..30 {
        for app in [&mut host, &mut guest, &mut same_device, &mut other_device] {
            app.update();
        }
        std::thread::sleep(TICK_DURATION);
    }
    assert_eq!(local_players(&mut same_device), 0, "one player per device");
    finish(&host).unwrap();
}

/// Step LAN-3, end to end on a real network (ignored: it needs one; run with `cargo nextest
/// run -p game --run-ignored only announced`): a world opened to LAN on this machine's LAN
/// address is heard by a guest's discovery listener under its display name, at the port its
/// pause menu shows.
#[test]
#[ignore = "needs a local network"]
fn a_world_open_to_lan_is_announced_and_heard_by_guests() {
    let lan_ip = game_server::lan::lan_ip().unwrap();
    let worlds = TempWorlds::new("announced");
    let mut host = started_on(&worlds, lan_ip);
    update_until(&mut host, |app| {
        app.world()
            .get_resource::<State<game_client::ClientPhase>>()
            .is_some_and(|phase| *phase.get() == game_client::ClientPhase::InGame)
    });
    let mut guest = game_client::LanWorlds::listen(game_protocol::DISCOVERY_PORT);
    assert_eq!(guest.error, None);
    host.world_mut().trigger(game_client::OpenLan);
    update_until(&mut host, |app| {
        matches!(
            *app.world().resource::<game_client::LanStatus>(),
            game_client::LanStatus::Open { .. }
        )
    });
    let game_client::LanStatus::Open { address, .. } =
        host.world().resource::<game_client::LanStatus>().clone()
    else {
        unreachable!()
    };
    let started = Instant::now();
    let heard = loop {
        assert!(started.elapsed() < Duration::from_secs(5), "never heard");
        guest.poll(started.elapsed(), Duration::from_secs(60));
        if let Some((_, world)) = guest.worlds().find(|(heard, _)| **heard == address) {
            break world.name.clone();
        }
        host.update();
        std::thread::sleep(TICK_DURATION);
    };
    // The default world's display name is its folder's.
    assert_eq!(heard.as_deref(), Some("default"));
    finish(&host).unwrap();
}
