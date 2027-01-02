//! What creatures throw leaves them (`throws` of a strike of their file, ADR 0106): out of nothing, aimed at where who they are
//! after is, and a flight as any other from then on.

use crate::realm::MainMut;
use std::hash::{BuildHasher, RandomState};

use bevy::prelude::*;
use game_sim::{FlightBody, Items, Tick};

use super::shoot::beside;
use super::{FlightLimits, Flights, Launch};
use crate::creatures::Creatures;

pub(super) fn throw(
    tick: Res<'_, Tick>,
    items: Option<Res<'_, Items>>,
    limits: Res<'_, FlightLimits>,
    mut creatures: MainMut<'_, '_, Creatures>,
    mut flights: MainMut<'_, '_, Flights>,
    chances: Local<'_, RandomState>,
) {
    if creatures.shots.is_empty() {
        return;
    }
    // Nothing of a creature changes by it.
    let shots = std::mem::take(&mut creatures.bypass_change_detection().shots);
    let Some(items) = items else {
        return;
    };
    for shot in shots {
        let throws = &shot.throws;
        let Some(projectile) = items.flights().number(&throws.projectile) else {
            continue;
        };
        let Some((_, flight)) = items.flights().get(projectile) else {
            continue;
        };
        for count in 0..u32::from(throws.shots) {
            if !flights.has_room_for_creatures(&limits) {
                debug!(creature = ?shot.by, "too much flies already");
                return;
            }
            let [a, b, c, d, ..] = chances.hash_one((shot.by.0, tick.0, count)).to_le_bytes();
            let draw = u32::from_le_bytes([a, b, c, d]);
            let aside = beside(count) * throws.apart;
            flights.launch(Launch {
                projectile,
                // Drawn as what its projectile shows.
                item: None,
                body: FlightBody::aimed(
                    shot.way,
                    throws.speed,
                    flight,
                    (aside, throws.spread, draw),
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
