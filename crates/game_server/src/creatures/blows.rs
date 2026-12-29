//! The blows of creatures (ADR 0097, ADR 0101): a mind says that one lands, and on whom; once all have thought and
//! their bodies moved, each strikes, or is missed, by where both are then. So which of them thinks first changes
//! nothing, and two may kill each other.
//!
//! A creature that is struck is harmed as by a player's weapon ([`super::harmed`]). What strikes a player is handed to
//! who keeps its gauges ([`StruckPlayers`]): what its mode, its statuses and a safe place spare it is told there. None
//! is pushed: its client works out how it moves by itself.

use std::num::NonZeroU8;

use bevy::prelude::*;
use game_protocol::{CreatureId, PlayerId};
use game_sim::struck;
use game_voxel::{Aabb, SUB_BLOCK_UNITS, SubBlockPos};

use super::harmed::DiesOf;
use super::mind::{Quarry, between};
use super::senses::{Met, Other};
use super::way::yaw_to;
use super::{Creatures, Kinds, Land};
use crate::mechanisms::TouchRules;

/// How much farther than it reaches a blow still strikes, in blocks: both moved since it began.
const REACH_SLACK: f32 = 0.5;
/// How far the way to who is struck is looked at, in units: past any body and any reach.
const IN_SIGHT: i32 = 16 * SUB_BLOCK_UNITS;
/// How long a kill is known to those that were after it, in ticks.
pub(super) const KILL_KNOWN: u64 = 90;

/// A blow that lands in the tick.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Lands {
    pub id: CreatureId,
    /// Among the strikes of its kind.
    pub by: usize,
    pub who: Other,
}

/// A blow that strikes a player.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct StruckPlayer {
    pub player: PlayerId,
    /// The kind of harm, by its number.
    pub harm: u16,
    /// In thousandths.
    pub amount: i32,
}

/// The players that creatures struck, until it is done to them ([`crate::gauges`]).
#[derive(Resource, Default, Debug)]
pub(crate) struct StruckPlayers(pub Vec<StruckPlayer>);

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
    fn found_at(&self, who: Other, kinds: &Kinds, land: Land<'_>) -> Option<Met> {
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

    /// The blows of the tick strike, but for whom `spares` holds: those that strike players are given back.
    pub(super) fn land_blows(
        &mut self,
        kinds: &Kinds,
        land: Land<'_>,
        harms: &TouchRules,
        spares: impl Fn(&Met) -> bool,
    ) -> Vec<StruckPlayer> {
        let mut players = Vec::new();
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
            let Some(state) = self.all.get(&id).map(|creature| creature.state) else {
                continue;
            };
            let body = land.bodies.of(Some(&kind.body_in(state.posture)));
            let far = between(&body, state.pos, &met);
            if far > strike.reach + REACH_SLACK || !is_in_sight(land, &attacker, &met) {
                continue;
            }
            let Some(number) = harms.kind(&strike.harm) else {
                continue;
            };
            let strikes = match who {
                Other::Player(player) => {
                    players.push(StruckPlayer {
                        player,
                        harm: number,
                        amount: strike.amount,
                    });
                    true
                }
                Other::Creature(target) => {
                    harms.kinds().get(usize::from(number)).is_some_and(|harm| {
                        let by = (attacker, DiesOf::Hunted);
                        let strikes = self.harm_by(target, (harm, strike.amount), by, kinds);
                        if strikes {
                            let from = (attacker.feet, toward(attacker.feet, met.feet));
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

/// The heading from `from` to `to`; any when one is right over the other.
fn toward(from: SubBlockPos, to: SubBlockPos) -> u16 {
    yaw_to(to.x.saturating_sub(from.x), to.z.saturating_sub(from.z))
}

/// Whether no block is between the eyes of `attacker` and the body of `met`: a fence holds a blow too.
fn is_in_sight(land: Land<'_>, attacker: &Met, met: &Met) -> bool {
    let eyes = SubBlockPos {
        y: attacker.feet.y.saturating_add(attacker.eyes),
        ..attacker.feet
    };
    let blow = game_sim::Blow {
        eyes,
        yaw: toward(attacker.feet, met.feet),
        pitch: 0,
        reach: IN_SIGHT,
        arc: 360,
    };
    let body = Aabb::from_feet(met.feet, met.half, met.eyes);
    !struck(land.world, land.blocks, &blow, [((), body)], NonZeroU8::MIN).is_empty()
}

#[cfg(test)]
mod tests;
