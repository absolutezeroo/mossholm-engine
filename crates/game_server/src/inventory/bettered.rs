//! The stacks improved or mended by a script or a command, for the scripts to hear: noted only where there are some, and
//! once it is done. What a handler that hears of one asks is not noted ([`Changes::quietly`](super::Changes::quietly)), or
//! two scripts could answer each other for ever.

use bevy::log::warn;
use bevy::prelude::*;
use game_persistence::ItemSlot;

/// The most noted between two runs of the scripts: past them, those that come are not heard.
const MOST_NOTED: usize = 1024;

/// A stack that was improved or mended.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct Bettered {
    /// Who or what holds it, and in which slot.
    pub(crate) at: ItemSlot,
    /// Its type's name.
    pub(crate) item: String,
    pub(crate) how: Better,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Better {
    /// The level of an improvement went from `was` to `level`, 0 being none.
    Improved {
        improvement: String,
        was: u8,
        level: u8,
    },
    /// It has so many uses more.
    Mended { uses: u16 },
}

/// Those that no script was told of yet.
#[derive(Resource, Default, Debug)]
pub(crate) struct ItemsBettered {
    noted: Vec<Bettered>,
    /// Whether the operator was told that some were not.
    told: bool,
}

impl ItemsBettered {
    pub(super) fn note(&mut self, all: impl IntoIterator<Item = Bettered>) {
        for one in all {
            if self.noted.len() < MOST_NOTED {
                self.noted.push(one);
            } else if !std::mem::replace(&mut self.told, true) {
                warn!("more stacks are improved or mended at once than scripts hear of");
            }
        }
    }

    pub(super) fn take(&mut self) -> Vec<Bettered> {
        std::mem::take(&mut self.noted)
    }
}
