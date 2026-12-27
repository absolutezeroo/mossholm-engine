//! The mode each player is in (ADR 0099), as the server decides it: the one kept with the player, else the
//! world's ([`WorldMode`]). [`KeptMode`] is what the world database holds of it, with the sets of slots the
//! player's other modes have; `game_sim::PlayerMode`, on the same entity, is its number, which everybody reads.
//!
//! One path changes it, [`ModeSwitch::change`], whoever asks: what the player was at ends (its mining, what it
//! consumes, the screen it has open, with what lay in a grid given back), its stacks are exchanged for those of
//! the new mode's set in the tick's transaction, and the abilities follow in the same tick
//! (`session::follow_rights`). Nothing of that asks what a mode is called.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::modes::{ModeRules, ModeTable};
use game_net::{Act, PlayerAction};
use game_persistence::{ModeSave, StoredMode};
use game_sim::{GameModes, PlayerMode, VoxelWorld};
use lightyear::prelude::ControlledBy;

use super::join::SessionPlayer;
use crate::consuming::Consuming;
use crate::edit::EditLimiter;
use crate::inventory::{AsideSets, GridsBack, Inventory, ItemSystem, NotExchanged};
use crate::screens::ScreenSession;
use crate::world::ChunkSaves;

#[cfg(test)]
mod tests;

/// The number of the mode the players of this world start in; `None` where the packs have no mode, or in an app
/// that has no world of its own.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct WorldMode(pub Option<u8>);

/// On a player: its mode as the world database holds it, and what its other modes hold.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct KeptMode {
    /// The mode chosen for it, by its full name; `None` follows the world's. One no pack has any more stays
    /// written, for the day it comes back: the player is in the world's meanwhile.
    chosen: Option<String>,
    /// The number of the one it is in.
    now: Option<u8>,
    /// The set of slots its own stacks are, empty for the one without a name.
    holds: String,
    aside: AsideSets,
}

/// The name of the set of slots of a mode of these `rules`.
fn set_of(rules: &ModeRules) -> &str {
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
    fn save(&self, saves: &mut ChunkSaves, SessionPlayer { player, session }: SessionPlayer) {
        let _ = saves.record_mode(ModeSave {
            player,
            session,
            mode: self.chosen.clone(),
            holds: self.holds.clone(),
            aside: self.aside.names(),
        });
    }
}

/// Why a player's mode did not change.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NotChanged {
    /// Not a player, or gone.
    NoPlayer,
    /// The packs have no such mode.
    NoMode,
    /// The world saves nothing now (halted, or its database behind).
    NotSaving,
    /// The player has as many sets of slots aside as one may.
    TooManySets,
}

/// The player is in another mode, for whoever listens. Its stacks and its mode are already those.
#[derive(Event, Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct ModeChanged {
    pub(crate) player: Entity,
    /// The number of the one it was in.
    pub(crate) from: Option<u8>,
    pub(crate) to: u8,
}

/// A player whose mode may change.
type Changing = (
    &'static SessionPlayer,
    &'static mut KeptMode,
    Option<&'static mut Consuming>,
    Option<&'static mut PlayerAction>,
    Option<&'static ControlledBy>,
);

/// Changes the modes of players, in a system that has only this to do.
#[derive(SystemParam)]
pub(crate) struct ModeChanger<'w, 's> {
    switch: ModeSwitch<'w, 's>,
    screens: Query<'w, 's, &'static mut ScreenSession>,
    items: ItemSystem<'w, 's>,
    world: Option<Res<'w, VoxelWorld>>,
}

impl ModeChanger<'_, '_> {
    /// The modes there are.
    pub(crate) fn modes(&self) -> Option<&ModeTable> {
        self.switch.modes()
    }

    /// The number of the mode `player` is in.
    pub(crate) fn now(&self, player: Entity) -> Option<u8> {
        self.switch.players.get(player).ok()?.1.now()
    }

    /// As [`ModeSwitch::change`], which whoever listens is told. Whether the player was in another mode.
    pub(crate) fn change(&mut self, player: Entity, to: u8) -> Result<bool, NotChanged> {
        let screen = self.screens.get_mut(player).ok();
        let world = self.world.as_deref();
        let changed = (self.switch).change(player, to, screen, &mut self.items, world)?;
        if let Some(changed) = changed {
            self.switch.commands.trigger(changed);
        }
        Ok(changed.is_some())
    }
}

/// What a change of mode needs beside the inventories, the open screens and the world: a system that holds those
/// for what else it does lends them.
#[derive(SystemParam)]
pub(crate) struct ModeSwitch<'w, 's> {
    modes: Option<Res<'w, GameModes>>,
    players: Query<'w, 's, Changing>,
    limiters: Query<'w, 's, &'static mut EditLimiter>,
    grids: GridsBack<'w, 's>,
    commands: Commands<'w, 's>,
}

impl ModeSwitch<'_, '_> {
    /// The modes there are.
    pub(crate) fn modes(&self) -> Option<&ModeTable> {
        self.modes.as_deref().map(|modes| &modes.0)
    }

    /// `player`, whose open `screen` this is, is in the mode numbered `to` from now on, and when it comes back; or
    /// nothing changes. What changed, for the caller to tell, or not; `None` when it was in that mode already.
    pub(crate) fn change(
        &mut self,
        player: Entity,
        to: u8,
        screen: Option<Mut<'_, ScreenSession>>,
        items: &mut ItemSystem<'_, '_>,
        world: Option<&VoxelWorld>,
    ) -> Result<Option<ModeChanged>, NotChanged> {
        let modes = self.modes.as_ref().ok_or(NotChanged::NoMode)?;
        let (name, rules) = modes.0.get(to).ok_or(NotChanged::NoMode)?;
        let (&whose, mut kept, consuming, action, owner) =
            (self.players.get_mut(player)).map_err(|_| NotChanged::NoPlayer)?;
        if !items.saves().accepts_edits() {
            return Err(NotChanged::NotSaving);
        }
        let from = kept.now;
        let set = set_of(rules);
        // One that came in with the stacks of another set, which could not go aside then, gets its own now.
        if from == Some(to) && set == kept.holds {
            // Chosen from now on, whatever the world's is.
            if kept.chosen.as_deref() != Some(name) {
                kept.chosen = Some(name.to_owned());
                kept.save(items.saves(), whose);
            }
            return Ok(None);
        }
        if set != kept.holds {
            // What lies in a grid is given back in the mode it was laid there. What has no room and may not be
            // thrown stays there, and goes aside with the rest.
            self.grids.give_back(player, items, world);
            let kept = &mut *kept;
            let sets = (kept.holds.as_str(), set);
            items
                .exchange_sets(player, &mut kept.aside, sets)
                .map_err(|why| match why {
                    NotExchanged::NotSaving => NotChanged::NotSaving,
                    NotExchanged::NoInventory => NotChanged::NoPlayer,
                    NotExchanged::TooMany => NotChanged::TooManySets,
                })?;
            set.clone_into(&mut kept.holds);
        }
        (kept.chosen, kept.now) = (Some(name.to_owned()), Some(to));
        kept.save(items.saves(), whose);
        if let Some(mut screen) = screen {
            screen.dismiss();
            screen.set_opening(None);
        }
        if let Some(mut consuming) = consuming {
            consuming.cut_short();
        }
        // Mining or consuming: both are over.
        if let Some(mut action) = action
            && action.act != Act::Nothing
        {
            action.act = Act::Nothing;
        }
        if let Some(owner) = owner
            && let Ok(mut limiter) = self.limiters.get_mut(owner.owner)
        {
            limiter.stop_mining();
        }
        if from == Some(to) {
            return Ok(None);
        }
        self.commands.entity(player).insert(PlayerMode(to));
        Ok(Some(ModeChanged { player, from, to }))
    }
}
