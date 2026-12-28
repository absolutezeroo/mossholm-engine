//! Players strike with what they hold (ADR 0101): the client says when it presses, never whom (`ClientIntent::Strike`).
//! What the item's file says decides the rest: a chain of blows, each with its pace, its width, when it lands and
//! what it does.
//!
//! A request names the last tick its client had simulated and is answered at the next one, once the edits before it
//! are applied (as emotes, ADR 0070). One that comes before the last blow is over waits, one at most: pressing
//! fast wins nothing and loses nothing. The next blow of the chain follows if it comes soon enough, with the same
//! stack; else the first does.
//!
//! The blow lands a little after it begins. Its attacker is taken as the server has it at that tick: where it
//! stands, where it looks, what is in its hand; dead, or with something else in the hand, it is lost. The others
//! are put back to where the attacker saw them, by what its client told and no more than the server's own bound
//! ([`StrikeLimits`]). The world is not: a wall built since is in the way.
//!
//! The blows of a tick are all found, then all done: two may kill each other. A blow that struck someone wears what it
//! was struck with, once, in the tick's batch with what it did. Creatures alone are struck so far.

use std::collections::BTreeMap;
use std::num::{NonZeroU8, NonZeroU16};

use bevy::prelude::*;
use game_content::items::StrikingItems;
use game_net::{Act, PlayerAction};
use game_protocol::{CreatureId, ItemId};
use game_sim::{
    Blocks, Blow, Bodies, BodyState, Items, PlayModes, PlayerInput, PlayerMode, SimPos, Tick,
    VoxelWorld, blow_ticks, struck,
};
use lightyear::prelude::ControlledBy;

use crate::commands::{Rights, ServerRights};
use crate::consuming::Consumes;
use crate::creatures::harmed::Attacker;
use crate::creatures::{Creatures, Kinds};
use crate::edit::{edit_rights, is_ahead};
use crate::gauges::{BodyRules, Dead};
use crate::inventory::{ItemSystem, SelectedSlot};
use crate::item_use::Uses;
use crate::mechanisms::TouchRules;
use crate::protected::{Areas, SafePlaces};
use crate::session::{Placing, SessionPlayer};
use crate::trail::MOST_BACK;

/// Default and range of `strike_rewind_ms`.
pub(crate) const DEFAULT_STRIKE_REWIND_MS: u32 = 250;
pub(crate) const STRIKE_REWIND_MS_RANGE: std::ops::RangeInclusive<u32> = 0..=500;
// What is kept of the bodies' ways goes as far back as the setting may.
const _: () =
    assert!(*STRIKE_REWIND_MS_RANGE.end() as u64 * game_sim::TICK_HZ as u64 / 1000 <= MOST_BACK);

/// The bound of what a client says of how late it sees the others (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct StrikeLimits {
    /// How many ticks a body is put back at most.
    pub rewind: u32,
}

impl Default for StrikeLimits {
    fn default() -> Self {
        Self::of_ms(DEFAULT_STRIKE_REWIND_MS)
    }
}

impl StrikeLimits {
    pub(crate) fn of_ms(ms: u32) -> Self {
        Self {
            rewind: blow_ticks(ms),
        }
    }
}

/// What the packs' items do as they strike, by their names: the server's part, beside what both sides know
/// (`ItemType::strikes`).
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct Weapons(BTreeMap<String, Weapon>);

#[derive(Clone, Debug)]
struct Weapon {
    /// The kind of harm, by its number.
    harm: u16,
    /// As many as the item's own.
    blows: Vec<Deals>,
}

/// What one blow does.
#[derive(Clone, Copy, Debug)]
struct Deals {
    /// In thousandths.
    amount: i32,
    most: NonZeroU8,
}

impl Weapons {
    /// Those of `items` whose harm is one of `touch`: the content was checked, so all of them.
    pub(crate) fn new(items: &StrikingItems, touch: &TouchRules) -> Self {
        let weapons = items.iter().filter_map(|(name, rules)| {
            let blows = rules.blows.iter().map(|blow| Deals {
                amount: blow.amount,
                most: NonZeroU8::new(blow.most).unwrap_or(NonZeroU8::MIN),
            });
            let weapon = Weapon {
                harm: touch.kind(&rules.harm)?,
                blows: blows.collect(),
            };
            Some((name.to_owned(), weapon))
        });
        Self(weapons.collect())
    }
}

/// The step in which blows begin and land.
#[derive(SystemSet, Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) struct Strikes;

/// On a player: the blow it is at, and what its client asked.
#[derive(Component, Clone, PartialEq, Eq, Default, Debug)]
pub(crate) struct Striking {
    asked: Option<Asked>,
    /// The last blow begun.
    last: Option<Begun>,
    /// The requests refused so far.
    refused: u32,
}

/// A press that is not answered yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Asked {
    tick: Tick,
    creatures_behind: u8,
}

/// A blow begun, all in ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Begun {
    since: Tick,
    /// In the chain of what it is struck with.
    number: usize,
    /// The stack in the hand, and its slot.
    stack: (u16, ItemId),
    lands: u32,
    every: u32,
    /// How long after `every` the next of the chain may still follow.
    chain: u32,
    creatures_behind: u8,
}

impl Striking {
    /// Its client pressed. One that waits already stays: constant work, and memory, a message. But for one
    /// from before the client's clock went back, whose tick it plays again.
    pub(crate) fn ask(&mut self, tick: Tick, creatures_behind: u8) {
        let earlier = |waits: Asked| tick.0.wrapping_sub(waits.tick.0) > u32::MAX / 2;
        if self.asked.is_none_or(earlier) {
            self.asked = Some(Asked {
                tick,
                creatures_behind,
            });
        }
    }

    /// What was asked, once it may be answered at `now`: after its tick, whose edits are applied once it is
    /// simulated, and once the last blow is over.
    fn due(&mut self, now: Tick) -> Option<Asked> {
        let over = (self.last).is_none_or(|last| last.age(now) >= last.every);
        self.asked
            .take_if(|asked| over && asked.tick != now && !is_ahead(asked.tick, now))
    }

    /// The blow that lands at `now`.
    fn lands(&self, now: Tick) -> Option<Begun> {
        self.last.filter(|last| last.age(now) == last.lands)
    }

    /// Which blow of a chain of `count` comes at `now` with the stack `stack`.
    fn next(&self, now: Tick, stack: (u16, ItemId), count: usize) -> usize {
        (self.last)
            .filter(|last| last.stack == stack && last.age(now) <= last.every + last.chain)
            .map_or(0, |last| (last.number + 1) % count.max(1))
    }
}

impl Begun {
    fn age(&self, now: Tick) -> u32 {
        now.0.wrapping_sub(self.since.0)
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, Striking>()
        .init_resource::<StrikeLimits>()
        .init_resource::<Weapons>()
        .add_systems(
            FixedPostUpdate,
            // Every tick, those simulated together in a late frame included, from where the tick left everybody.
            strike
                .in_set(Strikes)
                .after(Consumes)
                .before(Uses)
                .run_if(crate::shutdown::running),
        );
}

type Fighter = (
    Entity,
    &'static mut Striking,
    &'static mut PlayerAction,
    (
        &'static SimPos,
        &'static PlayerInput,
        Option<&'static BodyState>,
    ),
    (&'static SessionPlayer, Option<&'static ControlledBy>),
    Option<&'static SelectedSlot>,
    Option<&'static PlayerMode>,
    Has<Dead>,
);

/// A blow that lands in the tick.
struct Landing {
    player: Entity,
    blow: Blow,
    /// How many ticks the creatures are put back.
    back: u64,
    harm: u16,
    deals: Deals,
    by: Attacker,
    stack: (u16, ItemId),
    /// How many uses it takes of the stack once it strikes someone.
    costs: u16,
}

/// What blows are judged by.
type Rules<'w> = (
    Res<'w, Bodies>,
    Option<Res<'w, Items>>,
    Res<'w, Weapons>,
    Res<'w, BodyRules>,
    Res<'w, StrikeLimits>,
);

fn strike(
    tick: Res<'_, Tick>,
    (world, blocks): (Option<Res<'_, VoxelWorld>>, Option<Res<'_, Blocks>>),
    (bodies, kinds, weapons, harms, limits): Rules<'_>,
    modes: PlayModes<'_>,
    (areas, safe): (Option<Res<'_, Areas>>, SafePlaces<'_>),
    (server, rights): (Option<Res<'_, ServerRights>>, Query<'_, '_, &Rights>),
    (mut creatures, creature_kinds): (ResMut<'_, Creatures>, Res<'_, Kinds>),
    mut items: ItemSystem<'_, '_>,
    mut players: Query<'_, '_, Fighter, Without<Placing>>,
) {
    let (Some(world), Some(blocks), Some(kinds)) = (world, blocks, kinds) else {
        return;
    };
    let now = *tick;
    let mut landings = Vec::new();
    for (player, mut striking, mut action, body, who, slot, mode, dead) in &mut players {
        // Read first: most players strike nobody, and a mutable access marks what it touches changed.
        if striking.asked.is_none() && striking.lands(now).is_none() {
            continue;
        }
        let ((feet, input, state), (session, link)) = (body, who);
        let rules = modes.rules(mode);
        let slot = slot.map_or(0, |slot| slot.0);
        if dead {
            // The pace stays: one that comes back at once strikes no sooner for it.
            striking.asked = None;
            continue;
        }
        let mut land = |begun: Begun, items: &ItemSystem<'_, '_>| {
            let held =
                (items.held(player, slot)).filter(|held| (slot, held.item) == begun.stack)?;
            let id = kinds.id_of(&held.name)?;
            let item = kinds.get(id)?;
            let weapon = weapons.0.get(&held.name)?;
            let blow = item.strikes.as_ref()?.blows.get(begun.number)?;
            let eyes = bodies.of(state).eyes;
            let from = game_voxel::SubBlockPos {
                y: feet.0.y.saturating_add(eyes),
                ..feet.0
            };
            let reach = item.strikes.as_ref()?.reach;
            let costs = (item.durability.as_ref()).map_or(0, |wears| wears.costs.strike);
            landings.push(Landing {
                player,
                blow: Blow::looking(from, input.0, reach, blow.arc),
                back: u32::from(begun.creatures_behind).min(limits.rewind).into(),
                harm: weapon.harm,
                deals: *weapon.blows.get(begun.number)?,
                by: Attacker {
                    player: session.player,
                    feet: feet.0,
                    eyes,
                    sensed: rules.sensed,
                    with: Some(id),
                },
                stack: begun.stack,
                costs: if rules.free_items { 0 } else { costs },
            });
            Some(())
        };
        if let Some(begun) = striking.lands(now) {
            land(begun, &items);
        }
        let Some(asked) = striking.due(now) else {
            continue;
        };
        let began = (|| {
            let rights = link.and_then(|link| rights.get(link.owner).ok());
            if !edit_rights(server.as_deref(), rights, rules).1 {
                return Err("its player may not interact");
            }
            if matches!(action.act, Act::Consuming { .. }) && action.act.shows_at(now) {
                return Err("its player consumes something");
            }
            if !items.saves().accepts_edits() {
                return Err("what it does could not be saved");
            }
            let held = items.held(player, slot).ok_or("nothing is in the hand")?;
            let item = (kinds.id_of(&held.name))
                .and_then(|id| kinds.get(id))
                .ok_or("no such item")?;
            let strikes = item.strikes.as_ref().ok_or("it strikes nobody")?;
            if item.is_worn_out(held.wear) && !rules.free_items {
                return Err("it is worn out");
            }
            // One that came to wear may still be held in piles, which nothing wears.
            if item.durability.is_some() && held.quantity != NonZeroU16::MIN && !rules.free_items {
                return Err("only one alone strikes, of what wears");
            }
            let stack = (slot, held.item);
            let number = striking.next(now, stack, strikes.blows.len());
            let blow = strikes.blows.get(number).ok_or("it has no such blow")?;
            Ok(Begun {
                since: now,
                number,
                stack,
                lands: blow_ticks(blow.lands_ms),
                every: blow_ticks(blow.every_ms),
                chain: blow_ticks(strikes.chain_ms),
                creatures_behind: asked.creatures_behind,
            })
        })();
        match began {
            Ok(begun) => {
                striking.last = Some(begun);
                // The others see the arm go, whoever it meets.
                action.struck = action.struck.wrapping_add(1);
                if begun.lands == 0 {
                    land(begun, &items);
                }
            }
            Err(reason) => {
                striking.refused = striking.refused.saturating_add(1);
                debug!(?player, reason, "a blow refused");
            }
        }
    }
    // What they do and what they wear are saved together, or neither is done.
    if landings.is_empty() || !items.saves().accepts_edits() {
        return;
    }
    // By who strikes: whoever comes first in the players' tables wins nothing by it.
    landings.sort_unstable_by_key(|landing| landing.by.player);

    let met: Vec<Vec<CreatureId>> = (landings.iter())
        .map(|landing| {
            let from = (landing.blow.eyes, landing.blow.reach);
            let there = creatures.boxes_back(from, landing.back, (&creature_kinds, &bodies));
            let struck = struck(&world, &blocks, &landing.blow, there, landing.deals.most);
            struck.into_iter().map(|struck| struck.who).collect()
        })
        .collect();
    for (landing, met) in landings.iter().zip(met) {
        let Some(harm) = harms.kind(landing.harm) else {
            continue;
        };
        let mut any = false;
        for id in met {
            // Where it is now decides, whoever saw it elsewhere.
            let Some(feet) = creatures.feet(id) else {
                continue;
            };
            let kept = (areas.as_deref())
                .is_some_and(|areas| areas.forbids(Some(landing.by.player), feet.block(), true));
            if kept || safe.hold(feet) {
                continue;
            }
            any |= creatures.harm(
                id,
                (harm, landing.deals.amount),
                landing.by,
                &creature_kinds,
            );
        }
        if any && landing.costs > 0 {
            items.take_uses(landing.player, landing.stack, landing.costs);
        }
    }
}

#[cfg(test)]
mod tests;
