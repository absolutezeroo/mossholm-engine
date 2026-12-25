//! The LAN token exchange (step LAN-2 of `reports/First game menu M0.md`, ADR 0018 amendment
//! of 2026-12-12; protocol v10). A guest opens a TCP connection to the host's LAN address and
//! the game's UDP port number, sends one [`TokenRequest`] with the access code the host shows,
//! and gets one [`TokenReply`]: a connect token signed with the host's per-session key, or a
//! refusal. Then the connection closes. The token carries the guest's [`DeviceId`] in its user
//! data ([`device_user_data`]), which the server reads from the link once the guest connects
//! (`lan_device` identity, INV-28): never from a game message.
//!
//! Framing: a big-endian `u16` length, then the postcard bytes ([`encode_request`],
//! [`encode_reply`]); a frame longer than [`MAX_REQUEST_LEN`] or [`MAX_REPLY_LEN`] is refused
//! before it is read. Plain TCP: a sniffer on the LAN can read a token (and the code): LAN is
//! for a trusted network until X1. Decoding never panics and refuses trailing bytes.

use std::fmt;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::PROTOCOL_VERSION;

mod discovery;

pub use discovery::{
    ANNOUNCEMENT_MAGIC, DISCOVERY_GROUP, DISCOVERY_PORT, LanAnnouncement, MAX_ANNOUNCED_NAME_CHARS,
    MAX_ANNOUNCEMENT_LEN, decode_announcement, encode_announcement, is_hidden,
};

/// The first bytes of a request: anything else connecting to the port is not this game.
pub const TOKEN_REQUEST_MAGIC: [u8; 4] = *b"VXLN";
/// A netcode connect token's size (lightyear 0.31.0's `CONNECT_TOKEN_BYTES`).
pub const CONNECT_TOKEN_LEN: usize = 2048;
/// A netcode token's user data size (lightyear 0.31.0's `USER_DATA_BYTES`).
pub const USER_DATA_LEN: usize = 256;
/// The largest request frame's payload: a request encodes in at most 30 bytes.
pub const MAX_REQUEST_LEN: usize = 64;
/// The largest reply frame's payload: a token (its varint length and 2,048 bytes) and the tag.
pub const MAX_REPLY_LEN: usize = CONNECT_TOKEN_LEN + 8;
/// The largest access code: six digits.
pub const MAX_ACCESS_CODE: u32 = 999_999;
/// The longest life of a LAN guest's connect token, in seconds: the host never sets more
/// (`lan_token_lifetime_secs`), the guest refuses a token that would live longer.
pub const MAX_TOKEN_LIFETIME_SECS: u32 = 300;
/// The user data's first bytes when it names a device.
const DEVICE_MAGIC: [u8; 8] = *b"VXDEV001";

/// A guest device's stable random id (`game_client`, kept in the player's data folder): its
/// `lan_device` identity, so the guest finds its character again. Never all zero.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DeviceId(pub [u8; 16]);

impl fmt::Debug for DeviceId {
    /// Never the id itself in a log: it is the guest's identity on that world.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceId(..)")
    }
}

/// Guest -> host, once per connection.
///
/// Wire format: postcard, field order fixed, `magic` and `protocol_version` first, forever;
/// change the rest only with `PROTOCOL_VERSION`.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRequest {
    /// [`TOKEN_REQUEST_MAGIC`].
    pub magic: [u8; 4],
    /// The guest's [`PROTOCOL_VERSION`]: another one is refused (`OtherVersion`).
    pub protocol_version: u32,
    /// The six-digit code the host shows (0 to [`MAX_ACCESS_CODE`]).
    pub access_code: u32,
    pub device: DeviceId,
}

impl fmt::Debug for TokenRequest {
    /// Never the code in a log: a log of the attempts would hold the right one.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenRequest")
            .field("protocol_version", &self.protocol_version)
            .finish_non_exhaustive()
    }
}

impl TokenRequest {
    /// A request of this build for `access_code` and `device`.
    pub fn new(access_code: u32, device: DeviceId) -> Self {
        Self {
            magic: TOKEN_REQUEST_MAGIC,
            protocol_version: PROTOCOL_VERSION,
            access_code,
            device,
        }
    }
}

/// Host -> guest, once per connection.
///
/// Wire format: postcard encodes the variant index; append variants at the end only.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TokenReply {
    Token(ConnectTokenBytes),
    Refused(TokenRefusal),
}

/// Why the host hands no token out.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum TokenRefusal {
    /// Not the code the host shows.
    WrongCode,
    /// Too many attempts from this address, or from everyone: try again later.
    TooManyAttempts,
    /// Another `PROTOCOL_VERSION`: host and guest need the same game version.
    OtherVersion,
    /// The world has no room for another guest.
    Full,
    /// The device id is not a valid one (all zero).
    InvalidDevice,
}

/// A netcode connect token: exactly [`CONNECT_TOKEN_LEN`] bytes, checked before any copy.
///
/// On the wire: varint length, then the raw bytes (postcard `bytes`).
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectTokenBytes(Box<[u8; CONNECT_TOKEN_LEN]>);

impl ConnectTokenBytes {
    pub fn new(bytes: [u8; CONNECT_TOKEN_LEN]) -> Self {
        Self(Box::new(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; CONNECT_TOKEN_LEN] {
        &self.0
    }
}

impl fmt::Debug for ConnectTokenBytes {
    /// Never the token in a log: it lets its holder join the host's world.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ConnectTokenBytes(..)")
    }
}

impl Serialize for ConnectTokenBytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(self.0.as_slice())
    }
}

impl<'de> Deserialize<'de> for ConnectTokenBytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_byte_buf(TokenVisitor)
    }
}

struct TokenVisitor;

impl Visitor<'_> for TokenVisitor {
    type Value = ConnectTokenBytes;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "exactly {CONNECT_TOKEN_LEN} bytes of connect token")
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        let bytes: [u8; CONNECT_TOKEN_LEN] = v
            .try_into()
            .map_err(|_| E::invalid_length(v.len(), &self))?;
        Ok(ConnectTokenBytes::new(bytes))
    }
}

/// A frame that cannot be decoded.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum LanWireError {
    #[error("a frame of {len} bytes exceeds the {max}-byte limit")]
    TooLong { len: usize, max: usize },
    #[error("not a valid message: {0}")]
    Invalid(String),
    #[error("{0} bytes after the message")]
    Trailing(usize),
    #[error("not this game's message")]
    WrongMagic,
    #[error("an access code has at most six digits")]
    CodeOutOfRange,
    #[error("a message of protocol version {0}")]
    OtherVersion(u32),
}

/// Encodes `value`, refused past `max` bytes.
fn encode<T: Serialize>(value: &T, max: usize) -> Result<Vec<u8>, LanWireError> {
    let bytes =
        postcard::to_stdvec(value).map_err(|error| LanWireError::Invalid(error.to_string()))?;
    if bytes.len() > max {
        return Err(LanWireError::TooLong {
            len: bytes.len(),
            max,
        });
    }
    Ok(bytes)
}

/// Decodes `bytes` as exactly one `T`, refused past `max` bytes.
fn decode<'a, T: Deserialize<'a>>(bytes: &'a [u8], max: usize) -> Result<T, LanWireError> {
    if bytes.len() > max {
        return Err(LanWireError::TooLong {
            len: bytes.len(),
            max,
        });
    }
    let (value, rest) = postcard::take_from_bytes(bytes)
        .map_err(|error| LanWireError::Invalid(error.to_string()))?;
    if !rest.is_empty() {
        return Err(LanWireError::Trailing(rest.len()));
    }
    Ok(value)
}

pub fn encode_request(request: &TokenRequest) -> Result<Vec<u8>, LanWireError> {
    encode(request, MAX_REQUEST_LEN)
}

/// The two fields every version of a request and of an announcement keeps first.
#[derive(Deserialize)]
struct Head {
    magic: [u8; 4],
    protocol_version: u32,
}

/// Refuses a message whose head has not `magic`, then one of another version, before anything
/// after the head is read: the rest may have another layout.
fn check_head(bytes: &[u8], magic: [u8; 4]) -> Result<(), LanWireError> {
    let (head, _): (Head, _) = postcard::take_from_bytes(bytes)
        .map_err(|error| LanWireError::Invalid(error.to_string()))?;
    if head.magic != magic {
        return Err(LanWireError::WrongMagic);
    }
    if head.protocol_version != PROTOCOL_VERSION {
        return Err(LanWireError::OtherVersion(head.protocol_version));
    }
    Ok(())
}

/// A request's payload (the frame's length already checked against [`MAX_REQUEST_LEN`]).
/// Another game's bytes, then another version ([`LanWireError::OtherVersion`]), are read from
/// the head alone.
pub fn decode_request(bytes: &[u8]) -> Result<TokenRequest, LanWireError> {
    if bytes.len() > MAX_REQUEST_LEN {
        return Err(LanWireError::TooLong {
            len: bytes.len(),
            max: MAX_REQUEST_LEN,
        });
    }
    check_head(bytes, TOKEN_REQUEST_MAGIC)?;
    let request: TokenRequest = decode(bytes, MAX_REQUEST_LEN)?;
    if request.access_code > MAX_ACCESS_CODE {
        return Err(LanWireError::CodeOutOfRange);
    }
    Ok(request)
}

pub fn encode_reply(reply: &TokenReply) -> Result<Vec<u8>, LanWireError> {
    encode(reply, MAX_REPLY_LEN)
}

pub fn decode_reply(bytes: &[u8]) -> Result<TokenReply, LanWireError> {
    decode(bytes, MAX_REPLY_LEN)
}

/// A token's user data naming `device`: [`DEVICE_MAGIC`], the 16 bytes, then zeros.
pub fn device_user_data(device: DeviceId) -> [u8; USER_DATA_LEN] {
    let mut data = [0; USER_DATA_LEN];
    for (slot, byte) in data
        .iter_mut()
        .zip(DEVICE_MAGIC.iter().chain(device.0.iter()))
    {
        *slot = *byte;
    }
    data
}

/// The device a token's user data names: `None` unless it has [`DEVICE_MAGIC`], a device that
/// is not all zero, and only zeros after it (the layout [`device_user_data`] writes).
pub fn device_from_user_data(data: &[u8; USER_DATA_LEN]) -> Option<DeviceId> {
    let (magic, rest) = data.split_first_chunk::<8>()?;
    let (device, tail) = rest.split_first_chunk::<16>()?;
    if *magic != DEVICE_MAGIC || device.iter().all(|&b| b == 0) || tail.iter().any(|&b| b != 0) {
        return None;
    }
    Some(DeviceId(*device))
}
