//! What creatures throw leaves them (`throws` of a strike of their file, ADR 0106): out of nothing, aimed at where who they are
//! after is, and a flight as any other from then on.

use std::hash::{BuildHasher, RandomState};

use bevy::prelude::*;
use game_protocol::CreatureId;
use game_sim::{FlightBody, Items, Tick};

use super::shoot::beside;
use super::{FlightLimits, Flights, Launch};
use crate::creatures::{Creatures, Shot};
use crate::realm::{Realms, Turns};

pub(super) fn throw(
    tick: Res<'_, Tick>,
    items: Option<Res<'_, Items>>,
    limits: Res<'_, FlightLimits>,
    mut realms: Realms<'_, '_, (&'static mut Creatures, &'static mut Flights)>,
    (chances, mut turns): (Local<'_, RandomState>, Local<'_, Turns>),
) {
    for realm in turns.of(&realms) {
        let all = realms.sum(|(_, flights)| flights.flying.len());
        let Some((mut creatures, mut flights)) = realms.get_mut(realm) else {
            continue;
        };
        if creatures.shots.is_empty() {
            continue;
        }
        // Nothing of a creature changes by it.
        let shots = std::mem::take(&mut creatures.bypass_change_detection().shots);
        let limits = limits.of_one(&flights, all);
        if let Some(items) = &items {
            let draw = |by: CreatureId, count: u32| {
                let drawn = chances.hash_one((realm, by.0, tick.0, count));
                let [a, b, c, d, ..] = drawn.to_le_bytes();
                u32::from_le_bytes([a, b, c, d])
            };
            throw_in(&mut flights, shots, (items, &limits), draw);
        }
    }
}

/// `shots` leave the creatures of a realm, for as many as may fly there.
fn throw_in(
    flights: &mut Flights,
    shots: Vec<Shot>,
    (items, limits): (&Items, &FlightLimits),
    draw: impl Fn(CreatureId, u32) -> u32,
) {
    for shot in shots {
        let throws = &shot.throws;
        let Some(projectile) = items.flights().number(&throws.projectile) else {
            continue;
        };
        let Some((_, flight)) = items.flights().get(projectile) else {
            continue;
        };
        for count in 0..u32::from(throws.shots) {
            if !flights.has_room_for_creatures(limits) {
                debug!(creature = ?shot.by, "too much flies already");
                return;
            }
            let aside = beside(count) * throws.apart;
            flights.launch(Launch {
                projectile,
                // Drawn as what its projectile shows.
                item: None,
                body: FlightBody::aimed(
                    shot.way,
                    throws.speed,
                    flight,
                    (aside, throws.spread, draw(shot.by, count)),
                ),
                by: None,
                thrower: Some(shot.by),
                strength: shot.strength,
                improved: false,
                aloft: None,
            });
        }
    }
}
