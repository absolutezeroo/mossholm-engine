//! What players let go of leaves their hand: the item itself or what it takes, thrown from their eyes the way they look,
//! as the server has them at that tick.

use std::hash::{BuildHasher, RandomState};

use bevy::prelude::*;
use game_net::PlayerAction;
use game_protocol::MoveInput;
use game_sim::{
    Bodies, BodyState, FlightBody, Items, PlayModes, PlayerInput, PlayerMode, SimPos, Tick,
};
use game_voxel::{ItemTypeId, SubBlockPos};

use super::{FlightLimits, FlightRules, Flights, Launch};
use crate::creatures::harmed::Attacker;
use crate::drawing::{AsksToDraw, Handles, Released, Releases};
use crate::gauges::PlayerGauges;
use crate::inventory::{Ammunition, ItemSystem};
use crate::realm::Realms;
use crate::session::{Cooldowns, SessionPlayer};

/// The slowest one leaves, in thousandths of a block a second: hardly drawn, it falls at the feet of its player.
const SLOWEST: u32 = 1_000;

/// The player `player` let go of an item that is drawn, with so much power: told once it is thrown, if it throws.
#[derive(Event, Debug)]
pub(crate) struct ItemReleased {
    pub player: Entity,
    pub item: String,
    pub power: u8,
}

type Thrower = (
    (
        &'static SimPos,
        &'static PlayerInput,
        Option<&'static BodyState>,
    ),
    &'static SessionPlayer,
    &'static PlayerGauges,
    &'static mut Cooldowns,
    &'static mut PlayerAction,
    Option<&'static PlayerMode>,
);

/// What throwing needs.
struct Throwing<'a, 'w, 's> {
    kinds: &'a Items,
    rules: &'a FlightRules,
    limits: &'a FlightLimits,
    items: &'a mut ItemSystem<'w, 's>,
    flights: &'a mut Flights,
}

/// What is about to be thrown.
#[derive(Clone, Copy, Debug)]
struct Found {
    /// What leaves.
    kind: ItemTypeId,
    /// Where it is taken, if it is taken from its player.
    taken: Option<Ammunition>,
    projectile: u16,
    /// Whether something improves it.
    improved: bool,
}

/// Who throws, and from where.
struct Hand {
    by: Attacker,
    eyes: SubBlockPos,
    input: MoveInput,
    /// Nothing is taken from them.
    free: bool,
    /// What their blows take, in percent.
    strength: u32,
}

pub(super) fn shoot(
    tick: Res<'_, Tick>,
    (bodies, kinds): (Res<'_, Bodies>, Option<Res<'_, Items>>),
    (rules, limits, modes): (Res<'_, FlightRules>, Res<'_, FlightLimits>, PlayModes<'_>),
    mut releases: ResMut<'_, Releases>,
    mut flying: Realms<'_, '_, &'static mut Flights>,
    mut items: ItemSystem<'_, '_>,
    mut asks: AsksToDraw<'_, '_>,
    mut players: Query<'_, '_, Thrower>,
    chances: Local<'_, RandomState>,
    mut commands: Commands<'_, '_>,
) {
    if releases.0.is_empty() {
        return;
    }
    let released = std::mem::take(&mut releases.0);
    let Some(kinds) = kinds else {
        return;
    };
    let now = *tick;
    for (count, one) in released.into_iter().enumerate() {
        let Ok((body, session, gauges, mut cooldowns, mut action, mode)) =
            players.get_mut(one.player)
        else {
            continue;
        };
        let Some(item) = kinds.get(one.kind) else {
            continue;
        };
        let (feet, input, state) = body;
        let eyes = bodies.of(state).eyes;
        let rules_of_mode = modes.rules(mode);
        let from = Hand {
            by: Attacker {
                player: session.player,
                feet: feet.0,
                eyes,
                sensed: rules_of_mode.sensed,
                with: Some(one.kind),
                more: (items.held(one.player, one.stack.0))
                    .map_or(0, |held| items.betters(held).given),
            },
            eyes: SubBlockPos {
                y: feet.0.y.saturating_add(eyes),
                ..feet.0
            },
            input: input.0,
            free: rules_of_mode.free_items,
            strength: u32::try_from(gauges.fights().strikes(100)).unwrap_or(0),
        };
        // It flies in the realm of its player.
        let all = flying.sum(|flights| flights.flying.len());
        let Some(mut flights) = flying.get_mut(items.realm_of(one.player)) else {
            continue;
        };
        let limits = limits.of_one(&flights, all);
        let mut with = Throwing {
            kinds: &kinds,
            rules: &rules,
            limits: &limits,
            items: &mut items,
            flights: &mut flights,
        };
        let found = match item.throws.as_ref().map(|_| with.finds(&one, &from)) {
            None => None,
            Some(Ok(found)) => Some(found),
            Some(Err(reason)) => {
                debug!(player = ?one.player, reason, "nothing is thrown");
                continue;
            }
        };
        let thrown = found.and_then(|found| kinds.get(found.kind));
        let lets_go = Handles::LetsGo {
            power: one.power,
            throws: thrown.map(|thrown| thrown.name.as_str()),
            from: (found.and_then(|found| found.taken)).map(|taken| taken.leaves_slot()),
        };
        if !asks.lets(with.items, one.player, (item.name.as_str(), lets_go)) {
            debug!(player = ?one.player, "a script keeps an item from being let go of");
            continue;
        }
        if let Some(found) = &found {
            // Its bits, taken anew for each.
            let [a, b, c, d, ..] = chances.hash_one((one.player, now.0, count)).to_le_bytes();
            let draw = u32::from_le_bytes([a, b, c, d]);
            if let Err(reason) = with.throw(&one, &from, (found, draw)) {
                debug!(player = ?one.player, reason, "nothing is thrown");
                continue;
            }
            // The others see the hand go (ADR 0074).
            action.used = action.used.wrapping_add(1);
        } else if !from.free {
            // What comes of it is a script's, and costs as much.
            let costs = (item.durability.as_ref()).map_or(0, |wears| wears.costs.throw);
            items.take_uses(one.player, one.stack, costs);
        }
        if let Some(cooldown) = item.cooldown.as_ref().filter(|_| !from.free) {
            cooldowns.start_after(one.kind, cooldown, now, one.early);
            Cooldowns::save(&mut cooldowns, items.saves(), *session, now);
        }
        if item.drawn.is_some() {
            commands.trigger(ItemReleased {
                player: one.player,
                item: item.name.clone(),
                power: one.power,
            });
        }
    }
}

/// How many times to the left the one numbered `count` is turned, from 0, which goes straight: one to the left, one to the
/// right, then further.
pub(super) fn beside(count: u32) -> i32 {
    let steps = i32::try_from(count.div_ceil(2)).unwrap_or(0);
    if count.is_multiple_of(2) {
        -steps
    } else {
        steps
    }
}

/// `input` turned to the side for the one numbered `beside`, from 1: one to the left, one to the right, then further, each
/// `apart` thousandths of a degree from the next.
pub(super) fn beside_of(input: MoveInput, beside: u32, apart: i32) -> MoveInput {
    let steps = i64::from(beside.div_ceil(2));
    let turned = steps * i64::from(apart) * 65_536 / 360_000;
    // Under half a turn: eight of 45 degrees at most, half of them a side.
    let turned = u16::try_from(turned % 65_536).unwrap_or(0);
    let yaw = if beside.is_multiple_of(2) {
        input.yaw.wrapping_sub(turned)
    } else {
        input.yaw.wrapping_add(turned)
    };
    MoveInput { yaw, ..input }
}

impl Throwing<'_, '_, '_> {
    /// What `one` would throw from `from`. Why it would throw nothing, in words: nothing is taken yet.
    fn finds(&mut self, one: &Released, from: &Hand) -> Result<Found, &'static str> {
        let item = self.kinds.get(one.kind).ok_or("no such item")?;
        let throws = item.throws.as_ref().ok_or("it throws nothing")?;
        let (slot, stack) = one.stack;
        if (self.items.held(one.player, slot)).is_none_or(|held| held.item != stack) {
            return Err("its stack is gone");
        }
        if !self.items.saves().accepts_edits() {
            return Err("it could not be saved");
        }
        self.flights
            .has_room(Some(from.by.player), self.limits)
            .map_err(|_| "too much flies already")?;
        let found = if throws.itself() {
            self.items.in_hand(one.player, slot)
        } else {
            (self.items).ammunition(one.player, slot, |kind| throws.takes(kind))
        };
        // Free, it needs none: the first there is, when its player carries none.
        let kind = (found.map(|found| found.kind))
            .or_else(|| throws.takes.first().copied().filter(|_| from.free))
            .ok_or("its player has nothing to throw")?;
        let flies = self.kinds.get(kind).and_then(|item| item.projectile);
        Ok(Found {
            kind,
            improved: found.is_some_and(|found| self.items.is_improved(one.player, &found)),
            taken: found.filter(|_| !from.free),
            projectile: flies.ok_or("it does not fly")?,
        })
    }

    /// `found` leaves `from`, thrown by `one`. Why not, in words, having taken nothing.
    fn throw(
        &mut self,
        one: &Released,
        from: &Hand,
        (found, draw): (&Found, u32),
    ) -> Result<(), &'static str> {
        let item = self.kinds.get(one.kind).ok_or("no such item")?;
        let throws = item.throws.as_ref().ok_or("it throws nothing")?;
        let slot = one.stack.0;
        let &Found {
            kind,
            taken,
            projectile,
            improved,
        } = found;
        let does = self.rules.does(projectile).ok_or("no such projectile")?;

        // Read before it goes, or wears out.
        let (more, apart) = (self.items.held(one.player, slot))
            .map_or((0, 0), |held| self.items.betters(held).thrown);
        let costs = (item.durability.as_ref()).map_or(0, |wears| wears.costs.throw);
        let aloft = match taken {
            Some(found) => self.leaves(
                one,
                &found,
                (from.eyes, does.leaves_it),
                throws.itself(),
                costs,
            )?,
            None => None,
        };
        let speed = (throws.speed / 100 * u32::from(one.power)).max(SLOWEST);
        let spread = self.rules.spread(&item.name);
        let strength = from.strength * u32::from(one.power) / 100;
        let leaves = |input, aloft| Launch {
            projectile,
            item: Some(kind),
            body: FlightBody::thrown(from.eyes, input, speed, (spread, draw)),
            by: Some(from.by),
            thrower: None,
            strength,
            improved,
            aloft,
        };
        self.flights.launch(leaves(from.input, aloft));
        // The others are out of nothing, so gone where they end; as many as may fly.
        for beside in 1..=more {
            let room = self.flights.has_room(Some(from.by.player), self.limits);
            if room.is_err() {
                break;
            }
            let input = beside_of(from.input, beside, apart);
            self.flights.launch(leaves(input, None));
        }
        Ok(())
    }

    /// `found` is taken from its player, and `costs` uses of what they throw with, or of itself before it leaves: one whose
    /// last use it was flies all the same, and is no more.
    fn leaves(
        &mut self,
        one: &Released,
        found: &Ammunition,
        (eyes, keeps): (SubBlockPos, bool),
        itself: bool,
        costs: u16,
    ) -> Result<Option<crate::inventory::Aloft>, &'static str> {
        let wears = costs > 0;
        if itself && wears {
            // Alone in its stack, as all that wears: a place is all that may lack.
            if keeps && !(self.items).has_place(self.items.realm_of(one.player), eyes) {
                return Err("too many stacks lie around its player");
            }
            let (slot, item) = one.stack;
            self.items.take_uses(one.player, one.stack, costs);
            if (self.items.held(one.player, slot)).is_none_or(|held| held.item != item) {
                return Ok(None);
            }
        }
        let aloft = self.items.leaves(one.player, found, (eyes, keeps))?;
        if !itself && wears {
            self.items.take_uses(one.player, one.stack, costs);
        }
        Ok(aloft)
    }
}
