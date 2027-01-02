//! What each client is told of the stacks that lie near its player (ADR 0091): all those of a chunk once it
//! holds the chunk and is near it, then what happens to each, until it is far from it.

use crate::realm::{InRealm, Realms};
use std::collections::BTreeSet;

use bevy::prelude::*;
use game_net::WorldChannel;
use game_protocol::{BoundedList, LyingEnd, LyingEvent, MAX_LYING_EVENTS, WorldToClient};
use game_voxel::ChunkPos;
use lightyear::prelude::MessageSender;

use super::{Happened, Lying, LyingLimits, told};
use crate::streaming::{ChunkStream, distance_squared};

/// Every how many ticks a client is looked at for chunks it holds since: they come over time.
const LOOKED_AT_EVERY: u32 = 8;
/// What one event counts against a link's budget: more than its bytes ever are.
const EVENT_COST: usize = 42;

/// On a client's link: the chunks whose lying stacks it was told of. Only chunks where some lie.
#[derive(Component, Default, Debug)]
pub(crate) struct KnownLying {
    chunks: BTreeSet<ChunkPos>,
    centre: Option<ChunkPos>,
    /// Ticks until it is looked at again.
    wait: u32,
}

impl KnownLying {
    /// The events of this tick for a client whose player is in `centre`, which may be told of the chunks for
    /// which `holds` is true; `room` is whether whole chunks may be told now, `touched` where anything happened.
    fn follow(
        &mut self,
        (lying, touched): (&Lying, &BTreeSet<ChunkPos>),
        (centre, radius): (Option<ChunkPos>, i32),
        holds: impl Fn(ChunkPos) -> bool,
        room: bool,
    ) -> Vec<LyingEvent> {
        let reach = i64::from(radius) * i64::from(radius);
        let tellable = |chunk: ChunkPos| {
            centre.is_some_and(|centre| distance_squared(centre, chunk) <= reach) && holds(chunk)
        };
        let mut events = Vec::new();
        // What it was told of goes on, as it knew it: also in a chunk it is leaving, whose stacks may be in one
        // it stays in by now.
        for happened in &lying.happened {
            match *happened {
                Happened::In(chunk, event) if self.chunks.contains(&chunk) => events.push(event),
                Happened::In(..) => {}
                Happened::Crossed { from, to, stack } => {
                    match (self.chunks.contains(&from), self.chunks.contains(&to)) {
                        (true, false) => events.push(LyingEvent::Gone {
                            id: stack.id,
                            why: LyingEnd::Away,
                        }),
                        (false, true) => events.push(LyingEvent::Here(stack)),
                        (true, true) | (false, false) => {}
                    }
                }
            }
        }
        self.chunks.retain(|&chunk| {
            let still = tellable(chunk);
            if !still {
                let ids = lying.in_chunk(chunk).map(|(_, id)| id);
                events.extend(ids.map(|id| LyingEvent::Gone {
                    id,
                    why: LyingEnd::Away,
                }));
            }
            still && lying.chunks.contains_key(&chunk)
        });

        let mut new = touched.clone();
        self.wait = self.wait.saturating_sub(1);
        if let Some(centre) = centre
            && (self.wait == 0 || self.centre != Some(centre))
        {
            self.wait = LOOKED_AT_EVERY;
            let corner = |by: i32| {
                ChunkPos::new(
                    centre.x.saturating_add(by),
                    centre.y.saturating_add(by),
                    centre.z.saturating_add(by),
                )
            };
            new.extend(lying.chunks_from((corner(-radius), corner(radius))));
        }
        self.centre = centre;
        if !room {
            // Those that happened in this tick are found when it is next looked at.
            self.wait = self.wait.min(1);
            return events;
        }
        for chunk in new {
            if self.chunks.contains(&chunk)
                || !lying.chunks.contains_key(&chunk)
                || !tellable(chunk)
            {
                continue;
            }
            self.chunks.insert(chunk);
            events.extend(lying.all_of(chunk));
        }
        events
    }
}

impl Lying {
    /// What tells a client of every stack of `chunk`: those that came in this tick as such.
    fn all_of(&self, chunk: ChunkPos) -> impl Iterator<Item = LyingEvent> + '_ {
        self.in_chunk(chunk).filter_map(|(_, id)| {
            let stack = told(id, self.get(id)?)?;
            Some(if self.came.contains(&id) {
                LyingEvent::Came(stack)
            } else {
                LyingEvent::Here(stack)
            })
        })
    }
}

/// Tells every client what happened near its player since the last tick, in the realm it is shown.
pub(crate) fn tell_lying(
    limits: Res<'_, LyingLimits>,
    mut grounds: Realms<'_, '_, &'static mut Lying>,
    mut links: Query<
        '_,
        '_,
        (
            &mut ChunkStream,
            &mut KnownLying,
            &mut MessageSender<WorldToClient>,
            &InRealm,
        ),
    >,
) {
    for &realm in &*grounds.numbers() {
        let Some(mut lying) = grounds.get_mut(realm) else {
            continue;
        };
        let touched: BTreeSet<ChunkPos> = (lying.happened.iter())
            .map(|happened| match *happened {
                Happened::In(chunk, _) | Happened::Crossed { to: chunk, .. } => chunk,
            })
            .collect();
        for (mut stream, mut known, mut sender, shown) in &mut links {
            // Nothing lies anywhere, and nothing did: most ticks of most worlds.
            let quiet = lying.is_quiet() && known.chunks.is_empty();
            if shown.0 != realm || stream.cut_off() || quiet {
                continue;
            }
            let near = (stream.chunks().centre(), limits.told_radius);
            let room = stream.budget_left() > 0;
            let events = known.follow((&lying, &touched), near, |chunk| stream.holds(chunk), room);
            for part in events.chunks(MAX_LYING_EVENTS) {
                // `chunks` gives no more than the list takes.
                let Some(events) = BoundedList::new(part.to_vec()) else {
                    continue;
                };
                stream.spend(part.len() * EVENT_COST);
                sender.send::<WorldChannel>(WorldToClient::Lying { events });
            }
        }
        // Read first: a write would mark it changed at every tick.
        if !lying.happened.is_empty() {
            lying.happened.clear();
            lying.came.clear();
        }
    }
}

impl Lying {
    fn is_quiet(&self) -> bool {
        self.chunks.is_empty() && self.happened.is_empty()
    }
}

#[cfg(test)]
mod tests;
