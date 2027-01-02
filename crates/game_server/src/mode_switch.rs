//! A player put in another mode (ADR 0099), whoever asks: [`ModeSwitch::change`] is the one path, and [`ModeSwitch::lend`]
//! that of a realm which lends its own (ADR 0109), until the player leaves it. What the player was
//! at ends (its mining, what it consumes, the screen it has open, with what lay in a grid given back), its stacks
//! are exchanged for those of the new mode's set in the tick's transaction, and the abilities follow in the same
//! tick (`joining::follow_rights`). Nothing of that asks what a mode is called.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::modes::ModeTable;
use game_sim::{GameModes, PlayerMode, VoxelWorld};

use crate::interrupted::Interrupts;
use crate::inventory::{GridsBack, ItemSystem, NotExchanged};
use crate::joining::{KeptMode, Lent, WorldMode, own_mode};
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
    /// The realm the player is in says which.
    OfRealm,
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
type Changing = (&'static SessionPlayer, &'static mut KeptMode);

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
    of_world: Option<Res<'w, WorldMode>>,
    players: Query<'w, 's, Changing>,
    interrupts: Interrupts<'w, 's>,
    grids: GridsBack<'w, 's>,
    commands: Commands<'w, 's>,
}

/// What a player is to be in from now on.
struct Becomes {
    /// What is kept as its own.
    chosen: Option<String>,
    now: Option<u8>,
    lent: Lent,
}

impl ModeSwitch<'_, '_> {
    /// Whether `player` is there and holds its own slots ([`KeptMode::has_own_slots`]).
    pub(crate) fn has_own_slots(&self, player: Entity) -> bool {
        let world = self.of_world.as_deref().and_then(|world| world.0);
        (self.players.get(player)).is_ok_and(|(_, kept)| kept.has_own_slots(self.modes(), world))
    }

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
        let (name, _) = (self.modes())
            .and_then(|modes| modes.get(to))
            .ok_or(NotChanged::NoMode)?;
        let chosen = Some(name.to_owned());
        let (_, kept) = self.players.get(player).map_err(|_| NotChanged::NoPlayer)?;
        if kept.lent.mode.is_some() {
            return Err(NotChanged::OfRealm);
        }
        let becomes = Becomes {
            chosen,
            now: Some(to),
            lent: kept.lent.clone(),
        };
        self.becomes(player, becomes, screen, items, world)
    }

    /// As [`Self::change`], for a `player` that goes to a realm which lends it `lent`: what it chose stays its own, and it is
    /// in that again where nothing is lent. `world` is the land it leaves. Refused to one who has so many sets aside that what
    /// it held there would have no place as it leaves; one who leaves for where nothing is lent always may.
    pub(crate) fn lend(
        &mut self,
        player: Entity,
        lent: Lent,
        screen: Option<Mut<'_, ScreenSession>>,
        items: &mut ItemSystem<'_, '_>,
        world: Option<&VoxelWorld>,
    ) -> Result<Option<ModeChanged>, NotChanged> {
        let (_, kept) = self.players.get(player).map_err(|_| NotChanged::NoPlayer)?;
        if kept.lent == lent {
            return Ok(None);
        }
        let chosen = kept.chosen.clone();
        let of_world = self.of_world.as_ref().and_then(|mode| mode.0);
        let own = (self.modes()).map_or(of_world, |modes| {
            own_mode(chosen.as_deref(), modes, of_world)
        });
        let becomes = Becomes {
            chosen,
            now: lent.mode.or(own),
            lent,
        };
        self.becomes(player, becomes, screen, items, world)
    }

    /// What `player`, whose open `screen` this is, was at ends, and what lay in a grid is given back, or thrown in its
    /// `world`.
    pub(crate) fn leaves_off(
        &mut self,
        player: Entity,
        screen: Option<Mut<'_, ScreenSession>>,
        items: &mut ItemSystem<'_, '_>,
        world: Option<&VoxelWorld>,
    ) {
        self.interrupts.interrupt(player, screen);
        self.grids.give_back(player, items, world);
    }

    fn becomes(
        &mut self,
        player: Entity,
        Becomes { chosen, now, lent }: Becomes,
        screen: Option<Mut<'_, ScreenSession>>,
        items: &mut ItemSystem<'_, '_>,
        world: Option<&VoxelWorld>,
    ) -> Result<Option<ModeChanged>, NotChanged> {
        let none = ModeTable::default();
        let modes = self.modes.as_ref().map_or(&none, |modes| &modes.0);
        let (&whose, mut kept) =
            (self.players.get_mut(player)).map_err(|_| NotChanged::NoPlayer)?;
        if !items.saves().accepts_edits() {
            return Err(NotChanged::NotSaving);
        }
        let from = kept.now;
        let set = lent.set_in(modes, now).to_owned();
        let is_lent = lent.is_some();
        if set == kept.holds && !kept.aside.fits(is_lent) {
            return Err(NotChanged::TooManySets);
        }
        // One that came in with the stacks of another set, which could not go aside then, gets its own now.
        if from == now && set == kept.holds {
            kept.lent = lent;
            // Chosen from now on, whatever the world's is.
            if kept.chosen != chosen {
                kept.chosen = chosen;
                kept.save(items.saves(), whose);
            }
            return Ok(None);
        }
        if set != kept.holds {
            self.interrupts.pay(player, items);
            // What lies in a grid is given back in the mode it was laid there. What has no room and may not be
            // thrown stays there, and goes aside with the rest.
            self.grids.give_back(player, items, world);
            let kept = &mut *kept;
            let sets = (kept.holds.as_str(), set.as_str());
            items
                .exchange_sets(player, &mut kept.aside, sets, is_lent)
                .map_err(|why| match why {
                    NotExchanged::NotSaving => NotChanged::NotSaving,
                    NotExchanged::NoInventory => NotChanged::NoPlayer,
                    NotExchanged::TooMany => NotChanged::TooManySets,
                })?;
            kept.holds = set;
        }
        (kept.chosen, kept.now, kept.lent) = (chosen, now, lent);
        kept.save(items.saves(), whose);
        self.interrupts.interrupt(player, screen);
        if from == now {
            return Ok(None);
        }
        let Some(to) = now else {
            // Packs that have modes say which one players start in, so nobody goes from one to none.
            self.commands.entity(player).remove::<PlayerMode>();
            return Ok(None);
        };
        self.commands.entity(player).insert(PlayerMode(to));
        Ok(Some(ModeChanged { player, from, to }))
    }
}
