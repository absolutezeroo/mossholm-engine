//! Who else is asked before a player makes a recipe, throws items or picks a stack up: the mods' scripts, which may
//! refuse it. What a player asks on its slots is asked about where it is done (`requests::slot`), what it walks over
//! in the pass of the stacks that lie (`lying`).

use bevy::prelude::*;
use game_protocol::PlayerId;
use game_sim::{PlayerInput, PlayerMode, SimPos, Statuses, VoxelWorld};

use super::{GroundView, Handled, Inventory, SelectedSlot};
use crate::gauges::PlayerGauges;
use crate::session::SessionPlayer;

/// A player about to make a recipe.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Crafting<'a> {
    pub player: PlayerId,
    /// Its name, `pack:name`.
    pub recipe: &'a str,
    /// How often it would be made at once.
    pub times: u16,
    /// All that the player holds, before anything is done.
    pub inventory: &'a Inventory,
}

/// A player about to throw items.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Throwing<'a> {
    pub player: PlayerId,
    /// The slot of its inventory they leave, from 0: `None` for one of a container.
    pub from: Option<u16>,
    pub item: &'a str,
    pub count: u16,
    pub inventory: &'a Inventory,
}

/// What a query gives of a player for a [`PlayerNow`].
pub(crate) type PlayerParts = (
    Entity,
    &'static SessionPlayer,
    &'static SimPos,
    Option<&'static SelectedSlot>,
    Option<&'static PlayerInput>,
    Option<&'static PlayerGauges>,
    Option<&'static Statuses>,
    Option<&'static PlayerMode>,
);

type PlayerItem<'a> = (
    Entity,
    &'a SessionPlayer,
    &'a SimPos,
    Option<&'a SelectedSlot>,
    Option<&'a PlayerInput>,
    Option<&'a PlayerGauges>,
    Option<&'a Statuses>,
    Option<&'a PlayerMode>,
);

/// A player as it is now, for whoever is asked about it to read. What it holds comes from elsewhere.
#[derive(Clone, Copy)]
pub(crate) struct PlayerNow<'a> {
    pub entity: Entity,
    pub player: PlayerId,
    pub at: SimPos,
    pub slot: Option<u16>,
    pub input: Option<PlayerInput>,
    pub gauges: Option<&'a PlayerGauges>,
    pub statuses: Option<&'a Statuses>,
    pub mode: Option<u8>,
    pub inventory: &'a Inventory,
}

impl<'a> PlayerNow<'a> {
    pub(crate) fn of(parts: PlayerItem<'a>, inventory: &'a Inventory) -> Self {
        let (entity, session, at, slot, input, gauges, statuses, mode) = parts;
        Self {
            entity,
            player: session.player,
            at: *at,
            slot: slot.map(|slot| slot.0),
            input: input.copied(),
            gauges,
            statuses,
            mode: mode.map(|mode| mode.0),
            inventory,
        }
    }
}

/// A player about to pick up a stack it walks over, or what of it has room.
#[derive(Clone, Copy)]
pub(crate) struct PickingUp<'a> {
    pub who: PlayerNow<'a>,
    pub what: &'a Handled,
    /// It was refused already, and the player is there still: it was told why.
    pub again: bool,
}

pub(crate) trait LetsHandle: Send + Sync {
    /// Whether the recipe may be made. `world` is as it stands, to be read: it is given back as it was.
    fn lets_craft(&mut self, world: &mut VoxelWorld, crafting: &Crafting<'_>) -> bool;

    /// Whether the items may be thrown.
    fn lets_throw(&mut self, world: &mut VoxelWorld, throwing: &Throwing<'_>) -> bool;

    /// Whether somebody is asked before a stack is picked up: what would be is worked out for them alone.
    fn decides_picking_up(&self) -> bool;

    /// Whether the stack may be picked up. `ground`, all that lies, is given back as `world` is.
    fn lets_pick_up(
        &mut self,
        world: &mut VoxelWorld,
        ground: &mut GroundView,
        picking: &PickingUp<'_>,
    ) -> bool;
}

/// The one asked, if there is one.
#[derive(Resource, Default)]
pub(crate) struct StackJudge(pub Option<Box<dyn LetsHandle>>);
