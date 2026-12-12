//! LAN discovery (step LAN-3 of `reports/First game menu M0.md`, ADR 0018 amendment of
//! 2026-12-12; protocol v11): a host whose world is open to LAN multicasts one
//! [`LanAnnouncement`] (its world's name and the port its world and token service listen on)
//! to [`DISCOVERY_GROUP`]:[`DISCOVERY_PORT`] every few seconds, with a TTL of 1 (never routed
//! past the local network); a guest's Multiplayer screen lists what it hears. The address is
//! the datagram's source. Never the access code: discovery says where a world is, not how to
//! get in.
//!
//! One datagram is one announcement, at most [`MAX_ANNOUNCEMENT_LEN`] bytes. Its first two
//! fields, the magic and the version, keep their place in every version, so a guest reads the
//! version of any host's announcement and names another version instead of hiding the world.
//! Decoding never panics, refuses trailing bytes, a port 0 and a name a display could misuse.

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

use super::{LanWireError, decode, encode};
use crate::PROTOCOL_VERSION;

/// The multicast group of announcements: in the IPv4 local scope (239.255.0.0/16, RFC 2365),
/// which routers do not forward.
pub const DISCOVERY_GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 86, 79);
/// The UDP port announcements are sent to.
pub const DISCOVERY_PORT: u16 = 45_860;
/// The first bytes of an announcement.
pub const ANNOUNCEMENT_MAGIC: [u8; 4] = *b"VXAN";
/// The largest announcement: the head, the port and a name of 32 characters of 4 bytes.
pub const MAX_ANNOUNCEMENT_LEN: usize = 160;
/// The longest world name announced, in characters (`world_store`'s display name limit).
pub const MAX_ANNOUNCED_NAME_CHARS: usize = 32;

/// Host -> everyone on the LAN, every announcement interval.
///
/// Wire format: postcard, field order fixed; `magic` and `protocol_version` first, forever.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LanAnnouncement {
    /// [`ANNOUNCEMENT_MAGIC`].
    pub magic: [u8; 4],
    /// The host's [`PROTOCOL_VERSION`].
    pub protocol_version: u32,
    /// The port of the world (UDP) and of its token service (TCP).
    pub port: u16,
    /// The world's display name: at most [`MAX_ANNOUNCED_NAME_CHARS`] characters, none hidden.
    pub name: String,
}

/// The two fields every version keeps first.
#[derive(Deserialize)]
struct Head {
    magic: [u8; 4],
    protocol_version: u32,
}

impl LanAnnouncement {
    /// This version's announcement of a world on `port`; `name` cut to its first
    /// [`MAX_ANNOUNCED_NAME_CHARS`] characters, hidden ones dropped.
    pub fn new(port: u16, name: &str) -> Self {
        Self {
            magic: ANNOUNCEMENT_MAGIC,
            protocol_version: PROTOCOL_VERSION,
            port,
            name: name
                .chars()
                .filter(|&c| !is_hidden(c))
                .take(MAX_ANNOUNCED_NAME_CHARS)
                .collect(),
        }
    }
}

/// Control characters and the invisible ones that change how text shows (the rule of
/// `world_store`'s display names): what a hostile host could use to fake a line on screen.
pub fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}'
                | '\u{2029}'
                | '\u{200B}'..='\u{200F}'
                | '\u{202A}'..='\u{202E}'
                | '\u{2060}'..='\u{2064}'
                | '\u{2066}'..='\u{2069}'
                | '\u{FEFF}'
        )
}

pub fn encode_announcement(announcement: &LanAnnouncement) -> Result<Vec<u8>, LanWireError> {
    encode(announcement, MAX_ANNOUNCEMENT_LEN)
}

/// One datagram's announcement. Another version is [`LanWireError::OtherVersion`], read from
/// the head alone (the rest may have another layout).
pub fn decode_announcement(bytes: &[u8]) -> Result<LanAnnouncement, LanWireError> {
    if bytes.len() > MAX_ANNOUNCEMENT_LEN {
        return Err(LanWireError::TooLong {
            len: bytes.len(),
            max: MAX_ANNOUNCEMENT_LEN,
        });
    }
    let (head, _): (Head, _) = postcard::take_from_bytes(bytes)
        .map_err(|error| LanWireError::Invalid(error.to_string()))?;
    if head.magic != ANNOUNCEMENT_MAGIC {
        return Err(LanWireError::WrongMagic);
    }
    if head.protocol_version != PROTOCOL_VERSION {
        return Err(LanWireError::OtherVersion(head.protocol_version));
    }
    let announcement: LanAnnouncement = decode(bytes, MAX_ANNOUNCEMENT_LEN)?;
    if announcement.port == 0 {
        return Err(LanWireError::Invalid("port 0".to_owned()));
    }
    if announcement.name.chars().count() > MAX_ANNOUNCED_NAME_CHARS
        || announcement.name.chars().any(is_hidden)
        || announcement.name.trim().is_empty()
    {
        return Err(LanWireError::Invalid("world name".to_owned()));
    }
    Ok(announcement)
}
