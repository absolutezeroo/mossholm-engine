//! What mods' scripts read of the creatures, do to them and hear of them (ADR 0050). A script asks: each
//! request is judged here, as a blow or a command would be.

use std::collections::BTreeSet;

use bevy::prelude::Event;
use game_protocol::{CreatureId, PlayerId};
use game_voxel::{BlockPos, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos};

use super::harmed::DiesOf;
use super::senses::apart;
use super::{Creatures, Kinds, Land, NotMade, corners};

/// The most one look around gives, and the farthest it looks, in blocks.
pub(crate) const MOST_SEEN: usize = 64;
pub(crate) const FARTHEST_SEEN: i32 = 32;

const GONE: &str = "the creature is gone";

/// A creature as a script sees it.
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
    pub id: CreatureId,
    pub kind: String,
    pub cell: BlockPos,
    /// Who struck the blow it died of, when a player did.
    pub by: Option<PlayerId>,
    /// With what.
    pub with: Option<ItemTypeId>,
}

/// A player used an item, or an empty hand, on one, and nothing kept it from doing so.
#[derive(Event, Debug)]
pub(crate) struct CreatureUsed {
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
