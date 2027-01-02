//! What creatures give (ADR 0102): the packs' tables drawn for them, as they die ([`super::harmed`]) and as they live, for
//! what a player used on one ([`super::touched`]) or for a deed of theirs.
//!
//! What one that lives gives is noted as it happens and drawn once in the frame, after what the players used on creatures:
//! the batch that has it has the gauges it was paid with too. While the saves refuse what is new it waits, up to a number.

use std::cell::OnceCell;
use std::hash::{BuildHasher as _, RandomState};

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::blocks::Way;
use game_persistence::RealmId;
use game_sim::Blocks;
use game_voxel::{BlockId, BlockPos, ItemTypeId};

use super::Creatures;
use crate::inventory::OwedGives;
use crate::loot::{Asked, Drawn, LootRules};
use crate::lying::LyingSource;
use crate::realm::Realms;
use crate::world::{BlockBiomes, ChunkGenerator, ChunkSaves};

/// How many tables wait at most for what is saved: one that gives past it gives nothing.
const MOST_WAITING: usize = 1024;

/// What was in the hand of who has a creature give something: nothing for one that gives by itself.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Tool {
    pub item: Option<ItemTypeId>,
    /// How much more what improves it has the entries that say so give, in thousandths of a percent ([`Asked::more`]).
    pub more: u32,
}

/// What one that lives leaves where it stands.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) struct Yield {
    pub cell: BlockPos,
    pub what: Yields,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Yields {
    /// From this table, with this in the hand of who used it, and so many times as much as it says, in thousandths.
    Table(Box<str>, Tool, i32),
    One(ItemTypeId),
}

impl Creatures {
    /// `what` is to lie in `cell`. An item is always, for a player paid for it: one a press at most, while the saves take
    /// what is new.
    pub(super) fn leaves_there(&mut self, cell: BlockPos, what: Yields) {
        if self.yields.len() < MOST_WAITING || matches!(what, Yields::One(_)) {
            self.yields.push(Yield { cell, what });
        }
    }
}

/// Draws the packs' tables for creatures.
#[derive(SystemParam)]
pub(crate) struct Tables<'w, 's> {
    rules: Option<Res<'w, LootRules>>,
    blocks: Option<Res<'w, Blocks>>,
    generators: Realms<'w, 's, Option<&'static ChunkGenerator>>,
    /// From a seed no client knows, a new one at each start.
    chances: Local<'s, RandomState>,
    /// How many numbers were drawn.
    calls: Local<'s, u64>,
}

impl Tables<'_, '_> {
    /// What the table `table` gives in `cell` of `realm`, `way` being how it comes to give and `tool` what was in hand.
    pub fn draw(
        &mut self,
        table: &str,
        (realm, cell): (RealmId, BlockPos),
        (way, tool): (Way, Tool),
    ) -> Drawn {
        let mut drawn = Drawn::new();
        let (Some(rules), Some(blocks)) = (&self.rules, &self.blocks) else {
            return drawn;
        };
        let (chances, calls) = (&*self.chances, &mut *self.calls);
        let mut draw = |under: u32| {
            *calls = calls.wrapping_add(1);
            let number = chances.hash_one(*calls) % u64::from(under.max(1));
            u32::try_from(number).unwrap_or(0)
        };
        let place = OnceCell::new();
        let biomes = || {
            *place.get_or_init(|| match self.generators.get(realm).flatten() {
                Some(generator) => generator.biomes_at(cell),
                None => BlockBiomes::default(),
            })
        };
        let asked = Asked {
            registry: blocks,
            // No block goes: what asks for one gives nothing.
            block: BlockId::AIR,
            way,
            tool: tool.item,
            more: tool.more,
            biomes: &biomes,
        };
        rules.draw(&asked, Some(table), &mut draw, &mut drawn);
        drawn
    }

    /// `times` thousandths of what was `drawn`, what is left over a whole one being drawn: one of each at least.
    fn so_much(&mut self, mut drawn: Drawn, times: i32) -> Drawn {
        if times != 1000 {
            for count in drawn.values_mut().filter(|count| **count > 0) {
                let all = u64::from(*count) * u64::from(times.unsigned_abs());
                *self.calls = self.calls.wrapping_add(1);
                let more = self.chances.hash_one(*self.calls) % 1000 < all % 1000;
                let all = all / 1000 + u64::from(more);
                *count = u32::try_from(all).unwrap_or(u32::MAX).max(1);
            }
        }
        drawn
    }
}

/// What creatures left since the last frame is owed where they stood (`inventory::OwedGives`).
pub(crate) fn leave_yields(
    mut tables: Tables<'_, '_>,
    saves: Option<Res<'_, ChunkSaves>>,
    mut realms: Realms<'_, '_, (Option<&'static mut Creatures>, &'static mut OwedGives)>,
) {
    if saves.is_some_and(|saves| !saves.accepts_edits()) {
        return;
    }
    for &realm in &*realms.numbers() {
        let Some((creatures, mut owed)) = realms.get_mut(realm) else {
            continue;
        };
        // Read first: a write would mark it changed at every tick.
        let Some(mut creatures) = creatures.filter(|creatures| !creatures.yields.is_empty()) else {
            continue;
        };
        for Yield { cell, what } in std::mem::take(&mut creatures.yields) {
            let drawn = match what {
                Yields::Table(table, tool, times) => {
                    let drawn = tables.draw(&table, (realm, cell), (Way::Changed, tool));
                    tables.so_much(drawn, times)
                }
                Yields::One(item) => Drawn::from([(item, 1)]),
            };
            owed.leaves((cell, LyingSource::Creature), drawn, Vec::new());
        }
    }
}

#[cfg(test)]
mod tests;
