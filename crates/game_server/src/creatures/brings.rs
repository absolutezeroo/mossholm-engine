//! Others that one has come around it (the step `brings` of a deed, ADR 0097): they only pass, as what a file of `world/spawns/` has
//! `leaves` for, and live by their own file from then on. Nobody pays for them but the room of the world: so many around one, so many
//! in all, and so many that are looked a place for in a tick.

use game_content::creatures::Between;
use game_protocol::CreatureId;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::mind::Draws;
use super::senses::{apart, sees_through};
use super::way::{Around, Wet, ahead, yaw_to};
use super::{Came, Comes, Creatures, Kind, KindId, Kinds, Land, NotMade, Passing, floor_near};

/// How many have others come in a tick: those after them wait for the next. One past the most that wait has nobody come.
const AT_ONCE: usize = 8;
const MOST_WAITING: usize = 256;
/// How many places are looked at for each that comes.
const TRIES: usize = 12;
/// How far around one those of the kind are counted, in blocks.
const AROUND: f32 = 32.0;
/// How near a player is to be for it to matter whether one is seen to come, in blocks.
const SEEN_FROM: f32 = 64.0;

/// Who comes, and how.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Brings {
    pub kind: KindId,
    pub count: (u8, u8),
    /// None comes where as many of the kind are around it.
    pub most: usize,
    /// How far from it they come, in blocks.
    pub away: Between,
    pub passing: Passing,
}

impl Creatures {
    /// Those of `asked` have others come, after those that wait already.
    pub(super) fn others_come(
        &mut self,
        asked: Vec<(CreatureId, Brings)>,
        kinds: &Kinds,
        land: Land<'_>,
    ) {
        let room = MOST_WAITING.saturating_sub(self.brings.len());
        self.brings.extend(asked.into_iter().take(room));
        let now = self.brings.len().min(AT_ONCE);
        let turn: Vec<_> = self.brings.drain(..now).collect();
        for (id, brings) in turn {
            self.come_around(id, brings, kinds, land);
        }
    }

    fn come_around(
        &mut self,
        id: CreatureId,
        brings: Brings,
        kinds: &Kinds,
        land: Land<'_>,
    ) -> Option<()> {
        let caller = (self.all.get(&id)).filter(|_| !self.dying.contains_key(&id))?;
        let from = caller.state.pos;
        let kind = kinds.get(brings.kind)?;
        let there = self.count_near(brings.kind, from, AROUND);
        let mut draws = Draws::new(u64::from(id.0) ^ self.now.rotate_left(32));
        let count = draws.between(brings.count) as usize;
        for _ in 0..count.min(brings.most.saturating_sub(there)) {
            let feet = self.place_around(from, (kind, brings.away), land, &mut draws)?;
            let comes = Comes {
                feet,
                // To who called it.
                yaw: yaw_to(from.x - feet.x, from.z - feet.z),
                passing: Some(brings.passing),
            };
            match self.make_as((brings.kind, kind), comes, land, self.kept.most) {
                Ok(number) => self.came(number, kind, Came::Wild),
                Err(NotMade::TooMany) => return None,
                Err(NotMade::NoRoom) => {}
            }
        }
        Some(())
    }

    /// A place for one of `kind`, `away` from `from`: the first that no player sees, or else the first.
    fn place_around(
        &self,
        from: SubBlockPos,
        (kind, away): (&Kind, Between),
        land: Land<'_>,
        draws: &mut Draws,
    ) -> Option<SubBlockPos> {
        let body = land.bodies.of(Some(&kind.body_in(Default::default())));
        let around = Around {
            world: land.world,
            blocks: land.blocks,
            body: &body,
            ground: &kind.rules.ground,
        };
        let is_home = |feet: SubBlockPos| match around.wet(feet) {
            Some(Wet::Dry) => !around.lives_in(Wet::Swims),
            Some(wet) => around.lives_in(wet),
            None => false,
        };
        let mut seen = None;
        for _ in 0..TRIES {
            let far = away.at(draws.share());
            let (x, z) = ahead(draws.yaw(), (far * SUB_BLOCK_UNITS as f32) as i32);
            let at = SubBlockPos {
                x: from.x.saturating_add(x),
                z: from.z.saturating_add(z),
                ..from
            };
            let fits = |&feet: &SubBlockPos| {
                // What is not loaded stops a body too: it is no floor.
                let under = SubBlockPos::new(feet.x, feet.y - 1, feet.z).block();
                land.world.cell(under).is_some()
                    && is_home(feet)
                    && !around.hurts(feet)
                    && !around.stands_on(feet, &around.ground.never)
            };
            let Some(feet) = floor_near(land, kind, at.block()).filter(fits) else {
                continue;
            };
            if !self.is_seen(feet, body.eyes, land) {
                return Some(feet);
            }
            seen.get_or_insert(feet);
        }
        seen
    }

    /// Whether nothing stands between a player near enough and a body `tall` that stands at `feet`.
    fn is_seen(&self, feet: SubBlockPos, tall: i32, land: Land<'_>) -> bool {
        (self.players.iter())
            .filter(|player| apart(player.feet, feet) <= SEEN_FROM)
            .any(|player| {
                [0, tall].into_iter().any(|up| {
                    sees_through(
                        (land.world, land.blocks),
                        (player.feet, player.eyes),
                        (feet, up),
                    )
                })
            })
    }
}

#[cfg(test)]
mod tests;
