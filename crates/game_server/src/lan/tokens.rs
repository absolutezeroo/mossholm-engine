//! The LAN token service (step LAN-2b, ADR 0018 amendment of 2026-12-12): a TCP listener on
//! the host's LAN address and the game's UDP port number, on a thread of its own (blocking
//! I/O, never in the tick, INV-09). A guest sends one `TokenRequest` with the access code the
//! host shows; the service answers one `TokenReply` and closes: a connect token signed with
//! the per-session key, naming the guest's device in its user data (`lan_device` identity), or
//! a refusal.
//!
//! The listener is bound first ([`TokenListener::bind`]), before the world opens to UDP on the
//! same port number: a TCP port already taken must fail before the UDP opening, which cannot
//! be undone.
//!
//! What a hostile peer cannot do (`docs/PITFALLS.md` section 5; review of step LAN-2b):
//! - be served from outside the local network (closed at once, nothing read);
//! - hold the service: one connection at a time, each with a **total** deadline
//!   (`lan_request_timeout_ms`, default 500 ms; an honest request is one segment of about 30
//!   bytes) whatever it sends and however slowly, and each source address at most
//!   `lan_connections_per_minute` connections, counted when accepted, before anything is read
//!   (over it, closed unread): one address holds the service a few seconds a minute at most;
//! - guess the code quickly: at most `lan_code_attempts_per_minute` code requests per source
//!   and `lan_code_failures_per_minute` wrong codes from all sources together (an undecodable
//!   request counts as one), past which every request is refused `TooManyAttempts` until the
//!   minute passes. With the default 20 a minute, guessing one of the million codes takes 17
//!   days on average (0.4 % in a three hour session); at the ceiling, 60, about 6 days (1 % in
//!   three hours). The price: a few addresses sending wrong codes keep every guest out (the
//!   lock-outs are counted, [`TokenService::lockouts`], for the host to see). Trusted network
//!   until X1;
//! - grow memory: the per-source table holds the last minute only, at most
//!   `MAX_TRACKED_SOURCES` addresses (past it, the source seen least recently is forgotten);
//! - be the host: a token's netcode client id is never 0 nor `HOST_CLIENT_ID`.
//!
//! Plain TCP: a sniffer on the LAN reads the code, the device ids and the tokens. And
//! lightyear 0.31.0 does not refuse a token used twice (`TokenEntries::find_or_insert` always
//! accepts; `ClientIdInUse` only once the first link is connected): a captured token can be
//! replayed within its lifetime, hence the short default (30 s). Both are X1 items.

use std::collections::{BTreeMap, VecDeque};
use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bevy::log::{debug, info, warn};
use game_protocol::{
    ConnectTokenBytes, DeviceId, LanWireError, MAX_REQUEST_LEN, TokenRefusal, TokenReply,
    decode_request, device_user_data, encode_reply,
};
use lightyear::netcode::{ConnectToken, Key};

use super::LanError;
use crate::config::check_exposure;

/// The netcode client id of the integrated server's own player (the `game` binary's
/// `LOCAL_CLIENT_ID`): never handed to a guest (the host's gate always lets it in).
pub const HOST_CLIENT_ID: u64 = 1;
/// Source addresses tracked for the per-source limits, the last minute's.
pub const MAX_TRACKED_SOURCES: usize = 1_024;
/// How often the service looks at its stop flag, while nobody connects and while it reads.
const POLL: Duration = Duration::from_millis(50);
/// The window of the limits.
const MINUTE: Duration = Duration::from_secs(60);

/// Default of `lan_token_lifetime_secs`: a token is used within seconds of being handed out.
pub const DEFAULT_LAN_TOKEN_LIFETIME_SECS: u32 = 30;
/// Range of `lan_token_lifetime_secs`.
pub const LAN_TOKEN_LIFETIME_SECS_RANGE: std::ops::RangeInclusive<u32> =
    5..=game_protocol::MAX_TOKEN_LIFETIME_SECS;
/// Default of `lan_connections_per_minute` (per source address, counted before reading).
pub const DEFAULT_LAN_CONNECTIONS_PER_MINUTE: u32 = 10;
/// Range of `lan_connections_per_minute`.
pub const LAN_CONNECTIONS_PER_MINUTE_RANGE: std::ops::RangeInclusive<u32> = 1..=120;
/// Default of `lan_code_attempts_per_minute` (per source address).
pub const DEFAULT_LAN_CODE_ATTEMPTS_PER_MINUTE: u32 = 5;
/// Range of `lan_code_attempts_per_minute`.
pub const LAN_CODE_ATTEMPTS_PER_MINUTE_RANGE: std::ops::RangeInclusive<u32> = 1..=60;
/// Default of `lan_code_failures_per_minute` (wrong codes, all sources together).
pub const DEFAULT_LAN_CODE_FAILURES_PER_MINUTE: u32 = 20;
/// Range of `lan_code_failures_per_minute`: past 60, the code falls within days.
pub const LAN_CODE_FAILURES_PER_MINUTE_RANGE: std::ops::RangeInclusive<u32> = 1..=60;
/// Default of `lan_request_timeout_ms`: the whole request, not each read.
pub const DEFAULT_LAN_REQUEST_TIMEOUT_MS: u32 = 500;
/// Range of `lan_request_timeout_ms`.
pub const LAN_REQUEST_TIMEOUT_MS_RANGE: std::ops::RangeInclusive<u32> = 100..=5_000;

/// The token service's limits (`ServerConfig::token_limits`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenLimits {
    pub token_lifetime: Duration,
    pub connections_per_source: u32,
    pub attempts_per_source: u32,
    pub failures_overall: u32,
    pub request_timeout: Duration,
}

impl Default for TokenLimits {
    fn default() -> Self {
        Self {
            token_lifetime: Duration::from_secs(u64::from(DEFAULT_LAN_TOKEN_LIFETIME_SECS)),
            connections_per_source: DEFAULT_LAN_CONNECTIONS_PER_MINUTE,
            attempts_per_source: DEFAULT_LAN_CODE_ATTEMPTS_PER_MINUTE,
            failures_overall: DEFAULT_LAN_CODE_FAILURES_PER_MINUTE,
            request_timeout: Duration::from_millis(u64::from(DEFAULT_LAN_REQUEST_TIMEOUT_MS)),
        }
    }
}

/// The service's TCP listener, bound and not served yet.
pub struct TokenListener {
    listener: TcpListener,
    address: SocketAddr,
}

impl TokenListener {
    /// Binds `address` (port 0: the OS picks one). Refused before any bind when the address is
    /// not the loopback, a private, link-local or unique-local one (INV-20).
    pub fn bind(address: SocketAddr) -> Result<Self, LanError> {
        check_exposure(address.ip(), true)?;
        let listener = TcpListener::bind(address).map_err(|_| LanError::TokenBind(address))?;
        listener
            .set_nonblocking(true)
            .map_err(|_| LanError::TokenBind(address))?;
        let address = listener
            .local_addr()
            .map_err(|_| LanError::TokenBind(address))?;
        Ok(Self { listener, address })
    }

    /// The bound address: its port is the one to open UDP on.
    pub fn address(&self) -> SocketAddr {
        self.address
    }
}

/// What the service hands out.
pub struct TokenServiceConfig {
    /// The UDP address the world is open on, which the tokens name (never port 0).
    pub udp_address: SocketAddr,
    /// The per-session netcode key (never the dev key).
    pub key: Key,
    pub protocol_id: u64,
    /// The six-digit code the host shows ([`access_code`]).
    pub access_code: u32,
    pub limits: TokenLimits,
}

/// A fresh six-digit access code, from the OS's random source.
pub fn access_code() -> Result<u32, LanError> {
    let random = random_u64()?;
    // 0 to 999,999; the bias of a 64-bit value modulo a million is negligible.
    Ok(u32::try_from(random % 1_000_000).unwrap_or(0))
}

fn random_u64() -> Result<u64, LanError> {
    let bytes = lightyear::netcode::try_generate_key()
        .map_err(|error| LanError::Random(format!("{error:?}")))?;
    let word = bytes.first_chunk::<8>().copied().unwrap_or_default();
    Ok(u64::from_le_bytes(word))
}

/// A guest's netcode client id from a random value: never 0 nor [`HOST_CLIENT_ID`].
pub fn guest_client_id(random: u64) -> u64 {
    if random <= HOST_CLIENT_ID {
        random.wrapping_add(2)
    } else {
        random
    }
}

/// The running service, stopped and joined when dropped (within about `POLL`).
pub struct TokenService {
    stop: Arc<AtomicBool>,
    lockouts: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
    address: SocketAddr,
}

impl TokenService {
    /// Serves `listener` on a thread of its own.
    pub fn start(listener: TokenListener, config: TokenServiceConfig) -> Result<Self, LanError> {
        if config.udp_address.port() == 0 {
            return Err(LanError::UnboundAddress);
        }
        let address = listener.address;
        let stop = Arc::new(AtomicBool::new(false));
        let lockouts = Arc::new(AtomicU64::new(0));
        let thread = std::thread::Builder::new()
            .name("lan-tokens".to_owned())
            .spawn({
                let service = Served {
                    config,
                    stop: Arc::clone(&stop),
                    lockouts: Arc::clone(&lockouts),
                };
                move || service.serve(&listener.listener)
            })
            .map_err(|_| LanError::TokenBind(address))?;
        info!("LAN invitations open");
        Ok(Self {
            stop,
            lockouts,
            thread: Some(thread),
            address,
        })
    }

    /// Stops handing tokens out within about `POLL`, without waiting: for a system (the
    /// server stopping). The thread is joined when the service is dropped.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The address the listener is bound to.
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Requests refused because wrong codes from everyone reached the minute's limit: a
    /// guesser at work, or guests kept out by one.
    pub fn lockouts(&self) -> u64 {
        self.lockouts.load(Ordering::Relaxed)
    }
}

impl Drop for TokenService {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // The thread looks at the flag at least every `POLL`, reading included.
            let _ = thread.join();
        }
    }
}

/// One source's last minute.
#[derive(Default)]
struct Source {
    connections: VecDeque<Instant>,
    attempts: VecDeque<Instant>,
}

impl Source {
    fn last_seen(&self) -> Option<Instant> {
        self.connections.back().copied()
    }
}

/// The counters of the last minute.
#[derive(Default)]
struct Limits {
    sources: BTreeMap<IpAddr, Source>,
    /// Wrong codes from everyone: their times.
    failures: VecDeque<Instant>,
}

impl Limits {
    /// Forgets what is older than a minute.
    fn prune(&mut self, now: Instant) {
        let recent = |at: &Instant| now.duration_since(*at) < MINUTE;
        self.sources.retain(|_, source| {
            source.connections.retain(recent);
            source.attempts.retain(recent);
            !source.connections.is_empty()
        });
        self.failures.retain(recent);
    }

    /// Records a connection from `source`: `false` when the source is over its budget (then
    /// it is closed unread).
    fn connect(&mut self, source: IpAddr, now: Instant, limits: &TokenLimits) -> bool {
        self.prune(now);
        if !self.sources.contains_key(&source) && self.sources.len() >= MAX_TRACKED_SOURCES {
            // Forget the source seen least recently: refusing new ones would let 1,024 forged
            // addresses keep every guest out, and the overall limit still bounds guessing.
            let oldest = self
                .sources
                .iter()
                .min_by_key(|(_, seen)| seen.last_seen())
                .map(|(ip, _)| *ip);
            if let Some(oldest) = oldest {
                self.sources.remove(&oldest);
            }
        }
        let entry = self.sources.entry(source).or_default();
        if entry.connections.len() >= limits.connections_per_source as usize {
            return false;
        }
        entry.connections.push_back(now);
        true
    }

    /// Whether a code request from `source` may be judged: `None` when it may, else why not.
    fn attempt(&mut self, source: IpAddr, now: Instant, limits: &TokenLimits) -> Option<Over> {
        if self.failures.len() >= limits.failures_overall as usize {
            return Some(Over::Everyone);
        }
        let entry = self.sources.entry(source).or_default();
        if entry.attempts.len() >= limits.attempts_per_source as usize {
            return Some(Over::Source);
        }
        entry.attempts.push_back(now);
        None
    }

    fn failed(&mut self, now: Instant) {
        self.failures.push_back(now);
    }
}

/// Which limit a request is over.
enum Over {
    Source,
    Everyone,
}

/// The service's thread state.
struct Served {
    config: TokenServiceConfig,
    stop: Arc<AtomicBool>,
    lockouts: Arc<AtomicU64>,
}

impl Served {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn serve(&self, listener: &TcpListener) {
        let mut limits = Limits::default();
        while !self.stopping() {
            match listener.accept() {
                Ok((stream, peer)) => self.answer(stream, peer, &mut limits),
                Err(error) if error.kind() == ErrorKind::WouldBlock => std::thread::sleep(POLL),
                // A connection a peer reset before it was accepted: nothing to wait for.
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::ConnectionAborted
                            | ErrorKind::ConnectionReset
                            | ErrorKind::Interrupted
                    ) => {}
                Err(error) => {
                    debug!(%error, "LAN invitations: accept failed");
                    std::thread::sleep(POLL);
                }
            }
        }
        info!("LAN invitations closed");
    }

    /// One connection: counted, one request read before a total deadline, one reply, closed.
    fn answer(&self, mut stream: TcpStream, peer: SocketAddr, limits: &mut Limits) {
        if !super::is_local_peer(peer.ip()) {
            // Never an address above `debug`.
            debug!(%peer, "LAN invitation request from outside the local network: closed");
            return;
        }
        let accepted = Instant::now();
        if !limits.connect(peer.ip(), accepted, &self.config.limits) {
            debug!(%peer, "LAN invitation connections over the source's budget: closed");
            return;
        }
        let deadline = accepted + self.config.limits.request_timeout;
        if stream.set_nonblocking(false).is_err()
            || stream
                .set_write_timeout(Some(self.config.limits.request_timeout))
                .is_err()
        {
            return;
        }
        // Read first, whatever the answer: closing a socket with unread bytes resets it
        // (Windows sends RST), and the guest would lose the reply.
        let Some(bytes) = self.read_request(&mut stream, deadline) else {
            // Not this game, too long, too slow, cut, or the service stopping.
            debug!(%peer, "LAN invitation request unreadable: closed");
            return;
        };
        let now = Instant::now();
        let reply = match limits.attempt(peer.ip(), now, &self.config.limits) {
            None => self.decide(&bytes, limits, now),
            Some(over) => {
                if matches!(over, Over::Everyone) {
                    self.lockouts.fetch_add(1, Ordering::Relaxed);
                }
                debug!(%peer, "LAN invitation request over the attempt limits");
                TokenReply::Refused(TokenRefusal::TooManyAttempts)
            }
        };
        if let Ok(bytes) = encode_reply(&reply) {
            let _ = write_frame(&mut stream, &bytes);
        }
        // A graceful close: the reply is delivered before the end of the stream.
        let _ = stream.shutdown(std::net::Shutdown::Write);
    }

    /// The request frame's payload, or `None` when it is too long, not whole by `deadline`,
    /// cut, or the service stops meanwhile.
    fn read_request(&self, stream: &mut TcpStream, deadline: Instant) -> Option<Vec<u8>> {
        let mut length = [0; 2];
        self.read_by(stream, &mut length, deadline)?;
        let length = usize::from(u16::from_be_bytes(length));
        if length > MAX_REQUEST_LEN {
            return None;
        }
        let mut bytes = vec![0; length];
        self.read_by(stream, &mut bytes, deadline)?;
        Some(bytes)
    }

    /// Fills `buffer` before `deadline`: each read waits at most what is left (and `POLL`, to
    /// see the stop flag), so a peer sending a byte at a time gains nothing.
    fn read_by(&self, stream: &mut TcpStream, buffer: &mut [u8], deadline: Instant) -> Option<()> {
        let mut filled = 0;
        while filled < buffer.len() {
            if self.stopping() {
                return None;
            }
            let left = deadline
                .checked_duration_since(Instant::now())
                .filter(|left| !left.is_zero())?;
            stream.set_read_timeout(Some(left.min(POLL))).ok()?;
            match stream.read(buffer.get_mut(filled..)?) {
                Ok(0) => return None,
                Ok(read) => filled += read,
                Err(error)
                    if matches!(
                        error.kind(),
                        ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                    ) => {}
                Err(_) => return None,
            }
        }
        Some(())
    }

    /// The reply to a request's bytes.
    fn decide(&self, bytes: &[u8], limits: &mut Limits, now: Instant) -> TokenReply {
        let request = match decode_request(bytes) {
            Ok(request) => request,
            // Said as such, and no failed code: a guest with another version guesses nothing.
            Err(LanWireError::OtherVersion(_)) => {
                return TokenReply::Refused(TokenRefusal::OtherVersion);
            }
            Err(_) => {
                limits.failed(now);
                return TokenReply::Refused(TokenRefusal::WrongCode);
            }
        };
        // Integers compare in constant time; the answer tells whether the code was right anyway.
        if request.access_code != self.config.access_code {
            limits.failed(now);
            return TokenReply::Refused(TokenRefusal::WrongCode);
        }
        if request.device.0 == [0; 16] {
            return TokenReply::Refused(TokenRefusal::InvalidDevice);
        }
        match mint(&self.config, request.device) {
            Ok(token) => {
                info!("LAN invitation: a token handed out");
                TokenReply::Token(token)
            }
            Err(error) => {
                warn!("LAN invitation: no token could be made: {error}");
                TokenReply::Refused(TokenRefusal::Full)
            }
        }
    }
}

fn write_frame(stream: &mut TcpStream, bytes: &[u8]) -> std::io::Result<()> {
    let length =
        u16::try_from(bytes.len()).map_err(|_| std::io::Error::other("reply frame too long"))?;
    let mut frame = Vec::with_capacity(2 + bytes.len());
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(bytes);
    stream.write_all(&frame)?;
    stream.flush()
}

/// A connect token for `device`: signed with the session key, naming the world's UDP address
/// and the device, with a guest client id.
fn mint(config: &TokenServiceConfig, device: DeviceId) -> Result<ConnectTokenBytes, String> {
    let client_id = guest_client_id(random_u64().map_err(|error| error.to_string())?);
    let lifetime = i32::try_from(config.limits.token_lifetime.as_secs()).unwrap_or(i32::MAX);
    let token = ConnectToken::build(
        config.udp_address,
        config.protocol_id,
        client_id,
        config.key,
    )
    .user_data(device_user_data(device))
    .expire_seconds(lifetime)
    .generate()
    .map_err(|error| format!("{error:?}"))?;
    let bytes = token.try_into_bytes().map_err(|error| error.to_string())?;
    Ok(ConnectTokenBytes::new(bytes))
}

#[cfg(test)]
mod tests;
