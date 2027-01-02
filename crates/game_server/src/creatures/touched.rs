//! A player uses what is in hand, or an empty hand, on a creature (`ClientIntent::UseOn`, ADR 0102): the first rule of its
//! kind's `takes` that fits is done. It moves the gauges and the trust of the creature, begins a deed of it, and takes or
//! wears the item.
//!
//! The client names the creature it draws under its crosshair, a little late: it gains nothing by naming another that is
//! as near. It is refused when its player is dead or may not interact, when this client was not told of that
//! creature, when it is out of reach, hidden by a block or by itself, or in an area that keeps the player out, and when the hand does not hold
//! what it says. One for which no rule fits is no fault: the creature does not want it.
//!
//! What the item costs and what the creature is from then on are recorded in one frame, so in one tick's batch: both are
//! kept, or neither. Such a use is no use of the item elsewhere: it starts no cooldown and `items.on_used` does not tell
//! of it. Mods' scripts hear it as a use of a creature, a rule taking it or not, and may ask for items no rule of the
//! kind names ([`super::Kinds::set_uses`]).
//! In a mode whose items are free (ADR 0099) it costs nothing, and nothing is left in its place.
//!
//! What a rule gives lies where the creature stands ([`super::yields`]). One that has no room for what it would become is
//! left as it is, and nothing is spent.

use std::num::NonZeroU16;

use bevy::prelude::*;
use game_net::PlayerAction;
use game_protocol::{CreatureId, ItemId, PlayerId};
use game_sim::{
    Blocks, Bodies, BodyMotion, BodyState, Items, PlayModes, PlayerMode, SimPos, Statuses, TICK_HZ,
    Tick, body_in, hands_of,
};
use game_voxel::{Aabb, ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::ControlledBy;

use super::senses::{Other, sees_through};
use super::tell::KnownCreatures;
use super::yields::{Tool, Yields};
use super::{Above, CreatureJudge, CreatureUsed, Creatures, Kinds, Land, Over, Touching};
use crate::gauges::Dead;
use crate::inventory::{ItemSystem, SelectedSlot};
use crate::protected::Areas;
use crate::realm::{InRealm, RealmBlocks, Realms};
use crate::rights::edit_rights;
use crate::rights::{Rights, ServerRights};
use crate::session::{Placing, SessionPlayer};
use crate::ticks::is_ahead;
use game_persistence::RealmId;

/// Ticks between two uses of a player answered: one asked sooner waits.
const BETWEEN_TOUCHES: u32 = TICK_HZ / 5;
/// How much farther than its player reaches a creature may be, in units: its client draws it where it was when the last
/// word of it left, and it may run.
const DRAWN_LATE: i32 = 3 * SUB_BLOCK_UNITS / 2;

/// On a player: the last use on a creature its client asked for.
#[derive(Component, Default, Debug)]
pub(crate) struct TouchesCreature {
    /// Not answered yet, and its client's tick.
    pending: Option<(Tick, Option<ItemTypeId>, CreatureId)>,
    /// The tick the last one was answered.
    answered: Option<Tick>,
    /// The requests refused so far.
    refused: u32,
}

impl TouchesCreature {
    /// It takes the place of the last one asked: constant work, and memory, a message.
    pub(crate) fn ask(&mut self, tick: Tick, item: Option<ItemTypeId>, creature: CreatureId) {
        self.pending = Some((tick, item, creature));
    }

    /// Whether one waits that may be answered at `now`.
    pub(crate) fn is_due(&self, now: Tick) -> bool {
        self.pending.is_some_and(|(tick, ..)| {
            let soon = (self.answered)
                .is_some_and(|answered| now.0.wrapping_sub(answered.0) < BETWEEN_TOUCHES);
            !is_ahead(tick, now) && !soon
        })
    }
}

/// What the hand pays.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Pays {
    Nothing,
    /// So many of the stack, and what comes in their place.
    Count((u16, ItemId), NonZeroU16, Option<ItemTypeId>),
    /// So many uses of it.
    Uses((u16, ItemId), u16),
}

impl Creatures {
    /// The rule of the kind of `id` that `player` using `item`, or an empty hand, on it is now: its number.
    fn rule_of(
        &self,
        id: CreatureId,
        (player, item): (PlayerId, Option<ItemTypeId>),
        kinds: &Kinds,
        (land, over): (Land<'_>, Over<'_>),
    ) -> Option<usize> {
        self.asked(id, kinds, (land, over), |creature, ask| {
            creature.mind.rule_of(ask, player, item)
        })
        .flatten()
    }

    /// `player`, `tool` in hand, did to `id` what the rule `rule` of its kind says.
    pub(super) fn touched(
        &mut self,
        (id, rule): (CreatureId, usize),
        (player, tool): (PlayerId, Tool),
        kinds: &Kinds,
        (land, over): (Land<'_>, Over<'_>),
    ) {
        let (now, clock) = (self.now, self.clock);
        let met = self
            .players
            .iter()
            .find(|met| met.who == Other::Player(player));
        let met = met.copied();
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        let Some(kind) = kinds.get(creature.kind) else {
            return;
        };
        let Some(rule) = kind.rules.takes.get(rule) else {
            return;
        };
        (creature.mind).touched(&kind.rules, rule, (player, met), (now, clock));
        if let Some(row) = &mut creature.row {
            row.sooner = row.sooner.saturating_add(rule.ages);
        }
        let cell = creature.state.pos.block();
        if let Some(table) = &rule.gives {
            let times = creature.mind.gives_so_much(&kind.rules);
            self.leaves_there(cell, Yields::Table(table.clone(), tool, times));
        }
        self.thinks_soon(id);
        // With what it cost, in this frame.
        self.write_by(id, now);
        if let Some(into) = rule.becomes {
            self.turns(id, (into, clock), kinds, (land, over));
        }
    }

    /// Whether one whose feet are at `feet` reaches the creature `id` with `body`, nothing between them.
    fn is_at_hand(
        &self,
        id: CreatureId,
        (feet, body): (SubBlockPos, &BodyMotion),
        kinds: &Kinds,
        land: Land<'_>,
    ) -> Result<(), &'static str> {
        let creature = self.all.get(&id).ok_or("the creature is gone")?;
        // It leaves at the next tick: nothing is spent on it meanwhile.
        if self.dying.contains_key(&id) {
            return Err("the creature is dying");
        }
        let kind = kinds
            .get(creature.kind)
            .ok_or("the creature is of no kind")?;
        if creature.mind.is_hidden(&kind.rules) {
            return Err("the creature hides");
        }
        let state = &creature.state;
        let its = land.bodies.of(Some(&kind.body_in(state.posture)));
        let eyes = SubBlockPos {
            y: feet.y.saturating_add(body.eyes),
            ..feet
        };
        let reach = body.reach.saturating_add(DRAWN_LATE);
        if !is_within(eyes, its.aabb(state.pos), reach) {
            return Err("the creature is out of reach");
        }
        let seen = |up: i32| {
            let (from, to) = ((feet, body.eyes), (state.pos, up));
            sees_through((land.world, land.blocks), from, to)
        };
        if seen(its.eyes) || seen(its.eyes / 2) {
            Ok(())
        } else {
            Err("a block hides the creature")
        }
    }
}

/// Whether the nearest point of `aabb` is within `reach` units of `eyes`.
fn is_within(eyes: SubBlockPos, aabb: Aabb, reach: i32) -> bool {
    let axis = |eye: i32, min: i32, max: i32| {
        let eye = i64::from(eye);
        let off = eye - eye.max(i64::from(min)).min(i64::from(max));
        off.saturating_mul(off)
    };
    let (min, max) = (aabb.min, aabb.max);
    let far = axis(eyes.x, min.x, max.x)
        .saturating_add(axis(eyes.y, min.y, max.y))
        .saturating_add(axis(eyes.z, min.z, max.z));
    far <= i64::from(reach) * i64::from(reach)
}

type Toucher = (
    Entity,
    &'static mut TouchesCreature,
    &'static mut PlayerAction,
    (
        &'static SimPos,
        Option<&'static BodyState>,
        &'static InRealm,
    ),
    (&'static SessionPlayer, Option<&'static ControlledBy>),
    Option<&'static SelectedSlot>,
    (Option<&'static PlayerMode>, Option<&'static Statuses>),
    Has<Dead>,
);

/// What players reach in their realm.
type Reached = (
    Option<&'static mut RealmBlocks>,
    Option<&'static mut Creatures>,
    Option<&'static Areas>,
);

/// Answers what players asked to use on creatures, in the realm of each.
pub(crate) fn answer_touches(
    tick: Res<'_, Tick>,
    mut realms: Realms<'_, '_, Reached>,
    (blocks, bodies): (Option<Res<'_, Blocks>>, Res<'_, Bodies>),
    (kinds, types): (Option<Res<'_, Kinds>>, Option<Res<'_, Items>>),
    mut above: Above<'_, '_>,
    (server, modes): (Option<Res<'_, ServerRights>>, PlayModes<'_>),
    (rights, told): (Query<'_, '_, &Rights>, Query<'_, '_, &KnownCreatures>),
    mut players: Query<'_, '_, Toucher, Without<Placing>>,
    mut judge: Option<ResMut<'_, CreatureJudge>>,
    mut items: ItemSystem<'_, '_>,
    mut commands: Commands<'_, '_>,
) {
    let (Some(blocks), Some(kinds)) = (blocks, kinds) else {
        return;
    };
    let now = *tick;
    for (
        player,
        mut asks,
        mut action,
        (pos, body, &InRealm(realm)),
        (session, link),
        slot,
        (mode, statuses),
        dead,
    ) in &mut players
    {
        // Read first: a mutable access marks it changed.
        if !asks.is_due(now) {
            continue;
        }
        let Some((_, item, id)) = asks.pending.take() else {
            continue;
        };
        asks.answered = Some(now);
        let Some((Some(mut world), Some(mut creatures), areas)) = realms.get_mut(realm) else {
            continue;
        };
        // Lent to who is asked, and given back as it was: nothing of it changes.
        let world = world.bypass_change_detection();
        let creatures = creatures.bypass_change_detection();
        let rules = modes.rules(mode);
        let land = Land {
            world,
            blocks: &blocks,
            bodies: &bodies,
        };
        let done = (|| {
            if dead {
                return Err("its player is dead");
            }
            let owner = link.map(|link| link.owner);
            let own_rights = owner.and_then(|owner| rights.get(owner).ok());
            if !edit_rights(server.as_deref(), own_rights, rules).1 {
                return Err("its player may not interact");
            }
            if !(owner.and_then(|owner| told.get(owner).ok())).is_some_and(|told| told.knows(id)) {
                return Err("its client was not told of the creature");
            }
            let body = hands_of(statuses, now).on(body_in(rules, bodies.of(body)));
            creatures.is_at_hand(id, (pos.0, &body), &kinds, land)?;
            let at = (creatures.get(id)).map(|creature| creature.state.pos.block());
            let kept = (areas.zip(at))
                .is_some_and(|(areas, at)| areas.forbids(Some(session.player), at, true));
            if kept {
                return Err("the creature is in an area that keeps it out");
            }
            let slot = slot.map_or(0, |slot| slot.0);
            let held = items.held(player, slot);
            let stack = match item {
                None if held.is_some() => return Err("its hand is not empty"),
                None => None,
                Some(item) => {
                    let kind = (types.as_deref())
                        .and_then(|types| types.get(item))
                        .ok_or("no such item")?;
                    let held = (held.filter(|held| held.name == kind.name))
                        .ok_or("its player holds none")?;
                    if kind.is_worn_out(held.wear) {
                        return Err("it is worn out");
                    }
                    Some(((slot, held.item), kind, held.quantity))
                }
            };
            let by = (session.player, item);
            let Some(rule) = creatures.rule_of(id, by, &kinds, (land, above.over(realm))) else {
                return Ok(None);
            };
            let said = (creatures.get(id))
                .and_then(|creature| kinds.get(creature.kind)?.rules.takes.get(rule));
            let (count, leaves) = said.map_or((0, None), |rule| (rule.takes, rule.leaves));
            if let Some(into) = said.and_then(|rule| rule.becomes)
                && !creatures.has_room_as(id, into, &kinds, land)
            {
                return Err("the creature has no room for what it would become");
            }
            let pays = match (stack.filter(|_| !rules.free_items), NonZeroU16::new(count)) {
                (None, _) => Pays::Nothing,
                (Some((_, _, held)), Some(count)) if held < count => {
                    return Err("it holds too few");
                }
                (Some((stack, ..)), Some(count)) => Pays::Count(stack, count, leaves),
                (Some((stack, kind, _)), None) => {
                    let uses = (kind.durability.as_ref()).map_or(0, |wears| wears.costs.told);
                    match uses {
                        0 => Pays::Nothing,
                        uses => Pays::Uses(stack, uses),
                    }
                }
            };
            Ok(Some((rule, pays)))
        })();
        // Who decides is asked once nothing else refuses, and only of what would be told of.
        let done = done.and_then(|done| {
            if done.is_some() && !items.saves().accepts_edits() {
                return Err("what comes of it could not be saved");
            }
            let is_told = done.is_some()
                || (creatures.get(id))
                    .and_then(|creature| kinds.get(creature.kind))
                    .is_some_and(|kind| kind.is_used_with(item));
            let touching = Touching {
                player: session.player,
                id,
                item,
                harm: None,
                players: None,
            };
            // The scripts are asked of those of the main realm alone.
            let judge = (judge.as_mut()).filter(|_| is_told && realm == RealmId::MAIN);
            let lets = judge.is_none_or(|judge| judge.lets(world, creatures, &touching));
            lets.then_some(done).ok_or("a script refuses it")
        });
        // As it was used: it may be another once it is done.
        let used = creatures.seen(id, &kinds);
        let kind = (creatures.get(id)).and_then(|creature| kinds.get(creature.kind));
        // Read before it is paid with: its last use may take it.
        let held = item.and_then(|_| items.held(player, slot.map_or(0, |slot| slot.0)));
        let tool = Tool {
            item,
            more: held.map_or(0, |held| items.betters(held).given),
        };
        // What it costs first: refused, nothing is done to the creature.
        let done = done.and_then(|done| {
            let Some((rule, pays)) = done else {
                return Ok((false, session.player));
            };
            match pays {
                Pays::Nothing => {}
                Pays::Count(stack, count, leaves) => {
                    let left = items.exchange(player, stack, count, leaves)?;
                    if let Some((left, seen)) = left.zip(used) {
                        creatures.leaves_there(seen.cell, Yields::One(left));
                    }
                }
                Pays::Uses(stack, uses) => {
                    if !items.take_uses(player, stack, uses) {
                        return Err("the item could not be worn");
                    }
                }
            }
            let by = (session.player, tool);
            let land = Land {
                world,
                blocks: &blocks,
                bodies: &bodies,
            };
            creatures.touched((id, rule), by, &kinds, (land, above.over(realm)));
            Ok((true, session.player))
        });
        match done {
            Ok((taken, by)) => {
                // The others see the hand move (ADR 0074).
                if taken || kind.is_some_and(|kind| kind.is_used_by_scripts(item)) {
                    action.used = action.used.wrapping_add(1);
                }
                let asked = taken || kind.is_some_and(|kind| kind.is_used_with(item));
                if let Some(seen) = used.filter(|_| asked && realm == RealmId::MAIN) {
                    commands.trigger(CreatureUsed {
                        player: by,
                        id,
                        kind: seen.kind.to_owned(),
                        cell: seen.cell,
                        item,
                        taken,
                    });
                }
            }
            Err(reason) => {
                asks.refused = asks.refused.saturating_add(1);
                debug!(?player, reason, "nothing done to a creature");
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
