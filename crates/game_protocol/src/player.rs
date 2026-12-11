//! Players' identifiers (step S4c of `reports/Player persistence S4c.md`).

use std::num::NonZeroU32;

/// A player of this world: allocated by the server tick and written in that tick's
/// `CommitTick`, never reused nor deleted (INV-29). Never 0 (the type says so), never the
/// netcode client id (an identity resolves to it, INV-28). No message carries it yet, so it
/// is not part of the wire format (no `PROTOCOL_VERSION` change).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct PlayerId(NonZeroU32);

impl PlayerId {
    /// The first id of a world.
    pub const FIRST: Self = Self(NonZeroU32::MIN);

    /// The id `raw`, `None` for 0.
    pub const fn new(raw: u32) -> Option<Self> {
        match NonZeroU32::new(raw) {
            Some(raw) => Some(Self(raw)),
            None => None,
        }
    }

    /// Its value (the database's `player.id`).
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// The id after this one, `None` past `u32::MAX` (a world of four billion players).
    pub const fn next(self) -> Option<Self> {
        match self.0.checked_add(1) {
            Some(next) => Some(Self(next)),
            None => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_is_never_zero_and_ends_at_the_last_u32() {
        assert_eq!(PlayerId::new(0), None);
        assert_eq!(PlayerId::new(1), Some(PlayerId::FIRST));
        assert_eq!(PlayerId::FIRST.next().map(PlayerId::get), Some(2));
        let last = PlayerId::new(u32::MAX).unwrap();
        assert_eq!(last.get(), u32::MAX);
        assert_eq!(last.next(), None);
    }
}
