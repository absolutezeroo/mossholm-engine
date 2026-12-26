//! A player's look on the wire (ADR 0043 amendment of 2026-12-21): a profile property sent by
//! names, so a look made on one server's packs reads on any other. The client declares it
//! (`ClientIntent::SetAppearance`) until accounts exist; the server resolves it against its own
//! content and replicates the result with the player. Every name and list is bounded at decode.

use std::fmt;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::BoundedList;

/// Longest name in a look, in bytes: with the lists' bounds, the largest look stays under the
/// 1,200-byte message budget.
pub const MAX_LOOK_NAME_BYTES: usize = 32;
/// Most layers in a look (`game_content::skins::MAX_SKIN_LAYERS`, checked where both are known).
pub const MAX_LOOK_LAYERS: usize = 8;
/// Most colours in a look (`game_content::skins::MAX_TINT_CHANNELS`, checked where both are known).
pub const MAX_LOOK_COLORS: usize = 16;

/// A content name in a look (a shape, a category, a layer id, a channel; `pack:name` for a layer that
/// a pack adds to the character of another): 1 to
/// [`MAX_LOOK_NAME_BYTES`] bytes of `[a-z0-9_/:]`, checked when built and when decoded (on the
/// borrowed input, before the only copy).
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct LookName(String);

impl LookName {
    /// `name`, or `None` when it is empty, too long, or holds a byte outside `[a-z0-9_/:]`.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        let valid = !name.is_empty()
            && name.len() <= MAX_LOOK_NAME_BYTES
            && name
                .bytes()
                .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'/' | b':'));
        valid.then(|| Self(name.to_owned()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for LookName {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for LookName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(LookNameVisitor)
    }
}

struct LookNameVisitor;

impl Visitor<'_> for LookNameVisitor {
    type Value = LookName;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "1 to {MAX_LOOK_NAME_BYTES} bytes of [a-z0-9_/:]")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        LookName::new(v).ok_or_else(|| E::invalid_value(de::Unexpected::Str(v), &self))
    }
}

/// The layer a look wears in one category.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct LayerChoice {
    pub category: LookName,
    pub layer: LookName,
}

/// The palette entry a look picks for one channel.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct ColorChoice {
    pub channel: LookName,
    pub entry: u8,
}

/// A player's look by names: a body shape, a layer per category, a palette entry per channel.
/// Names the receiver does not know are resolved to its defaults (`game_content::skins::resolve_look`),
/// never refused; a category or channel named twice keeps its last choice.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Appearance {
    pub shape: LookName,
    pub layers: BoundedList<LayerChoice, MAX_LOOK_LAYERS>,
    pub colors: BoundedList<ColorChoice, MAX_LOOK_COLORS>,
}
