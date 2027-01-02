//! Creatures that eat what lies on the ground (ADR 0102): the step `eat_item` of a deed. Its mind finds a stack
//! ([`super::over::Over::lying`]) and goes to it; once beside it, it asks for one of the stack, which the item system takes
//! here, in the frame's batch: of two that ask for the last one, one has it, and the step of the other fails. Those that break or open
//! blocks ask and wait alike; the edits do it (`edit/frame/creatures.rs`).

use bevy::prelude::*;
use game_protocol::{CreatureId, LyingId};
use game_voxel::SubBlockPos;

use super::Creatures;
use crate::edit::Work;
use crate::inventory::ItemSystem;
use crate::realm::Realms;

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
            let waits = creature.mind.waits_for_answer().is_some() && !self.dying.contains_key(&id);
            waits.then_some((id, stack, creature.state.pos))
        };
        asked.filter_map(waits).collect()
    }

    /// One asks for something of the blocks against it.
    pub(super) fn asks_to_work(&mut self, work: Work) {
        if self.works.len() < MOST_ASKING {
            self.works.push(work);
        }
    }

    /// Adds to `works` what was asked of the blocks since the last call, and takes away what nobody waits for any more: one that is
    /// gone, dies, was struck or gave up. Past the most that wait, one is refused at once.
    pub(crate) fn take_works(&mut self, works: &mut Vec<Work>) {
        works.append(&mut self.works);
        works.retain(|work| self.waits_for(work));
        for work in works.split_off(works.len().min(MOST_ASKING)) {
            self.is_answered(work.by, false);
        }
    }

    fn waits_for(&self, work: &Work) -> bool {
        let waits = (self.all.get(&work.by)).and_then(|it| it.mind.waits_for_answer());
        waits == Some(work.number) && !self.dying.contains_key(&work.by)
    }

    /// Whether what `work` asked for was `done`; nothing for one that no longer waits for it.
    pub(crate) fn has_worked(&mut self, work: &Work, done: bool) {
        if self.waits_for(work) {
            self.is_answered(work.by, done);
        }
    }

    /// Whether `id` had what it asked for, or did it: it goes on from its next thought.
    pub(super) fn is_answered(&mut self, id: CreatureId, ate: bool) {
        if let Some(creature) = self.all.get_mut(&id) {
            creature.mind.is_answered(ate);
        }
        self.thinks_soon(id);
    }
}

/// Gives each creature that asks for it one of the stack that lies beside it.
pub(crate) fn eat_lying(
    mut items: ItemSystem<'_, '_>,
    mut realms: Realms<'_, '_, Option<&'static mut Creatures>>,
) {
    for &realm in &*realms.numbers() {
        // Read first: a write would mark it changed at every tick.
        let creatures = realms.get_mut(realm).flatten();
        let Some(mut creatures) = creatures.filter(|creatures| !creatures.eats.is_empty()) else {
            continue;
        };
        for (id, stack, to) in creatures.take_eaters() {
            let ate = items.eat_lying(realm, stack, to).is_ok();
            creatures.is_answered(id, ate);
        }
    }
}

#[cfg(test)]
mod tests;
