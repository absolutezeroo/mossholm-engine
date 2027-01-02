//! Who else is asked before a player draws an item, and before what it lets go of leaves: the mods' scripts, which may
//! refuse it.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_sim::VoxelWorld;

use crate::inventory::{ItemSystem, PlayerNow, PlayerParts};
use crate::realm::{RealmBlocks, Realms};

/// A player about to use an item that is drawn or thrown.
#[derive(Clone, Copy)]
pub(crate) struct Handling<'a> {
    pub who: PlayerNow<'a>,
    /// Its name, `pack:name`.
    pub item: &'a str,
    pub does: Handles<'a>,
}

/// What it is about to do with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Handles<'a> {
    Draws,
    LetsGo {
        /// In percent.
        power: u8,
        /// What would leave, by its name; nothing for an item that throws none.
        throws: Option<&'a str>,
        /// The slot of its inventory that this leaves, from 0, or that of the worn stack it is in.
        from: Option<u16>,
    },
}

pub(crate) trait LetsDraw: Send + Sync {
    /// Whether what `handling` describes may be done. `world` is as it stands, to be read, and given back as it was.
    fn lets_draw(&mut self, world: &mut VoxelWorld, handling: &Handling<'_>) -> bool;
}

/// The one asked, if there is one.
#[derive(Resource, Default)]
pub(crate) struct DrawJudge(pub Option<Box<dyn LetsDraw>>);

/// Who is asked, and what it reads.
#[derive(SystemParam)]
pub(crate) struct AsksToDraw<'w, 's> {
    judge: Option<ResMut<'w, DrawJudge>>,
    worlds: Realms<'w, 's, Option<&'static mut RealmBlocks>>,
    players: Query<'w, 's, PlayerParts>,
}

impl AsksToDraw<'_, '_> {
    /// Whether `player` may do that with `item`: without anyone to ask, it may.
    pub(crate) fn lets(
        &mut self,
        items: &ItemSystem<'_, '_>,
        player: Entity,
        (item, does): (&str, Handles<'_>),
    ) -> bool {
        let Some(judge) = self.judge.as_mut().and_then(|judge| judge.0.as_mut()) else {
            return true;
        };
        // What decides cannot be asked about a player that is not there.
        let (Some(mut world), Ok(parts), Some(inventory)) = (
            self.worlds.get_mut(items.realm_of(player)).flatten(),
            self.players.get(player),
            items.inventory_of(player),
        ) else {
            return false;
        };
        let handling = Handling {
            who: PlayerNow::of(parts, inventory),
            item,
            does,
        };
        // Lent, and given back as it was: nothing of it changes.
        judge.lets_draw(world.bypass_change_detection(), &handling)
    }
}
