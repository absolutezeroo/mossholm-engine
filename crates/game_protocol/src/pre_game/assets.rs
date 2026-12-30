//! The files a server sends (ADR 0012, "Binary assets"; protocol v39), as opaque bytes: each
//! is bounded here, before any allocation; what they hold is checked by
//! `game_content::assets`.

use std::fmt;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Most bytes of the encoded list of files.
pub const MAX_ASSET_MANIFEST_LEN: usize = 1024 * 1024;
/// Most bytes of a file one message carries.
pub const ASSET_PART_LEN: usize = 16 * 1024;
/// Most files one request may name: one bit each.
pub const MAX_REQUESTED_ASSETS: usize = 4096;

/// Bytes on the wire, at most `MAX`: checked on construction and before any allocation when
/// decoding. On the wire: varint length, then the raw bytes.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct BoundedBytes<const MAX: usize>(Vec<u8>);

/// The list of a server's files, encoded.
pub type AssetManifestBytes = BoundedBytes<MAX_ASSET_MANIFEST_LEN>;
/// A part of one file.
pub type AssetPartBytes = BoundedBytes<ASSET_PART_LEN>;

impl<const MAX: usize> BoundedBytes<MAX> {
    /// `None` past `MAX` bytes.
    pub fn new(bytes: Vec<u8>) -> Option<Self> {
        (bytes.len() <= MAX).then_some(Self(bytes))
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Adds `more` at the end; `false`, and nothing is added, past `MAX` bytes in all.
    #[must_use]
    pub fn extend(&mut self, more: &[u8]) -> bool {
        let fits = self.0.len().saturating_add(more.len()) <= MAX;
        if fits {
            self.0.extend_from_slice(more);
        }
        fits
    }
}

/// The length only: the bytes would flood a log.
impl<const MAX: usize> fmt::Debug for BoundedBytes<MAX> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BoundedBytes({} bytes)", self.0.len())
    }
}

impl<const MAX: usize> Serialize for BoundedBytes<MAX> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(&self.0)
    }
}

impl<'de, const MAX: usize> Deserialize<'de> for BoundedBytes<MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_byte_buf(BoundedBytesVisitor::<MAX>)
    }
}

struct BoundedBytesVisitor<const MAX: usize>;

impl<const MAX: usize> Visitor<'_> for BoundedBytesVisitor<MAX> {
    type Value = BoundedBytes<MAX>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at most {MAX} bytes")
    }

    fn visit_bytes<E: de::Error>(self, v: &[u8]) -> Result<Self::Value, E> {
        if v.len() > MAX {
            return Err(E::invalid_length(v.len(), &self));
        }
        Ok(BoundedBytes(v.to_vec()))
    }
}

/// Which files of the list a client asks for: bit `i` of the bytes, byte `i / 8` first, for
/// the file at place `i`. At most 512 bytes, so the request stays under one packet.
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct AssetSet(BoundedBytes<{ MAX_REQUESTED_ASSETS / 8 }>);

impl AssetSet {
    /// The set of `places`; a place past [`MAX_REQUESTED_ASSETS`] is left out.
    pub fn of(places: impl IntoIterator<Item = u16>) -> Self {
        let mut bytes = Vec::new();
        for place in places {
            let place = usize::from(place);
            if place >= MAX_REQUESTED_ASSETS {
                continue;
            }
            if bytes.len() <= place / 8 {
                bytes.resize(place / 8 + 1, 0);
            }
            if let Some(byte) = bytes.get_mut(place / 8) {
                *byte |= 1 << (place % 8);
            }
        }
        Self(BoundedBytes(bytes))
    }

    /// The places asked, rising.
    pub fn places(&self) -> impl Iterator<Item = u16> {
        (self.0.as_bytes().iter().enumerate()).flat_map(|(index, byte)| {
            (0..8_usize)
                .filter(move |bit| byte & (1 << bit) != 0)
                .filter_map(move |bit| u16::try_from(index * 8 + bit).ok())
        })
    }
}
