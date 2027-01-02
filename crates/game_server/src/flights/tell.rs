//! What each client is told of what flies (ADR 0106): one as it leaves, or as it comes into a chunk the client holds near
//! its player, then its end. In between it computes the way by itself.

use crate::realm::MainMut;
use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{BoundedList, FlightEvent, MAX_FLIGHT_EVENTS, WorldToClient};
use lightyear::prelude::MessageSender;

use super::Flights;
use crate::lying::LyingLimits;
use crate::streaming::{ChunkStream, distance_squared};

/// Every how many ticks each flight is looked at for the links that hold its chunk since: they come over time.
const LOOKED_AT_EVERY: u32 = 8;
/// What one event counts against a link's budget: as much as its bytes at most.
const EVENT_COST: usize = 44;

/// Tells every client what flies near its player, and what no longer does.
pub(super) fn tell_flights(
    limits: Res<'_, LyingLimits>,
    mut flights: MainMut<'_, '_, Flights>,
    mut links: Query<'_, '_, (Entity, &mut ChunkStream, &mut MessageSender<WorldToClient>)>,
) {
    if flights.flying.is_empty() && flights.over.is_empty() {
        return;
    }
    let flights = &mut *flights;
    flights.looked = flights.looked.wrapping_add(1);
    let looked = flights.looked;
    let reach = i64::from(limits.told_radius) * i64::from(limits.told_radius);
    for (link, mut stream, mut sender) in &mut links {
        if stream.cut_off() {
            continue;
        }
        let centre = stream.chunks().centre();
        let sees = |chunk| {
            centre.is_some_and(|centre| distance_squared(centre, chunk) <= reach)
                && stream.holds(chunk)
        };
        let mut events = Vec::new();
        for over in &mut flights.over {
            let mut told = over.flies.told.contains(&link);
            // It was over before anyone could be told that it left.
            let first = over.flies.launch.body;
            if !told && over.flies.new && sees(first.at.block().chunk()) {
                events.push(FlightEvent::Left(over.flies.seen(over.id, first)));
                told = true;
            }
            if told {
                events.push(FlightEvent::Ended {
                    id: over.id,
                    at: over.at,
                    how: over.how,
                });
            }
        }
        for (&id, flies) in &mut flights.flying {
            let due =
                flies.moved_chunk || id.0.wrapping_add(looked).is_multiple_of(LOOKED_AT_EVERY);
            if !due || flies.told.contains(&link) || !sees(flies.chunk()) {
                continue;
            }
            flies.told.insert(link);
            let seen = flies.seen(id, flies.body);
            events.push(if flies.new {
                FlightEvent::Left(seen)
            } else {
                FlightEvent::Here(seen)
            });
        }
        for part in events.chunks(MAX_FLIGHT_EVENTS) {
            // `chunks` gives no more than the list takes.
            let Some(events) = BoundedList::new(part.to_vec()) else {
                continue;
            };
            stream.spend(part.len() * EVENT_COST);
            sender.send::<WorldChannel>(WorldToClient::Flights { events });
        }
    }
    flights.over.clear();
    for flies in flights.flying.values_mut() {
        (flies.new, flies.moved_chunk) = (false, false);
    }
}
