//! What each client is told of what flies (ADR 0106): one as it leaves, or as it comes into a chunk the client holds near
//! its player, then its end. In between it computes the way by itself.

use bevy::prelude::*;
use game_net::WorldChannel;
use game_persistence::RealmId;
use game_protocol::{BoundedList, FlightEvent, MAX_FLIGHT_EVENTS, WorldToClient};
use lightyear::prelude::MessageSender;

use super::Flights;
use crate::lying::LyingLimits;
use crate::realm::{InRealm, LandLeft, Realms};
use crate::streaming::{ChunkStream, distance_squared};

/// Every how many ticks each flight is looked at for the links that hold its chunk since: they come over time.
const LOOKED_AT_EVERY: u32 = 8;
/// What one event counts against a link's budget: as much as its bytes at most.
const EVENT_COST: usize = 44;

/// Tells every client what flies near its player in the realm it is shown, and what no longer does.
pub(super) fn tell_flights(
    limits: Res<'_, LyingLimits>,
    mut realms: Realms<'_, '_, &'static mut Flights>,
    mut links: Links<'_, '_>,
) {
    for &realm in &*realms.numbers() {
        let flights = realms.get_mut(realm);
        let flying = flights.filter(|all| !(all.flying.is_empty() && all.over.is_empty()));
        if let Some(mut flights) = flying {
            tell_in((&mut flights, realm), &limits, &mut links);
        }
    }
}

/// The client forgets what flies in the land it leaves: should it come back there, it is told of it as anyone is.
pub(super) fn leave_land(
    left: On<'_, '_, LandLeft>,
    mut realms: Realms<'_, '_, &'static mut Flights>,
) {
    let Some(mut flights) = realms.get_mut(left.from) else {
        return;
    };
    let Flights { flying, over, .. } = &mut *flights;
    for flies in (flying.values_mut()).chain(over.iter_mut().map(|over| &mut over.flies)) {
        flies.told.remove(&left.link);
    }
}

type Links<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut ChunkStream,
        &'static mut MessageSender<WorldToClient>,
        &'static InRealm,
    ),
>;

fn tell_in(
    (flights, realm): (&mut Flights, RealmId),
    limits: &LyingLimits,
    links: &mut Links<'_, '_>,
) {
    flights.looked = flights.looked.wrapping_add(1);
    let looked = flights.looked;
    let reach = i64::from(limits.told_radius) * i64::from(limits.told_radius);
    for (link, mut stream, mut sender, shown) in links {
        if shown.0 != realm || stream.cut_off() {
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
