//! Who else is asked before a player uses something on a creature or harms one: the mods' scripts, which may refuse
//! it.

use bevy::prelude::*;
use game_protocol::{CreatureId, PlayerId};
use game_sim::VoxelWorld;
use game_voxel::ItemTypeId;

use super::Creatures;

/// What a player is about to do to a creature.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Touching<'a> {
    pub player: PlayerId,
    pub id: CreatureId,
    /// What is in hand, or struck with; nothing for an empty hand.
    pub item: Option<ItemTypeId>,
    /// The harm a blow would do, by its `pack:name`; none for a use.
    pub harm: Option<&'a str>,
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
