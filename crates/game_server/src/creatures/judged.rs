//! Who else is asked before a player uses something on a creature or harms one: the mods' scripts, which may refuse
//! it; and what one that died leaves, once it is drawn, which they may change.

use bevy::prelude::*;
use game_protocol::{CreatureId, PlayerId};
use game_sim::VoxelWorld;
use game_voxel::{BlockPos, ItemTypeId};

use super::Creatures;
use crate::inventory::{Carrying, PlayerNow, StackData};
use crate::loot::Drawn;

/// What a player is about to do to a creature.
#[derive(Clone, Copy)]
pub(crate) struct Touching<'a> {
    pub player: PlayerId,
    pub id: CreatureId,
    /// What is in hand, or struck with; nothing for an empty hand.
    pub item: Option<ItemTypeId>,
    /// The harm a blow would do, by its `pack:name`; none for a use.
    pub harm: Option<&'a str>,
    /// The only players there are to be read, as they are now, for what comes of no request of this frame; `None`: all
    /// of them, as they were looked at before the frame's requests.
    pub players: Option<&'a [PlayerNow<'a>]>,
}

pub(crate) trait LetsTouch: Send + Sync {
    /// Whether what `touching` describes may be done. `world` and `creatures` are as they stand, to be read: they
    /// are given back as they were.
    fn lets_touch(
        &mut self,
        world: &mut VoxelWorld,
        creatures: &mut Creatures,
        touching: &Touching<'_>,
    ) -> bool;
}

/// The one asked, if there is one.
#[derive(Resource, Default)]
pub(crate) struct CreatureJudge(pub Option<Box<dyn LetsTouch>>);

/// A creature that died and leaves something: it is in the world no more.
#[derive(Clone, Copy)]
pub(crate) struct Leaving<'a> {
    pub id: CreatureId,
    /// Its kind, `pack:name`.
    pub kind: &'a str,
    pub cell: BlockPos,
    /// The player whose blow killed it: nobody for one that died otherwise, or once they left.
    pub by: Option<PlayerNow<'a>>,
    /// What that player struck with.
    pub with: Option<ItemTypeId>,
    /// The creature whose blow killed it.
    pub by_creature: Option<CreatureId>,
    /// What mods kept on it.
    pub data: Option<&'a StackData>,
}

pub(crate) trait ChangesLeft: Send + Sync {
    /// Changes `drawn`, all that the creature of `leaving` leaves, and says what it leaves beside, with data. `world`
    /// and `creatures` are lent as to [`LetsTouch`].
    fn change_left(
        &mut self,
        world: &mut VoxelWorld,
        creatures: &mut Creatures,
        leaving: &Leaving<'_>,
        drawn: &mut Drawn,
    ) -> Vec<Carrying>;
}

/// The one asked, if there is one.
#[derive(Resource, Default)]
pub(crate) struct LeftJudge(pub Option<Box<dyn ChangesLeft>>);

impl CreatureJudge {
    /// Whether whoever is asked allows `touching`: without anyone, everything is.
    pub(crate) fn lets(
        &mut self,
        world: &mut VoxelWorld,
        creatures: &mut Creatures,
        touching: &Touching<'_>,
    ) -> bool {
        (self.0.as_mut()).is_none_or(|judge| judge.lets_touch(world, creatures, touching))
    }
}
