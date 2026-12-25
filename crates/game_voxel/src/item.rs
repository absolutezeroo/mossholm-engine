//! An item type's number (ADR 0023): here beside the block ids because the protocol will name
//! it, and the protocol depends on this crate alone.

use serde::{Deserialize, Serialize};

/// An item type, by its place among the item types in name order. Unlike a
/// [`BlockId`](crate::BlockId) it is never stored: it is given again at each server start, so a
/// save writes the item's name.
#[derive(
    Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default, Serialize, Deserialize,
)]
pub struct ItemTypeId(pub u16);
