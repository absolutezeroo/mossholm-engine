//! How creatures have young (ADR 0102, `breeds` of their files). Two of them are ready each by its own file, know the
//! nearest that is, and go to it by a deed; the step `breed` of one of them asks for the birth, which is judged here once
//! all have thought: whatever was true as they thought may not be any more.
//!
//! Nothing is paid unless one is born, and both pay in the tick it is: two that ask for the same birth have one.

use game_persistence::{MAX_CREATURE_TRAITS, StoredTrait};
use game_protocol::CreatureId;
use game_sim::Bodies;
use game_voxel::SubBlockPos;

use super::mind::Draws;
use super::rules::{Breeds, Trait};
use super::senses::{Met, apart};
use super::{
    Came, Comes, Creature, Creatures, Kind, KindId, Kinds, Land, MOST_MET, Over, corners, tell,
};

/// How far from one its mate is looked for, in blocks.
const MATE_WITHIN: f32 = 24.0;
/// How near its mate one has young, from feet to feet, in blocks.
pub(super) const BREEDS_WITHIN: f32 = 3.0;
/// How much farther they may be once all have thought: they move meanwhile.
const DRIFT: f32 = 1.0;
/// How far from the middle of what its parents have a trait is at most: a part of its range, one in so many.
const STRAYS: i32 = 10;

impl Creatures {
    /// The nearest that `id` may have young with now: none unless both are ready, or where there are as many of them as
    /// there may be.
    pub(super) fn partner_of(
        &self,
        (id, creature): (CreatureId, &Creature),
        kind: &Kind,
        (kinds, bodies): (&Kinds, &Bodies),
    ) -> Option<Met> {
        let breeds = kind.rules.breeds.as_ref().filter(|_| creature.ready)?;
        let met = |id: CreatureId, one: &Creature| {
            Some(one.met((id, self.now), kinds.get(one.kind)?, bodies))
        };
        let feet = creature.state.pos;
        if !creature.mind.gathers(self.now) {
            // Of the one it found last, only where it is now.
            let last = creature.mind.herd().partner?.who.creature()?;
            let still = self.all.get(&last).filter(|one| one.ready)?;
            return met(last, still);
        }
        let there = self.chunks_from(corners(feet.block(), MATE_WITHIN.ceil() as i32));
        let nearest = there
            .flat_map(|(_, there)| breeds.with.iter().filter_map(move |kind| there.get(kind)))
            .flatten()
            .filter(|other| **other != id)
            .take(MOST_MET)
            .filter_map(|other| Some((other, self.all.get(other)?)))
            .filter(|(other, one)| self.would_breed((**other, *one), creature.kind, kinds))
            .map(|(other, one)| (apart(one.state.pos, feet), other, one))
            .filter(|(far, ..)| *far <= MATE_WITHIN)
            .min_by(|(far, id, _), (farther, than, _)| far.total_cmp(farther).then(id.cmp(than)));
        let (_, other, one) = nearest?;
        (self.crowd(feet, (creature.kind, breeds)) < breeds.most)
            .then(|| met(*other, one))
            .flatten()
    }

    /// Whether `id`, which is `one`, would have young with one of the kind `with` now.
    fn would_breed(&self, (id, one): (CreatureId, &Creature), with: KindId, kinds: &Kinds) -> bool {
        one.ready
            && !self.dying.contains_key(&id)
            && kinds.get(one.kind).is_some_and(|kind| {
                let breeds = kind.rules.breeds.as_ref();
                !one.mind.is_hidden(&kind.rules)
                    && breeds.is_some_and(|breeds| breeds.with.contains(&with))
            })
    }

    /// How many are around `feet` of those that `breeds`, of the kind `own`, speaks of.
    fn crowd(&self, feet: SubBlockPos, (own, breeds): (KindId, &Breeds)) -> usize {
        let named =
            |kind: &KindId| *kind == own || *kind == breeds.young || breeds.with.contains(kind);
        self.chunks_from(corners(feet.block(), breeds.within.ceil() as i32))
            .flat_map(|(_, there)| there)
            .filter(|(kind, _)| named(kind))
            .flat_map(|(_, ids)| ids)
            .filter_map(|id| self.all.get(id))
            .filter(|one| apart(one.state.pos, feet) <= breeds.within)
            .take(breeds.most)
            .count()
    }

    /// Has each pair of `asked` have its young, the first of the two by its own file, if it still may.
    pub(super) fn births(
        &mut self,
        asked: Vec<(CreatureId, CreatureId)>,
        kinds: &Kinds,
        (land, over): (Land<'_>, Over<'_>),
    ) {
        for (id, with) in asked {
            self.gives_birth((id, with), kinds, (land, over));
        }
    }

    fn gives_birth(
        &mut self,
        (id, with): (CreatureId, CreatureId),
        kinds: &Kinds,
        (land, over): (Land<'_>, Over<'_>),
    ) -> Option<()> {
        // As they are now, not as they were at the last thought of each.
        for parent in [id, with] {
            let ready = self.asked(parent, kinds, (land, over), Creature::is_ready)?;
            self.all.get_mut(&parent)?.ready = ready;
        }
        let (one, other) = (self.all.get(&id)?, self.all.get(&with)?);
        let (kind, others) = (kinds.get(one.kind)?, kinds.get(other.kind)?);
        let feet = one.state.pos;
        let may = id != with
            && self.would_breed((id, one), other.kind, kinds)
            && self.would_breed((with, other), one.kind, kinds)
            && apart(feet, other.state.pos) <= BREEDS_WITHIN + DRIFT;
        let breeds = kind.rules.breeds.as_ref().filter(|_| may)?;
        let room = breeds
            .most
            .saturating_sub(self.crowd(feet, (one.kind, breeds)));
        let mother = one.row?.key;
        // Another at each birth, and the same after a restart from the same state.
        let mut draws = Draws::new(mother.get().cast_unsigned() ^ self.clock.rotate_left(32));
        let (coat, its_coat) = (tell::own(id, one), tell::own(with, other));
        let (its, those) = (one.mind.traits().to_vec(), other.mind.traits().to_vec());
        let parents = [
            (kind.rules.traits.as_slice(), its.as_slice()),
            (others.rules.traits.as_slice(), those.as_slice()),
        ];
        let born = (draws.between(breeds.count) as usize).min(room);
        let young = kinds.get(breeds.young)?;
        let mut came = Vec::new();
        for _ in 0..born {
            // Where its mother stands, or it would go through walls: they step aside.
            let comes = Comes {
                feet,
                yaw: draws.yaw(),
                passing: None,
            };
            let made = self.make_as((breeds.young, young), comes, land, self.kept.most);
            let Ok(number) = made else {
                break;
            };
            let traits = inherits(parents, &mut draws);
            let one = self.all.get_mut(&number)?;
            if let Some(row) = &mut one.row {
                row.mother = Some(mother);
                row.coat = Some(if draws.below(2) == 0 { coat } else { its_coat });
            }
            one.born_with(young, traits, (number, self.now));
            self.marks(number, kinds, (land, over));
            came.push(number);
        }
        if came.is_empty() {
            return None;
        }
        for (parent, rules) in [(id, &kind.rules), (with, &others.rules)] {
            let now = self.now;
            let one = self.all.get_mut(&parent)?;
            let pays = rules.breeds.iter().flat_map(|breeds| &breeds.gauges);
            for &(gauge, by) in pays {
                one.mind.add(rules, gauge, by, now);
            }
            one.mind.parts();
            one.ready = false;
            // In the same frame as the row of its young.
            self.write_by(parent, now);
            self.thinks_soon(parent);
        }
        for number in came {
            self.came(number, young, Came::Born);
        }
        Some(())
    }
}

/// What one has from its two parents, each with the traits of its kind and what they are for it: of each, the middle, give or
/// take a part of what there may be.
fn inherits(parents: [(&[Trait], &[i32]); 2], draws: &mut Draws) -> Vec<StoredTrait> {
    let mut all: Vec<StoredTrait> = Vec::new();
    for (traits, values) in parents {
        for (one, value) in traits.iter().zip(values) {
            let is_there = all.iter().any(|there| there.name == *one.name);
            if is_there || all.len() >= MAX_CREATURE_TRAITS {
                continue;
            }
            let of = |(traits, values): (&[Trait], &[i32])| {
                let at = traits.iter().position(|other| other.name == one.name)?;
                values.get(at).copied()
            };
            // Under this name for the other parent too, or this one's alone.
            let [first, second] = parents.map(|parent| of(parent).unwrap_or(*value));
            let strays = (one.to - one.from) / STRAYS;
            let value = first.midpoint(second) + draws.within(-strays, strays);
            all.push(StoredTrait {
                name: one.name.to_string(),
                value: value.clamp(one.from, one.to),
            });
        }
    }
    all
}

#[cfg(test)]
mod tests;
