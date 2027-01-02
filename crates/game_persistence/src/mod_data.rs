//! What mods' scripts keep (ADR 0050), as it is saved: values by pack and key, their bytes
//! never read here. All of it is read at start-up; a tick writes what changed.

use game_voxel::registry::MAX_BLOCK_NAME_LEN;

/// The longest name of a pack: what a block's name leaves it.
pub const MAX_MOD_PACK_LEN: usize = MAX_BLOCK_NAME_LEN;
/// The bytes of a key: a timer's holds its script's name and its own.
pub const MAX_MOD_KEY_LEN: usize = 1024;
/// The bytes of a value. The script runtime allows less.
pub const MAX_MOD_VALUE_LEN: usize = 64 * 1024;

/// Which of the things a pack keeps a value is of. Saved: a number never changes what it says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ModSpace {
    /// What the pack's scripts stored.
    Storage,
    /// Their timers.
    Timers,
    /// The areas it protects. The end of a realm forgets those of it (ADR 0109): one that is in another than the main one begins
    /// with [`Self::AREA_IN_REALM`], another byte, then the number of its realm in four, the least first.
    Areas,
}

impl ModSpace {
    /// The first byte of an area that says its realm.
    pub const AREA_IN_REALM: u8 = 2;

    pub(crate) fn number(self) -> i64 {
        match self {
            Self::Storage => 0,
            Self::Timers => 1,
            Self::Areas => 2,
        }
    }

    pub(crate) fn of(number: i64) -> Option<Self> {
        match number {
            0 => Some(Self::Storage),
            1 => Some(Self::Timers),
            2 => Some(Self::Areas),
            _ => None,
        }
    }
}

/// One value a pack keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModEntry {
    pub pack: String,
    pub space: ModSpace,
    pub key: String,
    pub value: Vec<u8>,
}

/// One value that changed in a tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModWrite {
    pub pack: String,
    pub space: ModSpace,
    pub key: String,
    /// `None`: the key is forgotten.
    pub value: Option<Vec<u8>>,
}

/// Why no server keeps `value` under `key` for `pack`, if so.
pub(crate) fn fault(pack: &str, key: &str, value: Option<&[u8]>) -> Option<&'static str> {
    if pack.is_empty() || pack.len() > MAX_MOD_PACK_LEN {
        Some("a pack name past its bounds")
    } else if key.is_empty() || key.len() > MAX_MOD_KEY_LEN {
        Some("a key past its bounds")
    } else if value.is_some_and(|value| value.len() > MAX_MOD_VALUE_LEN) {
        Some("a value past its bounds")
    } else {
        None
    }
}
