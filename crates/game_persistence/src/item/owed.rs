//! What the blocks that went are still to leave on the ground (ADR 0092, migration `20261227233000_owed`):
//! items drawn already that are no stack yet, and the cells whose container's stacks are to come out. A tick
//! writes a chunk's whole list ([`OwedChunk`] in [`crate::TickBatch`]): with the change of the block when it
//! grows, with the stacks that are made when it shrinks. Read once, at start-up.

use std::num::NonZeroU32;

use game_voxel::LocalPos;
use game_voxel::registry::is_valid_name;

use super::{MAX_ITEM_NAME_LEN, MAX_STACK_DATA_LEN};
use crate::ChunkKey;

/// All that the blocks gone from a chunk are to leave there still, in the order it was given; nothing once
/// all of it lies.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwedChunk {
    pub chunk: ChunkKey,
    pub list: Vec<OwedGive>,
}

/// One entry: where it is to lie, and what.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct OwedGive {
    pub local: LocalPos,
    pub what: OwedWhat,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum OwedWhat {
    /// The stacks of the container that was in that cell, which are its own still.
    Container,
    /// So many of an item, each with this data.
    Items {
        name: String,
        count: NonZeroU32,
        data: Option<Vec<u8>>,
    },
}

/// A row of `owed` after its chunk: `local`, `type_name`, `quantity`, `data`.
pub(crate) type OwedRow = (i64, Option<String>, i64, Option<Vec<u8>>);

impl OwedGive {
    /// Why no server could mean it, if so.
    pub(crate) fn fault(&self) -> Option<&'static str> {
        let OwedWhat::Items { name, data, .. } = &self.what else {
            return None;
        };
        if name.len() > MAX_ITEM_NAME_LEN || !is_valid_name(name) {
            return Some("not an item type's name");
        }
        (data.as_ref())
            .is_some_and(|data| data.is_empty() || data.len() > MAX_STACK_DATA_LEN)
            .then_some("no data, or too much of it")
    }

    /// A stored entry, untrusted: `None` past what a server writes.
    pub(crate) fn from_row((local, name, quantity, data): OwedRow) -> Option<Self> {
        let what = match name {
            None => OwedWhat::Container,
            Some(name) => OwedWhat::Items {
                name,
                count: NonZeroU32::new(u32::try_from(quantity).ok()?)?,
                data,
            },
        };
        let local = LocalPos::from_index(u16::try_from(local).ok()?)?;
        let give = Self { local, what };
        give.fault().is_none().then_some(give)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_no_server_writes_is_none() {
        let name = || Some("ns:item".to_owned());
        assert!(OwedGive::from_row((5, name(), 3, Some(vec![1]))).is_some());
        assert!(OwedGive::from_row((5, None, 0, None)).is_some());
        for row in [
            (-1, name(), 3, None),
            (32_768, name(), 3, None),
            (5, Some("No Name".to_owned()), 3, None),
            (5, name(), 0, None),
            (5, name(), 1 << 32, None),
            (5, name(), 3, Some(Vec::new())),
            (5, name(), 3, Some(vec![0; MAX_STACK_DATA_LEN + 1])),
        ] {
            assert_eq!(OwedGive::from_row(row.clone()), None, "{row:?}");
        }
    }
}
