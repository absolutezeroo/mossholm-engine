//! Creatures that grow (ADR 0102): an age is a kind of its own, and one becomes the next once it has lived so long,
//! by the world's clock, whether somebody was there or not.
//!
//! For the clients the young one is gone and another stands there: the creature gets a new [`CreatureId`]. For the
//! world's database it is the same row, its number, its parent, its home and its colours with it.

use game_protocol::CreatureId;
use game_sim::overlaps_solid;

use super::mind::Draws;
use super::{Came, Comes, CreatureDeed, CreatureNews, Creatures, Kinds, Land};

impl Creatures {
    /// `id` becomes what its kind grows into, if its time has come and its new body has room. Asked at each of its
    /// thoughts: one that has several ages behind it goes through them one after the other.
    pub(super) fn grows(&mut self, id: CreatureId, kinds: &Kinds, land: Land<'_>) {
        // One that only passes has no row, and does not grow.
        let Some((creature, row)) = (self.all.get(&id)).and_then(|it| Some((it, it.row?))) else {
            return;
        };
        let Some(from) = kinds.get(creature.kind) else {
            return;
        };
        let Some(grows) = from.rules.grows else {
            return;
        };
        // Each at an age of its own, the same after a restart.
        let mut draws = Draws::new(row.key.get().cast_unsigned());
        let became = row.became.saturating_add(draws.ticks(grows.after_s));
        if self.clock < became || self.dying.contains_key(&id) {
            return;
        }
        let Some(into) = kinds.get(grows.into) else {
            return;
        };
        // Where it stands, or not yet: put elsewhere, it would go through walls and floors.
        let feet = creature.state.pos;
        let body = land.bodies.of(Some(&into.body_in(Default::default())));
        if overlaps_solid(land.world, land.blocks, body.aabb(feet)) {
            return;
        }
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
        let (chunk, kind) = (creature.chunk, creature.kind);
        let cell = feet.block();
        let left = (creature.mind.cut_short(&from.rules))
            .and_then(|news| CreatureDeed::of(news, (id, cell), from));
        let Some(grown) = self.put((grows.into, needs), comes) else {
            return;
        };
        self.news.extend(left.map(CreatureNews::Deed));
        if let Some(creature) = self.all.get_mut(&grown) {
            creature.mind.remembers(trusts, home);
            creature.data = data;
        }
        self.takes_up(grown, lasts);
        self.hand_row(id, grown, became);
        self.lives(grown);
        self.sleeps(id);
        self.take_out(chunk, kind, id);
        self.forget(id);
        self.came(grown, into, Came::Grown(id));
    }
}

#[cfg(test)]
mod tests;
