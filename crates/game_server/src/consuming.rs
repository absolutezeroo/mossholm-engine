//! Items that players consume (ADR 0086): a player holds its use on what is in its hand for as long as
//! the item's file says, then loses one of it and gets what it does, both saved in one transaction.
//!
//! The client says when it starts and when it stops (`ClientIntent::Consume`); the time is the
//! server's, from the tick it answers the start. A request names the last tick its client had
//! simulated and is answered at the next one, once the edits before it are applied (as emotes, ADR
//! 0070). A stop, or a block mined next, that comes a little before the end still counts as one that
//! waited for it: the start may have been answered late (`mining_tolerance_ticks`).
//!
//! It ends for nothing when its player stops, mines, breaks, places or uses a block, dies, or when the
//! stack it is of is no longer in the slot it was held in. Choosing another slot does not end it here:
//! that message comes ahead of the ticks, and a client that means it says it stops.
//!
//! An item with a `cooldown` starts it once it is consumed, and none of its group begins before it is over
//! (`session::cooldowns`).
//!
//! The stack in the player's selected slot must be of the type the client names. In a mode whose items are
//! free (ADR 0099) it does the same, but nothing is taken nor waited for.
//!
//! The others see it (`game_net::Act::Consuming`), and each one consumed (`PlayerAction::consumed`).

use std::hash::{BuildHasher, RandomState};

use bevy::prelude::*;
use game_net::{Act, PlayerAction};
use game_protocol::ItemId;
use game_sim::{Items, PlayModes, PlayerMode, Statuses, TICK_HZ, Tick, status_ticks};
use game_voxel::ItemTypeId;

use crate::edit::EditLimits;
use crate::gauges::{
    BodyRules, ConsumedKind, Dead, GaugeRules, GaugeStep, Lasting, Moment, PlayerGauges,
};
use crate::inventory::{ItemSystem, SelectedSlot, count_stocks};
use crate::joining::GaugeSaves;
use crate::lying::LyingTurn;
use crate::session::{Cooldowns, Placing, SessionPlayer};
use crate::ticks::is_ahead;
use crate::world::WorldClock;

/// Ticks between two starts of a player: each is sent to everyone who sees it. One asked sooner waits.
const BETWEEN_STARTS: u32 = TICK_HZ / 5;

/// The step that answers what players asked and ends what is over.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Consumes;

/// On a player: what it consumes, and what its client asked of it.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Consuming {
    /// The last one asked, or none any more, not answered yet, and its client's tick.
    pending: Option<(Tick, Option<ItemTypeId>)>,
    under_way: Option<UnderWay>,
    /// The tick of its last start.
    started: Option<Tick>,
    /// The requests refused so far.
    refused: u32,
}

/// An item being consumed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct UnderWay {
    kind: ItemTypeId,
    /// The stack it is of, and its slot.
    stack: (u16, ItemId),
    since: Tick,
    /// In ticks.
    needed: u32,
    /// How many ticks before the end of its cooldown it began: added to the next one.
    early: u32,
    /// The blocks its player had broken and used by then: one more ends it.
    done: (u8, u8),
}

impl UnderWay {
    fn act(&self) -> Act {
        Act::consuming(self.since, self.needed)
    }
}

/// What becomes of what is under way in a tick.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Turn {
    GoesOn,
    Done,
    Lost,
}

impl Consuming {
    /// It takes the place of the last one asked: constant work, and memory, a message.
    pub(crate) fn ask(&mut self, tick: Tick, item: Option<ItemTypeId>) {
        self.pending = Some((tick, item));
    }

    /// What is under way ends, and what was asked is not answered.
    pub(crate) fn cut_short(&mut self) {
        (self.pending, self.under_way) = (None, None);
    }

    /// Whether what was asked is to be answered at `now`: after its tick, whose edits are applied once
    /// it is simulated, and for a start, some time after the last one.
    fn is_due(&self, now: Tick) -> bool {
        self.pending.is_some_and(|(tick, item)| {
            let soon = (self.started)
                .is_some_and(|started| now.0.wrapping_sub(started.0) < BETWEEN_STARTS);
            tick != now && !is_ahead(tick, now) && !(item.is_some() && soon)
        })
    }
}

impl UnderWay {
    /// What becomes of it at `now`: `held` says whether its stack is still there, `asked` whether its
    /// player asked something else since, and `tolerance` how many ticks early that may come.
    fn turn(
        &self,
        now: Tick,
        action: &PlayerAction,
        (held, asked): (bool, bool),
        tolerance: u32,
    ) -> Turn {
        let spent = now.0.wrapping_sub(self.since.0);
        let near = spent.saturating_add(tolerance) >= self.needed;
        let (broken, used) = self.done;
        let busy = action.act != self.act() || action.broken != broken;
        // A block placed may be what was consumed: never both.
        if !held || action.used != used || (busy && !near) {
            Turn::Lost
        } else if spent >= self.needed || ((busy || asked) && near) {
            Turn::Done
        } else {
            Turn::GoesOn
        }
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, Consuming>();
    // Every tick, those simulated together in a late frame included, after its movement and what it did
    // to the gauges, and before what became of each player is told.
    app.add_systems(
        FixedPostUpdate,
        consume
            .in_set(Consumes)
            .after(GaugeStep::Goes)
            .before(GaugeStep::Told)
            .run_if(crate::schedule::running),
    )
    .configure_sets(FixedPostUpdate, LyingTurn.after(Consumes))
    // An item may place a block too: the edits of the same frame are paid with what is left, and with
    // what was picked up.
    .add_systems(FixedPostUpdate, count_stocks.after(Consumes).after(LyingTurn));
}

/// What a player that may consume something is made of.
type Consumer = (
    Entity,
    &'static mut Consuming,
    &'static mut PlayerAction,
    &'static mut PlayerGauges,
    &'static mut Statuses,
    &'static mut Cooldowns,
    &'static SessionPlayer,
    Option<&'static SelectedSlot>,
    Option<&'static PlayerMode>,
    Has<Dead>,
);

/// The player `player` consumed one of `item`: told once it is gone and what it does is done.
#[derive(Event, Debug)]
pub(crate) struct ItemConsumed {
    pub player: Entity,
    pub item: String,
}

fn consume(
    (tick, clock): (Res<'_, Tick>, Res<'_, WorldClock>),
    (rules, bodies): (Option<Res<'_, GaugeRules>>, Res<'_, BodyRules>),
    kinds: Option<Res<'_, Items>>,
    (limits, modes): (Res<'_, EditLimits>, PlayModes<'_>),
    saves: GaugeSaves<'_>,
    mut items: ItemSystem<'_, '_>,
    mut players: Query<'_, '_, Consumer, Without<Placing>>,
    chances: Local<'_, RandomState>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(rules), Some(kinds)) = (rules, kinds) else {
        return;
    };
    let now = *tick;
    for (
        player,
        mut consuming,
        mut action,
        mut gauges,
        mut statuses,
        mut cooldowns,
        session,
        slot,
        mode,
        dead,
    ) in &mut players
    {
        // Read first: most players do nothing of it, and a mutable access marks what it touches changed.
        let asked = consuming.is_due(now);
        let free = modes.rules(mode).free_items;
        if let Some(way) = consuming.under_way {
            let (slot, stack) = way.stack;
            let held = (items.held(player, slot)).is_some_and(|held| held.item == stack);
            let turn = way.turn(
                now,
                &action,
                (held && !dead, asked),
                limits.mining_tolerance_ticks,
            );
            if turn != Turn::GoesOn {
                consuming.under_way = None;
                if action.act == way.act() {
                    action.act = Act::Nothing;
                }
            }
            if turn == Turn::Done {
                let item = kinds.get(way.kind);
                let named = item.map(|item| item.name.as_str());
                let kind = named.and_then(|name| bodies.consumed.get(name));
                let took = kind.ok_or("it is not consumed").and_then(|kind| {
                    let leaves = kind.leaves.as_deref();
                    if !free {
                        items.consume(player, slot, stack, leaves)?;
                    }
                    Ok(kind)
                });
                match took {
                    Ok(kind) => {
                        action.consumed = action.consumed.wrapping_add(1);
                        let mut calls = 0_u32;
                        let mut draw = || {
                            calls += 1;
                            let drawn = chances.hash_one((player, now.0, calls)) % 100;
                            // Under a hundred.
                            u8::try_from(drawn).unwrap_or(u8::MAX)
                        };
                        Lasting {
                            bodies: &bodies,
                            rules: &rules,
                            gauges: &mut gauges,
                            statuses: &mut statuses,
                            at: Moment::after(now, *clock),
                        }
                        .consumed(kind, &mut draw);
                        // With the item, in the tick's batch: neither without the other.
                        let batch = items.saves();
                        let cooldown = item.and_then(|item| item.cooldown.as_ref());
                        if let Some(cooldown) = cooldown.filter(|_| !free) {
                            cooldowns.start_after(way.kind, cooldown, now, way.early);
                            Cooldowns::save(&mut cooldowns, batch, *session, now);
                        }
                        if !free {
                            saves.save(batch, *session, Some(gauges.reborrow()), Some(&statuses));
                        }
                        if let Some(item) = named {
                            let item = item.to_owned();
                            commands.trigger(ItemConsumed { player, item });
                        }
                    }
                    Err(reason) => {
                        consuming.refused = consuming.refused.saturating_add(1);
                        debug!(?player, reason, "an item not consumed");
                    }
                }
            }
        }
        if !asked {
            continue;
        }
        let wanted = consuming.pending.take().and_then(|(_, item)| item);
        // What was under way ends, whatever is asked now.
        if let Some(way) = consuming.under_way.take()
            && action.act == way.act()
        {
            action.act = Act::Nothing;
        }
        let Some(kind) = wanted else {
            continue;
        };
        let began = (|| {
            if dead {
                return Err("its player is dead");
            }
            if action.act.shows_at(now) {
                return Err("its player is busy");
            }
            let item = kinds.get(kind).ok_or("no such item")?;
            let takes = item.consumed.as_ref().ok_or("it is not consumed")?;
            let cooldown = item.cooldown.as_ref().filter(|_| !free);
            let early = cooldown.map_or(0, |it| cooldowns.left(&it.group, now));
            if early > limits.mining_tolerance_ticks {
                return Err("its player still waits to use it again");
            }
            let rule: &ConsumedKind =
                (bodies.consumed.get(&item.name)).ok_or("it is not consumed")?;
            if !rule.may_begin(&rules, &gauges, clock.ticks()) {
                return Err("a gauge is not under its value");
            }
            let slot = slot.map_or(0, |slot| slot.0);
            let held = (items.held(player, slot))
                .filter(|held| held.name == item.name)
                .ok_or("its player holds none")?;
            let stack = (slot, held.item);
            Ok(UnderWay {
                kind,
                stack,
                since: now,
                needed: status_ticks(takes.takes_ms),
                early,
                done: (action.broken, action.used),
            })
        })();
        match began {
            Ok(way) => {
                consuming.started = Some(now);
                consuming.under_way = Some(way);
                action.act = way.act();
            }
            Err(reason) => {
                consuming.refused = consuming.refused.saturating_add(1);
                debug!(?player, reason, "consuming an item refused");
            }
        }
    }
}

#[cfg(test)]
mod tests;
