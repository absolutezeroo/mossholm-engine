//! A player put in another mode (ADR 0099), whoever asks: [`ModeSwitch::change`] is the one path. What the player was
//! at ends (its mining, what it consumes, the screen it has open, with what lay in a grid given back), its stacks
//! are exchanged for those of the new mode's set in the tick's transaction, and the abilities follow in the same
//! tick (`joining::follow_rights`). Nothing of that asks what a mode is called.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::modes::ModeTable;
use game_net::{Act, PlayerAction};
use game_sim::{GameModes, PlayerMode, VoxelWorld};
use lightyear::prelude::ControlledBy;

use crate::consuming::Consuming;
use crate::drawing::Drawing;
use crate::edit::EditLimiter;
use crate::inventory::{GridsBack, ItemSystem, NotExchanged};
use crate::joining::{KeptMode, set_of};
use crate::realm::{RealmBlocks, Realms};
use crate::screens::ScreenSession;
use crate::session::SessionPlayer;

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
    (Option<&'static mut Consuming>, Option<&'static mut Drawing>),
    Option<&'static mut PlayerAction>,
    Option<&'static ControlledBy>,
);

/// Changes the modes of players, in a system that has only this to do.
#[derive(SystemParam)]
pub(crate) struct ModeChanger<'w, 's> {
    switch: ModeSwitch<'w, 's>,
    screens: Query<'w, 's, &'static mut ScreenSession>,
    items: ItemSystem<'w, 's>,
    worlds: Realms<'w, 's, Option<&'static RealmBlocks>>,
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
        let world = self.worlds.get(self.items.realm_of(player)).flatten();
        let world = world.map(|world| &world.0);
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
        let (&whose, mut kept, (consuming, drawing), action, owner) =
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
        if let Some(mut drawing) = drawing {
            drawing.cut_short();
        }
        // Mining, consuming or drawing: all are over.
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
