//! Where the stacks that lie in the world are (ADR 0091; migrations `20261227180000_lying_stacks` and
//! `20270101120000_lying_gathered`): a row beside each stack of [`ItemOwner::Lying`](super::ItemOwner::Lying), written by a
//! tick ([`LyingWrite`] in [`crate::TickBatch`]) and read with its chunk's stacks.

use game_protocol::ItemId;
use game_voxel::SubBlockPos;

use super::StoredStack;
use crate::ChunkKey;

/// Where a stack lies, and for how many more ticks; `None`: it never goes by itself.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LyingPlace {
    pub at: SubBlockPos,
    pub left: Option<u64>,
    /// Whether blocks that gather pick it up, when somebody said it of this stack; `None`: as its item says.
    pub gathered: Option<bool>,
}

/// One change of a tick: `item`, which lies in `chunk` at the end of it, lies there. One that does not
/// (picked up later in the tick) is left alone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct LyingWrite {
    pub chunk: ChunkKey,
    pub item: ItemId,
    pub place: LyingPlace,
}

/// A stack that lies in a chunk, as a load reads it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct StoredLying {
    pub stack: StoredStack,
    /// `None` when its row is missing or cannot be read: the stack is there, whoever loads it finds it a
    /// place.
    pub place: Option<LyingPlace>,
}

/// A row of `lying` without its key: `x`, `y`, `z`, `ticks_left`, `gathered`.
pub(crate) type LyingRow = (i64, i64, i64, Option<i64>, Option<i64>);

/// `place` as the table stores it. A time past what SQLite holds is written as the longest it holds.
pub(crate) fn place_to_db(place: LyingPlace) -> LyingRow {
    let left = place
        .left
        .map(|left| i64::try_from(left).unwrap_or(i64::MAX));
    (
        i64::from(place.at.x),
        i64::from(place.at.y),
        i64::from(place.at.z),
        left,
        place.gathered.map(i64::from),
    )
}

/// A stored place, untrusted: `None` past what the table's `CHECK`s allow.
pub(crate) fn place_from_db((x, y, z, left, gathered): LyingRow) -> Option<LyingPlace> {
    let axis = |value: i64| i32::try_from(value).ok();
    Some(LyingPlace {
        at: SubBlockPos::new(axis(x)?, axis(y)?, axis(z)?),
        left: match left {
            Some(left) => Some(u64::try_from(left).ok()?),
            None => None,
        },
        gathered: match gathered {
            Some(0) => Some(false),
            Some(1) => Some(true),
            None => None,
            Some(_) => return None,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_comes_back_as_it_was_written() {
        for left in [None, Some(0), Some(9_000)] {
            let at = SubBlockPos::new(i32::MIN, -1, i32::MAX);
            for gathered in [None, Some(false), Some(true)] {
                let place = LyingPlace { at, left, gathered };
                assert_eq!(place_from_db(place_to_db(place)), Some(place));
            }
        }
    }

    #[test]
    fn a_place_no_server_writes_is_none() {
        assert_eq!(place_from_db((1 << 31, 0, 0, None, None)), None);
        assert_eq!(place_from_db((0, 0, 0, Some(-1), None)), None);
        assert_eq!(place_from_db((0, 0, 0, None, Some(2))), None);
    }
}
