//! The name of something a pack brings, on the wire: `pack:name`, bounded and checked at decode. An
//! emote (ADR 0074), an effect of particles (ADR 0083), a sound (ADR 0084), a creature (ADR 0096).

use std::fmt;
use std::sync::Arc;

use serde::de::{self, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The most bytes of such a name (`game_content`'s `MAX_EMOTE_NAME_BYTES` and `MAX_EFFECT_NAME_BYTES`).
pub const MAX_CONTENT_NAME_BYTES: usize = 64;
pub const MAX_EMOTE_NAME_BYTES: usize = MAX_CONTENT_NAME_BYTES;

pub type CreatureName = ContentName;
pub type EmoteName = ContentName;
pub type EffectName = ContentName;
pub type SoundName = ContentName;

/// `pack:name`, at most [`MAX_CONTENT_NAME_BYTES`] bytes, checked when built and when
/// decoded (on the borrowed input, before the only copy). Shared: a clone copies no text.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ContentName(Arc<str>);

impl ContentName {
    /// `name`, or `None` when it is too long or no `pack:name`.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        (name.len() <= MAX_CONTENT_NAME_BYTES && game_voxel::registry::is_valid_name(name))
            .then(|| Self(name.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for ContentName {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ContentName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(ContentNameVisitor)
    }
}

struct ContentNameVisitor;

impl Visitor<'_> for ContentNameVisitor {
    type Value = ContentName;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`pack:name`, at most {MAX_CONTENT_NAME_BYTES} bytes")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        ContentName::new(v).ok_or_else(|| E::invalid_value(de::Unexpected::Str(v), &self))
    }
}

/// The most bytes of the name of an act (`game_content`'s `MAX_ACT_NAME_BYTES`).
pub const MAX_ACT_NAME_BYTES: usize = 32;

/// What a creature's deed plays, `[a-z0-9_]+`, at most [`MAX_ACT_NAME_BYTES`] bytes, checked as a
/// [`ContentName`] is.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub struct ActName(Arc<str>);

impl ActName {
    /// `name`, or `None` when it is too long or no such name.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        (name.len() <= MAX_ACT_NAME_BYTES && game_voxel::registry::is_valid_name_part(name))
            .then(|| Self(name.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for ActName {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for ActName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(ActNameVisitor)
    }
}

struct ActNameVisitor;

impl Visitor<'_> for ActNameVisitor {
    type Value = ActName;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`[a-z0-9_]+`, at most {MAX_ACT_NAME_BYTES} bytes")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        ActName::new(v).ok_or_else(|| E::invalid_value(de::Unexpected::Str(v), &self))
    }
}
