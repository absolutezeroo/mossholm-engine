//! A player's look on the wire (ADR 0043 amendment of 2026-12-21): a profile property sent by
//! names, so a look made on one server's packs reads on any other. The client declares it
//! (`ClientIntent::SetAppearance`) until accounts exist; the server resolves it against its own
//! content and replicates the result with the player. Every name and list is bounded at decode.

use std::fmt;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::BoundedList;

/// Longest name in a look, in bytes.
pub const MAX_LOOK_NAME_BYTES: usize = 32;
/// Most layers in a look (`game_content::skins::MAX_SKIN_LAYERS`, checked where both are known).
pub const MAX_LOOK_LAYERS: usize = 8;
/// Most colours in a look (`game_content::skins::MAX_TINT_CHANNELS`, checked where both are known).
pub const MAX_LOOK_COLORS: usize = 16;
/// Most parts in a look (`game_content::skins::MAX_LOOK_PARTS`, checked where both are known).
pub const MAX_LOOK_PARTS: usize = 6;
/// The most bytes a look takes on the wire, checked at decode: a message that carries one stays under
/// the 1,200-byte budget. Lists that are all full of the longest names would not, so what a look wears
/// beside its layers and colours is bounded by what they leave ([`Appearance::room`]).
pub const MAX_APPEARANCE_BYTES: usize = 1_180;

/// The bytes of the longest name, its length before it.
const LONGEST_NAME: usize = 1 + MAX_LOOK_NAME_BYTES;
// A shape, and every layer and colour, fit whatever their names, with the one byte of an empty list of parts; a list's count is one byte.
const _: () = assert!(
    LONGEST_NAME
        + (1 + MAX_LOOK_LAYERS * 2 * LONGEST_NAME)
        + (1 + MAX_LOOK_COLORS * (LONGEST_NAME + 1))
        < MAX_APPEARANCE_BYTES
);

/// A content name in a look (a shape, a category, a layer id, a part id, a channel; `pack:name` for what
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

    /// Its bytes on the wire: its length, in one byte, then its text.
    #[must_use]
    pub fn size(&self) -> usize {
        1 + self.0.len()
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

/// A player's look by names: a body shape, a layer per category, a palette entry per channel, and the
/// parts it wears. Names the receiver does not know are resolved to its defaults
/// (`game_content::skins::resolve_look`), never refused; a category or channel named twice keeps its last
/// choice. At most [`MAX_APPEARANCE_BYTES`] when decoded.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(try_from = "Fields")]
pub struct Appearance {
    pub shape: LookName,
    pub layers: BoundedList<LayerChoice, MAX_LOOK_LAYERS>,
    pub colors: BoundedList<ColorChoice, MAX_LOOK_COLORS>,
    pub parts: BoundedList<LookName, MAX_LOOK_PARTS>,
}

/// The fields of an [`Appearance`] in their order, which a tuple has on the wire too, before their size
/// is checked together.
type Fields = (
    LookName,
    BoundedList<LayerChoice, MAX_LOOK_LAYERS>,
    BoundedList<ColorChoice, MAX_LOOK_COLORS>,
    BoundedList<LookName, MAX_LOOK_PARTS>,
);

/// A look past [`MAX_APPEARANCE_BYTES`].
#[derive(Clone, Copy, PartialEq, Eq, Debug, thiserror::Error)]
#[error("a look of {0} bytes, at most {MAX_APPEARANCE_BYTES}")]
pub struct TooLarge(usize);

impl TryFrom<Fields> for Appearance {
    type Error = TooLarge;

    fn try_from((shape, layers, colors, parts): Fields) -> Result<Self, TooLarge> {
        let look = Self {
            shape,
            layers,
            colors,
            parts,
        };
        match look.size() {
            size if size > MAX_APPEARANCE_BYTES => Err(TooLarge(size)),
            _ => Ok(look),
        }
    }
}

impl Appearance {
    /// Its bytes on the wire.
    #[must_use]
    pub fn size(&self) -> usize {
        let layers = (self.layers.as_slice().iter())
            .map(|choice| choice.category.size() + choice.layer.size());
        let colors = self.colors.as_slice().iter();
        let parts = self.parts.as_slice().iter().map(LookName::size);
        self.shape.size()
            + (1 + layers.sum::<usize>())
            + (1 + colors
                .map(|choice| choice.channel.size() + 1)
                .sum::<usize>())
            + (1 + parts.sum::<usize>())
    }

    /// The bytes left for more names, each as many as [`LookName::size`] says.
    #[must_use]
    pub fn room(&self) -> usize {
        MAX_APPEARANCE_BYTES.saturating_sub(self.size())
    }
}
