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
//! was struck with, once, in the tick's batch with what it did, and pushes who it struck away from its
//! attacker. Creatures and players are found together: one blow strikes the nearest of them, whatever they are.

use std::collections::BTreeMap;
use std::num::NonZeroU8;

use bevy::prelude::*;
use game_content::items::{Holding, Strikes as StrikesFile, StrikesRules, StrikingItems};
use game_net::{Act, PlayerAction};
use game_persistence::RealmId;
use game_protocol::{CreatureId, ItemId, PlayerId};
use game_sim::{
    Blocks, Blow, Bodies, BodyState, Items, PlayModes, PlayerInput, PlayerMode, SimPos, Tick,
    VoxelWorld, blow_ticks, next_blow, pace_tick, struck,
};
use game_voxel::SubBlockPos;
use lightyear::prelude::ControlledBy;

use crate::consuming::Consumes;
use crate::creatures::harmed::{Attacker, Dies};
use crate::creatures::{CreatureJudge, Creatures, Kinds, Touching};
use crate::drawing::DrawsAndLetsGo;
use crate::gauges::{BodyRules, Dead, GaugeStep, Source};
use crate::inventory::{ItemSystem, PlayerNow, SelectedSlot};
use crate::item_use::Uses;
use crate::mechanisms::{HarmKind, TouchRules};
use crate::protected::{Areas, SafeIn, SafePlaces};
use crate::realm::{RealmBlocks, Realms};
use crate::rights::may_strike;
use crate::rights::{Rights, ServerRights};
use crate::session::{Placing, SessionPlayer};
use crate::ticks::is_ahead;
use crate::trail::{MOST_BACK, PlayerTrail};

mod players;

pub(crate) use players::{Hit, Struck};
use players::{follow_players, forget_the_way};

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
pub(crate) struct Weapons {
    items: BTreeMap<String, Weapon>,
    /// The bare hand, and all that does not strike by itself.
    hand: Option<Weapon>,
}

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
    /// In thousandths of a block a second.
    push: u16,
}

impl Weapons {
    /// Those of `items` whose harm is one of `touch`: the content was checked, so all of them.
    pub(crate) fn new(items: &StrikingItems, touch: &TouchRules) -> Self {
        let weapon = |rules: &StrikesRules| {
            let blows = rules.blows.iter().map(|blow| Deals {
                amount: blow.amount,
                most: NonZeroU8::new(blow.most).unwrap_or(NonZeroU8::MIN),
                push: u16::try_from(blow.push).unwrap_or(0),
            });
            Some(Weapon {
                harm: touch.kind(&rules.harm)?,
                blows: blows.collect(),
            })
        };
        Self {
            items: (items.iter())
                .filter_map(|(name, rules)| Some((name.to_owned(), weapon(rules)?)))
                .collect(),
            hand: items.hand().and_then(weapon),
        }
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
    behind: Behind,
}

/// How many ticks before its own a client drew the others, as it says: not equally late.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Behind {
    pub players: u8,
    pub creatures: u8,
}

/// A blow begun, all in ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Begun {
    since: Tick,
    /// In the chain of what it is struck with.
    number: usize,
    /// The slot in the hand, and the stack there if there is one.
    stack: (u16, Option<ItemId>),
    /// By what that item says; else as a bare hand does.
    own: bool,
    /// `None`: lost on its way, its pace kept.
    lands: Option<u32>,
    every: u32,
    behind: Behind,
}

impl Striking {
    /// Its client pressed. One that waits already stays: constant work, and memory, a message. But for one
    /// from before the client's clock went back, whose tick it plays again.
    pub(crate) fn ask(&mut self, tick: Tick, behind: Behind) {
        let earlier = |waits: Asked| tick.0.wrapping_sub(waits.tick.0) > u32::MAX / 2;
        if self.asked.is_none_or(earlier) {
            self.asked = Some(Asked { tick, behind });
        }
    }

    /// The blow under way lands nowhere, and what was asked is not answered. The pace stays: nobody strikes sooner for it.
    pub(crate) fn cut_short(&mut self) {
        self.asked = None;
        if let Some(last) = &mut self.last {
            last.lands = None;
        }
    }

    /// Whether a blow may land at `now`: one begun lands then, or one asked may begin then.
    pub(crate) fn has_blow(&self, now: Tick) -> bool {
        let over = (self.last).is_none_or(|last| last.age(now) >= last.every);
        let begins = (self.asked)
            .is_some_and(|asked| over && asked.tick != now && !is_ahead(asked.tick, now));
        begins || self.lands(now).is_some()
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
        self.last.filter(|last| last.lands == Some(last.age(now)))
    }

    /// Which of `strikes` comes at `now` with the stack `stack`.
    fn next(&self, now: Tick, stack: (u16, Option<ItemId>), strikes: &StrikesFile) -> usize {
        let last = self.last.filter(|last| last.stack == stack);
        let last = last.map(|last| (last.since, last.number, last.every));
        next_blow(strikes, last, now)
    }
}

impl Begun {
    fn age(&self, now: Tick) -> u32 {
        now.0.wrapping_sub(self.since.0)
    }
}

pub(crate) fn plugin(app: &mut App) {
    app.register_required_components::<SessionPlayer, Striking>();
    app.register_required_components::<SessionPlayer, PlayerTrail>()
        .add_observer(forget_the_way)
        .init_resource::<StrikeLimits>()
        .init_resource::<Weapons>()
        .add_systems(
            FixedPostUpdate,
            // Every tick, those simulated together in a late frame included, from where the tick left everybody.
            (follow_players, strike)
                .chain()
                .in_set(Strikes)
                .after(Consumes)
                .after(DrawsAndLetsGo)
                .before(Uses)
                .before(Dies)
                // What it did to players is told with the rest.
                .before(GaugeStep::Told)
                .run_if(crate::schedule::running),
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
    /// Where it is.
    realm: RealmId,
    blow: Blow,
    back: Back,
    harm: u16,
    deals: Deals,
    by: Attacker,
    /// What it gives to each player it strikes.
    gives: Vec<(u16, Option<u32>)>,
    /// The stack that wears once it strikes someone, and by how many uses.
    wears: Option<((u16, ItemId), u16)>,
}

/// How many ticks the bodies are put back.
#[derive(Clone, Copy, Debug)]
struct Back {
    players: u64,
    creatures: u64,
}

impl Behind {
    /// As much as the server lets.
    fn within(self, limits: StrikeLimits) -> Back {
        let back = |behind: u8| u32::from(behind).min(limits.rewind).into();
        Back {
            players: back(self.players),
            creatures: back(self.creatures),
        }
    }
}

/// Whom a blow meets, or what flies. As near, a player comes first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Met {
    Player(PlayerId, Entity),
    Creature(CreatureId),
}

/// What blows are judged by.
type Rules<'w> = (
    Res<'w, Bodies>,
    Option<Res<'w, Items>>,
    Res<'w, Weapons>,
    Res<'w, BodyRules>,
    Res<'w, StrikeLimits>,
);

/// What blows strike in the realm of who deals them.
type StruckLand = (
    Option<&'static mut RealmBlocks>,
    &'static mut Creatures,
    Option<&'static Areas>,
);

fn strike(
    tick: Res<'_, Tick>,
    blocks: Option<Res<'_, Blocks>>,
    mut realms: Realms<'_, '_, StruckLand>,
    (bodies, kinds, weapons, harms, limits): Rules<'_>,
    modes: PlayModes<'_>,
    safe: SafePlaces<'_, '_>,
    (server, rights): (Option<Res<'_, ServerRights>>, Query<'_, '_, &Rights>),
    (creature_kinds, mut judge): (Res<'_, Kinds>, Option<ResMut<'_, CreatureJudge>>),
    mut items: ItemSystem<'_, '_>,
    mut players: Query<'_, '_, Fighter, Without<Placing>>,
    mut others: Struck<'_, '_>,
) {
    let (Some(blocks), Some(kinds)) = (blocks, kinds) else {
        return;
    };
    let now = *tick;
    let mut landings = Vec::new();
    for (player, mut striking, mut action, body, who, slot, mode, dead) in &mut players {
        // Read first: most players strike nobody, and a mutable access marks what it touches changed.
        if dead {
            // The pace stays: one that comes back at once strikes no sooner for it, nor with the blow it died in.
            if striking.asked.is_some() || striking.last.is_some_and(|last| last.lands.is_some()) {
                striking.cut_short();
            }
            continue;
        }
        if striking.asked.is_none() && striking.lands(now).is_none() {
            continue;
        }
        let ((feet, input, state), (session, link)) = (body, who);
        let rules = modes.rules(mode);
        let slot = slot.map_or(0, |slot| slot.0);
        let mut land = |begun: Begun, items: &ItemSystem<'_, '_>| {
            let held = items.held(player, slot);
            let stack = (slot, held.map(|held| held.item));
            // Its mode may be another since: two sets of stacks may both leave the hand empty.
            if stack != begun.stack || !rules.strikes {
                return None;
            }
            let id = held.and_then(|held| kinds.id_of(&held.name));
            let item = id.and_then(|id| kinds.get(id));
            let (weapon, strikes) = if begun.own {
                let (held, item) = (held?, item?);
                (weapons.items.get(&held.name)?, item.strikes.as_ref()?)
            } else {
                (weapons.hand.as_ref()?, kinds.hand()?)
            };
            let blow = strikes.blows.get(begun.number)?;
            let deals = *weapon.blows.get(begun.number)?;
            // What the weapon carries is its own: no bare hand has it.
            let better = held.filter(|_| begun.own).map(|held| items.betters(held));
            let better = better.unwrap_or_default();
            let (fights, _) = others.hands(player, now);
            let deals = Deals {
                amount: fights.strikes(deals.amount.saturating_add(better.strike)),
                ..deals
            };
            // Hands so weakened that they take nothing push nobody, and wear nothing.
            if deals.amount <= 0 {
                return None;
            }
            let eyes = bodies.of(state).eyes;
            let from = SubBlockPos {
                y: feet.0.y.saturating_add(eyes),
                ..feet.0
            };
            // A weapon that strikes as a bare hand does is not used for it.
            let wears = item.filter(|_| begun.own && !rules.free_items);
            let costs = wears.and_then(|item| Some(item.durability.as_ref()?.costs.strike));
            landings.push(Landing {
                player,
                realm: items.realm_of(player),
                blow: Blow::looking(from, input.0, strikes.reach, blow.arc),
                back: begun.behind.within(*limits),
                harm: weapon.harm,
                deals,
                by: Attacker {
                    player: session.player,
                    feet: feet.0,
                    eyes,
                    sensed: rules.sensed,
                    with: id,
                    more: better.given,
                },
                gives: better.struck,
                wears: (begun.stack.1.zip(costs))
                    .map(|(item, costs)| ((begun.stack.0, item), costs)),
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
            if !may_strike(server.as_deref(), rights, rules) {
                return Err("its player may not strike");
            }
            if matches!(action.act, Act::Consuming { .. } | Act::Drawing { .. })
                && action.act.shows_at(now)
            {
                return Err("its player consumes or draws something");
            }
            if !items.saves().accepts_edits() {
                return Err("what it does could not be saved");
            }
            let held = items.held(player, slot);
            let holding = held.and_then(|held| {
                let item = kinds.get(kinds.id_of(&held.name)?)?;
                Some(Holding {
                    item,
                    worn_out: item.is_worn_out(held.wear) && !rules.free_items,
                    // One that came to wear may still be held in piles, which nothing wears.
                    count: (!rules.free_items).then_some(held.quantity.get()),
                })
            });
            let (strikes, own) = kinds.strikes(holding).ok_or("it strikes nobody")?;
            let stack = (slot, held.map(|held| held.item));
            let number = striking.next(now, stack, strikes);
            let blow = strikes.blows.get(number).ok_or("it has no such blow")?;
            let (_, hands) = others.hands(player, pace_tick(now));
            Ok(Begun {
                since: now,
                number,
                stack,
                own,
                lands: Some(hands.striking(blow_ticks(blow.lands_ms))),
                every: hands.striking(blow_ticks(blow.every_ms)),
                behind: asked.behind,
            })
        })();
        match began {
            Ok(begun) => {
                striking.last = Some(begun);
                // The others see the arm go, whoever it meets.
                action.struck = action.struck.wrapping_add(1);
                if begun.lands == Some(0) {
                    land(begun, &items);
                }
            }
            Err(reason) => {
                striking.refused = striking.refused.saturating_add(1);
                debug!(?player, reason, "a blow refused");
            }
        }
    }
    // What they wear and the creatures they kill are saved together, or nothing is done. What is taken from a player
    // is saved with its gauges, at their own time, as after any harm.
    if landings.is_empty() || !items.saves().accepts_edits() {
        return;
    }
    let known = (&*blocks, &*bodies, &*harms, &*creature_kinds);
    let who = (&mut realms, &mut others, &mut items);
    land_them(landings, known, (&safe, now), who, judge.as_deref_mut());
}

/// The blows `landings` land, each in its realm: what they take, and what whoever deals them wears.
fn land_them(
    mut landings: Vec<Landing>,
    (blocks, bodies, harms, kinds): (&Blocks, &Bodies, &BodyRules, &Kinds),
    (safe, now): (&SafePlaces<'_, '_>, Tick),
    (realms, others, items): (
        &mut Realms<'_, '_, StruckLand>,
        &mut Struck<'_, '_>,
        &mut ItemSystem<'_, '_>,
    ),
    mut judge: Option<&mut CreatureJudge>,
) {
    // By who strikes: whoever comes first in the players' tables wins nothing by it.
    landings.sort_unstable_by_key(|landing| landing.by.player);

    let met: Vec<Vec<Met>> = (landings.iter())
        .map(|landing| {
            let Some((Some(world), creatures, _)) = realms.get(landing.realm) else {
                return Vec::new();
            };
            let from = (landing.blow.eyes, landing.blow.reach);
            let there = (creatures.boxes_back(from, landing.back.creatures, (kinds, bodies)))
                .map(|(id, body)| (Met::Creature(id), body))
                .chain(others.boxes_back(landing.realm, landing, bodies));
            let struck = struck(world, blocks, &landing.blow, there, landing.deals.most);
            struck.into_iter().map(|struck| struck.who).collect()
        })
        .collect();
    for (landing, met) in landings.iter().zip(met) {
        let Some(harm) = harms.kind(landing.harm) else {
            continue;
        };
        let realm = landing.realm;
        let Some((Some(mut world), mut creatures, areas)) = realms.get_mut(realm) else {
            continue;
        };
        // Lent to who is asked, and given back as it was: nothing of it changes.
        let world = world.bypass_change_detection();
        let mut any = false;
        for who in met {
            // Where it is now decides, whoever saw it elsewhere.
            let feet = match who {
                Met::Player(_, player) => others.feet(player),
                Met::Creature(id) => creatures.feet(id),
            };
            let Landing { by, deals, .. } = landing;
            let Some(feet) = feet else {
                continue;
            };
            if is_spared(areas, safe.of(realm), by, (who, feet)) {
                continue;
            }
            any |= match who {
                Met::Player(_, player) => {
                    let hit = Hit {
                        harm: landing.harm,
                        amount: deals.amount,
                        source: Source::Player {
                            by: by.player,
                            with: by.with,
                        },
                        from: (by.feet, landing.blow.yaw),
                        push: deals.push,
                    };
                    let struck = others.strike(player, &hit, harms, now);
                    if struck && !landing.gives.is_empty() {
                        others.give(player, &landing.gives, harms, now);
                    }
                    struck
                }
                Met::Creature(id) => {
                    // The scripts are asked of those of the main realm alone.
                    let judge = judge.as_deref_mut().filter(|_| realm == RealmId::MAIN);
                    let struck = strikes_creature(
                        world,
                        (&mut creatures, kinds, judge),
                        (id, *by, None),
                        (harm, deals.amount),
                    );
                    if struck {
                        let from = (*by, landing.blow.yaw);
                        creatures.push(id, from, deals.push, kinds);
                    }
                    struck
                }
            };
        }
        if let Some((stack, costs)) = landing.wears.filter(|(_, costs)| any && *costs > 0) {
            items.take_uses(landing.player, stack, costs);
        }
    }
}

/// Whether where one is keeps `by` from harming it: an area it may not touch, or a place where nothing harms. Between
/// players, only what the other could give back: nobody strikes from where they may not be struck.
pub(crate) fn is_spared(
    areas: Option<&Areas>,
    safe: SafeIn<'_>,
    by: &Attacker,
    (who, feet): (Met, SubBlockPos),
) -> bool {
    let keeps_out = |player: PlayerId, from: SubBlockPos| {
        areas.is_some_and(|areas| areas.forbids(Some(player), from.block(), true))
    };
    if keeps_out(by.player, feet) || safe.hold(feet) {
        return true;
    }
    match who {
        Met::Player(other, _) => keeps_out(other, by.feet) || safe.hold(by.feet),
        Met::Creature(_) => false,
    }
}

/// Takes `amount` by `harm` from the creature `id`, struck by `by`, if whoever is asked lets it, who reads the players
/// `now` or those looked at in this frame ([`Touching::players`]): whether anything was taken.
pub(crate) fn strikes_creature(
    world: &mut VoxelWorld,
    (creatures, kinds, judge): (&mut Creatures, &Kinds, Option<&mut CreatureJudge>),
    (id, by, now): (CreatureId, Attacker, Option<&[PlayerNow<'_>]>),
    (harm, amount): (&HarmKind, i32),
) -> bool {
    let touching = Touching {
        player: by.player,
        id,
        item: by.with,
        harm: Some(&harm.name),
        players: now,
    };
    // Asked only of what the blow would take from. One that is spared was still in its way.
    let lets = !creatures.takes_harm(id, harm, kinds)
        || judge.is_none_or(|judge| judge.lets(world, creatures, &touching));
    lets && creatures.harm(id, (harm, amount), by, kinds)
}

#[cfg(test)]
mod tests;
