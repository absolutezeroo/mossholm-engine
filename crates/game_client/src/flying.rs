//! What flies near the player, as this client knows it (ADR 0106): told as it leaves and as it ends ([`FlightsTold`]),
//! and in between computed by the function the server flies the real one with ([`step_flight`]). Drawn, and heard, by
//! `character::held::lying`.
//!
//! The two ends are told with the same delay, so that what flies here is where it ends about when that is told. It
//! then goes to the very place, in a tick, and is no more: one that ended before it was ever drawn is seen too.

use std::collections::BTreeMap;

use bevy::prelude::*;
use game_content::items::ItemRegistry;
use game_protocol::{FlightEvent, FlightId, Flying};
use game_sim::{Blocks, FlightBody, Items, TICK_HZ, VoxelWorld, status_ticks, step_flight};
use game_voxel::{BlockRegistry, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos};

use crate::coords::sub_block_to_vec3;
use crate::net::FlightsTold;
use crate::schedule::ClientSet;
use crate::turns::Turns;

/// The most kept, whatever the server tells: far above what one lets fly.
const MOST_KEPT: usize = 16 * 1024;
/// The ticks one is kept past its time, for its end to be told.
const UNTOLD: u32 = 2 * TICK_HZ;
/// The fastest one may be said to go along an axis, in units a tick.
const FASTEST: i32 = 8 * SUB_BLOCK_UNITS;

/// One that flies.
#[derive(Clone, Debug)]
struct Flies {
    /// The item it is drawn as.
    kind: ItemTypeId,
    /// Drawn as one that something improves.
    improved: bool,
    projectile: u16,
    body: FlightBody,
    /// Where it was a tick ago.
    before: SubBlockPos,
    /// In ticks.
    age: u32,
    goes: Goes,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Goes {
    On,
    /// Against a block that stops it: the server says the rest.
    Stopped,
    /// To the place where it ends.
    To(SubBlockPos),
    /// It is there.
    Over,
}

/// One as it is drawn in this frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct DrawnFlight {
    pub kind: ItemTypeId,
    /// As one that something improves.
    pub improved: bool,
    /// The middle of its box.
    pub at: Vec3,
    /// Where it goes, of length 1.
    pub ahead: Vec3,
    /// The seconds it has flown.
    pub since_s: f32,
}

/// Everything that flies, as far as this client was told.
#[derive(Resource, Default, Debug)]
pub(crate) struct Flights {
    flying: BTreeMap<FlightId, Flies>,
    /// What left in this frame, and where.
    pub left: Vec<(ItemTypeId, Vec3)>,
    turns: Turns,
}

impl Flights {
    /// Each as it is drawn in this frame.
    pub fn drawn(&self) -> impl Iterator<Item = (FlightId, DrawnFlight)> {
        self.flying.iter().map(|(&id, flies)| {
            let part = self.turns.part_of(id.0).clamp(0.0, 1.0);
            let [from, to] = [flies.before, flies.body.at].map(sub_block_to_vec3);
            let drawn = DrawnFlight {
                kind: flies.kind,
                improved: flies.improved,
                at: from.lerp(to, part),
                ahead: sub_block_to_vec3(flies.body.vel).normalize_or(Vec3::NEG_Z),
                since_s: (flies.age as f32 + part) / TICK_HZ as f32,
            };
            (id, drawn)
        })
    }

    /// What the server says happened. One it did not tell of, or that cannot be, is left out.
    fn told(&mut self, event: FlightEvent, items: &ItemRegistry) {
        match event {
            FlightEvent::Left(one) => {
                if let Some(kind) = self.come(one, items) {
                    self.left.push((kind, sub_block_to_vec3(one.at)));
                }
            }
            FlightEvent::Here(one) => {
                self.come(one, items);
            }
            FlightEvent::Ended { id, at, .. } => {
                if at.block().is_in_world() {
                    if let Some(flies) = self.flying.get_mut(&id) {
                        flies.goes = Goes::To(at);
                    }
                } else {
                    self.flying.remove(&id);
                }
            }
        }
    }

    /// The item `one` is drawn as, if it is kept.
    fn come(&mut self, one: Flying, items: &ItemRegistry) -> Option<ItemTypeId> {
        let (_, flight) = items.flights().get(one.projectile)?;
        let shows = || items.id_of(flight.shows.as_ref()?);
        let kind = one.item.or_else(shows)?;
        let slow = [one.vel.x, one.vel.y, one.vel.z]
            .iter()
            .all(|speed| (-FASTEST..=FASTEST).contains(speed));
        if !slow || !one.at.block().is_in_world() {
            return None;
        }
        if self.flying.len() >= MOST_KEPT && !self.flying.contains_key(&one.id) {
            debug!("more flies around than this client keeps");
            return None;
        }
        let flies = Flies {
            kind,
            improved: one.improved,
            projectile: one.projectile,
            body: FlightBody {
                at: one.at,
                vel: one.vel,
                bounced: one.bounced,
            },
            before: one.at,
            age: 0,
            goes: Goes::On,
        };
        self.flying.insert(one.id, flies);
        Some(kind)
    }

    /// `seconds` go by.
    fn advance(&mut self, seconds: f32, land: (&VoxelWorld, &BlockRegistry), items: &ItemRegistry) {
        let passed = self.turns.pass(seconds);
        self.flying.retain(|id, flies| {
            let Some((_, flight)) = items.flights().get(flies.projectile) else {
                return false;
            };
            for _ in 0..passed.ticks_of(id.0) {
                flies.age = flies.age.saturating_add(1);
                flies.before = flies.body.at;
                match flies.goes {
                    Goes::On => {
                        // Its chunk may still be on its way: tried again.
                        if let Some(turn) = step_flight(land.0, land.1, &flies.body, flight) {
                            let vel = flies.body.vel;
                            flies.body = turn.body;
                            if turn.met.is_some_and(|met| met.ends) {
                                flies.goes = Goes::Stopped;
                                // It still points where it went.
                                flies.body.vel = vel;
                            }
                        }
                    }
                    Goes::Stopped => {}
                    Goes::To(at) => {
                        flies.body.at = at;
                        flies.goes = Goes::Over;
                    }
                    Goes::Over => return false,
                }
            }
            flies.age <= status_ticks(flight.lasts_ms).saturating_add(UNTOLD)
        });
    }
}

/// The windowed client's alone.
pub(crate) fn plugin(app: &mut App) {
    app.init_resource::<FlightsTold>()
        .init_resource::<Flights>()
        .add_systems(
            Update,
            follow
                .run_if(resource_exists::<Blocks>)
                .in_set(ClientSet::Scene),
        );
    crate::session::land::reset_with_land::<FlightsTold>(app);
    crate::session::land::reset_with_land::<Flights>(app);
}

/// Takes what the server told, and moves what flies.
pub(crate) fn follow(
    time: Res<'_, Time>,
    (world, blocks): (Res<'_, VoxelWorld>, Res<'_, Blocks>),
    items: Option<Res<'_, Items>>,
    mut told: ResMut<'_, FlightsTold>,
    mut flights: ResMut<'_, Flights>,
) {
    let still = flights.flying.is_empty() && flights.left.is_empty();
    if told.0.is_empty() && still {
        return;
    }
    let events = std::mem::take(&mut told.0);
    let flights = &mut *flights;
    flights.left.clear();
    // Without the world's items nothing is known of what flies.
    let Some(items) = items else {
        return;
    };
    flights.advance(time.delta_secs(), (&world, &blocks.0), &items.0);
    for event in events {
        flights.told(event, &items.0);
    }
}

#[cfg(test)]
mod tests;
