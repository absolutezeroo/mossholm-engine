//! LAN discovery, the guest's side (step LAN-3c, ADR 0018 amendment of 2026-12-12): while the
//! Multiplayer screen is shown, a socket that joined `DISCOVERY_GROUP` on `DISCOVERY_PORT`
//! hears the worlds hosts announce (`game_server::lan::Announcer`), and [`LanWorlds`] lists
//! them: the world's name and the address to join (the datagram's source and the announced
//! port). Never a code: the guest still types the one the host shows.
//!
//! Anyone on the LAN can send datagrams there (INV-02): each is at most
//! `MAX_ANNOUNCEMENT_LEN` bytes and decoded strictly (names a display could misuse refused);
//! only sources on the local network count; a source (an IP) is heard at most once per
//! `MIN_HEARD_GAP`; at most [`MAX_WORLDS_PER_SOURCE`] worlds per address and [`MAX_WORLDS`] in
//! all, the rest ignored (a peer forging many private sources can fill the list and hide real
//! worlds: the address can still be typed; trusted network until X1); a world not heard for
//! `lan_world_expiry_ms` goes. At most [`MAX_DATAGRAMS_PER_FRAME`] are read a frame, and the
//! rows are rebuilt at most once per `MIN_HEARD_GAP` ([`LanWorlds::take_change`]).
//!
//! A name proves nothing: any peer can announce any name from its own address. The screen
//! shows the address first and asks to check it against the one the host shows.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::time::Duration;

use bevy::log::debug;
use bevy::prelude::Resource;
use game_protocol::{DISCOVERY_GROUP, LanWireError, MAX_ANNOUNCEMENT_LEN, decode_announcement};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};

/// The most worlds listed.
pub const MAX_WORLDS: usize = 32;
/// The most worlds one address may list.
pub const MAX_WORLDS_PER_SOURCE: usize = 4;
/// The most datagrams read a frame (the rest wait in the socket's buffer, or are dropped by
/// the OS when it is full).
pub const MAX_DATAGRAMS_PER_FRAME: usize = 64;
/// A world is heard again at most this often (hosts announce every second or so).
const MIN_HEARD_GAP: Duration = Duration::from_millis(250);

/// A world a host announced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundWorld {
    /// The world's name; `None` for a host of another protocol version (its port and name
    /// cannot be read: only its address is shown).
    pub name: Option<String>,
    /// When it was last heard (`Time<Real>` elapsed).
    pub heard: Duration,
}

/// The worlds heard on the LAN, by the address to join (port 0: another version's host).
#[derive(Resource, Default)]
pub struct LanWorlds {
    listener: Option<UdpSocket>,
    /// Why nothing (or only unicast) is heard: the port taken, no network, the group not
    /// joined...
    pub error: Option<String>,
    worlds: BTreeMap<SocketAddr, FoundWorld>,
    /// A change not shown yet, and when the rows were last rebuilt.
    dirty: bool,
    shown: Option<Duration>,
}

/// Whether `ip` is on the local network: loopback, private, link-local or unique-local (as
/// the hosts' own rule, `game_server::lan::is_local_peer`).
pub fn is_lan_source(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
    }
}

impl LanWorlds {
    /// Listens on `port` (`DISCOVERY_PORT`; tests pass 0) for the discovery group; a socket
    /// that cannot be opened is kept as [`LanWorlds::error`], never a failure of the screen.
    pub fn listen(port: u16) -> Self {
        match open(port) {
            Ok((listener, joined)) => Self {
                listener: Some(listener),
                // Unicast still arrives: kept, with the reason the group is not heard.
                error: (!joined)
                    .then(|| "this computer could not join the discovery group".to_owned()),
                ..Self::default()
            },
            Err(error) => Self {
                error: Some(error.to_string()),
                ..Self::default()
            },
        }
    }

    /// Whether the rows should be rebuilt now: a change happened and the last rebuild is at
    /// least `MIN_HEARD_GAP` old (a peer renaming its worlds cannot rebuild them every frame,
    /// which would also swallow clicks).
    pub fn take_change(&mut self, now: Duration) -> bool {
        let due = self
            .shown
            .is_none_or(|shown| now.saturating_sub(shown) >= MIN_HEARD_GAP);
        if !(self.dirty && due) {
            return false;
        }
        self.dirty = false;
        self.shown = Some(now);
        true
    }

    /// The port listened on (tests).
    #[cfg(test)]
    pub fn port(&self) -> Option<u16> {
        self.listener
            .as_ref()
            .and_then(|socket| socket.local_addr().ok())
            .map(|address| address.port())
    }

    /// The worlds heard, by address.
    pub fn worlds(&self) -> impl Iterator<Item = (&SocketAddr, &FoundWorld)> {
        self.worlds.iter()
    }

    /// Reads what arrived (at most [`MAX_DATAGRAMS_PER_FRAME`]) and forgets the worlds not
    /// heard for `expiry`. Whether the list changed.
    pub fn poll(&mut self, now: Duration, expiry: Duration) -> bool {
        let mut changed = false;
        let mut buffer = [0; MAX_ANNOUNCEMENT_LEN + 1];
        for _ in 0..MAX_DATAGRAMS_PER_FRAME {
            let Some(socket) = self.listener.as_ref() else {
                break;
            };
            match socket.recv_from(&mut buffer) {
                Ok((len, source)) => {
                    let datagram = buffer.get(..len).unwrap_or_default();
                    changed |= self.hear(datagram, source, now);
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                // A datagram longer than the buffer (an error on Windows), a reset from an
                // earlier send: that one only.
                Err(error) => debug!(%error, "LAN discovery: a datagram skipped"),
            }
        }
        let before = self.worlds.len();
        self.worlds
            .retain(|_, world| now.saturating_sub(world.heard) < expiry);
        let changed = changed || self.worlds.len() != before;
        self.dirty |= changed;
        changed
    }

    /// One datagram from `source`: whether the list changed (then shown at the next
    /// [`LanWorlds::take_change`] due).
    pub fn hear(&mut self, datagram: &[u8], source: SocketAddr, now: Duration) -> bool {
        let changed = self.hear_unshown(datagram, source, now);
        self.dirty |= changed;
        changed
    }

    fn hear_unshown(&mut self, datagram: &[u8], source: SocketAddr, now: Duration) -> bool {
        if !is_lan_source(source.ip()) {
            return false;
        }
        let last_from_source = self
            .worlds
            .iter()
            .filter(|(known, _)| known.ip() == source.ip())
            .map(|(_, world)| world.heard)
            .max();
        if last_from_source.is_some_and(|last| now.saturating_sub(last) < MIN_HEARD_GAP) {
            return false;
        }
        let (address, name) = match decode_announcement(datagram) {
            Ok(announcement) => (
                SocketAddr::new(source.ip(), announcement.port),
                Some(announcement.name),
            ),
            Err(LanWireError::OtherVersion(_)) => (SocketAddr::new(source.ip(), 0), None),
            Err(_) => return false,
        };
        if let Some(known) = self.worlds.get_mut(&address) {
            known.heard = now;
            if known.name == name {
                return false;
            }
            known.name = name;
            return true;
        }
        let from_source = self
            .worlds
            .keys()
            .filter(|known| known.ip() == address.ip())
            .count();
        if self.worlds.len() >= MAX_WORLDS || from_source >= MAX_WORLDS_PER_SOURCE {
            return false;
        }
        self.worlds.insert(address, FoundWorld { name, heard: now });
        true
    }
}

/// A non-blocking socket on `port`, reusable by another game on this machine, that joined
/// the discovery group on the interface the OS picks **and** on the one of the default route
/// (the interface hosts announce from): on a machine with several (a VPN, a virtual switch),
/// the OS's pick alone can be the wrong one, and nothing would ever be heard. Whether a join
/// worked (if none did, only unicast arrives).
fn open(port: u16) -> std::io::Result<(UdpSocket, bool)> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    socket.bind(&SockAddr::from(SocketAddrV4::new(
        Ipv4Addr::UNSPECIFIED,
        port,
    )))?;
    let mut joined = socket
        .join_multicast_v4(&DISCOVERY_GROUP, &Ipv4Addr::UNSPECIFIED)
        .is_ok();
    if let Some(interface) = default_route_v4() {
        // Already a member through the OS's pick: an error, harmless.
        joined |= socket
            .join_multicast_v4(&DISCOVERY_GROUP, &interface)
            .is_ok();
    }
    socket.set_nonblocking(true)?;
    Ok((socket.into(), joined))
}

/// This machine's IPv4 address on its default route (the hosts' `lan_ip` rule: a UDP
/// `connect` to a documentation address sends nothing), if it has one.
fn default_route_v4() -> Option<Ipv4Addr> {
    let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // TEST-NET-1 (RFC 5737): never answered, nothing is sent by `connect`.
    probe.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match probe.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() => Some(ip),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
