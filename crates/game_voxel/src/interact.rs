//! What a press on a block does to its state (ADR 0041, amendment of 2026-12-22, the
//! `interact` component): one property goes from each of its values to the one named, or stays.
//! Every action a pack writes (toggle, cycle, set) is such a table, so the simulation, the
//! snapshot and the content hash know one rule.

/// A type's press: which property it changes, how, and from where it answers.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Interact {
    /// The property, by index in the type's; [`Interact::NO_PROPERTY`] for a press that changes
    /// nothing, the server alone doing something about it.
    pub property: u8,
    /// Per value of the property, the value a press writes; `None`: a press does nothing there.
    pub next: Vec<Option<u8>>,
    /// Per state index, the faces a press answers on, bit `Face as u8`, turned as the state is;
    /// empty: every face of every state.
    pub faces: Vec<u8>,
    /// Whether a sneaking player presses it. The client's gesture only: no rule of the server
    /// depends on it.
    pub sneaking: SneakPress,
}

impl Interact {
    /// The [`property`](Self::property) of a press that changes nothing: `next` is then empty.
    pub const NO_PROPERTY: u8 = u8::MAX;
}

/// Whether a sneaking player's click presses a block, or places one against it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum SneakPress {
    /// Only a player who does not sneak presses it (the ordinary).
    #[default]
    Refused = 0,
    /// Sneaking or not.
    Either = 1,
    /// Only a sneaking player presses it.
    Required = 2,
}

impl SneakPress {
    /// The value of its byte, `None` for no such value.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::Refused),
            1 => Some(Self::Either),
            2 => Some(Self::Required),
            _ => None,
        }
    }

    /// Whether a click of a player, `sneaking` or not, is a press.
    #[must_use]
    pub const fn answers(self, sneaking: bool) -> bool {
        match self {
            Self::Refused => !sneaking,
            Self::Either => true,
            Self::Required => sneaking,
        }
    }
}
