//! Creatures that become another kind (ADR 0102). An age is a kind of its own, and one becomes the next once it has lived
//! so long, by the world's clock, whether somebody was there or not; one that a player uses something on may become
//! another at once ([`super::touched`]).
//!
//! For the clients the first one is gone and another stands there: the creature gets a new [`CreatureId`]. For the
//! world's database it is the same row, its number, its parent, its home and its colours with it.

use game_protocol::CreatureId;
use game_sim::overlaps_solid;

use super::mind::{Draws, ticks_between};
use super::{Came, Comes, CreatureDeed, CreatureNews, Creatures, KindId, Kinds, Land, Over};

impl Creatures {
    /// `id` becomes what its kind grows into, if its time has come and its new body has room. Asked at each of its
    /// thoughts: one that has several ages behind it goes through them one after the other.
    pub(super) fn grows(
        &mut self,
        id: CreatureId,
        kinds: &Kinds,
        (land, over): (Land<'_>, Over<'_>),
    ) {
        // One that only passes has no row, and does not grow.
        let Some((creature, row)) = (self.all.get(&id)).and_then(|it| Some((it, it.row?))) else {
            return;
        };
        let Some(grows) = kinds.get(creature.kind).and_then(|kind| kind.rules.grows) else {
            return;
        };
        // Each at an age of its own, the same after a restart.
        let mut draws = Draws::new(row.key.get().cast_unsigned());
        let after = ticks_between(&mut draws, grows.after_s).saturating_sub(row.sooner);
        let became = row.became.saturating_add(after);
        let is_ripe = self.clock >= became && !self.dying.contains_key(&id);
        if is_ripe && self.has_room_as(id, grows.into, kinds, land) {
            self.turns(id, (grows.into, became), kinds, (land, over));
        }
    }

    /// Whether the body of the kind `into` is free where `id` stands: put elsewhere, it would go through walls and floors.
    pub(super) fn has_room_as(
        &self,
        id: CreatureId,
        into: KindId,
        kinds: &Kinds,
        land: Land<'_>,
    ) -> bool {
        let found = self.all.get(&id).zip(kinds.get(into));
        found.is_some_and(|(creature, into)| {
            let body = land.bodies.of(Some(&into.body_in(Default::default())));
            !overlaps_solid(land.world, land.blocks, body.aabb(creature.state.pos))
        })
    }

    /// `id` is one of the kind `into` from now on, and since `became` by the world's clock, if a number is left for it. One
    /// that only passed is kept.
    pub(super) fn turns(
        &mut self,
        id: CreatureId,
        (kind_into, became): (KindId, u64),
        kinds: &Kinds,
        (land, over): (Land<'_>, Over<'_>),
    ) {
        let Some(creature) = self.all.get(&id) else {
            return;
        };
        let Some((from, into)) = kinds.get(creature.kind).zip(kinds.get(kind_into)) else {
            return;
        };
        let feet = creature.state.pos;
        let now = self.now;
        let needs = into.rules.gauges.held(now, |number| {
            let (name, _) = into.rules.measures.get(number)?;
            let mut own = from.rules.measures.iter();
            let had = own.position(|(other, _)| other == name)?;
            Some(creature.mind.gauge(&from.rules, had, now))
        });
        let comes = Comes {
            feet,
            yaw: creature.input.yaw,
            passing: None,
        };
        let trusts = creature.mind.trusts().to_vec();
        let home = creature.mind.home();
        let data = creature.data.clone();
        let lasts = creature.lasts.clone();
        let born = creature.born.clone();
        let (chunk, kind) = (creature.chunk, creature.kind);
        let cell = feet.block();
        let left = (creature.mind.cut_short(&from.rules))
            .and_then(|news| CreatureDeed::of(news, (self.kept.realm, id, cell), from));
        let had_row = creature.row.is_some();
        let Some(grown) = self.put((kind_into, needs), comes) else {
            return;
        };
        self.news.extend(left.map(CreatureNews::Deed));
        if let Some(creature) = self.all.get_mut(&grown) {
            creature.mind.remembers(trusts, home);
            creature.data = data;
        }
        if had_row {
            self.hand_row(id, grown, became);
        } else {
            let row = self.new_row(grown);
            if let Some(creature) = self.all.get_mut(&grown) {
                creature.row = row;
            }
            self.write_by(grown, now);
        }
        self.takes_up(grown, lasts);
        if let Some(creature) = self.all.get_mut(&grown) {
            creature.born_with(into, born, (grown, now));
        }
        self.marks(grown, kinds, (land, over));
        self.lives(grown);
        self.sleeps(id);
        self.take_out(chunk, kind, id);
        self.forget(id);
        self.came(grown, into, Came::Grown(id));
    }
}

#[cfg(test)]
mod tests;
