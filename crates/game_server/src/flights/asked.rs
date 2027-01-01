//! Who else is asked before what flies strikes a body: the mods' scripts, which may have it go through.

use bevy::prelude::*;
use game_protocol::{CreatureId, PlayerId};
use game_sim::VoxelWorld;
use game_voxel::{BlockPos, ItemTypeId};

use crate::creatures::Creatures;
use crate::inventory::{Answer, PlayerNow};

/// What flies, about to strike a body.
#[derive(Clone, Copy)]
pub(crate) struct Meeting<'a> {
    /// The number of its projectile.
    pub projectile: u16,
    pub item: Option<ItemTypeId>,
    pub by: Option<PlayerId>,
    /// The cell where it meets it.
    pub at: BlockPos,
    pub body: MeetsBody,
    /// Of whose blow it is and of whom it strikes, those that are players in the world, as they are now.
    pub players: &'a [PlayerNow<'a>],
}

/// Whom it is about to strike.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MeetsBody {
    Player(PlayerId),
    Creature(CreatureId),
}

pub(crate) trait LetsStrike: Send + Sync {
    /// Whether anything of it is decided: nothing is looked at for it otherwise.
    fn decides_strikes(&self) -> bool;

    /// Whether what flies strikes whom `meeting` says. `world` and `creatures` are as they stand, to be read: they are
    /// given back as they were.
    fn lets_strike(
        &mut self,
        world: &mut VoxelWorld,
        creatures: &mut Creatures,
        meeting: &Meeting<'_>,
    ) -> Answer;
}

/// The one asked, if there is one.
#[derive(Resource, Default)]
pub(crate) struct FlightJudge(pub Option<Box<dyn LetsStrike>>);
