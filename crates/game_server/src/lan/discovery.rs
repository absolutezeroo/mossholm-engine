//! LAN discovery, the host's side (step LAN-3b, ADR 0018 amendment of 2026-12-12): while a
//! world is open to LAN, an [`Announcer`] thread multicasts its `game_protocol::LanAnnouncement`
//! (the world's name and port, never the access code) to `DISCOVERY_GROUP`:`DISCOVERY_PORT`
//! every `lan_announce_interval_ms`, from the host's LAN address, with a TTL of 1: the
//! datagrams never leave the local network (INV-20). IPv4 only (the group is an IPv4 one).
//!
//! Sending only: the announcer reads nothing, so no peer can make it do anything. A send that
//! fails (no route, the network gone) is retried at the next interval, logged at `debug` only.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bevy::log::{debug, info};
use game_protocol::{DISCOVERY_GROUP, DISCOVERY_PORT, LanAnnouncement, encode_announcement};
use socket2::{Domain, Protocol, SockAddr, Socket, Type};

use super::LanError;
use crate::config::check_exposure;

/// How often the announcer looks at its stop flag between two announcements.
const POLL: Duration = Duration::from_millis(50);

/// Default of `lan_announce_interval_ms`.
pub const DEFAULT_LAN_ANNOUNCE_INTERVAL_MS: u32 = 1_500;
/// Range of `lan_announce_interval_ms`.
/// At most 2 s: guests forget a world not heard for `lan_world_expiry_ms` (6 s at least).
pub const LAN_ANNOUNCE_INTERVAL_MS_RANGE: std::ops::RangeInclusive<u32> = 500..=2_000;

/// What an announcer sends, from where, to where, how often.
pub struct AnnouncerConfig {
    /// The host's LAN address: the datagrams leave from it (its interface), never another.
    pub source: Ipv4Addr,
    /// `DISCOVERY_GROUP`:`DISCOVERY_PORT` ([`AnnouncerConfig::new`]); tests send to a
    /// loopback port instead.
    pub target: SocketAddrV4,
    pub announcement: LanAnnouncement,
    pub interval: Duration,
}

impl AnnouncerConfig {
    /// Announces the world `name` open on `port` to the discovery group from `source` (the
    /// name cut and cleaned by `LanAnnouncement::new`).
    pub fn new(source: Ipv4Addr, port: u16, name: &str, interval: Duration) -> Self {
        Self {
            source,
            target: SocketAddrV4::new(DISCOVERY_GROUP, DISCOVERY_PORT),
            announcement: LanAnnouncement::new(port, name),
            interval,
        }
    }
}

/// The running announcer, stopped and joined when dropped (within about `POLL`).
pub struct Announcer {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Announcer {
    /// Opens the sending socket on `config.source` (refused past the local network, INV-20)
    /// and starts announcing at once, then every `config.interval`.
    pub fn start(config: AnnouncerConfig) -> Result<Self, LanError> {
        check_exposure(config.source.into(), true)?;
        let bytes = encode_announcement(&config.announcement)
            .map_err(|error| LanError::Announce(error.to_string()))?;
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
            .and_then(|socket| {
                socket.bind(&SockAddr::from(SocketAddrV4::new(config.source, 0)))?;
                // Never routed: one hop, the local network.
                socket.set_ttl_v4(1)?;
                if config.target.ip().is_multicast() {
                    socket.set_multicast_if_v4(&config.source)?;
                    socket.set_multicast_ttl_v4(1)?;
                    // A guest on this machine hears it too (a second game, a test); on
                    // Windows the receiving socket's setting decides, on by default.
                    socket.set_multicast_loop_v4(true)?;
                }
                Ok(socket)
            })
            .map_err(|error| LanError::Announce(error.kind().to_string()))?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread = std::thread::Builder::new()
            .name("lan-announce".to_owned())
            .spawn({
                let stop = Arc::clone(&stop);
                let target = SockAddr::from(config.target);
                // Never a busy loop, whatever a caller passes.
                let interval = config.interval.max(POLL);
                move || announce(&socket, &target, &bytes, interval, &stop)
            })
            .map_err(|error| LanError::Announce(error.kind().to_string()))?;
        info!("announcing the world on the local network");
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }

    /// Stops announcing within about `POLL`, without waiting: for a system (the server
    /// stopping). The thread is joined when the announcer is dropped.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn announce(
    socket: &Socket,
    target: &SockAddr,
    bytes: &[u8],
    interval: Duration,
    stop: &AtomicBool,
) {
    let mut failing = false;
    while !stop.load(Ordering::Relaxed) {
        match socket.send_to(bytes, target) {
            Ok(_) => failing = false,
            Err(error) => {
                // Once per run of failures: the network may come back.
                if !failing {
                    debug!(%error, "LAN announcement not sent");
                }
                failing = true;
            }
        }
        let next = Instant::now() + interval;
        while !stop.load(Ordering::Relaxed) && Instant::now() < next {
            std::thread::sleep(POLL.min(next.saturating_duration_since(Instant::now())));
        }
    }
}

#[cfg(test)]
mod tests;
