//! What creatures hear besides steps: the calls of others, which move the gauges of those that heed them, and
//! the players at work. A call is made as one thinks and heard at the next tick, after all have thought: in
//! which order they do changes nothing.

use std::collections::BTreeSet;

use bevy::prelude::debug;
use game_protocol::{ActName, CreatureId, PlayerId};
use game_sim::TICK_HZ;
use game_voxel::SubBlockPos;

use super::mind::Heard;
use super::senses::{MOST_HEARD, Met, Other, apart};
use super::{Creatures, KindId, Kinds, MOST_HEARS, corners};

/// How long a block broken or placed is heard, in ticks: one that just looked about it hears it at its next
/// look.
const WORK_LASTS: u64 = TICK_HZ as u64;
/// Within this many blocks and ticks of the last, it is the same work again.
const SAME_WITHIN: f32 = 8.0;
const SAME_FOR: u64 = 30 * TICK_HZ as u64;
/// What each time leaves of how far it is heard, and what is left of it at least.
const USED_TO: f32 = 0.85;
const NEVER_USED_TO: f32 = 0.25;

/// How long one that called is heard by those that look about them, in ticks.
const CALL_LASTS: u64 = TICK_HZ as u64;
/// No call is heard farther, however well one hears, in blocks: as far as anything is sensed.
const MOST_REACHED: f32 = 48.0;
/// How many hear one call.
const MOST_HEARERS: usize = 64;
/// When more would, those of one ring this wide around the caller, in blocks, are as near as each other: the
/// one that heard nothing for the longest goes first.
const AS_NEAR: f32 = 8.0;

/// A player at work.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Noise {
    /// The tick it was last at it, and where it began.
    last: u64,
    from: Option<SubBlockPos>,
    /// How many times since, nearly in the same place.
    times: u16,
    /// Since the last tick.
    is_new: bool,
}

impl Noise {
    fn is_heard(&self, now: u64) -> bool {
        now < self.last + WORK_LASTS
    }

    /// How far it is heard, in blocks, by one that hears at 1, `at_first` being what it was the first time.
    fn loud(&self, at_first: f32) -> f32 {
        at_first * USED_TO.powi(self.times.into()).max(NEVER_USED_TO)
    }

    /// It comes from `feet` now.
    fn comes_from(&mut self, feet: SubBlockPos) {
        if (self.from).is_some_and(|from| apart(from, feet) <= SAME_WITHIN) {
            self.times = self.times.saturating_add(1);
        } else {
            (self.from, self.times) = (Some(feet), 0);
        }
        self.is_new = false;
    }
}

/// The last call of a creature, as those that look about them hear it.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) struct Called {
    reaches: f32,
    until: u64,
}

impl Called {
    /// How far it is heard at the tick `now`, in blocks.
    pub fn loud(self, now: u64) -> f32 {
        if now < self.until { self.reaches } else { 0.0 }
    }
}

/// One that makes the call `call` of its kind, about somebody or not.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Calls {
    pub id: CreatureId,
    pub call: usize,
    pub about: Option<Met>,
}

impl Creatures {
    /// `player` broke or placed a block: it is heard from far, at the next tick.
    pub(crate) fn hear_work(&mut self, player: PlayerId) {
        if self.all.is_empty() {
            return;
        }
        let now = self.now;
        let noise = self.noisy.entry(player).or_insert(Noise {
            last: now,
            from: None,
            times: 0,
            is_new: true,
        });
        (noise.last, noise.is_new) = (now, true);
    }

    /// The players as they are now. Those that hear one at work look about them at once.
    pub(super) fn meet(&mut self, mut players: Vec<Met>, kinds: &Kinds) {
        let now = self.now;
        self.noisy.retain(|_, noise| now < noise.last + SAME_FOR);
        let mut alarmed = BTreeSet::new();
        for met in &mut players {
            let Other::Player(player) = met.who else {
                continue;
            };
            let Some(noise) = self.noisy.get_mut(&player) else {
                continue;
            };
            let is_new = noise.is_new;
            if is_new {
                noise.comes_from(met.feet);
            }
            if !noise.is_heard(now) {
                continue;
            }
            let loud = noise.loud(met.works);
            met.loud = met.loud.max(loud);
            if !is_new {
                continue;
            }
            // As far as the one that hears best.
            let blocks = (loud * MOST_HEARS).min(MOST_HEARD).ceil() as i32;
            for (_, there) in self.chunks_from(corners(met.feet.block(), blocks)) {
                for (&kind, ids) in there {
                    let hears = (kinds.get(kind))
                        .filter(|kind| kind.rules.matters.players)
                        .and_then(|kind| kind.rules.senses.as_ref())
                        .map_or(0.0, |senses| senses.hears);
                    alarmed.extend(ids.iter().copied().filter(|id| {
                        self.all.get(id).is_some_and(|creature| {
                            apart(creature.state.pos, met.feet) < loud * hears
                        })
                    }));
                }
            }
        }
        self.players = players;
        let at = self.now + 1;
        for id in alarmed {
            let hears = self
                .all
                .get_mut(&id)
                .is_some_and(|creature| creature.thinks.is_some() && creature.mind.alarm(at));
            if hears {
                self.thinks_soon(id);
            }
        }
    }

    /// `calls` are made: those that heed one hear of it, and the clients.
    pub(super) fn make_calls(&mut self, calls: Vec<Calls>, kinds: &Kinds) {
        for Calls { id, call, about } in calls {
            let now = self.now;
            let Some(caller) = self.all.get_mut(&id) else {
                continue;
            };
            let kind = caller.kind;
            let Some(call) = (kinds.get(kind)).and_then(|kind| kind.rules.calls.get(call)) else {
                continue;
            };
            caller.called = Called {
                reaches: call.reaches,
                until: now + CALL_LASTS,
            };
            let from = caller.state.pos;
            self.called.push((id, call.name.clone()));
            let heard = Heard {
                call: call.name.clone(),
                kind,
                about,
            };
            let hearers = self.hearers((id, kind), (&call.name, call.reaches), from, kinds);
            for hearer in hearers {
                let Some(creature) = self.all.get_mut(&hearer) else {
                    continue;
                };
                let mut heard = heard.clone();
                // Nobody learns of itself.
                heard.about = about.filter(|met| met.who != Other::Creature(hearer));
                creature.mind.hear(heard);
                creature.heard = Some(now);
                creature.mind.alarm(now + 1);
                self.thinks_soon(hearer);
            }
        }
    }

    /// Those that heed the call `name` of `caller`, made at `from` and heard as far as it `reaches`. In a crowd
    /// the nearest do, and those as near as each other in turn: never the same ones left out each time.
    fn hearers(
        &self,
        (caller, of): (CreatureId, KindId),
        (name, reaches): (&ActName, f32),
        from: SubBlockPos,
        kinds: &Kinds,
    ) -> Vec<CreatureId> {
        let most = (reaches * MOST_HEARS).min(MOST_REACHED);
        let mut hearers: Vec<_> = self
            .chunks_from(corners(from.block(), most.ceil() as i32))
            .flat_map(|(_, there)| there)
            .filter_map(|(kind, ids)| {
                let rules = &kinds.get(*kind)?.rules;
                let heeds =
                    |heeds: &super::rules::Heeds| heeds.call == *name && heeds.of.contains(&of);
                let senses = rules.senses.as_ref()?;
                (rules.heeds.iter().any(heeds)).then_some((rules, senses, ids))
            })
            .flat_map(|(rules, senses, ids)| ids.iter().map(move |id| (rules, senses, *id)))
            .filter_map(|(rules, senses, id)| {
                let creature = self.all.get(&id).filter(|_| id != caller)?;
                let asleep = creature.mind.is_asleep(rules);
                let hears = senses.hears * if asleep { senses.asleep } else { 1.0 };
                let far = apart(creature.state.pos, from);
                let does = creature.thinks.is_some() && far <= (reaches * hears).min(MOST_REACHED);
                // Of two lengths, the longer has the greater bits.
                does.then_some(((far / AS_NEAR) as u32, creature.heard, far.to_bits(), id))
            })
            .collect();
        if hearers.len() > MOST_HEARERS {
            debug!(
                call = name.as_str(),
                would = hearers.len(),
                do_hear = MOST_HEARERS,
                "a call in a crowd is not heard by all that heed it"
            );
            hearers.sort_unstable();
            hearers.truncate(MOST_HEARERS);
        }
        hearers.into_iter().map(|(.., id)| id).collect()
    }
}

#[cfg(test)]
mod tests;
