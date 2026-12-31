//! Creatures harmed (ADR 0101), by a player or by another creature: the bodies a blow may meet, put back to where its attacker saw them; what a
//! harm takes from one, by the gauge of its own that the kind of harm names; and its death.
//!
//! One whose gauge that kills is empty is noted ([`Creatures::dying`]) and goes at the end of the tick, however many struck
//! it in it: it dies once. Its row in the world's database and what it gives are in one batch.

use std::cell::OnceCell;
use std::hash::{BuildHasher as _, RandomState};

use bevy::prelude::*;
use game_content::blocks::Way;
use game_protocol::{ContentName, CreatureId, MoveInput, PlayerId};
use game_sim::{Blocks, Bodies, MoveState, Tick, VoxelWorld, push_away};
use game_voxel::{Aabb, BlockId, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos};

use super::judged::{Leaving, LeftJudge};
use super::senses::{Met, Other};
use super::{CreatureDied, CreatureHarmed, CreatureNews, Creatures, Kinds, NEAR_A_BLOCK, corners};
use crate::inventory::{Inventory, OwedGives, PlayerNow, PlayerParts, StackData};
use crate::loot::{Asked, Drawn, LootRules};
use crate::lying::LyingSource;
use crate::mechanisms::HarmKind;
use crate::world::{BlockBiomes, ChunkGenerator, ChunkSaves};

/// Half of how wide a player is taken to be until the creature sees it itself, in units.
const PLAYER_HALF: i32 = 3 * SUB_BLOCK_UNITS / 10;

/// A player that harms a creature, as that one knows it from then on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Attacker {
    pub player: PlayerId,
    pub feet: SubBlockPos,
    /// Over its feet, in units.
    pub eyes: i32,
    /// Whether creatures heed it, by its mode.
    pub sensed: bool,
    /// The type of what it struck with.
    pub with: Option<ItemTypeId>,
}

impl Attacker {
    fn met(&self) -> Met {
        Met {
            who: Other::Player(self.player),
            kind: None,
            feet: self.feet,
            eyes: self.eyes,
            half: PLAYER_HALF,
            loud: 0.0,
            works: 0.0,
            sneaks: false,
            is_nothing: !self.sensed,
            lit: None,
            holds: self.with,
        }
    }
}

impl Creatures {
    /// The box of each that a blow from `eyes` may reach, `reach` units far, where it was `back` ticks ago.
    pub(crate) fn boxes_back<'a>(
        &'a self,
        (eyes, reach): (SubBlockPos, i32),
        back: u64,
        (kinds, bodies): (&'a Kinds, &'a Bodies),
    ) -> impl Iterator<Item = (CreatureId, Aabb)> + 'a {
        let tick = self.now.saturating_sub(back);
        // Past the reach by as much as a body is wide and may have gone since.
        let blocks = reach / SUB_BLOCK_UNITS + 1 + NEAR_A_BLOCK;
        self.chunks_from(corners(eyes.block(), blocks))
            .flat_map(|(_, there)| there.values().flatten())
            .filter_map(move |&id| {
                let creature = self.all.get(&id)?;
                let state = &creature.state;
                let was = creature.trail.at(tick);
                let (feet, posture) = was.unwrap_or((state.pos, state.posture));
                let kind = kinds.get(creature.kind)?;
                if creature.mind.is_hidden(&kind.rules) {
                    return None;
                }
                let body = kind.body_in(posture);
                Some((id, bodies.of(Some(&body)).aabb(feet)))
            })
    }

    /// Where the feet of `id` are.
    pub(crate) fn feet(&self, id: CreatureId) -> Option<SubBlockPos> {
        self.all.get(&id).map(|creature| creature.state.pos)
    }

    /// Whether `harm` would take from `id`: it is there, not dying, and its kind has the gauge the harm names.
    pub(crate) fn takes_harm(&self, id: CreatureId, harm: &HarmKind, kinds: &Kinds) -> bool {
        !self.dying.contains_key(&id)
            && (self.all.get(&id))
                .and_then(|creature| kinds.get(creature.kind))
                .is_some_and(|kind| {
                    let named = |(name, _): &(Box<str>, _)| **name == *harm.takes_from;
                    kind.rules.measures.iter().any(named)
                })
    }

    /// `by` does `amount` thousandths of the harm `harm` to `id`: whether that struck it, which one that is dying
    /// of another is too. It takes from the gauge of its kind that the harm names, and nothing from a kind without it.
    pub(crate) fn harm(
        &mut self,
        id: CreatureId,
        (harm, amount): (&HarmKind, i32),
        by: Attacker,
        kinds: &Kinds,
    ) -> bool {
        let of = DiesOf::Blow(by.with, Some(by.player));
        self.harm_by(id, (harm, amount), (Some(by.met()), of), kinds)
    }

    /// The same as a script asks it: by a player, or by nobody.
    pub(crate) fn harm_asked(
        &mut self,
        id: CreatureId,
        harm: (&HarmKind, i32),
        by: Option<Attacker>,
        kinds: &Kinds,
    ) -> Result<(), &'static str> {
        if !self.all.contains_key(&id) {
            return Err("the creature is gone");
        }
        let struck = match by {
            Some(by) => self.harm(id, harm, by, kinds),
            None => self.harm_by(id, harm, (None, DiesOf::Itself), kinds),
        };
        struck
            .then_some(())
            .ok_or("the harm takes nothing from its kind")
    }

    /// The same by whoever `by` is, if anybody; `of` is what it dies of if it does.
    pub(super) fn harm_by(
        &mut self,
        id: CreatureId,
        (harm, amount): (&HarmKind, i32),
        (by, of): (Option<Met>, DiesOf),
        kinds: &Kinds,
    ) -> bool {
        if self.dying.contains_key(&id) {
            return true;
        }
        let (now, clock) = (self.now, self.clock);
        let Some(creature) = self.all.get_mut(&id) else {
            return false;
        };
        let Some(kind) = kinds.get(creature.kind) else {
            return false;
        };
        let amount = creature.lasts.resisted(&harm.name, amount);
        let rules = &kind.rules;
        let named = |(name, _): &(Box<str>, _)| **name == *harm.takes_from;
        let Some(gauge) = rules.measures.iter().position(named) else {
            return false;
        };
        if !creature.mind.harm(rules, (gauge, amount), by, (now, clock)) {
            return false;
        }
        let dies = creature.mind.is_dead(rules, now);
        self.hurt
            .extend(ContentName::new(&harm.name).map(|name| (id, name)));
        if dies {
            self.dying.insert(id, of);
        } else {
            // One that dies of it is told as dead alone.
            self.news.push(CreatureNews::Harmed(CreatureHarmed {
                id,
                kind: kind.name.as_str().to_owned(),
                cell: creature.state.pos.block(),
                harm: harm.name.to_string(),
                by: by.and_then(|met| met.who.player()),
                by_creature: by.and_then(|met| met.who.creature()),
            }));
            self.thinks_soon(id);
            self.write_by(id, now);
        }
        true
    }

    /// `by`, that looks by `yaw`, pushes `id` away by `speed` thousandths of a block a second, less what its kind resists.
    /// The clients are told of it at once, and go on from there as the server does. One that is dying falls where it is.
    pub(crate) fn push(
        &mut self,
        id: CreatureId,
        (by, yaw): (Attacker, u16),
        speed: u16,
        kinds: &Kinds,
    ) {
        self.push_from(id, (by.feet, yaw), speed, kinds);
    }

    /// The same by whoever stands at `from`.
    pub(super) fn push_from(
        &mut self,
        id: CreatureId,
        (from, yaw): (SubBlockPos, u16),
        speed: u16,
        kinds: &Kinds,
    ) {
        let now = self.now;
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        let resists = (kinds.get(creature.kind)).map_or(100, |kind| kind.rules.resists_push);
        let felt = u32::from(speed) * u32::from(100_u8.saturating_sub(resists)) / 100;
        let felt = u16::try_from(felt).unwrap_or(speed);
        let felt = creature.lasts.fights.feels(felt);
        // One that no player is near to does not move.
        if felt == 0 || creature.thinks.is_none() || self.dying.contains_key(&id) {
            return;
        }
        // It lets go of what it held on to.
        creature.input.modes &= !MoveInput::CLING;
        creature.state.movement.prev_modes &= !(MoveInput::CLING | MoveState::UNDER);
        push_away(&mut creature.state, (from, yaw), felt);
        creature.told = now;
        self.changed.insert(id);
        self.moving.insert(id, true);
    }

    /// Those that die leave the world, each with where it was, what it gives from, and how it went.
    pub(super) fn bury(&mut self, kinds: &Kinds) -> Vec<Buried> {
        let mut buried = Vec::new();
        for (id, of) in std::mem::take(&mut self.dying) {
            let Some(creature) = self.all.get(&id) else {
                continue;
            };
            let kind = kinds.get(creature.kind);
            buried.push(Buried {
                id,
                kind: kind.map_or_else(String::new, |kind| kind.name.as_str().to_owned()),
                feet: creature.state.pos,
                gives: kind.and_then(|kind| kind.rules.gives.clone()),
                of,
                data: creature.data.clone(),
            });
            self.remove(id);
            self.died.insert(id);
            if matches!(of, DiesOf::Hunted(_)) {
                self.killed.insert(id, self.now);
            }
        }
        buried
    }
}

/// When those that died in the tick leave the world: whatever harms them comes before.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Dies;

/// What one dies of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum DiesOf {
    /// What its own gauges do as time passes.
    Itself,
    /// A blow, with an item of this type, by this player when one struck it.
    Blow(Option<ItemTypeId>, Option<PlayerId>),
    /// A blow of this other creature.
    Hunted(CreatureId),
}

/// One that died.
pub(super) struct Buried {
    id: CreatureId,
    kind: String,
    feet: SubBlockPos,
    /// A table of the packs' loot.
    gives: Option<Box<str>>,
    of: DiesOf,
    /// What mods kept on it.
    data: Option<StackData>,
}

/// Those that die in the tick leave, and what they give, once the mods changed it ([`LeftJudge`]), is owed where they
/// were (`inventory::OwedGives`): the frame's batch has both.
pub(super) fn die(
    (tick, kinds, blocks): (Res<'_, Tick>, Res<'_, Kinds>, Option<Res<'_, Blocks>>),
    (rules, generator): (Option<Res<'_, LootRules>>, Option<Res<'_, ChunkGenerator>>),
    (mut judge, mut world, players): (
        Option<ResMut<'_, LeftJudge>>,
        Option<ResMut<'_, VoxelWorld>>,
        Query<'_, '_, (PlayerParts, &Inventory)>,
    ),
    saves: Option<Res<'_, ChunkSaves>>,
    mut creatures: ResMut<'_, Creatures>,
    mut owed: ResMut<'_, OwedGives>,
    chances: Local<'_, RandomState>,
    mut commands: Commands<'_, '_>,
) {
    // Read first: a write would mark it changed at every tick. Without saves to tell, they wait.
    if creatures.dying.is_empty() || saves.is_some_and(|saves| !saves.accepts_edits()) {
        return;
    }
    let mut calls = 0_u32;
    // From a seed no client knows, a new one at each start.
    let mut draw = |under: u32| {
        calls = calls.wrapping_add(1);
        let drawn = chances.hash_one((tick.0, calls)) % u64::from(under.max(1));
        u32::try_from(drawn).unwrap_or(0)
    };
    let mut judge = judge.as_mut().and_then(|judge| judge.0.as_mut());
    for buried in creatures.bury(&kinds) {
        let Buried {
            id,
            kind,
            feet,
            gives,
            of,
            data,
        } = buried;
        let (by, with) = match of {
            DiesOf::Blow(with, by) => (by, with),
            DiesOf::Itself | DiesOf::Hunted(_) => (None, None),
        };
        let by_creature = match of {
            DiesOf::Hunted(by) => Some(by),
            DiesOf::Itself | DiesOf::Blow(..) => None,
        };
        let cell = feet.block();
        let mut drawn = Drawn::new();
        if let (Some(table), Some(rules), Some(blocks)) = (gives, &rules, &blocks) {
            let place = OnceCell::new();
            let biomes = || {
                *place.get_or_init(|| match &generator {
                    Some(generator) => generator.biomes_at(cell),
                    None => BlockBiomes::default(),
                })
            };
            let (way, tool) = match of {
                DiesOf::Blow(with, _) => (Way::Broken, with),
                DiesOf::Itself => (Way::Changed, None),
                DiesOf::Hunted(_) => (Way::Hunted, None),
            };
            let asked = Asked {
                registry: blocks,
                // No block goes: what asks for one gives nothing.
                block: BlockId::AIR,
                way,
                tool,
                biomes: &biomes,
            };
            rules.draw(&asked, Some(&table), &mut draw, &mut drawn);
        }
        let mut carrying = Vec::new();
        if let (Some(judge), Some(world)) = (judge.as_mut(), world.as_mut()) {
            // One blow at most killed it: the players are looked at once, and only where somebody is asked.
            let striker = by
                .and_then(|by| (players.iter()).find(|((_, session, ..), _)| session.player == by));
            let leaving = Leaving {
                id,
                kind: &kind,
                cell,
                by: striker.map(|(parts, inventory)| PlayerNow::of(parts, inventory)),
                with,
                by_creature,
                data: data.as_ref(),
            };
            let world = world.bypass_change_detection();
            carrying = judge.change_left(world, &mut creatures, &leaving, &mut drawn);
        }
        owed.leaves((cell, LyingSource::Creature), drawn, carrying);
        commands.trigger(CreatureDied {
            id,
            kind,
            cell,
            by,
            with,
            by_creature,
            data,
        });
    }
}

#[cfg(test)]
mod tests;
