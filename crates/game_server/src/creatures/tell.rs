//! What each client is told of the creatures near its player (ADR 0096): each once it comes near and into a
//! chunk the client holds, then its state and its input when its mind changes, now and then while it moves,
//! and what is seen of what it does, until it is far or no more.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_net::CreatureChannel;
use game_protocol::{
    BoundedList, CreatureEvent, CreatureId, CreaturesToClient, Looked, MAX_CREATURE_EVENTS,
    PlayerId,
};
use game_voxel::ChunkPos;
use game_worldgen::splitmix64;
use lightyear::prelude::MessageSender;

use super::mind::Shown;
use super::senses::Other;
use super::{Creature, CreatureLimits, Creatures, Kind, KindId, Kinds, Mark};
use crate::player_interest::PlayerInterest;
use crate::realm::{InRealm, LandMark, LandShown, Marked, Realms};
use crate::session::{LinkControls, Sessions};
use crate::streaming::{ChunkStream, distance_squared};

/// Every how many ticks a client is looked at for creatures of the chunks it holds since.
const LOOKED_AT_EVERY: u32 = 8;

/// On a client's link: the creatures it was told of.
#[derive(Component, Default, Debug)]
pub(crate) struct KnownCreatures {
    known: BTreeSet<CreatureId>,
    /// The kinds it was told what may be used on.
    kinds: BTreeSet<KindId>,
    /// Those of them it is to be told so, before anything else.
    new_kinds: Vec<KindId>,
    centre: Option<ChunkPos>,
    /// Ticks until it is looked at again.
    wait: u32,
    mark: LandMark,
}

impl KnownCreatures {
    /// Whether the client was told of `id`, and not since that it is gone.
    /// What may be used on the kinds it knows is to be told again: scripts were loaded anew.
    pub(crate) fn retell(&mut self) {
        self.new_kinds = self.kinds.iter().copied().collect();
    }

    pub(super) fn knows(&self, id: CreatureId) -> bool {
        self.known.contains(&id)
    }

    /// A client that was told of `known`.
    #[cfg(test)]
    pub(super) fn of(known: impl IntoIterator<Item = CreatureId>) -> Self {
        Self {
            known: known.into_iter().collect(),
            ..Self::default()
        }
    }

    /// The events of this tick for a client whose player is in `centre`, which may be told of the chunks for
    /// which `holds` is true, and where the players are for which `sees` is; `room` is whether more of them may
    /// be told now.
    fn follow(
        &mut self,
        (creatures, kinds): (&Creatures, &Kinds),
        (centre, radius): (Option<ChunkPos>, i32),
        (holds, sees): (impl Fn(ChunkPos) -> bool, impl Fn(PlayerId) -> bool),
        room: bool,
    ) -> Vec<CreatureEvent> {
        let reach = i64::from(radius) * i64::from(radius);
        let tellable = |chunk: ChunkPos| {
            centre.is_some_and(|centre| distance_squared(centre, chunk) <= reach) && holds(chunk)
        };
        let mut events = Vec::new();
        for (id, by) in &creatures.hurt {
            if self.known.contains(id) {
                let (id, by) = (*id, by.clone());
                events.push(CreatureEvent::Hurt { id, by });
            }
        }
        for &id in &creatures.gone {
            if self.known.remove(&id) {
                events.push(if creatures.died.contains(&id) {
                    CreatureEvent::Dies { id }
                } else {
                    CreatureEvent::Gone { id }
                });
            }
        }
        let mut new = Vec::new();
        for &id in &creatures.changed {
            let Some(creature) = creatures.get(id) else {
                continue;
            };
            match (tellable(creature.chunk), self.known.contains(&id)) {
                (true, true) => events.push(CreatureEvent::Does {
                    id,
                    state: creature.state.into(),
                    input: creature.input,
                }),
                (true, false) => new.push(id),
                (false, true) => {
                    self.known.remove(&id);
                    events.push(CreatureEvent::Gone { id });
                }
                (false, false) => {}
            }
        }
        for &id in &creatures.acted {
            if let Some(creature) = creatures.get(id).filter(|_| self.known.contains(&id)) {
                events.push(acts(creatures, (id, creature), &sees));
            }
        }
        for &id in &creatures.marked {
            if let Some(creature) = creatures.get(id).filter(|_| self.known.contains(&id)) {
                events.push(shows((id, creature), kinds));
            }
        }
        for (id, call) in &creatures.called {
            if self.known.contains(id) {
                let (id, call) = (*id, call.clone());
                events.push(CreatureEvent::Calls { id, call });
            }
        }
        self.wait = self.wait.saturating_sub(1);
        if self.wait == 0 || self.centre != centre {
            self.wait = LOOKED_AT_EVERY;
            let here: BTreeSet<CreatureId> = centre
                .into_iter()
                .flat_map(|centre| creatures.chunks_from(corners(centre, radius)))
                .filter(|&(chunk, _)| tellable(chunk))
                .flat_map(|(_, kinds)| kinds.values().flatten().copied())
                .collect();
            self.known.retain(|&id| {
                let still = here.contains(&id);
                if !still {
                    events.push(CreatureEvent::Gone { id });
                }
                still
            });
            new.extend(here);
        }
        self.centre = centre;
        if !room {
            // Found when it is next looked at.
            self.wait = self.wait.min(1);
            return events;
        }
        for id in new {
            let Some(creature) = creatures.get(id) else {
                continue;
            };
            let Some(kind) = kinds.get(creature.kind) else {
                continue;
            };
            // It would be seen as it is not: found once it is known, when the client is next looked at.
            if creature.mark == Mark::NotYet && !kind.rules.shows.is_empty() {
                continue;
            }
            if self.known.insert(id) {
                if self.kinds.insert(creature.kind) {
                    self.new_kinds.push(creature.kind);
                }
                events.push(CreatureEvent::Here {
                    id,
                    kind: kind.name.clone(),
                    body: kind.body.0,
                    state: creature.state.into(),
                    input: creature.input,
                    own: own(id, creature),
                });
                if creature.shown != Shown::default() {
                    events.push(acts(creatures, (id, creature), &sees));
                }
                if matches!(creature.mark, Mark::Is(Some(_))) {
                    events.push(shows((id, creature), kinds));
                }
            }
        }
        events
    }
}

/// What says of `creature` how it is unlike the others of its kind: the same as long as it lives, whenever it
/// comes back.
pub(super) fn own(id: CreatureId, creature: &Creature) -> u8 {
    let [own, ..] = splitmix64(creature.seed(id)).to_be_bytes();
    // One that was born is as one of its parents.
    creature.row.and_then(|row| row.coat).unwrap_or(own)
}

/// What is seen of `creature` besides what it does.
fn shows((id, creature): (CreatureId, &Creature), kinds: &Kinds) -> CreatureEvent {
    let what = match creature.mark {
        Mark::NotYet | Mark::Is(None) => None,
        Mark::Is(Some(number)) => (kinds.get(creature.kind))
            .and_then(|kind| kind.rules.shows.get(number))
            .map(|(name, _)| name.clone()),
    };
    CreatureEvent::Shows { id, what }
}

/// What `creature` does now, for a client to draw that receives the players for which `sees` is true.
fn acts(
    creatures: &Creatures,
    (id, creature): (CreatureId, &Creature),
    sees: impl Fn(PlayerId) -> bool,
) -> CreatureEvent {
    let looks_at = creature.shown.looks_at.and_then(|who| match who {
        // Where the player is, not who: no message names one. Nothing of one the client is not to know of.
        Other::Player(player) if sees(player) => (creatures.players.iter())
            .find(|met| met.who == who)
            .map(|met| Looked::Player(met.feet)),
        Other::Player(_) => None,
        Other::Creature(id) => Some(Looked::Creature(id)),
    });
    CreatureEvent::Acts {
        id,
        act: creature.shown.act.clone(),
        looks_at,
    }
}

impl Creatures {
    /// Whether anything happened that clients are to be told of.
    fn has_news(&self) -> bool {
        !(self.changed.is_empty()
            && self.acted.is_empty()
            && self.marked.is_empty()
            && self.called.is_empty()
            && self.hurt.is_empty()
            && self.gone.is_empty())
    }
}

/// The corners of the cube of chunks `radius` around `centre`.
fn corners(centre: ChunkPos, radius: i32) -> (ChunkPos, ChunkPos) {
    let corner = |by: i32| {
        ChunkPos::new(
            centre.x.saturating_add(by),
            centre.y.saturating_add(by),
            centre.z.saturating_add(by),
        )
    };
    (corner(-radius), corner(radius))
}

/// Tells every client what happened near its player since the last tick, in the realm it is shown.
pub(crate) fn tell_creatures(
    (limits, kinds): (Res<'_, CreatureLimits>, Res<'_, Kinds>),
    (sessions, interest): (Res<'_, Sessions>, Res<'_, PlayerInterest>),
    mut realms: Realms<'_, '_, &'static mut Creatures>,
    mut links: Query<
        '_,
        '_,
        (
            &mut ChunkStream,
            &mut KnownCreatures,
            &mut MessageSender<CreaturesToClient>,
            Option<&LinkControls>,
            (&InRealm, &LandShown),
        ),
    >,
) {
    for (mut stream, mut known, mut sender, controls, (shown, land)) in &mut links {
        let Some(creatures) = realms.get(shown.0) else {
            continue;
        };
        if stream.cut_off() {
            continue;
        }
        match known.mark.of(*land) {
            Marked::NotYet => continue,
            Marked::First(epoch) => {
                sender.send::<CreatureChannel>(CreaturesToClient::EnterRealm { epoch });
            }
            Marked::Already => {}
        }
        // There are none, and there were none: a world without creatures costs nothing.
        if creatures.all.is_empty() && known.known.is_empty() {
            continue;
        }
        let near = (stream.chunks().centre(), limits.told_radius);
        let room = stream.budget_left() > 0;
        let holds = |chunk| stream.holds(chunk);
        let own = controls.and_then(|controls| controls.iter().next());
        let sees = |player| {
            (own.zip(sessions.entity_of(player)))
                .is_some_and(|(own, other)| own == other || interest.sees(own, other))
        };
        let events = known.follow((creatures, &kinds), near, (holds, sees), room);
        for kind in std::mem::take(&mut known.new_kinds) {
            if let Some(takes) = kinds.get(kind).and_then(Kind::takes) {
                if let CreaturesToClient::Takes { items, .. } = &takes {
                    stream.spend(CreaturesToClient::takes_bytes(items.as_slice().len()));
                }
                sender.send::<CreatureChannel>(takes);
            }
        }
        for part in events.chunks(MAX_CREATURE_EVENTS) {
            // `chunks` gives no more than the list takes.
            let Some(events) = BoundedList::new(part.to_vec()) else {
                continue;
            };
            stream.spend(part.iter().map(CreatureEvent::most_bytes).sum());
            sender.send::<CreatureChannel>(CreaturesToClient::Events { events });
        }
    }
    for &realm in &*realms.numbers() {
        // Read first: a write would mark it changed at every tick.
        let creatures = realms.get_mut(realm);
        if let Some(mut creatures) = creatures.filter(|creatures| creatures.has_news()) {
            creatures.changed.clear();
            creatures.acted.clear();
            creatures.marked.clear();
            creatures.called.clear();
            creatures.hurt.clear();
            creatures.gone.clear();
            creatures.died.clear();
        }
    }
}

#[cfg(test)]
mod tests;
