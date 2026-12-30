//! What a `world/spawns/` file says, checked: the names it has come out whole.

use super::Known;
use crate::checks::Checks;
use crate::creatures::{
    LEAVES_AFTER_S_RANGE, LEAVES_BEYOND_RANGE, MAX_ONE_IN, MAX_SPAWN_GROUP, MAX_SPAWN_WITH,
    SPAWN_AWAY_RANGE, SPAWN_EVERY_S_RANGE, SPAWN_NEAR_RANGE, SpawnFile,
};

impl Checks<'_> {
    /// `None` when its creature is none; what else is wrong is among the errors.
    pub(super) fn spawn(&mut self, mut spawn: SpawnFile, known: &Known<'_>) -> Option<SpawnFile> {
        if spawn.with_land.is_none() && spawn.over_time.is_none() {
            self.refuse("neither `with_land` nor `over_time`: none ever comes".to_owned());
        }
        if let Some(with_land) = spawn.with_land {
            if !(1..=MAX_ONE_IN).contains(&with_land.one_in) {
                self.refuse(format!(
                    "`with_land.one_in` is {}, expected 1 to {MAX_ONE_IN}",
                    with_land.one_in
                ));
            }
            self.group_size("with_land.group", with_land.group);
            if spawn.place.under_sky == Some(false) {
                self.refuse(
                    "`with_land`: those come on the surface, never where `under_sky` is `false`"
                        .to_owned(),
                );
            }
            if spawn.leaves.is_some() {
                self.refuse(
                    "`with_land` with `leaves`: those of the land come once, and stay".to_owned(),
                );
            }
        }
        if let Some(over_time) = spawn.over_time {
            self.within("over_time.every_s", over_time.every_s, SPAWN_EVERY_S_RANGE);
            self.within("over_time.near", over_time.near, SPAWN_NEAR_RANGE);
            self.span("over_time.away", over_time.away, SPAWN_AWAY_RANGE);
            self.group_size("over_time.group", over_time.group);
            if over_time.most_near == 0 {
                self.refuse("`over_time.most_near` is 0: none ever comes".to_owned());
            }
        } else if spawn.hours.is_some() {
            self.refuse("`hours` says when they come `over_time`, which is not there".to_owned());
        }
        if let Some((from, to)) = spawn.hours {
            self.within("hours", from, 0.0..=24.0);
            self.within("hours", to, 0.0..=24.0);
        }
        if let Some(leaves) = spawn.leaves {
            self.within("leaves.beyond", leaves.beyond, LEAVES_BEYOND_RANGE);
            self.within("leaves.after_s", leaves.after_s, LEAVES_AFTER_S_RANGE);
        }
        let place = &mut spawn.place;
        place.biomes = self.names("where.biomes", std::mem::take(&mut place.biomes));
        if !place.on.is_empty() {
            self.blocks_of("where.on", &mut place.on, known);
        }
        if !place.fluids.is_empty() {
            self.blocks_of("where.in", &mut place.fluids, known);
            for fluid in &place.fluids {
                let registry = &known.loaded.registry;
                let is_one = (registry.type_of(fluid))
                    .and_then(|kind| registry.default_state(kind))
                    .is_some_and(|id| registry.fluid(id).is_some());
                if !is_one {
                    self.refuse(format!("`where.in`: `{fluid}` is no fluid"));
                }
            }
            if !place.on.is_empty() {
                self.refuse("`where`: `on` with `in`: one in a fluid stands on nothing".to_owned());
            }
        }
        if let Some((lowest, highest)) = place.height
            && lowest > highest
        {
            self.refuse(format!(
                "`where.height` is ({lowest}, {highest}), expected the lowest first"
            ));
        }
        if let Some((least, most)) = place.lit
            && (least > most || most > 15)
        {
            self.refuse(format!(
                "`where.lit` is ({least}, {most}), expected the least first, 15 at most"
            ));
        }
        self.count("with", spawn.with.len(), 0..=MAX_SPAWN_WITH);
        for beside in &mut spawn.with {
            let (least, most) = beside.count;
            if least > most || most == 0 || most > MAX_SPAWN_GROUP {
                self.refuse(format!(
                    "`with.count` is ({least}, {most}), expected the least first, 0 to {MAX_SPAWN_GROUP}"
                ));
            }
            let Some(creature) = self.name("with.creature", &beside.creature) else {
                continue;
            };
            if !known.kinds.contains(&creature) {
                self.refuse(format!("`with`: no pack has the creature `{creature}`"));
            }
            beside.creature = creature;
        }
        let creature = self.name("creature", &spawn.creature)?;
        if !known.kinds.contains(&creature) {
            self.refuse(format!("`creature`: no pack has the creature `{creature}`"));
            return None;
        }
        spawn.creature = creature;
        Some(spawn)
    }

    fn group_size(&mut self, at: &str, (least, most): (u8, u8)) {
        if least == 0 || least > most || most > MAX_SPAWN_GROUP {
            self.refuse(format!(
                "`{at}` is ({least}, {most}), expected the least first, 1 to {MAX_SPAWN_GROUP}"
            ));
        }
    }
}
