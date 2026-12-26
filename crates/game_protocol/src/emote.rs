//! The name of an emote on the wire (ADR 0074): `pack:name`, bounded and checked at decode.

use std::fmt;
use std::sync::Arc;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The most bytes of an emote's name (`game_content::emotes::MAX_EMOTE_NAME_BYTES`, checked where both are
/// known).
pub const MAX_EMOTE_NAME_BYTES: usize = 64;

/// An emote's name, `pack:name`, at most [`MAX_EMOTE_NAME_BYTES`] bytes, checked when built and when
/// decoded (on the borrowed input, before the only copy). Shared: a clone copies no text.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct EmoteName(Arc<str>);

impl EmoteName {
    /// `name`, or `None` when it is too long or no `pack:name`.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        (name.len() <= MAX_EMOTE_NAME_BYTES && game_voxel::registry::is_valid_name(name))
            .then(|| Self(name.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for EmoteName {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for EmoteName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(EmoteNameVisitor)
    }
}

struct EmoteNameVisitor;

impl Visitor<'_> for EmoteNameVisitor {
    type Value = EmoteName;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`pack:name`, at most {MAX_EMOTE_NAME_BYTES} bytes")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        EmoteName::new(v).ok_or_else(|| E::invalid_value(de::Unexpected::Str(v), &self))
    }
}
