//! The blows of creatures (ADR 0097, ADR 0101): a mind says that one lands, and on whom; once all have thought and
//! their bodies moved, each strikes, or is missed, by where both are then. So which of them thinks first changes
//! nothing, and two may kill each other.
//!
//! A creature that is struck is harmed as by a player's weapon ([`super::harmed`]). What strikes a player is handed to
//! who keeps its gauges ([`crate::gauges::StruckPlayers`]): what its mode, its statuses and a safe place spare it is
//! told there.

use std::num::NonZeroU8;

use game_protocol::CreatureId;
use game_sim::struck;
use game_voxel::{Aabb, SUB_BLOCK_UNITS, SubBlockPos};

use super::harmed::DiesOf;
use super::mind::{Quarry, between};
use super::senses::{Met, Other};
use super::way::yaw_to;
use super::{Creatures, Kinds, Land, Throws};
use crate::gauges::StruckPlayer;
use crate::mechanisms::TouchRules;

/// How much farther than it reaches a blow still strikes, in blocks: both moved since it began.
const REACH_SLACK: f32 = 0.5;
/// How far the way to who is struck is looked at, in units: past any body and any reach.
const IN_SIGHT: i32 = 16 * SUB_BLOCK_UNITS;
/// The same for what is thrown: past the farthest that a file may say.
const THROWN_IN_SIGHT: i32 = 48 * SUB_BLOCK_UNITS;
/// How long a kill is known to those that were after it, in ticks.
pub(super) const KILL_KNOWN: u64 = 90;

/// What a creature throws in the tick.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Shot {
    pub by: CreatureId,
    pub throws: Throws,
    /// From its eyes to the body it is thrown at.
    pub way: (SubBlockPos, SubBlockPos),
    /// What it takes of what its projectile says, in percent, by the statuses of who throws it.
    pub strength: u32,
}

/// A blow that lands in the tick.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Lands {
    pub id: CreatureId,
    /// Among the strikes of its kind.
    pub by: usize,
    pub who: Other,
}

impl Creatures {
    /// What became of `who`, that a creature is after.
    pub(super) fn quarry(&self, who: Other, kinds: &Kinds, land: Land<'_>) -> Quarry {
        if let Some(met) = self.found_at(who, kinds, land) {
            return Quarry::There(met);
        }
        match who {
            Other::Creature(id) if self.killed.contains_key(&id) => Quarry::Killed,
            _ => Quarry::Lost,
        }
    }

    /// `who` as it is now, if anybody finds it.
    pub(super) fn found_at(&self, who: Other, kinds: &Kinds, land: Land<'_>) -> Option<Met> {
        match who {
            Other::Player(_) => self.players.iter().find(|met| met.who == who).copied(),
            Other::Creature(id) => {
                let creature = self.all.get(&id)?;
                let kind = kinds.get(creature.kind)?;
                let met = || creature.met((id, self.now), kind, land.bodies);
                (!creature.mind.is_hidden(&kind.rules)).then(met)
            }
        }
    }

    /// Whether nothing is between `id` and `quarry`, if it is to throw something at it and is near enough.
    pub(super) fn is_clear(
        &self,
        id: CreatureId,
        quarry: Quarry,
        kinds: &Kinds,
        land: Land<'_>,
    ) -> bool {
        let Quarry::There(met) = quarry else {
            return false;
        };
        let found = (self.all.get(&id)).and_then(|it| Some((it, kinds.get(it.kind)?)));
        let Some((creature, kind)) = found else {
            return false;
        };
        let by = (creature.mind.strikes_by()).and_then(|by| kind.rules.strikes.get(by));
        let Some(strike) = by.filter(|strike| strike.throws.is_some()) else {
            return false;
        };
        let state = &creature.state;
        let body = land.bodies.of(Some(&kind.body_in(state.posture)));
        // Farther, it throws nothing whatever it sees: the way there is not looked at.
        if between(&body, state.pos, &met) > strike.reach {
            return false;
        }
        let own = creature.met((id, self.now), kind, land.bodies);
        is_in_sight(land, &own, &met, THROWN_IN_SIGHT)
    }

    /// The blows of the tick strike, but for whom `spares` holds: those that strike players are given back,
    /// and what is thrown is in [`Creatures::shots`].
    pub(super) fn land_blows(
        &mut self,
        kinds: &Kinds,
        land: Land<'_>,
        harms: &TouchRules,
        spares: impl Fn(&Met) -> bool,
    ) -> Vec<StruckPlayer> {
        let mut players = Vec::new();
        // Those of the last tick fly, or nothing does in this world.
        self.shots.clear();
        self.strike_back((kinds, land, harms), &spares, &mut players);
        for Lands { id, by, who } in std::mem::take(&mut self.blows) {
            let Some(attacker) = self.found_at(Other::Creature(id), kinds, land) else {
                continue;
            };
            let kind = (attacker.kind).and_then(|kind| kinds.get(kind));
            let Some((kind, strike)) = kind.and_then(|it| Some((it, it.rules.strikes.get(by)?)))
            else {
                continue;
            };
            let Some(met) =
                (self.found_at(who, kinds, land)).filter(|met| !met.is_nothing && !spares(met))
            else {
                continue;
            };
            let attacking = self.all.get(&id);
            let Some((state, fights)) = attacking.map(|it| (it.state, it.lasts.fights)) else {
                continue;
            };
            if let Some(throws) = &strike.throws {
                if is_in_sight(land, &attacker, &met, THROWN_IN_SIGHT) {
                    self.shots.push(Shot {
                        by: id,
                        throws: throws.clone(),
                        // Over the middle of it: what falls short still meets it.
                        way: (
                            above(&attacker, attacker.eyes),
                            above(&met, met.eyes / 3 * 2),
                        ),
                        strength: u32::try_from(fights.strikes(100)).unwrap_or(0),
                    });
                    if let Some(creature) = self.all.get_mut(&id) {
                        creature.mind.struck_it();
                    }
                }
                continue;
            }
            let amount = fights.strikes(strike.amount);
            let body = land.bodies.of(Some(&kind.body_in(state.posture)));
            let far = between(&body, state.pos, &met);
            if far > strike.reach + REACH_SLACK || !is_in_sight(land, &attacker, &met, IN_SIGHT) {
                continue;
            }
            let Some(number) = harms.kind(&strike.harm) else {
                continue;
            };
            let from = (attacker.feet, toward(attacker.feet, met.feet));
            let strikes = match who {
                Other::Player(player) => {
                    players.push(StruckPlayer {
                        player,
                        harm: number,
                        amount,
                        from,
                        push: strike.push,
                    });
                    true
                }
                Other::Creature(target) => {
                    harms.kinds().get(usize::from(number)).is_some_and(|harm| {
                        let by = (Some(attacker), DiesOf::Hunted(id));
                        let strikes = self.harm_by(target, (harm, amount), by, kinds);
                        if strikes {
                            self.push_from(target, from, strike.push, kinds);
                        }
                        strikes
                    })
                }
            };
            if strikes && let Some(creature) = self.all.get_mut(&id) {
                creature.mind.struck_it();
            }
        }
        players
    }
}

impl Creatures {
    /// Each that was struck since the last call does something back to who did it from near, if its file says so.
    fn strike_back(
        &mut self,
        (kinds, land, harms): (&Kinds, Land<'_>, &TouchRules),
        spares: &impl Fn(&Met) -> bool,
        players: &mut Vec<StruckPlayer>,
    ) {
        for (id, who) in std::mem::take(&mut self.struck_by) {
            let (Some(own), Some(met)) = (
                self.found_at(Other::Creature(id), kinds, land),
                self.found_at(who, kinds, land),
            ) else {
                continue;
            };
            let (Some(kind), Some(creature)) =
                (own.kind.and_then(|kind| kinds.get(kind)), self.all.get(&id))
            else {
                continue;
            };
            let Some(back) = &kind.rules.struck.back else {
                continue;
            };
            let body = land.bodies.of(Some(&kind.body_in(creature.state.posture)));
            let is_near = between(&body, own.feet, &met) <= back.within;
            if !is_near || met.is_nothing || spares(&met) {
                continue;
            }
            let Some(number) = harms.kind(&back.harm) else {
                continue;
            };
            match who {
                Other::Player(player) => players.push(StruckPlayer {
                    player,
                    harm: number,
                    amount: back.amount,
                    from: (own.feet, toward(own.feet, met.feet)),
                    push: 0,
                }),
                Other::Creature(other) => {
                    if let Some(harm) = harms.kinds().get(usize::from(number)) {
                        let by = (Some(own), DiesOf::Hunted(id));
                        self.harm_by(other, (harm, back.amount), by, kinds);
                        // It is no blow: two of a kind would answer each other for ever.
                        self.struck_by.clear();
                    }
                }
            }
        }
    }
}

/// The place `up` units over the feet of `met`.
fn above(met: &Met, up: i32) -> SubBlockPos {
    SubBlockPos {
        y: met.feet.y.saturating_add(up),
        ..met.feet
    }
}

/// The heading from `from` to `to`; any when one is right over the other.
fn toward(from: SubBlockPos, to: SubBlockPos) -> u16 {
    yaw_to(to.x.saturating_sub(from.x), to.z.saturating_sub(from.z))
}

/// Whether no block is between the eyes of `attacker` and the body of `met`: one as low as itself holds a blow too.
/// It is looked for no farther than `reach`, in units.
fn is_in_sight(land: Land<'_>, attacker: &Met, met: &Met, reach: i32) -> bool {
    let eyes = above(attacker, attacker.eyes);
    let blow = game_sim::Blow {
        eyes,
        yaw: toward(attacker.feet, met.feet),
        pitch: 0,
        reach,
        arc: 360,
    };
    let body = Aabb::from_feet(met.feet, met.half, met.eyes);
    !struck(land.world, land.blocks, &blow, [((), body)], NonZeroU8::MIN).is_empty()
}

#[cfg(test)]
mod tests;
