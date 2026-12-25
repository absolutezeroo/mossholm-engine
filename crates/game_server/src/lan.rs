//! Open to LAN (step LAN-1 of `reports/First game menu M0.md`, ADR 0018 amendment of
//! 2026-12-12): a UDP socket added to an already started netcode server, on the machine's
//! private address, and the guards lightyear 0.31.0 lacks.
//!
//! - [`lan_ip`]: the machine's address on its local network (the one the OS would use for
//!   the default route; a UDP `connect` sends nothing), refused unless private (INV-20).
//! - [`open_lan`]: binds the server entity's UDP endpoint (`LocalAddr` + `ServerUdpIo`, then
//!   `LinkStart`) next to the links it already serves (the integrated server's in-memory host
//!   link). Never `Unlink` or `Stop` the server to close it: lightyear despawns every link
//!   then, the host's included; LAN stays open until the world closes.
//! - Guards, for every UDP server (the dedicated one too): lightyear spawns a link for every new
//!   source address, with no filter and no reaping. A link from outside the local network, or
//!   past `max_pending_udp_links` waiting ones, or past `max_pending_udp_links_per_address` of
//!   them from its machine (one alone would keep every guest out), has every packet dropped before
//!   netcode reads it (despawning it at once would make lightyear log an error per packet and spawn it
//!   again); a waiting link may send `pending_link_packets_per_second`, the rest is dropped; a
//!   connected one `link_packets_per_second` and `link_bytes_per_second`, and one that goes past
//!   them again and again is refused (`limit_connected_links`); a link that does not
//!   authenticate within `lan_link_timeout_ms` is despawned (a peer that
//!   keeps sending is spawned again: about two lightyear log lines per timeout). Bounds
//!   lightyear still lacks: its UDP endpoint keeps an address entry until that address sends
//!   again (#1847): LAN is for a trusted network until X1. What netcode refuses is counted and told
//!   ([`tell_netcode_errors`]) without the identity netcode's own lines name.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

use bevy::prelude::*;
use lightyear::connection::ConnectionSystems;
use lightyear::link::LinkSystems;
use lightyear::netcode::Error as NetcodeError;
use lightyear::prelude::endpoint::UdpLinkOfIO;
use lightyear::prelude::server::{NetcodeServerError, ServerUdpIo};
use lightyear::prelude::{Connected, Link, LinkOf, LinkStart, Linked, LocalAddr, PeerAddr};

use crate::config::{Exposure, ExposureError, check_exposure};
use crate::session::PreGameViolations;

mod discovery;
mod tokens;

pub use discovery::{
    Announcer, AnnouncerConfig, DEFAULT_LAN_ANNOUNCE_INTERVAL_MS, LAN_ANNOUNCE_INTERVAL_MS_RANGE,
};

pub use tokens::{
    DEFAULT_LAN_CODE_ATTEMPTS_PER_MINUTE, DEFAULT_LAN_CODE_FAILURES_PER_MINUTE,
    DEFAULT_LAN_CONNECTIONS_PER_MINUTE, DEFAULT_LAN_REQUEST_TIMEOUT_MS,
    DEFAULT_LAN_TOKEN_LIFETIME_SECS, HOST_CLIENT_ID, LAN_CODE_ATTEMPTS_PER_MINUTE_RANGE,
    LAN_CODE_FAILURES_PER_MINUTE_RANGE, LAN_CONNECTIONS_PER_MINUTE_RANGE,
    LAN_REQUEST_TIMEOUT_MS_RANGE, LAN_TOKEN_LIFETIME_SECS_RANGE, MAX_TRACKED_SOURCES, TokenLimits,
    TokenListener, TokenService, TokenServiceConfig, access_code, guest_client_id,
};

/// Default of `lan_port`: 0, the OS picks a free port when LAN opens.
pub const DEFAULT_LAN_PORT: u32 = 0;
/// Range of `lan_port`.
pub const LAN_PORT_RANGE: std::ops::RangeInclusive<u32> = 0..=65_535;
/// Default of `lan_link_timeout_ms`: how long a new UDP link may stay unauthenticated.
pub const DEFAULT_LAN_LINK_TIMEOUT_MS: u32 = 10_000;
/// Range of `lan_link_timeout_ms`.
pub const LAN_LINK_TIMEOUT_MS_RANGE: std::ops::RangeInclusive<u32> = 1_000..=120_000;
/// Default of `max_pending_udp_links`: UDP links waiting to authenticate, all peers together.
pub const DEFAULT_MAX_PENDING_UDP_LINKS: u32 = 64;
/// Range of `max_pending_udp_links`.
pub const MAX_PENDING_UDP_LINKS_RANGE: std::ops::RangeInclusive<u32> = 4..=4_096;
/// Default of `max_pending_udp_links_per_address`: of those, how many from one address (its
/// ports are free to take). A quarter, and room for several players behind one address.
pub const DEFAULT_MAX_PENDING_UDP_LINKS_PER_ADDRESS: u32 = 16;
/// Range of `max_pending_udp_links_per_address`.
pub const MAX_PENDING_UDP_LINKS_PER_ADDRESS_RANGE: std::ops::RangeInclusive<u32> = 1..=4_096;
/// Default of `pending_link_packets_per_second`: what a link waiting to authenticate may send
/// netcode (a handshake needs a few packets; more is dropped before netcode reads it).
pub const DEFAULT_PENDING_LINK_PACKETS_PER_SECOND: u32 = 10;
/// Range of `pending_link_packets_per_second`.
pub const PENDING_LINK_PACKETS_PER_SECOND_RANGE: std::ops::RangeInclusive<u32> = 2..=1_000;
/// Default of `link_packets_per_second`: what a connected link may send netcode. An honest client
/// sends about one packet per frame it draws, so far fewer.
pub const DEFAULT_LINK_PACKETS_PER_SECOND: u32 = 4_000;
/// Range of `link_packets_per_second`: at least the 16 movement messages per tick the server reads.
pub const LINK_PACKETS_PER_SECOND_RANGE: std::ops::RangeInclusive<u32> = 500..=100_000;
/// Default of `link_bytes_per_second`: an honest client sends a few tens of KB.
pub const DEFAULT_LINK_BYTES_PER_SECOND: u32 = 512 * 1024;
/// Range of `link_bytes_per_second`.
pub const LINK_BYTES_PER_SECOND_RANGE: std::ops::RangeInclusive<u32> = 64 * 1024..=64 * 1024 * 1024;

/// The UDP guards' limits (`ServerConfig::lan_limits`).
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct LanLimits {
    /// A UDP link not connected after this long is despawned.
    pub link_timeout: Duration,
    /// Past this many UDP links waiting to authenticate, a new one is ignored like an outside
    /// peer (until it is reaped).
    pub max_pending_links: u32,
    /// Of those, how many may come from one address; this machine's own programs (loopback, the
    /// load test's bots) are not concerned.
    pub max_pending_links_per_address: u32,
    /// Packets a waiting link may send per second (also its burst); the rest is dropped.
    pub pending_packets_per_second: u32,
    /// Packets a connected link may send per second (also its burst); the rest is dropped.
    pub packets_per_second: u32,
    /// Bytes it may send per second (also its burst).
    pub bytes_per_second: u32,
}

impl Default for LanLimits {
    fn default() -> Self {
        Self {
            link_timeout: Duration::from_millis(u64::from(DEFAULT_LAN_LINK_TIMEOUT_MS)),
            max_pending_links: DEFAULT_MAX_PENDING_UDP_LINKS,
            max_pending_links_per_address: DEFAULT_MAX_PENDING_UDP_LINKS_PER_ADDRESS,
            pending_packets_per_second: DEFAULT_PENDING_LINK_PACKETS_PER_SECOND,
            packets_per_second: DEFAULT_LINK_PACKETS_PER_SECOND,
            bytes_per_second: DEFAULT_LINK_BYTES_PER_SECOND,
        }
    }
}

/// What the guards did, for logs and tests. A peer that keeps sending is spawned again after
/// each reaping, so it counts once per `link_timeout`.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct LanGuardCounts {
    /// Links from outside the local network whose packets are dropped.
    pub outside_links: u64,
    /// Links ignored because `max_pending_links` were already waiting, or
    /// `max_pending_links_per_address` from their address.
    pub capped_links: u64,
    /// Packets dropped past a waiting link's budget.
    pub over_budget_packets: u64,
    /// Packets dropped past a connected link's budget.
    pub flood_packets: u64,
    /// Links despawned for not authenticating in time.
    pub reaped_links: u64,
    /// Packets and requests netcode refused ([`refused_because`]).
    pub netcode_errors: u64,
}

/// UDP links waiting to authenticate (`UdpLinkOfIO`, neither `Connected` nor ignored), kept by
/// observers: never counted by walking them.
#[derive(Resource, Default, Debug)]
struct PendingLinks {
    total: u32,
    /// Of those, how many from each address. Never a zero entry, so no more of them than links.
    by_address: BTreeMap<IpAddr, u32>,
}

impl PendingLinks {
    fn waiting_from(&self, address: IpAddr) -> u32 {
        self.by_address.get(&address).copied().unwrap_or(0)
    }

    fn add(&mut self, Pending(address): Pending) {
        self.total = self.total.saturating_add(1);
        if let Some(address) = address {
            let count = self.by_address.entry(address).or_insert(0);
            *count = count.saturating_add(1);
        }
    }

    fn remove(&mut self, Pending(address): Pending) {
        self.total = self.total.saturating_sub(1);
        if let Some(address) = address
            && let Some(count) = self.by_address.get_mut(&address)
        {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.by_address.remove(&address);
            }
        }
    }
}

/// A UDP link counted in [`PendingLinks`], with the address it is counted for: the count goes
/// down exactly once, when this marker goes (removed at `Connected`, or with the link). Never
/// inferred from other components at removal: lightyear replaces `Connected` before it despawns
/// a disconnected link.
#[derive(Component, Clone, Copy, Debug)]
struct Pending(Option<IpAddr>);

/// A UDP link seen for the first time at this real time (`Time<Real>::elapsed`).
#[derive(Component, Clone, Copy, Debug)]
struct FirstSeen(Duration);

/// A UDP link whose packets are all dropped: from outside the local network, or past a cap of
/// waiting links.
#[derive(Component, Clone, Copy, Debug)]
struct IgnoredPeer;

/// A waiting link's packet budget (a token bucket refilled per real second).
#[derive(Component, Clone, Copy, Debug)]
struct PacketBudget {
    tokens: u32,
    refilled: Duration,
}

/// What a connected link may still send: two token buckets, given back as real time passes, never
/// more than a second's worth.
#[derive(Component, Clone, Copy, Debug)]
struct LinkBudget {
    packets: u32,
    bytes: u32,
    refilled: Duration,
    /// When it last counted as a violation to have gone past it.
    violation: Option<Duration>,
}

impl LinkBudget {
    fn full(limits: &LanLimits, now: Duration) -> Self {
        Self {
            packets: limits.packets_per_second,
            bytes: limits.bytes_per_second,
            refilled: now,
            violation: None,
        }
    }

    fn refill(&mut self, limits: &LanLimits, now: Duration) {
        // A second's worth is a full bucket: more time gives no more.
        let millis = now
            .saturating_sub(self.refilled)
            .min(Duration::from_secs(1))
            .as_millis();
        if millis == 0 {
            return;
        }
        let refilled = |tokens: u32, rate: u32| {
            let earned = u32::try_from(u128::from(rate) * millis / 1_000).unwrap_or(rate);
            tokens.saturating_add(earned).min(rate)
        };
        self.packets = refilled(self.packets, limits.packets_per_second);
        self.bytes = refilled(self.bytes, limits.bytes_per_second);
        self.refilled = now;
    }

    /// Whether a packet of `len` bytes is within the budget, which pays for it.
    fn pay(&mut self, len: usize) -> bool {
        let left = u32::try_from(len)
            .ok()
            .and_then(|len| self.bytes.checked_sub(len));
        match (self.packets.checked_sub(1), left) {
            (Some(packets), Some(bytes)) => {
                (self.packets, self.bytes) = (packets, bytes);
                true
            }
            _ => false,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LanError {
    #[error("no local network address: {0} (is this machine on a network?)")]
    NoLanAddress(String),
    #[error(transparent)]
    Exposure(#[from] ExposureError),
    #[error("{0} is the loopback address: LAN needs the machine's network address")]
    Loopback(IpAddr),
    #[error("could not open UDP {0} (see the error above)")]
    Bind(SocketAddr),
    #[error("the world is already open to LAN on {0}")]
    AlreadyOpen(SocketAddr),
    #[error("the server is gone")]
    NoServer,
    #[error("could not open TCP {0} for invitations (is the port taken?)")]
    TokenBind(SocketAddr),
    #[error("the OS's random source failed: {0}")]
    Random(String),
    #[error("invitations need the UDP address the world is open on, not port 0")]
    UnboundAddress,
    #[error("could not announce the world on the local network: {0}")]
    Announce(String),
}

impl LanError {
    /// What went wrong, without any address: for logs above `debug` (an address is personal
    /// data, and a public one would name the machine on the Internet).
    pub fn kind(&self) -> &'static str {
        match self {
            Self::NoLanAddress(_) => "no local network address",
            Self::Exposure(_) => "the machine's address is not a private one",
            Self::Loopback(_) => "only the loopback address was found",
            Self::Bind(_) => "the UDP port could not be opened",
            Self::AlreadyOpen(_) => "already open",
            Self::NoServer => "the server is gone",
            Self::TokenBind(_) => "the invitation port could not be opened",
            Self::Random(_) => "the random source failed",
            Self::UnboundAddress => "no UDP address for the invitations",
            Self::Announce(_) => "the world could not be announced",
        }
    }
}

/// The machine's private address on its local network: the source address the OS picks for
/// the default route (a UDP `connect` to a documentation address sends nothing). Refused when
/// it is not a private, link-local or unique-local address (INV-20).
pub fn lan_ip() -> Result<IpAddr, LanError> {
    let probe = || -> std::io::Result<IpAddr> {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        // TEST-NET-1 (RFC 5737): never answered, nothing is sent by `connect`.
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
        Ok(socket.local_addr()?.ip())
    };
    let ip = probe().map_err(|error| LanError::NoLanAddress(error.to_string()))?;
    match check_exposure(ip, true)? {
        Exposure::Lan => Ok(ip),
        Exposure::Loopback => Err(LanError::Loopback(ip)),
    }
}

/// Opens the started netcode server `server` to UDP on `address` (port 0: the OS picks) and
/// returns the address bound. The app's error handler must not panic (`add_server_plugins`
/// sets one that logs): the bind's error goes there. Loopback is accepted (tests); anything but a private address
/// otherwise is refused (INV-20). The links the server already serves keep working.
pub fn open_lan(
    world: &mut World,
    server: Entity,
    address: SocketAddr,
) -> Result<SocketAddr, LanError> {
    check_exposure(address.ip(), true)?;
    if world.get::<ServerUdpIo>(server).is_some() {
        let bound = world
            .get::<LocalAddr>(server)
            .map_or(address, |bound| bound.0);
        return Err(LanError::AlreadyOpen(bound));
    }
    world
        .get_entity_mut(server)
        .map_err(|_| LanError::NoServer)?
        .insert((LocalAddr(address), ServerUdpIo));
    world.trigger(LinkStart { entity: server });
    world.flush();
    // The bind runs in an observer: its error went to the error handler.
    if world.get::<Linked>(server).is_none() {
        if let Ok(mut entity) = world.get_entity_mut(server) {
            entity.remove::<(LocalAddr, ServerUdpIo)>();
        }
        return Err(LanError::Bind(address));
    }
    Ok(world
        .get::<LocalAddr>(server)
        .map_or(address, |bound| bound.0))
}

pub fn plugin(app: &mut App) {
    app.init_resource::<LanLimits>()
        .init_resource::<LanGuardCounts>()
        .init_resource::<PendingLinks>()
        // Registered by netcode's plugin too, absent from the apps without a socket.
        .add_message::<NetcodeServerError>()
        .add_observer(mark_new_udp_link)
        .add_observer(count_connected_link)
        .add_observer(count_removed_link)
        .add_systems(
            PreUpdate,
            (drop_unwanted_packets, limit_connected_links)
                .chain()
                .after(LinkSystems::Receive)
                .before(ConnectionSystems::Receive),
        )
        .add_systems(
            Update,
            // After the command dispatcher, an exclusive system (it conflicts with every
            // system it is not ordered against); the order itself does not matter.
            (tell_netcode_errors, reap_unauthenticated_links)
                .chain()
                .in_set(crate::schedule::ServerSet::Commands)
                .after(crate::commands::dispatch_commands),
        );
}

/// Counts what netcode refused this frame, and says why: netcode's own lines name the identity,
/// and are off (`game_net::LIGHTYEAR_LOG_FILTER`). As many as the packets, but written a few times
/// a minute (`log_writer`).
fn tell_netcode_errors(
    mut errors: MessageReader<'_, '_, NetcodeServerError>,
    mut counts: ResMut<'_, LanGuardCounts>,
) {
    for refused in errors.read() {
        let Some(why) = refused_because(&refused.error) else {
            continue;
        };
        counts.netcode_errors += 1;
        warn!(link = ?refused.client_entity, "netcode refuses a connection or a packet: {why}");
    }
}

/// Why, without the identity some of these errors hold; `None` for a packet from a link that has
/// not asked to connect yet, or late from one that left: nothing is refused.
fn refused_because(error: &NetcodeError) -> Option<String> {
    let known = match error {
        NetcodeError::Ignored(_) => return None,
        NetcodeError::ServerIsFull(_) => "the server is full",
        NetcodeError::ClientIdInUse(_) => {
            "this identity is already connected (a game that crashed is, until its link times out)"
        }
        NetcodeError::ConnectTokenInUse(_) => "this connect token was already used",
        NetcodeError::Denied(_) => "the server denied it",
        NetcodeError::UnknownClient(_) => "an answer from an identity that asked nothing",
        NetcodeError::ConnectTokenEncryptionFailure(_) => "its challenge could not be encrypted",
        NetcodeError::ClientNotFound(_) | NetcodeError::ClientNotConnected(_) => {
            "this identity is not connected"
        }
        // None of the others names anybody.
        other => return Some(other.to_string()),
    };
    Some(known.to_owned())
}

/// A peer on this machine or the local network (`check_exposure`'s rule for bind addresses).
/// Its address can be forged on the LAN, and a NAT can hide an outside one: a defence in
/// depth only. INV-20's barrier is the bind on a private address with no port forwarding.
pub fn is_local_peer(ip: IpAddr) -> bool {
    check_exposure(ip, true).is_ok()
}

/// Dates a new UDP link at the flush that spawns it (whatever the schedule's order), and
/// ignores it when it comes from outside the local network or too many links already wait, in
/// all or from its address.
fn mark_new_udp_link(
    add: On<'_, '_, Add<UdpLinkOfIO>>,
    peers: Query<'_, '_, &PeerAddr>,
    time: Res<'_, Time<Real>>,
    limits: Res<'_, LanLimits>,
    mut pending: ResMut<'_, PendingLinks>,
    mut counts: ResMut<'_, LanGuardCounts>,
    mut commands: Commands<'_, '_>,
) {
    let link = add.event_target();
    let now = time.elapsed();
    let mut entity = commands.entity(link);
    entity.insert((
        FirstSeen(now),
        PacketBudget {
            tokens: limits.pending_packets_per_second,
            refilled: now,
        },
        LinkBudget::full(&limits, now),
    ));
    let address = peers.get(link).ok().map(|peer| peer.0.ip());
    let crowded = address.is_some_and(|address| {
        !address.is_loopback()
            && pending.waiting_from(address) >= limits.max_pending_links_per_address
    });
    if let Some(peer) = address.filter(|&address| !is_local_peer(address)) {
        entity.insert(IgnoredPeer);
        counts.outside_links += 1;
        // Never the address in `info` logs (personal data).
        debug!(%peer, "UDP link from outside the local network: ignored");
    } else if crowded || pending.total >= limits.max_pending_links {
        entity.insert(IgnoredPeer);
        counts.capped_links += 1;
        debug!(
            ?link,
            crowded, "too many UDP links waiting to authenticate: ignored"
        );
    } else {
        // Only the links that may authenticate count: ignored ones never take a LAN guest's
        // place (an outside flood cannot fill the cap). Counted now, at once: several links
        // spawned in one flush are each checked against the count.
        let waits = Pending(address);
        pending.add(waits);
        entity.insert(waits);
    }
}

/// A UDP link that authenticated no longer waits.
fn count_connected_link(
    add: On<'_, '_, Add<Connected>>,
    pending_links: Query<'_, '_, (), With<Pending>>,
    mut commands: Commands<'_, '_>,
) {
    if pending_links.contains(add.event_target()) {
        commands.entity(add.event_target()).remove::<Pending>();
    }
}

/// The count goes down when a counted link stops waiting: connected, or despawned.
fn count_removed_link(
    removed: On<'_, '_, Remove<Pending>>,
    links: Query<'_, '_, &Pending>,
    mut pending: ResMut<'_, PendingLinks>,
) {
    // Still there: the observer runs before the marker goes.
    if let Ok(&waited) = links.get(removed.event_target()) {
        pending.remove(waited);
    }
}

/// Before netcode reads them: drops everything an ignored peer sent, and what a waiting link
/// sends past its budget (an unauthenticated peer could otherwise make netcode log a warning
/// per packet).
fn drop_unwanted_packets(
    mut ignored: Query<'_, '_, &mut Link, (With<UdpLinkOfIO>, With<IgnoredPeer>)>,
    mut waiting: Query<
        '_,
        '_,
        (&mut Link, &mut PacketBudget),
        (With<UdpLinkOfIO>, Without<IgnoredPeer>, Without<Connected>),
    >,
    time: Res<'_, Time<Real>>,
    limits: Res<'_, LanLimits>,
    mut counts: ResMut<'_, LanGuardCounts>,
) {
    for mut link in &mut ignored {
        link.recv.drain().for_each(drop);
    }
    let now = time.elapsed();
    let rate = limits.pending_packets_per_second;
    for (mut link, mut budget) in &mut waiting {
        let whole_seconds = now.saturating_sub(budget.refilled).as_secs();
        if whole_seconds > 0 {
            budget.tokens = rate;
            budget.refilled = now;
        }
        let packets: Vec<_> = link.recv.drain().collect();
        let kept = packets.len().min(budget.tokens as usize);
        budget.tokens -= u32::try_from(kept).unwrap_or(budget.tokens);
        counts.over_budget_packets += (packets.len() - kept) as u64;
        for packet in packets.into_iter().take(kept) {
            link.recv.push_raw(packet);
        }
    }
}

/// Before netcode reads them: drops what a connected link sends past its budget. lightyear reads
/// the socket until it is empty, and decrypts and decodes all of it, so one client's bytes would
/// take the tick of everybody. The budgets are far above what an honest client sends, a second's
/// worth at once included (what waited in the socket while the server or the client hung); each
/// second in which a link goes past them counts as a violation ([`PreGameViolations`]), and
/// [`run_pre_game`](crate::session) refuses it at the limit.
fn limit_connected_links(
    mut links: Query<
        '_,
        '_,
        (
            Entity,
            &mut Link,
            &mut LinkBudget,
            Option<&mut PreGameViolations>,
        ),
        (With<UdpLinkOfIO>, With<Connected>),
    >,
    time: Res<'_, Time<Real>>,
    limits: Res<'_, LanLimits>,
    mut counts: ResMut<'_, LanGuardCounts>,
) {
    let now = time.elapsed();
    for (entity, mut link, mut budget, violations) in &mut links {
        if link.recv.len() == 0 {
            continue;
        }
        budget.refill(&limits, now);
        let sent = link.recv.len();
        // In arrival order: each packet taken from the front goes to the back if it is paid for.
        for _ in 0..sent {
            if let Some(packet) = link.recv.pop()
                && budget.pay(packet.len())
            {
                link.recv.push_raw(packet);
            }
        }
        let dropped = sent - link.recv.len();
        if dropped == 0 {
            continue;
        }
        counts.flood_packets += dropped as u64;
        let counted = budget
            .violation
            .is_some_and(|last| now.saturating_sub(last) < Duration::from_secs(1));
        if let Some(mut violations) = violations
            && !counted
        {
            budget.violation = Some(now);
            violations.add(1);
            // `debug` only: a client could drive a `warn`.
            debug!(
                link = ?entity,
                dropped,
                "a client sends more than its link may: the rest is dropped"
            );
        }
    }
}

/// Despawns the UDP links still not connected after `LanLimits::link_timeout` (a scan, a
/// wrong game, an outside peer): lightyear keeps them for ever otherwise.
fn reap_unauthenticated_links(
    links: Query<
        '_,
        '_,
        (Entity, &FirstSeen),
        (With<UdpLinkOfIO>, With<LinkOf>, Without<Connected>),
    >,
    time: Res<'_, Time<Real>>,
    limits: Res<'_, LanLimits>,
    mut counts: ResMut<'_, LanGuardCounts>,
    mut commands: Commands<'_, '_>,
) {
    let now = time.elapsed();
    for (link, seen) in &links {
        if now.saturating_sub(seen.0) >= limits.link_timeout {
            commands.entity(link).despawn();
            counts.reaped_links += 1;
            debug!(?link, "UDP link not authenticated in time: dropped");
        }
    }
}

#[cfg(test)]
mod tests;
