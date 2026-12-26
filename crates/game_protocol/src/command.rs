//! Commands on the wire (ADR 0031; protocol v12): the client sends the raw line it
//! typed, `ClientIntent::Command`, and the server answers `WorldToClient::CommandReply`. The
//! server parses and checks everything, so new commands, mods' included, never change these
//! types. Every text is bounded at decode, before any allocation. [`text`] renders the
//! replies in English for both consoles (the client's and the dedicated server's operator
//! console).

pub(crate) mod text;

use std::fmt;
use std::marker::PhantomData;

use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// The longest command line, in bytes: the wire's ceiling (the server's `max_command_bytes`
/// may be lower).
pub const MAX_COMMAND_LINE_BYTES: usize = 512;
/// The longest message key of a reply (`core.tp.done`).
pub const MAX_REPLY_KEY_BYTES: usize = 64;
/// The longest argument of a reply, in bytes.
pub const MAX_REPLY_ARG_BYTES: usize = 96;
/// The most arguments of a reply.
pub const MAX_REPLY_ARGS: usize = 8;
/// The longest argument name in a `MissingArgument` failure.
pub const MAX_ARG_NAME_BYTES: usize = 32;
/// The longest command name (the server's rule: `[a-z0-9_-]`, one optional `namespace:`,
/// 32 bytes; protocol v13).
pub const MAX_COMMAND_NAME_BYTES: usize = 32;
/// The most command names in one `WorldToClient::CommandNames` part: a longer list goes in
/// several parts, so a part stays under 1,200 bytes (1 + 1 + 1 + 32 × 33 = 1,059).
pub const MAX_COMMAND_NAMES_PER_PART: usize = 32;

/// One part of the list of the commands a player may run (ADR 0031 "completion,
/// first phase"): names only, no grammar.
pub type CommandNamesPart =
    BoundedList<BoundedText<MAX_COMMAND_NAME_BYTES>, MAX_COMMAND_NAMES_PER_PART>;

/// A UTF-8 text of at most `MAX` bytes, checked when built and when decoded (on the borrowed
/// input, before the only copy).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct BoundedText<const MAX: usize>(String);

impl<const MAX: usize> BoundedText<MAX> {
    /// `text`, or `None` past `MAX` bytes.
    pub fn new(text: &str) -> Option<Self> {
        (text.len() <= MAX).then(|| Self(text.to_owned()))
    }

    /// `text` cut to its longest prefix of at most `MAX` bytes on a character boundary.
    pub fn truncated(text: &str) -> Self {
        Self(
            text.get(..text.floor_char_boundary(MAX))
                .unwrap_or_default()
                .to_owned(),
        )
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<const MAX: usize> Serialize for BoundedText<MAX> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de, const MAX: usize> Deserialize<'de> for BoundedText<MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(BoundedTextVisitor::<MAX>)
    }
}

struct BoundedTextVisitor<const MAX: usize>;

impl<const MAX: usize> Visitor<'_> for BoundedTextVisitor<MAX> {
    type Value = BoundedText<MAX>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a text of at most {MAX} bytes")
    }

    fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
        BoundedText::new(v).ok_or_else(|| E::invalid_length(v.len(), &self))
    }
}

/// At most `MAX` items, checked at decode before reading past the bound.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct BoundedList<T, const MAX: usize>(Vec<T>);

/// By hand: a derived one would ask it of `T` too.
impl<T, const MAX: usize> Default for BoundedList<T, MAX> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T, const MAX: usize> BoundedList<T, MAX> {
    /// `items`, or `None` past `MAX`.
    pub fn new(items: Vec<T>) -> Option<Self> {
        (items.len() <= MAX).then_some(Self(items))
    }

    pub fn as_slice(&self) -> &[T] {
        &self.0
    }
}

impl<T: Serialize, const MAX: usize> Serialize for BoundedList<T, MAX> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>, const MAX: usize> Deserialize<'de> for BoundedList<T, MAX> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_seq(BoundedListVisitor::<T, MAX>(PhantomData))
    }
}

struct BoundedListVisitor<T, const MAX: usize>(PhantomData<T>);

impl<'de, T: Deserialize<'de>, const MAX: usize> Visitor<'de> for BoundedListVisitor<T, MAX> {
    type Value = BoundedList<T, MAX>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "at most {MAX} items")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        if let Some(len) = seq.size_hint()
            && len > MAX
        {
            return Err(de::Error::invalid_length(len, &self));
        }
        let mut items = Vec::new();
        while let Some(item) = seq.next_element()? {
            if items.len() == MAX {
                return Err(de::Error::invalid_length(MAX + 1, &self));
            }
            items.push(item);
        }
        Ok(BoundedList(items))
    }
}

/// The command line the client sends, without its leading `/`.
pub type CommandLine = BoundedText<MAX_COMMAND_LINE_BYTES>;

/// A text the client shows: a message key and its arguments (English for now, translated by
/// key later).
#[derive(Clone, PartialEq, Eq, Debug, Default, Serialize, Deserialize)]
pub struct ReplyText {
    pub key: BoundedText<MAX_REPLY_KEY_BYTES>,
    pub args: BoundedList<BoundedText<MAX_REPLY_ARG_BYTES>, MAX_REPLY_ARGS>,
}

impl ReplyText {
    /// `key` with `args`, each cut to its bound, at most [`MAX_REPLY_ARGS`] of them.
    pub fn new(key: &str, args: &[&str]) -> Self {
        let args = args
            .iter()
            .take(MAX_REPLY_ARGS)
            .map(|arg| BoundedText::truncated(arg))
            .collect();
        Self {
            key: BoundedText::truncated(key),
            args: BoundedList(args),
        }
    }
}

/// The server's answer to one `ClientIntent::Command`.
///
/// Wire format: postcard, variants appended at the end only.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CommandOutcome {
    Done(ReplyText),
    /// The line was refused; `start..end` is the failing part, in bytes of the line sent.
    Failed {
        failure: CommandFailure,
        start: u16,
        end: u16,
    },
}

/// Why a command failed. Variants appended at the end only.
#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum CommandFailure {
    Empty,
    TooLong {
        max: u16,
    },
    TooManyTokens,
    UnterminatedQuote,
    /// No such command, or one the player may not run (never told apart).
    UnknownCommand,
    MissingArgument(BoundedText<MAX_ARG_NAME_BYTES>),
    UnexpectedArgument,
    NotAnInteger,
    OutOfRange {
        min: i64,
        max: i64,
    },
    NotAChoice,
    /// The command ran and refused (a rank too low, a player not found...): why.
    Refused(ReplyText),
    /// Too many commands too fast: this one was not run.
    RateLimited,
}
