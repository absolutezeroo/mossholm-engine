//! The mode each player is in (ADR 0099), as the server decides it: the one kept with the player, else the
//! world's ([`WorldMode`]). [`KeptMode`] is what the world database holds of it, with the sets of slots the
//! player's other modes have; `game_sim::PlayerMode`, on the same entity, is its number, which everybody reads.
//!
//! A realm may lend both ([`Lent`], ADR 0109): the mode in force is then the realm's, and so is the set of slots. Nothing
//! of it is written as the player's choice, which it finds again wherever it goes from there.
//!
//! One path changes them once the player is in the world, `mode_switch::ModeSwitch`.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::modes::ModeTable;
use game_persistence::{ModeSave, StoredMode};
use game_sim::GameModes;

use crate::inventory::{AsideSets, Inventory};
use crate::session::SessionPlayer;
use crate::world::ChunkSaves;

#[cfg(test)]
mod tests;

/// The number of the mode the players of this world start in; `None` where the packs have no mode, or in an app
/// that has no world of its own.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct WorldMode(pub Option<u8>);

/// What a realm lends whoever is in it: on the realm, and on each player what its own lends it.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Lent {
    /// The number of the mode they are in, whatever theirs is.
    pub(crate) mode: Option<u8>,
    /// The set of slots they hold, whatever their mode's is.
    pub(crate) set: Option<String>,
}

impl Lent {
    /// Whether there is anything.
    pub(crate) fn is_some(&self) -> bool {
        self.mode.is_some() || self.set.is_some()
    }

    /// The name of the set of slots of who is in the mode `mode` of `modes`, empty for the one without a name.
    pub(crate) fn set_in<'a>(&'a self, modes: &'a ModeTable, mode: Option<u8>) -> &'a str {
        let of_mode = || modes.get(mode?)?.1.inventory.as_deref();
        self.set.as_deref().or_else(of_mode).unwrap_or_default()
    }
}

/// On a player: its mode as the world database holds it, and what its other modes hold. Written as it enters, then
/// by `mode_switch` alone.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct KeptMode {
    /// The mode chosen for it, by its full name; `None` follows the world's. One no pack has any more stays
    /// written, for the day it comes back: the player is in the world's meanwhile.
    pub(crate) chosen: Option<String>,
    /// The number of the one it is in: what its realm lends, else its own.
    pub(crate) now: Option<u8>,
    /// What its realm lends it. Written nowhere.
    pub(crate) lent: Lent,
    /// The set of slots its own stacks are, empty for the one without a name.
    pub(crate) holds: String,
    pub(crate) aside: AsideSets,
}

/// The number of the mode of a player that chose `chosen`, in a world whose players start in `world`.
pub(crate) fn own_mode(chosen: Option<&str>, modes: &ModeTable, world: Option<u8>) -> Option<u8> {
    chosen.and_then(|name| modes.number(name)).or(world)
}

/// Who holds slots of their own.
#[derive(SystemParam)]
pub(crate) struct OwnSlots<'w> {
    modes: Option<Res<'w, GameModes>>,
    world: Option<Res<'w, WorldMode>>,
}

impl OwnSlots<'_> {
    /// [`KeptMode::has_own_slots`].
    pub(crate) fn has(&self, kept: &KeptMode) -> bool {
        let modes = self.modes.as_deref().map(|modes| &modes.0);
        kept.has_own_slots(modes, self.world.as_deref().and_then(|world| world.0))
    }
}

impl KeptMode {
    /// Whether the slots a player holds are those it would hold where nothing is lent, `modes` and `world` as for [`own_mode`]: what
    /// is put in those that a realm lends, by itself or with a mode, stays there.
    pub(crate) fn has_own_slots(&self, modes: Option<&ModeTable>, world: Option<u8>) -> bool {
        let Some(modes) = modes else {
            return !self.lent.is_some();
        };
        let own = own_mode(self.chosen.as_deref(), modes, world);
        Lent::default().set_in(modes, own) == self.holds
    }

    /// That of the player `whose`, which enters holding `held` with the row `stored`, in a world whose players
    /// start in `world` and a realm that lends `lent`. The mode it is in may have another set than when it left, its pack
    /// gone or back, its file changed or its realm another: they are exchanged here, in the batch of its join. The saves
    /// accept edits.
    pub(super) fn entering(
        stored: Option<StoredMode>,
        held: &mut Inventory,
        (modes, world, lent): (&ModeTable, Option<u8>, Lent),
        whose: SessionPlayer,
        saves: &mut ChunkSaves,
    ) -> Self {
        let kept = stored.as_ref().map(|stored| stored.holds.clone());
        let (chosen, aside) = stored.map_or_else(Default::default, |stored| {
            (stored.mode, AsideSets::from_stored(stored.aside))
        });
        let own = own_mode(chosen.as_deref(), modes, world);
        let now = lent.mode.or(own);
        let set = lent.set_in(modes, now).to_owned();
        // One never saved holds the set of the mode it is in: written down, for the day that mode changes.
        let holds = kept.clone().unwrap_or_else(|| set.clone());
        let mut this = Self {
            chosen,
            now,
            lent,
            holds,
            aside,
        };
        let mut changed = kept.is_none() && now.is_some();
        if this.holds != set {
            let sets = (this.holds.as_str(), set.as_str());
            let is_lent = this.lent.is_some();
            match (this.aside).exchange(saves, whose.player, held, sets, is_lent) {
                Ok(()) => {
                    this.holds = set;
                    changed = true;
                }
                // It keeps what it holds, and comes in all the same. Nothing is lent it then: what a mode gives for
                // nothing would be among its own.
                Err(why) => {
                    (this.now, this.lent) = (own, Lent::default());
                    warn!(
                        player_id = whose.player.get(),
                        ?why,
                        "a returning player keeps the stacks of another mode"
                    );
                }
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
            holds: Lent::default().set_in(modes, world).to_owned(),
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
