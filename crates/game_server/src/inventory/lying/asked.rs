//! What a player walks over, asked about before it is picked up ([`LetsHandle::lets_pick_up`]): what would be taken,
//! worked out without taking it, and what was refused lately, which is not asked about at every tick.

use std::collections::BTreeMap;
use std::num::NonZeroU16;

use bevy::prelude::*;
use game_persistence::{ItemOp, ItemOwner};
use game_protocol::LyingId;
use game_sim::{TICK_HZ, VoxelWorld};

use super::{Handled, max_stack, picked_up, saved};
use crate::inventory::ItemIds;
use crate::inventory::asked::{Answer, LetsHandle, PickingUp, PlayerNow, PlayerParts};
use crate::inventory::inside::gather;
use crate::inventory::movers::brought;
use crate::inventory::system::ItemSystem;

/// The ticks before a stack refused to a player is asked about again for them.
const ASKED_AGAIN_AFTER: u64 = 2 * TICK_HZ as u64;
/// How long after that it is still the same refusal, whose reason was told: a tick may have nothing left to ask it
/// again.
const SAME_REFUSAL: u64 = TICK_HZ as u64 / 2;
/// The stacks asked about in one tick at most: past them, those walked over wait for the next.
const MOST_ASKED: usize = 64;

/// The stacks refused to players lately, each until when nobody is asked again.
#[derive(Default)]
pub(crate) struct Refusals(BTreeMap<(Entity, LyingId), u64>);

/// Who is asked in one tick, and how often it was.
pub(super) struct Asking<'a> {
    judge: Option<&'a mut Box<dyn LetsHandle>>,
    refusals: &'a mut Refusals,
    /// How often in this tick; [`MOST_ASKED`] too once nothing is left for one more.
    asked: usize,
    now: u64,
}

impl<'a> Asking<'a> {
    /// `judge` when it decides something of it, at `now` of the world's clock.
    pub(super) fn of(
        judge: Option<&'a mut Box<dyn LetsHandle>>,
        refusals: &'a mut Refusals,
        now: u64,
    ) -> Self {
        (refusals.0).retain(|_, until| until.saturating_add(SAME_REFUSAL) >= now);
        Self {
            judge: judge.filter(|judge| judge.decides_picking_up()),
            refusals,
            asked: 0,
            now,
        }
    }

    /// Whether `player` was refused the stack `id` too lately to ask again.
    pub(super) fn is_refused(&self, player: Entity, id: LyingId) -> bool {
        let until = self.refusals.0.get(&(player, id));
        self.judge.is_some() && until.is_some_and(|&until| until > self.now)
    }

    /// Whether `player`, who walks over the stack `id` and holds the slot `selected`, may pick it up in this tick,
    /// when it [was not refused](Self::is_refused) lately. One none of which has room is let through, for its caller
    /// to find that out. What was not asked about is noted nowhere: it is no refusal.
    pub(super) fn lets(
        &mut self,
        system: &mut ItemSystem<'_, '_>,
        world: &mut VoxelWorld,
        players: &Query<'_, '_, PlayerParts>,
        (player, id, selected): (Entity, LyingId, u16),
    ) -> Answer {
        let Some(judge) = self.judge.as_mut() else {
            return Answer::Lets;
        };
        // Before what would be taken is worked out, which costs as much as taking it.
        if self.asked >= MOST_ASKED {
            return Answer::NotAsked;
        }
        let refused = self.refusals.0.contains_key(&(player, id));
        let Some(what) = system.would_pick_up(player, id, selected) else {
            return Answer::Lets;
        };
        self.asked += 1;
        let realm = system.realm_of(player);
        let mut ground = system.lend_ground(realm);
        let answer = match (players.get(player), system.players.get(player)) {
            (Ok(parts), Ok((_, inventory))) => {
                let picking = PickingUp {
                    who: PlayerNow::of(parts, inventory),
                    what: &what,
                    again: refused,
                };
                judge.lets_pick_up(world, &mut ground, &picking)
            }
            // It is not there any more.
            _ => Answer::NotAsked,
        };
        system.give_back_ground(realm, ground);
        match answer {
            Answer::Lets => {
                self.refusals.0.remove(&(player, id));
            }
            Answer::Refuses => {
                let until = self.now.saturating_add(ASKED_AGAIN_AFTER);
                self.refusals.0.insert((player, id), until);
            }
            // Nor would there be anything left for the stacks after it.
            Answer::NotAsked => self.asked = MOST_ASKED,
        }
        answer
    }
}

impl ItemSystem<'_, '_> {
    /// What of `id` [`Self::pick_up`] would give `player`, who holds the slot `selected`; `None` when nothing of it
    /// has room. Nothing is changed, and no id is given.
    fn would_pick_up(&mut self, player: Entity, id: LyingId, selected: u16) -> Option<Handled> {
        let realm = self.realm_of(player);
        let (session, inventory) = self.players.get(player).ok()?;
        let (Some(items), Some(floor)) = (&self.items, self.ground.open(realm)) else {
            return None;
        };
        let (lies, held) = floor.held(id)?;
        let inside = inventory.inside_total().saturating_add(held.inside_len());
        if held.holds_stacks() && inside > self.limits.inner_stacks {
            return None;
        }
        let mut from = saved(realm, lies, held);
        // Ids of its own: nothing is made of these operations.
        let gathered = self.holders.as_ref().map_or_else(Vec::new, |holders| {
            let holders = (&*holders.0, self.limits.inner_stacks);
            let ids = &mut ItemIds::default();
            gather(items, ids, inventory, holders, (held, from))
        });
        let gathered = (gathered.iter()).fold(0_u16, |sum, (_, op)| sum.saturating_add(put(op)));
        let there = from.quantity.get();
        let mut count = gathered.min(there);
        if let Some(left) = NonZeroU16::new(there - count) {
            from.quantity = left;
            let owner = ItemOwner::Player(session.player);
            let ops = picked_up(
                inventory,
                (held, from),
                max_stack(items, &held.name),
                (owner, self.limits.slots, selected),
            );
            count = (ops.iter()).fold(count, |sum, op| sum.saturating_add(put(op)));
        }
        (count > 0).then(|| Handled {
            id,
            cell: lies.body.cell(),
            item: held.name.clone(),
            count: count.into(),
            source: lies.source,
        })
    }
}

/// How many items `op` puts somewhere.
fn put(op: &ItemOp) -> u16 {
    brought(op).map_or(0, |(_, count)| count.get())
}

#[cfg(test)]
mod tests;
