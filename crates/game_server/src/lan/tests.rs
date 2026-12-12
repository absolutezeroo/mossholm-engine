//! The LAN guards headless (step LAN-1): no sockets, links spawned as lightyear's UDP endpoint
//! spawns them, time advanced by hand.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use bevy::platform::time::Instant;
use bevy::time::TimeUpdateStrategy;
use lightyear::link::RecvPayload;
use lightyear::prelude::{PeerId, RemoteId};

use super::*;

fn guard_app() -> (App, Instant) {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, plugin));
    let now = Instant::now();
    app.insert_resource(TimeUpdateStrategy::ManualInstant(now));
    app.update();
    (app, now)
}

/// A link as lightyear's UDP endpoint spawns it for a new source address, one packet queued.
fn udp_link(app: &mut App, peer: [u8; 4]) -> Entity {
    let mut link = Link::default();
    link.recv.push_raw(RecvPayload::from(&b"packet"[..]));
    let endpoint = app.world_mut().spawn_empty().id();
    app.world_mut()
        .spawn((
            LinkOf { endpoint },
            link,
            Linked,
            PeerAddr(SocketAddr::new(IpAddr::V4(Ipv4Addr::from(peer)), 5000)),
            UdpLinkOfIO,
        ))
        .id()
}

fn queued(app: &App, link: Entity) -> usize {
    app.world().get::<Link>(link).unwrap().recv.len()
}

#[test]
fn local_peers_pass_and_outside_ones_are_ignored() {
    assert!(is_local_peer(IpAddr::V4(Ipv4Addr::LOCALHOST)));
    assert!(is_local_peer(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20))));
    assert!(is_local_peer(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7))));
    assert!(!is_local_peer(IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8))));
    assert!(!is_local_peer(IpAddr::V4(Ipv4Addr::UNSPECIFIED)));

    let (mut app, _) = guard_app();
    let lan = udp_link(&mut app, [192, 168, 1, 20]);
    let outside = udp_link(&mut app, [203, 0, 113, 9]);
    app.update();
    // The guard runs in `PreUpdate`: the outside packet is gone before netcode reads it.
    app.world_mut()
        .get_mut::<Link>(outside)
        .unwrap()
        .recv
        .push_raw(RecvPayload::from(&b"more"[..]));
    app.update();
    assert_eq!(queued(&app, outside), 0);
    assert_eq!(
        queued(&app, lan),
        1,
        "a LAN peer's packets are left to netcode"
    );
    assert_eq!(app.world().resource::<LanGuardCounts>().outside_links, 1);
}

#[test]
fn links_that_never_authenticate_are_reaped_after_the_timeout() {
    let (mut app, now) = guard_app();
    let waiting = udp_link(&mut app, [192, 168, 1, 21]);
    let connected = udp_link(&mut app, [192, 168, 1, 22]);
    // As netcode marks a link it accepted.
    app.world_mut()
        .entity_mut(connected)
        .insert((RemoteId(PeerId::Netcode(2)), Connected));
    app.update();
    let timeout = app.world().resource::<LanLimits>().link_timeout;
    app.insert_resource(TimeUpdateStrategy::ManualInstant(
        now + timeout - Duration::from_millis(100),
    ));
    app.update();
    assert!(app.world().get_entity(waiting).is_ok(), "not yet");
    app.insert_resource(TimeUpdateStrategy::ManualInstant(
        now + timeout + Duration::from_millis(100),
    ));
    app.update();
    assert!(app.world().get_entity(waiting).is_err());
    assert!(
        app.world().get_entity(connected).is_ok(),
        "a connected link stays"
    );
    assert_eq!(app.world().resource::<LanGuardCounts>().reaped_links, 1);
}

/// `open_lan` refuses a public address before touching the server (INV-20).
#[test]
fn opening_lan_on_a_public_address_is_refused() {
    let mut world = World::new();
    let server = world.spawn_empty().id();
    let error = open_lan(&mut world, server, "8.8.8.8:5000".parse().unwrap()).unwrap_err();
    assert!(matches!(error, LanError::Exposure(_)), "{error}");
    assert!(world.get::<ServerUdpIo>(server).is_none());
}

#[test]
fn past_the_cap_of_waiting_links_a_new_one_is_ignored() {
    let (mut app, _) = guard_app();
    app.insert_resource(LanLimits {
        max_pending_links: 4,
        ..LanLimits::default()
    });
    let first: Vec<Entity> = (0..4)
        .map(|i| udp_link(&mut app, [192, 168, 1, 30 + i]))
        .collect();
    let fifth = udp_link(&mut app, [192, 168, 1, 40]);
    app.update();
    assert_eq!(app.world().resource::<LanGuardCounts>().capped_links, 1);
    assert_eq!(queued(&app, fifth), 0, "ignored");
    assert_eq!(queued(&app, first[0]), 1, "within the cap");
    // One authenticates: it no longer waits, so a new link is let in.
    app.world_mut()
        .entity_mut(first[0])
        .insert((RemoteId(PeerId::Netcode(3)), Connected));
    let sixth = udp_link(&mut app, [192, 168, 1, 41]);
    app.update();
    assert_eq!(app.world().resource::<LanGuardCounts>().capped_links, 1);
    assert_eq!(queued(&app, sixth), 1);
}

#[test]
fn a_waiting_link_gets_its_budget_of_packets_and_no_more() {
    let (mut app, _) = guard_app();
    app.insert_resource(LanLimits {
        pending_packets_per_second: 2,
        ..LanLimits::default()
    });
    let link = udp_link(&mut app, [192, 168, 1, 50]);
    let mut queue = app.world_mut().get_mut::<Link>(link).unwrap();
    for _ in 0..4 {
        queue.recv.push_raw(RecvPayload::from(&b"flood"[..]));
    }
    app.update();
    assert_eq!(
        queued(&app, link),
        2,
        "two of the five packets reach netcode"
    );
    assert_eq!(
        app.world().resource::<LanGuardCounts>().over_budget_packets,
        3
    );
}

/// A guest that connected, then left (lightyear replaces `Connected`, then despawns the link),
/// is uncounted once: the count never drifts below the waiting links (security review).
#[test]
fn a_link_that_connected_then_left_is_uncounted_once() {
    let (mut app, _) = guard_app();
    let waiting = udp_link(&mut app, [192, 168, 1, 60]);
    let guest = udp_link(&mut app, [192, 168, 1, 61]);
    app.update();
    assert_eq!(app.world().resource::<PendingLinks>().0, 2);
    app.world_mut()
        .entity_mut(guest)
        .insert((RemoteId(PeerId::Netcode(4)), Connected));
    app.update();
    assert_eq!(app.world().resource::<PendingLinks>().0, 1);
    app.world_mut().entity_mut(guest).remove::<Connected>();
    app.world_mut().entity_mut(guest).despawn();
    app.update();
    assert_eq!(
        app.world().resource::<PendingLinks>().0,
        1,
        "still the one waiting"
    );
    app.world_mut().entity_mut(waiting).despawn();
    app.update();
    assert_eq!(app.world().resource::<PendingLinks>().0, 0);
}
