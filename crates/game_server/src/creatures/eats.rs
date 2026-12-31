//! Creatures that eat what lies on the ground (ADR 0102): the step `eat_item` of a deed. Its mind finds a stack
//! ([`super::over::Over::lying`]) and goes to it; once beside it, it asks for one of the stack, which the item system takes
//! here, in the frame's batch: of two that ask for the last one, one has it, and the step of the other fails.

use bevy::prelude::*;
use game_protocol::{CreatureId, LyingId};
use game_voxel::SubBlockPos;

use super::Creatures;
use crate::inventory::ItemSystem;

/// How many ask at most between two frames: one past it waits for nothing, and gives up.
const MOST_ASKING: usize = 1024;

impl Creatures {
    /// `id` is to have one of the stack `stack`.
    pub(super) fn asks_to_eat(&mut self, id: CreatureId, stack: LyingId) {
        if self.eats.len() < MOST_ASKING {
            self.eats.push((id, stack));
        }
    }

    /// Those that ask since the last call, but for one that is no more, dies, or does something else by now: each with where
    /// it stands.
    pub(super) fn take_eaters(&mut self) -> Vec<(CreatureId, LyingId, SubBlockPos)> {
        let asked = std::mem::take(&mut self.eats).into_iter();
        let waits = |(id, stack): (CreatureId, LyingId)| {
            let creature = self.all.get(&id)?;
            let waits = creature.mind.waits_to_eat() && !self.dying.contains_key(&id);
            waits.then_some((id, stack, creature.state.pos))
        };
        asked.filter_map(waits).collect()
    }

    /// Whether `id` had what it asked for: it goes on from its next thought.
    pub(super) fn has_eaten(&mut self, id: CreatureId, ate: bool) {
        if let Some(creature) = self.all.get_mut(&id) {
            creature.mind.has_eaten(ate);
        }
        self.thinks_soon(id);
    }
}

/// Gives each creature that asks for it one of the stack that lies beside it.
pub(crate) fn eat_lying(mut items: ItemSystem<'_, '_>, creatures: Option<ResMut<'_, Creatures>>) {
    // Read first: a write would mark it changed at every tick.
    let Some(mut creatures) = creatures.filter(|creatures| !creatures.eats.is_empty()) else {
        return;
    };
    for (id, stack, to) in creatures.take_eaters() {
        let ate = items.eat_lying(stack, to).is_ok();
        creatures.has_eaten(id, ate);
    }
}

#[cfg(test)]
mod tests;
