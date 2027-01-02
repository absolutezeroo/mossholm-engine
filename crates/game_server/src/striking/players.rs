//! Players that blows strike (ADR 0101): those that the attacker's own client receives, where it saw them, if the
//! world lets players harm one another; and what a blow does to one, harm by the rules of every harm (ADR 0086),
//! then a push that its client learns as it learns any correction.

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_persistence::RealmId;
use game_protocol::PlayerId;
use game_sim::{
    Bodies, BodyState, HandsChange, MoveState, PlayModes, PlayerInput, PlayerMode, SimPos, SimVel,
    Statuses, Tick, hands_of,
};
use game_voxel::{Aabb, SubBlockPos};

use super::{Landing, Met};
use crate::between_players::PlayersHarmPlayers;
use crate::gauges::{
    BodyRules, Dead, Fights, GaugeRules, Lasting, Moment, PlayerGauges, Source, push_player,
};
use crate::inventory::{Inventory, PlayerNow, SelectedSlot};
use crate::player_interest::PlayerInterest;
use crate::realm::{InRealm, Realms};
use crate::session::{Placing, SessionPlayer};
use crate::trail::PlayerTrail;
use crate::world::WorldClock;

type Body = (
    Entity,
    (&'static SessionPlayer, &'static InRealm),
    (
        &'static SimPos,
        Option<&'static BodyState>,
        &'static PlayerTrail,
    ),
    Option<&'static PlayerMode>,
    (&'static mut PlayerGauges, &'static mut Statuses),
    (&'static mut SimVel, &'static mut MoveState),
);

/// What strikes a player, whoever deals it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hit {
    /// The kind of harm, by its number.
    pub harm: u16,
    /// In thousandths.
    pub amount: i32,
    pub source: Source,
    /// Where it comes from and which way that looks: it pushes away from there.
    pub from: (SubBlockPos, u16),
    /// In thousandths of a block a second.
    pub push: u16,
}

/// The players in the realms, alive, as blows find them.
#[derive(SystemParam)]
pub(crate) struct Struck<'w, 's> {
    realms: Realms<'w, 's, (&'static PlayersHarmPlayers, &'static PlayerInterest)>,
    modes: PlayModes<'w>,
    rules: Option<Res<'w, GaugeRules>>,
    clock: Res<'w, WorldClock>,
    bodies: Query<'w, 's, Body, (Without<Placing>, Without<Dead>)>,
    asked: Query<'w, 's, (Option<&'static SelectedSlot>, Option<&'static PlayerInput>)>,
}

impl Struck<'_, '_> {
    /// The box of each player of `realm` that `landing` may strike, where its attacker saw it. A blow goes through one whose
    /// mode spares it.
    pub(super) fn boxes_back(
        &self,
        realm: RealmId,
        landing: &Landing,
        bodies: &Bodies,
    ) -> Vec<(Met, Aabb)> {
        let Some((PlayersHarmPlayers(true), interest)) = self.realms.get(realm) else {
            return Vec::new();
        };
        let tick = self.clock.ticks().saturating_sub(landing.back.players);
        (interest.seen_by(landing.player))
            .filter(|&other| other != landing.player)
            .filter_map(|other| {
                let (_, (session, shown), (feet, state, trail), mode, ..) =
                    self.bodies.get(other).ok()?;
                if shown.0 != realm || !self.modes.rules(mode).harmed {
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
        let (_, _, (feet, ..), ..) = self.bodies.get(player).ok()?;
        Some(feet.0)
    }

    /// `player` as it is now, which holds `inventory`, for who is asked about it to read: none for one that died, or
    /// is being placed.
    pub fn now<'a>(
        &'a self,
        player: Entity,
        inventory: Option<&'a Inventory>,
    ) -> Option<PlayerNow<'a>> {
        let (entity, (session, _), (at, ..), mode, (gauges, statuses), _) =
            self.bodies.get(player).ok()?;
        let (slot, input) = self.asked.get(player).ok()?;
        let parts = (
            entity,
            session,
            at,
            slot,
            input,
            Some(gauges),
            Some(statuses),
            mode,
        );
        Some(PlayerNow::of(parts, inventory?))
    }

    /// The box of each player of `realm` that harm may find, with who it is: those whose mode spares them are not there. Whoever
    /// throws something at them is asked about apart (`harm_each_other`).
    pub fn all(&self, realm: RealmId, bodies: &Bodies) -> Vec<(PlayerId, Entity, Aabb)> {
        (self.bodies.iter())
            .filter_map(|(player, (session, shown), (feet, state, _), mode, ..)| {
                let found = shown.0 == realm && self.modes.rules(mode).harmed;
                found.then(|| (session.player, player, bodies.of(state).aabb(feet.0)))
            })
            .collect()
    }

    /// Whether players may harm one another in `realm`.
    pub fn harm_each_other(&self, realm: RealmId) -> bool {
        (self.realms.get(realm)).is_some_and(|(harm_each_other, _)| harm_each_other.0)
    }

    /// Gives `player` the statuses `gives`, each for so many ticks or as long as its file says.
    pub fn give(
        &mut self,
        player: Entity,
        gives: &[(u16, Option<u32>)],
        harms: &BodyRules,
        now: Tick,
    ) {
        let (Some(rules), Ok((.., (mut gauges, mut statuses), _))) =
            (&self.rules, self.bodies.get_mut(player))
        else {
            return;
        };
        let mut lasting = Lasting {
            bodies: harms,
            rules,
            gauges: gauges.bypass_change_detection(),
            statuses: &mut statuses,
            at: Moment::after(now, *self.clock),
        };
        for &(status, lasts) in gives {
            lasting.give(status, lasts);
        }
    }

    /// Does to `player` what `hit` does: whether that took anything from it.
    pub fn strike(&mut self, player: Entity, hit: &Hit, harms: &BodyRules, now: Tick) -> bool {
        let Some(rules) = &self.rules else {
            return false;
        };
        let Ok((_, _, (feet, ..), _, (mut gauges, mut statuses), (mut vel, mut movement))) =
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
        if !lasting.deal(hit.harm, hit.amount, hit.source) {
            return false;
        }
        // One that dies of it falls where it is.
        if !gauges.emptied(rules, self.clock.ticks()) {
            let push = gauges.fights().feels(hit.push);
            push_player(feet.0, (&mut vel, &mut movement), hit.from, push);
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
