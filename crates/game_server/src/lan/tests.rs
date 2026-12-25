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

/// Failed before: only the total was limited, so one machine without the code, sending from as
/// many ports, took every place and no guest could join.
#[test]
fn one_address_leaves_places_to_the_others() {
    let (mut app, _) = guard_app();
    let limits = LanLimits {
        max_pending_links: 8,
        max_pending_links_per_address: 3,
        ..LanLimits::default()
    };
    app.insert_resource(limits);
    let flood = [192, 168, 1, 66];
    let links: Vec<Entity> = (0..20).map(|_| udp_link(&mut app, flood)).collect();
    let guest = udp_link(&mut app, [192, 168, 1, 20]);
    app.update();
    let heard = |app: &App, links: &[Entity]| links.iter().filter(|&&l| queued(app, l) > 0).count();
    assert_eq!(heard(&app, &links), 3, "its share");
    assert_eq!(app.world().resource::<LanGuardCounts>().capped_links, 17);
    assert_eq!(queued(&app, guest), 1, "the guest is heard");

    // One of its links stops waiting: its address has a place again, one only.
    app.world_mut().entity_mut(links[0]).despawn();
    let again = [udp_link(&mut app, flood), udp_link(&mut app, flood)];
    app.update();
    assert_eq!(heard(&app, &again), 1);

    // This machine's own programs (the load test's bots) share one address: the total alone
    // holds them.
    let local: Vec<Entity> = (0..6).map(|_| udp_link(&mut app, [127, 0, 0, 1])).collect();
    app.update();
    assert_eq!(heard(&app, &local), 4, "3 + 1 + 4 waiting: the total");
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

/// A UDP link netcode accepted, nothing queued.
fn connected_link(app: &mut App) -> Entity {
    let link = udp_link(app, [192, 168, 1, 60]);
    app.world_mut().entity_mut(link).insert((
        RemoteId(PeerId::Netcode(9)),
        Connected,
        PreGameViolations::default(),
    ));
    app.world_mut()
        .get_mut::<Link>(link)
        .unwrap()
        .recv
        .drain()
        .for_each(drop);
    link
}

/// Queues `count` packets of `len` bytes, runs a frame at `at` and returns how many were kept.
fn frame_of(app: &mut App, link: Entity, at: Instant, count: usize, len: usize) -> usize {
    let mut packets = app.world_mut().get_mut::<Link>(link).unwrap();
    for _ in 0..count {
        packets
            .recv
            .push_raw(RecvPayload::from(vec![0; len].as_slice()));
    }
    app.insert_resource(TimeUpdateStrategy::ManualInstant(at));
    app.update();
    let kept = queued(app, link);
    let mut packets = app.world_mut().get_mut::<Link>(link).unwrap();
    packets.recv.drain().for_each(drop);
    kept
}

fn violations(app: &App, link: Entity) -> u32 {
    app.world().get::<PreGameViolations>(link).unwrap().0
}

/// Audit 2, SERVEUR-05. Failed before: a connected link's packets had no limit, and every client
/// paid for reading them in the tick.
#[test]
fn a_connected_link_gets_its_packets_and_bytes_of_the_second_and_no_more() {
    let (mut app, now) = guard_app();
    app.insert_resource(LanLimits {
        packets_per_second: 1_000,
        bytes_per_second: 100_000,
        ..LanLimits::default()
    });
    let link = connected_link(&mut app);
    let at = |ms: u64| now + Duration::from_millis(ms);
    // An honest client at 1,000 frames per second, then what piled up while it or the server hung.
    for ms in (0..1_000).step_by(33) {
        assert_eq!(frame_of(&mut app, link, at(ms), 33, 60), 33, "at {ms} ms");
    }
    assert_eq!(frame_of(&mut app, link, at(3_000), 1_000, 60), 1_000);
    assert_eq!(violations(&app, link), 0);

    // A flood of small packets: what a tenth of a second gives back, and one violation.
    assert_eq!(frame_of(&mut app, link, at(3_100), 5_000, 1), 100);
    assert_eq!(violations(&app, link), 1);
    assert_eq!(
        app.world().resource::<LanGuardCounts>().flood_packets,
        4_900
    );
    // The same second, still flooding: not one per frame. Then the next one.
    for ms in [3_200, 3_300, 4_000] {
        frame_of(&mut app, link, at(ms), 5_000, 1);
    }
    assert_eq!(violations(&app, link), 1);
    frame_of(&mut app, link, at(4_100), 5_000, 1);
    assert_eq!(violations(&app, link), 2);

    // Few packets, too many bytes.
    assert_eq!(frame_of(&mut app, link, at(6_000), 200, 1_000), 100);
    assert_eq!(violations(&app, link), 3);
}

/// The host's link is not a UDP one: what it sends has no budget.
#[test]
fn a_link_in_memory_has_no_budget() {
    let (mut app, now) = guard_app();
    let link = connected_link(&mut app);
    app.world_mut().entity_mut(link).remove::<UdpLinkOfIO>();
    let count = usize::try_from(2 * DEFAULT_LINK_PACKETS_PER_SECOND).unwrap();
    assert_eq!(frame_of(&mut app, link, now, count, 1), count);
    assert_eq!(violations(&app, link), 0);
}

/// A guest that connected, then left (lightyear replaces `Connected`, then despawns the link),
/// is uncounted once: the count never drifts below the waiting links (security review).
#[test]
fn a_link_that_connected_then_left_is_uncounted_once() {
    let (mut app, _) = guard_app();
    let waiting = udp_link(&mut app, [192, 168, 1, 60]);
    let guest = udp_link(&mut app, [192, 168, 1, 61]);
    app.update();
    assert_eq!(app.world().resource::<PendingLinks>().total, 2);
    app.world_mut()
        .entity_mut(guest)
        .insert((RemoteId(PeerId::Netcode(4)), Connected));
    app.update();
    assert_eq!(app.world().resource::<PendingLinks>().total, 1);
    app.world_mut().entity_mut(guest).remove::<Connected>();
    app.world_mut().entity_mut(guest).despawn();
    app.update();
    assert_eq!(
        app.world().resource::<PendingLinks>().total,
        1,
        "still the one waiting"
    );
    app.world_mut().entity_mut(waiting).despawn();
    app.update();
    assert_eq!(app.world().resource::<PendingLinks>().total, 0);
}

/// Netcode's own lines name the identity of who is refused; ours say why, never who. Failed
/// before: they were written at `warn`.
#[test]
fn what_netcode_refuses_is_counted_and_told_without_an_identity() {
    const WHO: u64 = 987_654_321;
    let who = PeerId::Netcode(WHO);
    let link = Entity::PLACEHOLDER;
    for error in [
        NetcodeError::ClientNotFound(who),
        NetcodeError::ClientNotConnected(who),
        NetcodeError::ConnectTokenInUse(who),
        NetcodeError::ConnectTokenEncryptionFailure(who),
        NetcodeError::ClientIdInUse(who),
        NetcodeError::UnknownClient(who),
        NetcodeError::ServerIsFull(who),
        NetcodeError::Denied(who),
        NetcodeError::ConnectTokenDecryptionFailure,
        NetcodeError::ClientEntityInUse(link),
    ] {
        let why = refused_because(&error).unwrap();
        assert!(!why.is_empty() && !why.contains(&WHO.to_string()), "{why}");
    }
    let (mut app, _) = guard_app();
    let mut write = |error| {
        app.world_mut().write_message(NetcodeServerError {
            server_entity: link,
            client_entity: link,
            error,
        });
    };
    write(NetcodeError::ServerIsFull(who));
    write(NetcodeError::Ignored(link));
    app.update();
    assert_eq!(app.world().resource::<LanGuardCounts>().netcode_errors, 1);
}
