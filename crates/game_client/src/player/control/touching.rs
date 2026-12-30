//! A press of use on a creature (ADR 0102): one under the crosshair, nearer than any block, whose kind takes what is in
//! hand. With anything else in hand the creature is not there: one eats and builds beside a herd.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_net::IntentChannel;
use game_protocol::{ClientIntent, CreatureId};
use game_sim::Tick;
use game_voxel::ItemTypeId;

use super::editing::Senders;
use crate::creatures::Creatures;
use crate::local_player::LocalHand;
use crate::net::CreaturesTake;
use crate::player::aim::TargetedCreature;

/// What a press on a creature is judged from.
#[derive(SystemParam)]
pub(crate) struct Touching<'w> {
    aimed: Option<Res<'w, TargetedCreature>>,
    creatures: Option<Res<'w, Creatures>>,
    take: Option<Res<'w, CreaturesTake>>,
    hand: Option<ResMut<'w, LocalHand>>,
}

impl Touching<'_> {
    /// The creature that a press with `item`, or an empty hand, is for.
    fn is_for(&self, item: Option<ItemTypeId>) -> Option<CreatureId> {
        let id = self.aimed.as_ref()?.0?;
        let kind = &self.creatures.as_ref()?.get(id)?.kind;
        (self.take.as_ref()?.takes(kind, item)).then_some(id)
    }

    /// Tells the server of a press with `item`, or an empty hand, if it is for a creature; whether it is.
    pub fn press(
        &mut self,
        item: Option<ItemTypeId>,
        tick: Tick,
        senders: &mut Senders<'_, '_>,
    ) -> bool {
        let Some(creature) = self.is_for(item) else {
            return false;
        };
        if let Ok(mut sender) = senders.single_mut() {
            sender.send::<IntentChannel>(ClientIntent::UseOn {
                tick: tick.0,
                item,
                creature,
            });
            // The arm goes at once: what the creature does of it is the server's word.
            if let Some(hand) = &mut self.hand {
                hand.used = hand.used.wrapping_add(1);
            }
        }
        true
    }
}
