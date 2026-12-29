//! Players that blows strike (ADR 0101): those that the attacker's own client receives, where it saw them, if the
//! world lets players harm one another; and what a blow does to one, harm by the rules of every harm (ADR 0086),
//! then a push that its client learns as it learns any correction.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_sim::{
    Bodies, BodyState, HandsChange, MoveState, PlayModes, PlayerMode, PlayerState, SimPos, SimVel,
    Statuses, Tick, hands_of, push_away,
};
use game_voxel::{Aabb, SubBlockPos};

use super::{Landing, Met};
use crate::between_players::PlayersHarmPlayers;
use crate::gauges::{BodyRules, Dead, Fights, GaugeRules, Lasting, Moment, PlayerGauges, Source};
use crate::player_interest::PlayerInterest;
use crate::session::{Placing, SessionPlayer};
use crate::trail::PlayerTrail;
use crate::world::WorldClock;

type Body = (
    &'static SessionPlayer,
    (
        &'static SimPos,
        Option<&'static BodyState>,
        &'static PlayerTrail,
    ),
    Option<&'static PlayerMode>,
    (&'static mut PlayerGauges, &'static mut Statuses),
    (&'static mut SimVel, &'static mut MoveState),
);

/// The players in the world, alive, as blows find them.
#[derive(SystemParam)]
pub(super) struct Struck<'w, 's> {
    harm_each_other: Res<'w, PlayersHarmPlayers>,
    interest: Res<'w, PlayerInterest>,
    modes: PlayModes<'w>,
    rules: Option<Res<'w, GaugeRules>>,
    clock: Res<'w, WorldClock>,
    bodies: Query<'w, 's, Body, (Without<Placing>, Without<Dead>)>,
}

impl Struck<'_, '_> {
    /// The box of each player that `landing` may strike, where its attacker saw it. A blow goes through one whose
    /// mode spares it.
    pub fn boxes_back(&self, landing: &Landing, bodies: &Bodies) -> Vec<(Met, Aabb)> {
        if !self.harm_each_other.0 {
            return Vec::new();
        }
        let tick = self.clock.ticks().saturating_sub(landing.back.players);
        (self.interest.seen_by(landing.player))
            .filter(|&other| other != landing.player)
            .filter_map(|other| {
                let (session, (feet, state, trail), mode, ..) = self.bodies.get(other).ok()?;
                if !self.modes.rules(mode).harmed {
                    return None;
                }
                let state = state.copied().unwrap_or_default();
                let (feet, posture) = trail.at(tick).unwrap_or((feet.0, state.posture));
                let body = BodyState { posture, ..state };
                let met = Met::Player(session.player, other);
                Some((met, bodies.of(Some(&body)).aabb(feet)))
            })
            .collect()
    }

    /// What the statuses of `player` do to its blows, and to how fast they come at `now`.
    pub fn hands(&self, player: Entity, now: Tick) -> (Fights, HandsChange) {
        let Ok((.., (gauges, statuses), _)) = self.bodies.get(player) else {
            return Default::default();
        };
        (gauges.fights(), hands_of(Some(statuses), now))
    }

    /// Where the feet of `player` are.
    pub fn feet(&self, player: Entity) -> Option<SubBlockPos> {
        let (_, (feet, ..), ..) = self.bodies.get(player).ok()?;
        Some(feet.0)
    }

    /// Does to `player` what `landing` does: whether that took anything from it.
    pub fn strike(
        &mut self,
        player: Entity,
        landing: &Landing,
        harms: &BodyRules,
        now: Tick,
    ) -> bool {
        let Some(rules) = &self.rules else {
            return false;
        };
        let Ok((_, (feet, ..), _, (mut gauges, mut statuses), (mut vel, mut movement))) =
            self.bodies.get_mut(player)
        else {
            return false;
        };
        let mut lasting = Lasting {
            bodies: harms,
            rules,
            gauges: gauges.bypass_change_detection(),
            statuses: &mut statuses,
            at: Moment::after(now, *self.clock),
        };
        let source = Source::Player {
            by: landing.by.player,
            with: landing.by.with,
        };
        if !lasting.deal(landing.harm, landing.deals.amount, source) {
            return false;
        }
        // One that dies of it falls where it is.
        if !gauges.emptied(rules, self.clock.ticks()) {
            let mut body = PlayerState {
                pos: feet.0,
                vel: vel.0,
                movement: *movement,
                ..PlayerState::default()
            };
            let from = (landing.by.feet, landing.blow.yaw);
            push_away(&mut body, from, gauges.fights().feels(landing.deals.push));
            vel.set_if_neq(SimVel(body.vel));
            movement.set_if_neq(body.movement);
        }
        true
    }
}

/// Writes where each player was, once the tick has moved them. One being placed goes nowhere by itself.
pub(super) fn follow_players(
    clock: Res<'_, WorldClock>,
    mut players: Query<'_, '_, (&SimPos, Option<&BodyState>, &mut PlayerTrail), Without<Placing>>,
) {
    for (feet, body, mut trail) in &mut players {
        trail.follow(clock.ticks(), feet.0, body.copied().unwrap_or_default());
    }
}

/// A player is put somewhere until it is known to stand there: no blow finds it where it was.
pub(super) fn forget_the_way(
    placed: On<'_, '_, Insert<Placing>>,
    mut players: Query<'_, '_, &mut PlayerTrail>,
) {
    if let Ok(mut trail) = players.get_mut(placed.entity) {
        trail.forget();
    }
}
