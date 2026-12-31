//! What the world does to creatures (ADR 0101), by the rules it has for players ([`crate::gauges`]): the fall that ends, the
//! fluid one is in, with the statuses it gives and ends, and the blocks it touches.
//!
//! No creature is looked at without a reason: one whose body moves, every few ticks; one that comes to rest, or that something
//! changed beside, once; and one that is harmed where it is, as often as that harms.

use std::collections::BTreeSet;

use game_protocol::{CreatureId, MoveInput};
use game_sim::{Fall, TICK_HZ, fluid_contact};
use game_voxel::SubBlockPos;

use super::harmed::DiesOf;
use super::{Creature, Creatures, Kinds, Land};
use crate::gauges::{BodyRules, Where, WorldHarm, harms_landing, harms_there};

/// Every how many ticks what one that moves touches is looked at: it goes less than a block meanwhile.
const LOOKED_EVERY: u64 = 5;

/// Every how many ticks a fluid that gives a status is asked again for one that rests in it.
const GIVEN_EVERY: u64 = TICK_HZ as u64;

/// What one took of the world, and what it may take next.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Suffers {
    fall: Fall,
    /// The kinds that harmed it where it is, each with the first tick it may again.
    next: Vec<(u16, u64)>,
    /// When it is looked at again, as noted in [`Creatures::burns`].
    again: Option<u64>,
}

impl Creatures {
    /// The world harms those that moved in the tick and those it harms already, but for those whose feet are where `spares`
    /// holds.
    pub(super) fn suffer(
        &mut self,
        kinds: &Kinds,
        land: Land<'_>,
        rules: &BodyRules,
        spares: impl Fn(SubBlockPos) -> bool,
    ) {
        let now = self.now;
        let went = std::mem::take(&mut self.went);
        let mut due = BTreeSet::new();
        for &(id, was) in &went {
            let turn = (now + u64::from(id.0)).is_multiple_of(LOOKED_EVERY);
            if was.is_none() || turn {
                due.insert(id);
            }
            if let Some(was) = was {
                self.lands((id, was), kinds, land, (rules, &spares));
            }
        }
        self.went = went;
        while let Some(&(at, id)) = self.burns.first() {
            if at > now {
                break;
            }
            self.burns.pop_first();
            due.insert(id);
        }
        for id in due {
            self.touches(id, kinds, land, (rules, &spares));
        }
    }

    /// `id` was at `was` until this tick: what its fall does to it, if one ends.
    fn lands(
        &mut self,
        (id, was): (CreatureId, SubBlockPos),
        kinds: &Kinds,
        land: Land<'_>,
        (rules, spares): (&BodyRules, &impl Fn(SubBlockPos) -> bool),
    ) {
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        let Some(kind) = kinds.get(creature.kind) else {
            return;
        };
        let state = &creature.state;
        let fall = &mut creature.suffers.fall;
        if state.movement.on_ground && !fall.is_on() {
            // It walks: nothing around is read.
            fall.step((was, state.pos), true, false);
            return;
        }
        let body = land.bodies.of(Some(&kind.body_in(state.posture)));
        let contact = fluid_contact(land.world, land.blocks, body.aabb(state.pos));
        let place = Where {
            world: land.world,
            registry: land.blocks,
            body: &body,
            places: (was, state.pos),
            movement: &state.movement,
            sneaks: false,
            fluid: contact.flatten().map(|contact| contact.fluid),
        };
        let harms = harms_landing(rules, &place, fall);
        if spares(state.pos) {
            return;
        }
        for harm in harms {
            self.takes_from_world(id, harm, kinds, rules);
        }
    }

    /// What `id` is in or against harms it, and it is looked at again for as long as it does.
    fn touches(
        &mut self,
        id: CreatureId,
        kinds: &Kinds,
        land: Land<'_>,
        (rules, spares): (&BodyRules, &impl Fn(SubBlockPos) -> bool),
    ) {
        let now = self.now;
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        if let Some(noted) = creature.suffers.again.take() {
            self.burns.remove(&(noted, id));
        }
        // Far from every player nothing happens to it; it is looked at again as it wakes.
        if creature.thinks.is_none() || self.dying.contains_key(&id) {
            return;
        }
        let Some(kind) = kinds.get(creature.kind) else {
            return;
        };
        let Creature { state, suffers, .. } = creature;
        let body = land.bodies.of(Some(&kind.body_in(state.posture)));
        // Beside what is not loaded, it is not known what it is in.
        let Some(contact) = fluid_contact(land.world, land.blocks, body.aabb(state.pos)) else {
            return;
        };
        let place = Where {
            world: land.world,
            registry: land.blocks,
            body: &body,
            places: (state.pos, state.pos),
            movement: &state.movement,
            sneaks: state.movement.prev_buttons & MoveInput::SNEAK != 0,
            fluid: contact.map(|contact| contact.fluid),
        };
        suffers.next.retain(|(_, next)| now < *next);
        let spared = spares(state.pos);
        let (mut harms, mut again) = (Vec::new(), None::<u64>);
        for harm in harms_there(rules, &place) {
            let waits = suffers.next.iter().find(|(kind, _)| *kind == harm.kind);
            let next = match waits {
                Some((_, next)) => *next,
                None => now + u64::from(harm.every.max(1)),
            };
            if waits.is_none() && !spared {
                suffers.next.push((harm.kind, next));
                harms.push(harm);
            }
            again = Some(again.map_or(next, |again| again.min(next)));
        }
        // A fluid that gives something gives it for as long as one is in it.
        let gives = (place.fluid.and_then(|fluid| rules.flow.contact(fluid)))
            .is_some_and(|contact| contact.gives.is_some());
        let soon = gives.then_some(now + GIVEN_EVERY);
        let again = again.into_iter().chain(soon).min();
        suffers.again = again;
        self.burns.extend(again.map(|again| (again, id)));
        for harm in harms {
            self.takes_from_world(id, harm, kinds, rules);
        }
        let of = contact.and_then(|contact| rules.flow.contact(contact.fluid));
        for ended in of.iter().flat_map(|of| &of.ends) {
            // Nothing is done if it does not have it.
            self.take_status(id, ended, (rules, kinds)).ok();
        }
        if let Some(status) = of.and_then(|of| of.gives.as_deref()).filter(|_| !spared) {
            self.renew_status(id, status, (rules, kinds));
        }
    }

    fn takes_from_world(
        &mut self,
        id: CreatureId,
        WorldHarm { kind, amount, .. }: WorldHarm,
        kinds: &Kinds,
        rules: &BodyRules,
    ) {
        if let Some(harm) = rules.kind(kind) {
            self.harm_by(id, (harm, amount), (None, DiesOf::Itself), kinds);
        }
    }
}

#[cfg(test)]
mod tests;
