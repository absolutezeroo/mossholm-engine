//! What mods' scripts read of the creatures, do to them and hear of them (ADR 0050). A script asks: each
//! request is judged here, as a blow or a command would be.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::{Commands, DetectChangesMut as _, Event, Resource};
use game_persistence::{MAX_CREATURE_DATA_LEN, MAX_TRUST, RealmId};
use game_protocol::{CreatureId, PlayerId};
use game_voxel::{BlockPos, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos};

use super::harmed::DiesOf;
use super::senses::{Other, apart, trust_in};
use super::{Creatures, DeedNews, Kind, Kinds, Land, NotMade, Phase, corners};
use crate::inventory::StackData;
use crate::realm::Realms;

/// The most one look around gives, and the farthest it looks, in blocks.
pub(crate) const MOST_SEEN: usize = 64;
pub(crate) const FARTHEST_SEEN: i32 = 32;
/// The farthest place one is sent to, in blocks.
const FARTHEST_SENT: f32 = 48.0;

const GONE: &str = "the creature is gone";

/// A creature as a script sees it.
#[derive(Clone, Copy)]
pub(crate) struct SeenCreature<'a> {
    pub id: CreatureId,
    /// `pack:name`.
    pub kind: &'a str,
    /// The cell its feet are in.
    pub cell: BlockPos,
}

/// One died: it is in the world no more.
#[derive(Event, Debug)]
pub(crate) struct CreatureDied {
    pub realm: RealmId,
    pub id: CreatureId,
    pub kind: String,
    pub cell: BlockPos,
    /// Who struck the blow it died of, when a player did.
    pub by: Option<PlayerId>,
    /// With what.
    pub with: Option<ItemTypeId>,
    /// The creature whose blow it was, when one's.
    pub by_creature: Option<CreatureId>,
    /// What mods kept on it.
    pub data: Option<StackData>,
}

/// One began a told deed, or what became of it.
#[derive(Event, Clone, PartialEq, Debug)]
pub(crate) struct CreatureDeed {
    pub realm: RealmId,
    pub id: CreatureId,
    pub kind: String,
    pub cell: BlockPos,
    pub deed: String,
    pub phase: Phase,
    /// The player its steps were about, if one.
    pub player: Option<PlayerId>,
    /// The other creature they were about, if one.
    pub other: Option<CreatureId>,
}

/// What a deed that a script asks for is about.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum DeedAbout {
    Player(PlayerId),
    /// Another creature: a step whose `who` names its kind is about that one.
    Creature(CreatureId),
    /// Where a step `go_to_place` goes.
    Place(BlockPos),
}

/// A harm took from one, and it lives.
#[derive(Event, Clone, PartialEq, Debug)]
pub(crate) struct CreatureHarmed {
    pub realm: RealmId,
    pub id: CreatureId,
    pub kind: String,
    pub cell: BlockPos,
    /// `pack:name`.
    pub harm: String,
    /// Who struck it, when a player did.
    pub by: Option<PlayerId>,
    /// The creature that struck it, when one did.
    pub by_creature: Option<CreatureId>,
}

/// How one appeared.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Came {
    /// The spawn rules brought it.
    Wild,
    /// A script or a command made it.
    Spawned,
    /// It came back with its land.
    Back,
    /// It took the place of the one of this id, which grew.
    Grown(CreatureId),
    /// It was born of two that are there.
    Born,
}

/// One appeared.
#[derive(Event, Clone, PartialEq, Debug)]
pub(crate) struct CreatureCame {
    pub realm: RealmId,
    pub id: CreatureId,
    pub kind: String,
    pub cell: BlockPos,
    pub how: Came,
}

impl CreatureDeed {
    /// `news` of the creature `id` of the kind `kind`, that stands in `cell` of `realm`.
    pub(super) fn of(
        news: DeedNews,
        (realm, id, cell): (RealmId, CreatureId, BlockPos),
        kind: &Kind,
    ) -> Option<Self> {
        let deed = kind.rules.does.get(news.deed)?;
        Some(Self {
            realm,
            id,
            kind: kind.name.as_str().to_owned(),
            cell,
            deed: deed.name.to_string(),
            phase: news.phase,
            player: news.about.and_then(Other::player),
            other: news.about.and_then(Other::creature),
        })
    }
}

/// One thing the scripts have yet to hear of a creature.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum CreatureNews {
    Deed(CreatureDeed),
    Harmed(CreatureHarmed),
    Came(CreatureCame),
}

/// Has the scripts hear who appeared, what became of the told deeds and who was harmed, whenever it was: at the tick's turn
/// of the creatures, realm by realm.
pub(super) fn report_to_scripts(
    mut realms: Realms<'_, '_, &'static mut Creatures>,
    mut commands: Commands<'_, '_>,
) {
    for &realm in &*realms.numbers() {
        let Some(mut creatures) = realms.get_mut(realm) else {
            continue;
        };
        for news in creatures.bypass_change_detection().news.drain(..) {
            match news {
                CreatureNews::Deed(deed) => commands.trigger(deed),
                CreatureNews::Harmed(harmed) => commands.trigger(harmed),
                CreatureNews::Came(came) => commands.trigger(came),
            }
        }
    }
}

/// What the creatures that died kept for their mods, and the realm they died in, until the scripts have heard of the death: read by
/// the handlers that hear of it. Only a world with scripts has it, so that nothing piles up without them.
#[derive(Resource, Default, Debug)]
pub(crate) struct Remains(pub(crate) BTreeMap<CreatureId, (RealmId, StackData)>);

/// A player used an item, or an empty hand, on one, and nothing kept it from doing so.
#[derive(Event, Debug)]
pub(crate) struct CreatureUsed {
    pub realm: RealmId,
    pub player: PlayerId,
    pub id: CreatureId,
    pub kind: String,
    pub cell: BlockPos,
    pub item: Option<ItemTypeId>,
    /// Whether a rule of its kind's file took it.
    pub taken: bool,
}

/// The middle of a cell, on its floor.
fn floor_of(cell: BlockPos) -> SubBlockPos {
    let corner = SubBlockPos::from_block(cell);
    let half = SUB_BLOCK_UNITS / 2;
    SubBlockPos::new(corner.x + half, corner.y, corner.z + half)
}

impl Creatures {
    /// `id`, of the kind `kind`, appeared as `how` says: the scripts are to hear of it.
    pub(super) fn came(&mut self, id: CreatureId, kind: &Kind, how: Came) {
        let Some(creature) = self.all.get(&id) else {
            return;
        };
        self.news.push(CreatureNews::Came(CreatureCame {
            realm: self.kept.realm,
            id,
            kind: kind.name.as_str().to_owned(),
            cell: creature.state.pos.block(),
            how,
        }));
    }

    /// The creature `id`, if it is there.
    pub(crate) fn seen<'a>(&self, id: CreatureId, kinds: &'a Kinds) -> Option<SeenCreature<'a>> {
        let creature = self.all.get(&id)?;
        let kind = kinds.get(creature.kind)?;
        Some(SeenCreature {
            id,
            kind: kind.name.as_str(),
            cell: creature.state.pos.block(),
        })
    }

    /// Those within `within` blocks of `at`, of the kind `only` or of any, by their numbers: [`MOST_SEEN`] at
    /// most, those after `after`. The cost is that of those in the chunks around.
    pub(crate) fn seen_around<'a>(
        &self,
        at: BlockPos,
        within: i32,
        (only, after): (Option<&str>, Option<CreatureId>),
        kinds: &'a Kinds,
    ) -> Vec<SeenCreature<'a>> {
        let only = match only.map(|name| kinds.named(name)) {
            None => None,
            Some(Some(kind)) => Some(kind),
            Some(None) => return Vec::new(),
        };
        if !at.is_in_world() {
            return Vec::new();
        }
        let within = within.clamp(0, FARTHEST_SEEN);
        let from = floor_of(at);
        let mut found = BTreeSet::new();
        for (_, there) in self.chunks_from(corners(at, within)) {
            let asked = (there.iter()).filter(|(kind, _)| only.is_none_or(|only| only == **kind));
            for &id in asked.flat_map(|(_, ids)| ids) {
                let near = |id| (self.all.get(&id)).map(|creature| apart(creature.state.pos, from));
                if after.is_none_or(|after| id > after)
                    && near(id).is_some_and(|far| far <= within as f32)
                {
                    found.insert(id);
                    if found.len() > MOST_SEEN {
                        found.pop_last();
                    }
                }
            }
        }
        (found.into_iter())
            .filter_map(|id| self.seen(id, kinds))
            .collect()
    }

    /// What `id` has of the gauge `gauge` of its kind, in thousandths.
    pub(crate) fn gauge_of(&self, id: CreatureId, gauge: &str, kinds: &Kinds) -> Option<i32> {
        let creature = self.all.get(&id)?;
        let rules = &kinds.get(creature.kind)?.rules;
        let number = (rules.measures.iter()).position(|(name, _)| &**name == gauge)?;
        Some(creature.mind.gauge(rules, number, self.now))
    }

    /// What mods keep on `id`.
    pub(crate) fn data_of(&self, id: CreatureId) -> Option<&StackData> {
        self.all.get(&id)?.data.as_ref()
    }

    /// Keeps `value` on `id` for the pack `pack`, in place of what it kept; `None` takes it away. It goes with
    /// the creature into its row, and into what it grows into.
    pub(crate) fn set_data(
        &mut self,
        id: CreatureId,
        (pack, value): (&str, Option<&[u8]>),
    ) -> Result<(), &'static str> {
        if self.dying.contains_key(&id) {
            return Err("the creature is dying");
        }
        let creature = self.all.get_mut(&id).ok_or(GONE)?;
        if creature.row.is_none() {
            return Err("it only passes: nothing is kept of it");
        }
        let data = StackData::with(creature.data.as_ref(), pack, value);
        let long = |data: &StackData| data.bytes().len() > MAX_CREATURE_DATA_LEN;
        if data.as_ref().is_some_and(long) {
            return Err("a creature keeps no more data than that");
        }
        if data != creature.data {
            creature.data = data;
            self.write_by(id, self.now);
        }
        Ok(())
    }

    /// The name of the deed `id` is at, told or not.
    pub(crate) fn deed_of<'a>(&self, id: CreatureId, kinds: &'a Kinds) -> Option<&'a str> {
        let creature = self.all.get(&id)?;
        let deeds = &kinds.get(creature.kind)?.rules.does;
        Some(&*deeds.get(creature.mind.current_deed()?)?.name)
    }

    /// Has `id` do the deed `name` of its kind, about `about` if it says so.
    pub(crate) fn request_deed(
        &mut self,
        id: CreatureId,
        (name, about): (&str, Option<DeedAbout>),
        (kinds, land): (&Kinds, Land<'_>),
    ) -> Result<(), &'static str> {
        if self.dying.contains_key(&id) {
            return Err("the creature is dying");
        }
        let now = self.now;
        // One that is not found is refused, or the deed would be about whoever is nearest.
        let (met, place) = match about {
            None => (None, None),
            Some(DeedAbout::Player(player)) => {
                let met = self.found_at(Other::Player(player), kinds, land);
                (Some(met.ok_or("no such player is there")?), None)
            }
            Some(DeedAbout::Creature(other)) => {
                if other == id {
                    return Err("a creature does nothing about itself");
                }
                let met = self.found_at(Other::Creature(other), kinds, land);
                (
                    Some(met.ok_or("the other creature is gone, or hides")?),
                    None,
                )
            }
            Some(DeedAbout::Place(place)) => {
                let from = self.all.get(&id).ok_or(GONE)?.state.pos;
                if !place.is_in_world() || apart(from, floor_of(place)) > FARTHEST_SENT {
                    return Err("the place is too far from it");
                }
                (None, Some(place))
            }
        };
        let creature = self.all.get_mut(&id).ok_or(GONE)?;
        if creature.thinks.is_none() {
            return Err("no player is near: it does not move");
        }
        let kind = kinds.get(creature.kind).ok_or(GONE)?;
        let deed = (kind.rules.does.iter())
            .position(|deed| *deed.name == *name)
            .ok_or("its kind has no such deed")?;
        (creature.mind).request(deed, (met.map(|met| met.who), met), place, now);
        self.thinks_soon(id);
        Ok(())
    }

    /// How much `id` trusts `player`, in thousandths: 0 for one it takes for a stranger.
    pub(crate) fn trust_of(&self, id: CreatureId, player: PlayerId) -> Option<i32> {
        let creature = self.all.get(&id)?;
        Some(trust_in(creature.mind.trusts(), player))
    }

    /// From now on `id` trusts `player` by `value` thousandths, kept with it if it is kept.
    pub(crate) fn set_trust(
        &mut self,
        id: CreatureId,
        (player, value): (PlayerId, i32),
    ) -> Result<(), &'static str> {
        if self.dying.contains_key(&id) {
            return Err("the creature is dying");
        }
        if !(0..=MAX_TRUST).contains(&value) {
            return Err("a trust is from 0 to 100");
        }
        let (now, clock) = (self.now, self.clock);
        let creature = self.all.get_mut(&id).ok_or(GONE)?;
        if trust_in(creature.mind.trusts(), player) != value {
            creature.mind.set_trust(player, value, clock);
            self.write_by(id, now);
        }
        Ok(())
    }

    /// One more of the kind `kind`, standing in the cell `at`, `most` in all.
    pub(crate) fn spawn(
        &mut self,
        kind: &str,
        at: BlockPos,
        (kinds, land): (&Kinds, Land<'_>),
        most: usize,
    ) -> Result<CreatureId, &'static str> {
        let none = "no pack has that kind of creature";
        let id = kinds.named(kind).ok_or(none)?;
        let kind = kinds.get(id).ok_or(none)?;
        if !at.is_in_world() {
            return Err("the cell is past the world's edge");
        }
        self.make((id, kind), floor_of(at), land, most)
            .map_err(|why| match why {
                NotMade::TooMany => "there are as many creatures as there may be",
                NotMade::NoRoom => "there is no room for it there",
            })
    }

    /// `id` is no more, and leaves nothing.
    pub(crate) fn take_away(&mut self, id: CreatureId) -> Result<(), &'static str> {
        if !self.all.contains_key(&id) {
            return Err(GONE);
        }
        self.remove(id);
        Ok(())
    }

    /// `amount` thousandths more, or fewer, of the gauge `gauge` of `id`. One whose gauge that kills is empty
    /// then dies as of its own gauges.
    pub(crate) fn add_to_gauge(
        &mut self,
        id: CreatureId,
        (gauge, amount): (&str, i32),
        kinds: &Kinds,
    ) -> Result<(), &'static str> {
        if self.dying.contains_key(&id) {
            return Err("the creature is dying");
        }
        let now = self.now;
        let creature = self.all.get_mut(&id).ok_or(GONE)?;
        let rules = &kinds.get(creature.kind).ok_or(GONE)?.rules;
        let number = (rules.measures.iter())
            .position(|(name, _)| &**name == gauge)
            .ok_or("its kind has no such gauge")?;
        creature.mind.add(rules, number, amount, now);
        if creature.mind.is_dead(rules, now) {
            self.dying.insert(id, DiesOf::Itself);
        } else {
            self.thinks_soon(id);
            self.write_by(id, now);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
