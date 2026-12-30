//! The mode each player is in (ADR 0099), as the server decides it: the one kept with the player, else the
//! world's ([`WorldMode`]). [`KeptMode`] is what the world database holds of it, with the sets of slots the
//! player's other modes have; `game_sim::PlayerMode`, on the same entity, is its number, which everybody reads.
//!
//! One path changes it once the player is in the world, `mode_switch::ModeSwitch::change`.

use bevy::prelude::*;
use game_content::modes::{ModeRules, ModeTable};
use game_persistence::{ModeSave, StoredMode};

use super::sessions::SessionPlayer;
use crate::inventory::{AsideSets, Inventory};
use crate::world::ChunkSaves;

#[cfg(test)]
mod tests;

/// The number of the mode the players of this world start in; `None` where the packs have no mode, or in an app
/// that has no world of its own.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct WorldMode(pub Option<u8>);

/// On a player: its mode as the world database holds it, and what its other modes hold. Written as it enters, then
/// by `mode_switch` alone.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct KeptMode {
    /// The mode chosen for it, by its full name; `None` follows the world's. One no pack has any more stays
    /// written, for the day it comes back: the player is in the world's meanwhile.
    pub(crate) chosen: Option<String>,
    /// The number of the one it is in.
    pub(crate) now: Option<u8>,
    /// The set of slots its own stacks are, empty for the one without a name.
    pub(crate) holds: String,
    pub(crate) aside: AsideSets,
}

/// The name of the set of slots of a mode of these `rules`.
pub(crate) fn set_of(rules: &ModeRules) -> &str {
    rules.inventory.as_deref().unwrap_or_default()
}

/// The set of slots of the mode numbered `mode`.
fn set_in(modes: &ModeTable, mode: Option<u8>) -> &str {
    mode.and_then(|mode| modes.get(mode))
        .map_or("", |(_, rules)| set_of(rules))
}

impl KeptMode {
    /// That of the player `whose`, which enters holding `held` with the row `stored`, in a world whose players
    /// start in `world`. The mode it is in may have another set than when it left, its pack gone or back or
    /// its file changed: they are exchanged here, in the batch of its join. The saves accept edits.
    pub(super) fn entering(
        stored: Option<StoredMode>,
        held: &mut Inventory,
        (modes, world): (&ModeTable, Option<u8>),
        whose: SessionPlayer,
        saves: &mut ChunkSaves,
    ) -> Self {
        let kept = stored.as_ref().map(|stored| stored.holds.clone());
        let (chosen, aside) = stored.map_or_else(Default::default, |stored| {
            (stored.mode, AsideSets::from_stored(stored.aside))
        });
        let now = (chosen.as_deref())
            .and_then(|name| modes.number(name))
            .or(world);
        let set = set_in(modes, now);
        // One never saved holds the set of the mode it is in: written down, for the day that mode changes.
        let holds = kept.clone().unwrap_or_else(|| set.to_owned());
        let mut this = Self {
            chosen,
            now,
            holds,
            aside,
        };
        let mut changed = kept.is_none() && now.is_some();
        if this.holds != set {
            let sets = (this.holds.as_str(), set);
            match this.aside.exchange(saves, whose.player, held, sets) {
                Ok(()) => {
                    set.clone_into(&mut this.holds);
                    changed = true;
                }
                // It keeps what it holds, and comes in all the same.
                Err(why) => warn!(
                    player_id = whose.player.get(),
                    ?why,
                    "a returning player keeps the stacks of another mode"
                ),
            }
        }
        if changed {
            this.save(saves, whose);
        }
        this
    }

    /// That of a player of a server without a world database, which keeps nothing.
    pub(super) fn unsaved(modes: &ModeTable, world: Option<u8>) -> Self {
        Self {
            now: world,
            holds: set_in(modes, world).to_owned(),
            ..Self::default()
        }
    }

    /// The number of the mode it is in.
    pub(crate) fn now(&self) -> Option<u8> {
        self.now
    }

    /// Records it in the tick's batch. Refused only while halted: nothing more is saved then.
    pub(crate) fn save(
        &self,
        saves: &mut ChunkSaves,
        SessionPlayer { player, session }: SessionPlayer,
    ) {
        let _ = saves.record_mode(ModeSave {
            player,
            session,
            mode: self.chosen.clone(),
            holds: self.holds.clone(),
            aside: self.aside.names(),
        });
    }
}
