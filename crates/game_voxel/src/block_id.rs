//! A block state's number, the one identity of a block that chunks store.

use serde::{Deserialize, Serialize};

/// Block type in the global registry. `0` is air.
#[derive(
    Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug, Default, Serialize, Deserialize,
)]
pub struct BlockId(pub u16);

impl BlockId {
    pub const AIR: Self = Self(0);
}
