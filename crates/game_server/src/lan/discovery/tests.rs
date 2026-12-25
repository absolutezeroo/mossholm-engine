//! The announcer over real UDP: to a loopback port (any machine), and to the multicast group
//! from this machine's LAN address (ignored: it needs a network, `--run-ignored only`).

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::time::{Duration, Instant};

use game_protocol::{LanAnnouncement, decode_announcement};

use super::*;

fn listener() -> UdpSocket {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(60)))
        .unwrap();
    socket
}

fn receive(socket: &UdpSocket) -> Option<LanAnnouncement> {
    let mut buffer = [0; 512];
    let (len, _) = socket.recv_from(&mut buffer).ok()?;
    decode_announcement(buffer.get(..len)?).ok()
}

/// The durations compared are far apart (an interval no test waits for), so the machine's speed
/// decides nothing.
#[test]
fn it_announces_at_once_then_every_interval_and_stops_promptly() {
    let socket = listener();
    let Ok(std::net::SocketAddr::V4(target)) = socket.local_addr() else {
        panic!("an IPv4 listener");
    };
    let announcement = LanAnnouncement::new(51_234, "Cozy world");
    let start = |interval: Duration| {
        Announcer::start(AnnouncerConfig {
            source: Ipv4Addr::LOCALHOST,
            target,
            announcement: announcement.clone(),
            interval,
        })
        .unwrap()
    };
    let long = Duration::from_secs(600);
    let started = Instant::now();
    let announcer = start(long);
    assert_eq!(receive(&socket), Some(announcement.clone()), "at once");
    drop(announcer);
    assert!(started.elapsed() < long / 10, "stopped within the interval");

    let interval = Duration::from_millis(200);
    let started = Instant::now();
    let announcer = start(interval);
    assert_eq!(receive(&socket), Some(announcement.clone()));
    assert_eq!(receive(&socket), Some(announcement.clone()));
    // The second leaves an interval after the first, which left after the start.
    assert!(
        started.elapsed() >= interval,
        "the interval is kept: {:?}",
        started.elapsed()
    );
    drop(announcer);
    // Nothing after the stop: what was in flight drains within a few reads.
    socket
        .set_read_timeout(Some(Duration::from_millis(500)))
        .unwrap();
    let mut drained = 0;
    while receive(&socket).is_some() {
        drained += 1;
        assert!(drained < 5, "still announcing after the stop");
    }
}

/// Never from an address past the local network (INV-20).
#[test]
fn it_refuses_a_public_or_unspecified_source() {
    for source in [Ipv4Addr::UNSPECIFIED, Ipv4Addr::new(8, 8, 8, 8)] {
        let config = AnnouncerConfig::new(source, 5, "World", Duration::from_secs(1));
        assert!(
            matches!(Announcer::start(config), Err(LanError::Exposure(_))),
            "{source}"
        );
    }
}

/// The real path: multicast to the discovery group from this machine's LAN address, heard by
/// a socket that joined the group (loopback of multicast on). Needs a network: run with
/// `cargo nextest run -p game_server --run-ignored only multicast`.
#[test]
#[ignore = "needs a local network"]
fn a_multicast_announcement_is_heard_on_the_group() {
    use socket2::{Domain, Protocol, SockAddr, Socket, Type};

    let std::net::IpAddr::V4(lan) = super::super::lan_ip().unwrap() else {
        panic!("an IPv4 LAN address");
    };
    let receiver = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP)).unwrap();
    receiver.set_reuse_address(true).unwrap();
    receiver
        .bind(&SockAddr::from(SocketAddrV4::new(
            Ipv4Addr::UNSPECIFIED,
            DISCOVERY_PORT,
        )))
        .unwrap();
    receiver.join_multicast_v4(&DISCOVERY_GROUP, &lan).unwrap();
    let receiver: UdpSocket = receiver.into();
    receiver
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let announcement = LanAnnouncement::new(40_000, "Multicast test");
    let _announcer = Announcer::start(AnnouncerConfig::new(
        lan,
        40_000,
        "Multicast test",
        Duration::from_millis(200),
    ))
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        assert!(Instant::now() < deadline, "nothing heard on the group");
        if receive(&receiver).as_ref() == Some(&announcement) {
            break;
        }
    }
}
