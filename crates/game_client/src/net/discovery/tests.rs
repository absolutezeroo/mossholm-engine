//! The discovery list's rules (pure: `hear` and `poll` with given times) and the listening
//! socket over real UDP on loopback.

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use game_protocol::{ANNOUNCEMENT_MAGIC, LanAnnouncement, PROTOCOL_VERSION, encode_announcement};

use super::*;

fn datagram(port: u16, name: &str) -> Vec<u8> {
    encode_announcement(&LanAnnouncement::new(port, name)).unwrap()
}

fn from(ip: [u8; 4]) -> SocketAddr {
    SocketAddr::from((ip, 40_000))
}

const HOST: [u8; 4] = [192, 168, 1, 20];
const EXPIRY: Duration = Duration::from_secs(5);

fn listed(worlds: &LanWorlds) -> Vec<(SocketAddr, Option<String>)> {
    worlds
        .worlds()
        .map(|(address, world)| (*address, world.name.clone()))
        .collect()
}

#[test]
fn a_host_is_listed_at_its_address_and_announced_port() {
    let mut worlds = LanWorlds::default();
    assert!(worlds.hear(&datagram(51_234, "Cozy"), from(HOST), Duration::ZERO));
    assert_eq!(
        listed(&worlds),
        [(SocketAddr::from((HOST, 51_234)), Some("Cozy".to_owned()))]
    );
}

/// Sources past the local network, garbage and hostile names are ignored.
#[test]
fn outside_sources_and_bad_datagrams_are_ignored() {
    let mut worlds = LanWorlds::default();
    assert!(!worlds.hear(&datagram(5, "World"), from([8, 8, 8, 8]), Duration::ZERO));
    assert!(!worlds.hear(b"GET / HTTP/1.1", from(HOST), Duration::ZERO));
    let hostile = encode_announcement(&LanAnnouncement {
        magic: ANNOUNCEMENT_MAGIC,
        protocol_version: PROTOCOL_VERSION,
        port: 5,
        name: "fake\nline".to_owned(),
    })
    .unwrap();
    assert!(!worlds.hear(&hostile, from(HOST), Duration::ZERO));
    assert!(listed(&worlds).is_empty());
}

/// A host of another version is listed at its address alone (its port cannot be read).
#[test]
fn another_version_is_listed_without_a_name() {
    let mut worlds = LanWorlds::default();
    let other = encode_announcement(&LanAnnouncement {
        protocol_version: PROTOCOL_VERSION + 1,
        ..LanAnnouncement::new(7, "Elsewhere")
    })
    .unwrap();
    assert!(worlds.hear(&other, from(HOST), Duration::ZERO));
    assert_eq!(listed(&worlds), [(SocketAddr::from((HOST, 0)), None)]);
}

/// A world is heard again at most every quarter second; a name change shows.
#[test]
fn a_world_heard_again_too_soon_changes_nothing() {
    let mut worlds = LanWorlds::default();
    worlds.hear(&datagram(5, "One"), from(HOST), Duration::ZERO);
    assert!(!worlds.hear(&datagram(5, "Two"), from(HOST), Duration::from_millis(100)));
    assert_eq!(listed(&worlds)[0].1.as_deref(), Some("One"));
    assert!(!worlds.hear(&datagram(5, "One"), from(HOST), Duration::from_secs(1)));
    assert!(worlds.hear(&datagram(5, "Two"), from(HOST), Duration::from_secs(2)));
    assert_eq!(listed(&worlds)[0].1.as_deref(), Some("Two"));
}

/// One address lists at most four worlds, everyone at most 32: a flood never grows the list.
#[test]
fn the_list_is_bounded_per_source_and_in_all() {
    let mut worlds = LanWorlds::default();
    for port in 1..=10 {
        let now = Duration::from_millis(300 * u64::from(port));
        worlds.hear(&datagram(port, "Flood"), from(HOST), now);
    }
    assert_eq!(listed(&worlds).len(), MAX_WORLDS_PER_SOURCE);
    for host in 0..=40 {
        worlds.hear(&datagram(5, "Many"), from([10, 0, 0, host]), Duration::ZERO);
    }
    assert_eq!(listed(&worlds).len(), MAX_WORLDS);
}

/// A world not heard for the expiry goes.
#[test]
fn a_silent_world_expires() {
    let mut worlds = LanWorlds::default();
    worlds.hear(&datagram(5, "World"), from(HOST), Duration::ZERO);
    assert!(!worlds.poll(Duration::from_secs(4), EXPIRY));
    assert_eq!(listed(&worlds).len(), 1);
    assert!(worlds.poll(Duration::from_secs(5), EXPIRY));
    assert!(listed(&worlds).is_empty());
}

/// The real socket: a datagram sent to its port is heard by `poll`.
#[test]
fn the_listener_hears_a_datagram_sent_to_its_port() {
    // The group may not be joinable here (no network): unicast still arrives.
    let mut worlds = LanWorlds::listen(0);
    let port = worlds.port().unwrap();
    let sender = UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    sender
        .send_to(
            &datagram(51_234, "Loopback"),
            (std::net::Ipv4Addr::LOCALHOST, port),
        )
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !worlds.poll(Duration::ZERO, EXPIRY) {
        assert!(Instant::now() < deadline, "nothing heard");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(listed(&worlds)[0].1.as_deref(), Some("Loopback"));
}

/// A source (an IP) is heard at most once per quarter second, whatever port it announces: a
/// peer cannot churn its entries faster.
#[test]
fn a_source_is_heard_at_most_every_quarter_second() {
    let mut worlds = LanWorlds::default();
    assert!(worlds.hear(&datagram(5, "One"), from(HOST), Duration::ZERO));
    assert!(!worlds.hear(&datagram(6, "Two"), from(HOST), Duration::from_millis(100)));
    assert_eq!(listed(&worlds).len(), 1);
    assert!(worlds.hear(&datagram(6, "Two"), from(HOST), Duration::from_millis(300)));
    // Another source is not held back by the first.
    assert!(worlds.hear(
        &datagram(5, "Other"),
        from([192, 168, 1, 21]),
        Duration::from_millis(310)
    ));
}

/// The rows are rebuilt at most once per quarter second, and a change is never lost.
#[test]
fn changes_are_shown_at_most_every_quarter_second() {
    let mut worlds = LanWorlds::default();
    assert!(!worlds.take_change(Duration::ZERO), "nothing changed");
    worlds.hear(&datagram(5, "One"), from(HOST), Duration::ZERO);
    worlds.poll(Duration::ZERO, EXPIRY);
    assert!(worlds.take_change(Duration::ZERO));
    worlds.hear(&datagram(6, "Two"), from(HOST), Duration::from_millis(300));
    worlds.poll(Duration::from_millis(300), EXPIRY);
    assert!(worlds.take_change(Duration::from_millis(300)));
    worlds.hear(
        &datagram(7, "Three"),
        from(HOST),
        Duration::from_millis(600),
    );
    worlds.poll(Duration::from_millis(600), EXPIRY);
    assert!(!worlds.take_change(Duration::from_millis(400)), "too soon");
    assert!(
        worlds.take_change(Duration::from_millis(600)),
        "kept for later"
    );
    assert!(
        !worlds.take_change(Duration::from_millis(900)),
        "shown once"
    );
}
