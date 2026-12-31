//! Those a creature keeps to: which others are of its group, who leads it, and the one whose place it stands
//! in. Nothing of it is kept but whom it found last: the oldest of those around leads, so all of them find the
//! same one without a word.

use game_protocol::CreatureId;
use game_sim::Bodies;
use game_voxel::SubBlockPos;

use super::rules::Group;
use super::senses::{Met, Other, apart};
use super::{Creature, Creatures, Kind, Kinds, MOST_MET, corners};

/// How often one looks who is of its group, in ticks; between two, it only follows where they are.
pub(super) const GATHERS_EVERY: u64 = 45;
/// How many bodies one looks at for the one it stands in.
const MOST_BODIES: usize = 64;
/// How far from it one still knows where its parent is, in blocks.
const PARENT_WITHIN: f32 = 48.0;
/// The same of its young: they are looked for among all those around it.
const YOUNG_WITHIN: f32 = 24.0;
/// How far its own feet may be from those of one it stands in, in blocks.
const BODIES_WITHIN: i32 = 3;

/// The group of a creature, as it is now.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Herd {
    /// `None`: it leads, or is alone.
    pub leader: Option<Met>,
    /// The nearest of the others.
    pub mate: Option<Met>,
    /// The one it came with or was born of, wherever that one is within [`PARENT_WITHIN`].
    pub parent: Option<Met>,
    /// The nearest that came with it or was born of it, within [`YOUNG_WITHIN`].
    pub young: Option<Met>,
    /// The nearest it may have young with now ([`super::breeds`]).
    pub partner: Option<Met>,
    /// Itself counted.
    pub count: usize,
    /// Whether they were looked for again, or only followed.
    pub is_new: bool,
}

impl Creatures {
    /// The one `id` found last, if it is still there.
    fn still(&self, met: &Met, (kinds, bodies): (&Kinds, &Bodies)) -> Option<Met> {
        let Other::Creature(id) = met.who else {
            return None;
        };
        let creature = self.all.get(&id)?;
        Some(creature.met((id, self.now), kinds.get(creature.kind)?, bodies))
    }

    /// The one `creature` came with or was born of, if it is there and near.
    pub(super) fn parent_of(
        &self,
        creature: &Creature,
        (kinds, bodies): (&Kinds, &Bodies),
    ) -> Option<Met> {
        let id = self.kept.id_of(creature.row?.mother?)?;
        let parent = self.all.get(&id)?;
        let near = apart(parent.state.pos, creature.state.pos) <= PARENT_WITHIN;
        let kind = kinds.get(parent.kind).filter(|_| near)?;
        Some(parent.met((id, self.now), kind, bodies))
    }

    /// The nearest of the young of `creature`: the one it found last between two looks for them.
    pub(super) fn young_of(
        &self,
        creature: &Creature,
        (kinds, bodies): (&Kinds, &Bodies),
    ) -> Option<Met> {
        let own = creature.row?.key;
        if !creature.mind.gathers(self.now) {
            let before = creature.mind.herd().young?;
            return self.still(&before, (kinds, bodies));
        }
        let feet = creature.state.pos;
        let there = self.chunks_from(corners(feet.block(), YOUNG_WITHIN.ceil() as i32));
        let nearest = there
            .flat_map(|(_, there)| there.values().flatten())
            .take(MOST_MET)
            .filter_map(|id| Some((id, self.all.get(id)?)))
            .filter(|(_, one)| one.row.is_some_and(|row| row.mother == Some(own)))
            // One that grew up looks after itself.
            .filter(|(_, one)| {
                (kinds.get(one.kind)).is_some_and(|kind| kind.rules.grows.is_some())
            })
            .map(|(id, one)| (apart(one.state.pos, feet), id, one))
            .filter(|(far, ..)| *far <= YOUNG_WITHIN)
            .min_by(|(far, id, _), (farther, than, _)| far.total_cmp(farther).then(id.cmp(than)));
        let (_, id, one) = nearest?;
        Some(one.met((*id, self.now), kinds.get(one.kind)?, bodies))
    }

    /// The group of `creature`, which keeps to `group`.
    pub(super) fn herd_of(
        &self,
        (id, creature): (CreatureId, &Creature),
        group: &Group,
        known: (&Kinds, &Bodies),
    ) -> Herd {
        let before = creature.mind.herd();
        if !creature.mind.gathers(self.now) {
            let still = |met: Option<Met>| met.map(|met| self.still(&met, known));
            let (leader, mate) = (still(before.leader), still(before.mate));
            // One of them is gone: another is looked for now.
            if leader != Some(None) && mate != Some(None) {
                return Herd {
                    leader: leader.flatten(),
                    mate: mate.flatten(),
                    parent: None,
                    young: None,
                    partner: None,
                    count: before.count,
                    is_new: false,
                };
            }
        }
        self.gather((id, creature), group, known)
    }

    /// Looks for them all: the oldest first, so many to a group.
    fn gather(
        &self,
        (id, creature): (CreatureId, &Creature),
        group: &Group,
        known: (&Kinds, &Bodies),
    ) -> Herd {
        let feet = creature.state.pos;
        let there = self.chunks_from(corners(feet.block(), group.within.ceil() as i32));
        let mut all: Vec<_> = there
            .flat_map(|(_, there)| group.kinds.iter().filter_map(move |kind| there.get(kind)))
            .flatten()
            .filter(|other| **other != id)
            .take(MOST_MET)
            .filter_map(|other| Some((other, self.all.get(other)?)))
            .map(|(other, one)| (age(*other, one), apart(one.state.pos, feet)))
            .filter(|(_, far)| *far <= group.within)
            .collect();
        let own = age(id, creature);
        all.push((own, 0.0));
        all.sort_by_key(|(age, _)| *age);
        let place = all.iter().position(|(age, _)| *age == own).unwrap_or(0);
        let first = place / group.most * group.most;
        let these = all.iter().skip(first).take(group.most);
        let met = |id: CreatureId| {
            let one = self.all.get(&id)?;
            Some(one.met((id, self.now), known.0.get(one.kind)?, known.1))
        };
        let mut others = these.clone().filter(|(age, _)| *age != own);
        let leads = first == place;
        let nearest = (others.clone()).min_by(|(_, far), (_, farther)| far.total_cmp(farther));
        Herd {
            leader: (others.next().filter(|_| !leads)).and_then(|((.., id), _)| met(*id)),
            mate: nearest.and_then(|((.., id), _)| met(*id)),
            parent: None,
            young: None,
            partner: None,
            count: these.count(),
            is_new: true,
        }
    }

    /// The feet of another whose body `creature` stands in, and that came before it: one of two steps aside.
    pub(super) fn stands_in(
        &self,
        (id, creature): (CreatureId, &Creature),
        kind: &Kind,
        (kinds, bodies): (&Kinds, &Bodies),
    ) -> Option<SubBlockPos> {
        let body = |one: &Creature, kind: &Kind| {
            let body = bodies.of(Some(&kind.body_in(one.state.posture)));
            body.aabb(one.state.pos)
        };
        let own = body(creature, kind);
        self.chunks_from(corners(creature.state.pos.block(), BODIES_WITHIN))
            .flat_map(|(_, there)| there.values().flatten())
            .take(MOST_BODIES)
            .filter(|other| **other < id)
            .filter_map(|other| self.all.get(other))
            .find(|other| (kinds.get(other.kind)).is_some_and(|it| body(other, it).overlaps(own)))
            .map(|other| other.state.pos)
    }
}

/// The oldest first, those that only pass after all that stay.
type Age = (bool, Option<game_persistence::CreatureKey>, CreatureId);

fn age(id: CreatureId, creature: &Creature) -> Age {
    let key = creature.row.map(|row| row.key);
    (key.is_none(), key, id)
}

#[cfg(test)]
mod tests;
