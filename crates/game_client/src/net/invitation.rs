//! Joining a world opened to LAN (step LAN-2c, ADR 0018 amendment of 2026-12-12): the guest
//! types the host's address and access code; [`request_token`] asks the host's token service
//! (TCP, the same port number as the world's UDP one) for a connect token naming this
//! device ([`device_id`]), which the client then presents over UDP. Blocking I/O, bounded in
//! time: run on the `IoTaskPool`, never in a system.
//!
//! The host may be anything on the LAN: its answer is bounded before it is read (at most
//! `MAX_REPLY_LEN` bytes, within the whole `invitation_timeout_ms`) and decoded strictly.

use std::fmt::Display;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use game_protocol::{
    DeviceId, MAX_REPLY_LEN, MAX_TOKEN_LIFETIME_SECS, TokenRefusal, TokenReply, TokenRequest,
    decode_reply, encode_request,
};
use lightyear::netcode::ConnectToken;

use crate::texts::Said;

/// The file, in the player's data folder, that holds this device's id (32 hex digits).
pub const DEVICE_FILE: &str = "device-id";

/// Why no token came.
#[derive(Debug)]
pub enum InvitationError {
    Unreachable(SocketAddr),
    Timeout,
    Refused(TokenRefusal),
    /// The answer is no invitation of this game.
    Invalid,
    /// This device's id could not be read or made.
    Device(Said),
}

impl InvitationError {
    /// What the Multiplayer screen says of it.
    pub fn said(&self) -> Said {
        match self {
            Self::Unreachable(address) => Said::with("mossholm.join.unreachable", &[address]),
            Self::Timeout => Said::text("mossholm.join.timeout"),
            Self::Refused(refusal) => Said::text(refusal_key(*refusal)),
            Self::Invalid => Said::text("mossholm.join.invalid"),
            Self::Device(why) => why.clone(),
        }
    }
}

fn refusal_key(refusal: TokenRefusal) -> &'static str {
    match refusal {
        TokenRefusal::WrongCode => "mossholm.join.wrong_code",
        TokenRefusal::TooManyAttempts => "mossholm.join.too_many_attempts",
        TokenRefusal::OtherVersion => "mossholm.join.other_game_version",
        TokenRefusal::Full => "mossholm.join.no_invitation",
        TokenRefusal::InvalidDevice => "mossholm.join.device_refused",
    }
}

/// The device's id failed for what the system says.
fn device_failed(why: &dyn Display) -> InvitationError {
    InvitationError::Device(Said::with("mossholm.join.device", &[why]))
}

/// This device's id, read from `folder`'s [`DEVICE_FILE`], or made once from the OS's random
/// source. Hosts know a guest by it (its players in their worlds): a file that cannot be read
/// is an error, never silently replaced (the guest would lose those players).
pub fn device_id(folder: &Path) -> Result<DeviceId, InvitationError> {
    let path = folder.join(DEVICE_FILE);
    match fs::read_to_string(&path) {
        Ok(text) => return parse_device(&text),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(device_failed(&error)),
    }
    let device = random_device()?;
    let device_error = |error: std::io::Error| device_failed(&error);
    fs::create_dir_all(folder).map_err(device_error)?;
    // Written aside under a name of its own (two requests of this process may race), then
    // linked in place only if no other game made one meanwhile: never a half-written file,
    // never two ids for one device.
    static TEMPORARIES: AtomicU64 = AtomicU64::new(0);
    let temporary = folder.join(format!(
        "{DEVICE_FILE}.{}.{}.tmp",
        std::process::id(),
        TEMPORARIES.fetch_add(1, Ordering::Relaxed)
    ));
    let linked = write_new(&temporary, device).and_then(|()| fs::hard_link(&temporary, &path));
    let _ = fs::remove_file(&temporary);
    let created = match linked {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => {
            // No hard links here (FAT, some network drives): created in place instead. A
            // crash mid-write leaves a damaged file, refused with its explanation.
            write_new(&path, device)
        }
        other => other,
    };
    match created {
        Ok(()) => Ok(device),
        // Another game made it first: that one is this device's id.
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            let text = fs::read_to_string(&path).map_err(device_error)?;
            parse_device(&text)
        }
        Err(error) => Err(device_error(error)),
    }
}

/// Writes `device` to a new file at `path` (never over one), readable by this user only on
/// Unix: the id is a bearer secret.
fn write_new(path: &Path, device: DeviceId) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(path)?;
    file.write_all(format_device(device).as_bytes())?;
    file.sync_all()
}

fn random_device() -> Result<DeviceId, InvitationError> {
    let bytes = lightyear::netcode::try_generate_key()
        .map_err(|error| device_failed(&format!("random source: {error:?}")))?;
    let mut device = [0; 16];
    if let Some(first) = bytes.first_chunk::<16>() {
        device = *first;
    }
    if device == [0; 16] {
        return Err(device_failed(&"random source gave zeros"));
    }
    Ok(DeviceId(device))
}

fn format_device(device: DeviceId) -> String {
    device.0.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn parse_device(text: &str) -> Result<DeviceId, InvitationError> {
    let invalid =
        || InvitationError::Device(Said::with("mossholm.join.device_damaged", &[&DEVICE_FILE]));
    let text = text.trim();
    if text.len() != 32 || !text.is_ascii() {
        return Err(invalid());
    }
    let mut device = [0; 16];
    let (pairs, _) = text.as_bytes().as_chunks::<2>();
    for (byte, pair) in device.iter_mut().zip(pairs) {
        let pair = std::str::from_utf8(pair).map_err(|_| invalid())?;
        *byte = u8::from_str_radix(pair, 16).map_err(|_| invalid())?;
    }
    if device == [0; 16] {
        return Err(invalid());
    }
    Ok(DeviceId(device))
}

/// Asks the token service at `address` for a token, with the host's `code`, for `device`.
/// Never longer than `timeout` in all (connecting, sending, reading).
pub fn request_token(
    address: SocketAddr,
    code: u32,
    device: DeviceId,
    timeout: Duration,
) -> Result<ConnectToken, InvitationError> {
    let deadline = Instant::now() + timeout;
    let mut stream = TcpStream::connect_timeout(&address, timeout).map_err(|error| {
        if error.kind() == ErrorKind::TimedOut {
            InvitationError::Timeout
        } else {
            InvitationError::Unreachable(address)
        }
    })?;
    let request =
        encode_request(&TokenRequest::new(code, device)).map_err(|_| InvitationError::Invalid)?;
    let length = u16::try_from(request.len()).map_err(|_| InvitationError::Invalid)?;
    let mut frame = length.to_be_bytes().to_vec();
    frame.extend_from_slice(&request);
    stream
        .set_write_timeout(Some(timeout))
        .and_then(|()| stream.write_all(&frame))
        .map_err(|_| InvitationError::Unreachable(address))?;
    let mut prefix = [0; 2];
    read_by(&mut stream, &mut prefix, deadline)?;
    let length = usize::from(u16::from_be_bytes(prefix));
    if length > MAX_REPLY_LEN {
        return Err(InvitationError::Invalid);
    }
    let mut bytes = vec![0; length];
    read_by(&mut stream, &mut bytes, deadline)?;
    match decode_reply(&bytes).map_err(|_| InvitationError::Invalid)? {
        TokenReply::Token(token) => {
            check_token(token.as_bytes(), address)?;
            ConnectToken::try_from_bytes(token.as_bytes()).map_err(|_| InvitationError::Invalid)
        }
        TokenReply::Refused(refusal) => Err(InvitationError::Refused(refusal)),
    }
}

/// Where lightyear 0.31.0 writes a connect token's public fields (`ConnectToken::write_to`,
/// big-endian): the version, the protocol id, then these. Checked against tokens lightyear
/// builds by `the_token_check_reads_lightyears_layout`.
const CREATE_AT: usize = 13 + 8;
const EXPIRE_AT: usize = CREATE_AT + 8;
/// After the 24-byte nonce and the 1,024 bytes of private data.
const TIMEOUT_AT: usize = EXPIRE_AT + 8 + 24 + 1_024;
const ADDRESSES_AT: usize = TIMEOUT_AT + 4;
/// The longest connection timeout a host may set, in seconds (netcode's default is 15).
const MAX_TOKEN_TIMEOUT_SECS: i32 = 60;

/// A host's token must send the guest where it typed and nowhere else: netcode connects to
/// the token's first address, whatever the guest typed, so a hostile host could aim the
/// guest's UDP anywhere. Also a lifetime and a timeout within bounds (a timeout of 0 or less
/// would wait for ever).
fn check_token(bytes: &[u8], address: SocketAddr) -> Result<(), InvitationError> {
    fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], InvitationError> {
        bytes
            .get(at..at + N)
            .and_then(|slice| slice.try_into().ok())
            .ok_or(InvitationError::Invalid)
    }
    let create = u64::from_be_bytes(field(bytes, CREATE_AT)?);
    let expire = u64::from_be_bytes(field(bytes, EXPIRE_AT)?);
    let timeout = i32::from_be_bytes(field(bytes, TIMEOUT_AT)?);
    let lifetime = expire.checked_sub(create).ok_or(InvitationError::Invalid)?;
    if lifetime == 0
        || lifetime > u64::from(MAX_TOKEN_LIFETIME_SECS)
        || !(1..=MAX_TOKEN_TIMEOUT_SECS).contains(&timeout)
    {
        return Err(InvitationError::Invalid);
    }
    let count = u32::from_be_bytes(field(bytes, ADDRESSES_AT)?);
    let kind_at = ADDRESSES_AT + 4;
    let named = match field::<1>(bytes, kind_at)? {
        [1] => SocketAddr::from((
            Ipv4Addr::from(field::<4>(bytes, kind_at + 1)?),
            u16::from_be_bytes(field(bytes, kind_at + 5)?),
        )),
        [2] => SocketAddr::from((
            Ipv6Addr::from(field::<16>(bytes, kind_at + 1)?),
            u16::from_be_bytes(field(bytes, kind_at + 17)?),
        )),
        _ => return Err(InvitationError::Invalid),
    };
    if count != 1 || named != address {
        return Err(InvitationError::Invalid);
    }
    Ok(())
}

/// Fills `buffer` before `deadline`, whatever pace the host sends at.
fn read_by(
    stream: &mut TcpStream,
    buffer: &mut [u8],
    deadline: Instant,
) -> Result<(), InvitationError> {
    let mut filled = 0;
    while filled < buffer.len() {
        let left = deadline
            .checked_duration_since(Instant::now())
            .filter(|left| !left.is_zero())
            .ok_or(InvitationError::Timeout)?;
        stream
            .set_read_timeout(Some(left))
            .map_err(|_| InvitationError::Invalid)?;
        let rest = buffer.get_mut(filled..).ok_or(InvitationError::Invalid)?;
        match stream.read(rest) {
            // Closed before a whole answer: refused without a word, or not this game.
            Ok(0) => return Err(InvitationError::Invalid),
            Ok(read) => filled += read,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
                ) => {}
            Err(_) => return Err(InvitationError::Invalid),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
