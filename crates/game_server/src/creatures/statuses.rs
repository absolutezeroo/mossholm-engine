//! What lasts on a creature (ADR 0086, ADR 0102): the players' statuses, given by mods' scripts. What they change
//! of its gauges, its body and its blows is worked out again only when they change. Saved with its creature by
//! name, with the ticks each has left; the time it is away is taken from that.

use bevy::prelude::*;
use game_content::statuses::Again;
use game_persistence::{MAX_STATUS_LEFT, StoredStatus};
use game_protocol::{ContentName, CreatureId};
use game_sim::{BodyChange, MAX_STATUSES, Move, Sway, TICK_HZ};

use super::harmed::DiesOf;
use super::rules::Rules;
use super::{Creatures, Kinds};
use crate::gauges::{BodyRules, Fights, StatusKind, StatusKinds};
use crate::realm::Realms;

const GONE: &str = "the creature is gone";

#[derive(Clone, PartialEq, Eq, Debug)]
struct Held {
    /// One of a pack that is not here does nothing, and its time runs.
    name: ContentName,
    times: u8,
    /// The first of the creatures' ticks it is over at; `None`: something else ends it.
    until: Option<u64>,
}

/// The statuses a creature has, and what they come to together.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(super) struct Lasts {
    held: Vec<Held>,
    pub body: BodyChange,
    pub fights: Fights,
    /// The part of each harm it does not take, in hundredths, by the harm's name.
    resists: Vec<(Box<str>, u8)>,
    /// When the first of those that end does, as noted in [`Creatures::ends`].
    pub next_end: Option<u64>,
}

impl Lasts {
    pub fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// What is left of `amount` of the harm `harm` to one that has these, and whose kind does not take `own` hundredths of it.
    pub fn resisted(&self, harm: &str, own: u8, amount: i32) -> i32 {
        let resisted = (self.resists.iter())
            .find(|(name, _)| &**name == harm)
            .map_or(own, |(_, percent)| percent.saturating_add(own))
            .min(100);
        let left = i64::from(amount) * i64::from(100 - resisted) / 100;
        i32::try_from(left).unwrap_or(amount)
    }

    fn give(
        &mut self,
        kind: &StatusKind,
        until: Option<u64>,
        now: u64,
    ) -> Result<(), &'static str> {
        if let Some(held) = self.held.iter_mut().find(|held| held.name == *kind.name()) {
            match kind.again() {
                Again::Ignore => return Err("it has it, and is not given it again"),
                Again::Replace => held.until = until,
                Again::Extend => {
                    held.until = (held.until.zip(until))
                        .map(|(old, new)| old.saturating_add(new.saturating_sub(now)));
                }
                Again::Stack(most) => {
                    held.until = until;
                    held.times = held.times.saturating_add(1).min(most.max(1));
                }
            }
            return Ok(());
        }
        if self.held.len() >= MAX_STATUSES {
            return Err("it has as many statuses as there may be");
        }
        self.held.push(Held {
            name: kind.name().clone(),
            times: 1,
            until,
        });
        Ok(())
    }
}

impl Lasts {
    /// Those a row says, `away` ticks after it said so, at the tick `now`: one whose time ran out meanwhile is
    /// over at the next tick, and what follows it is given then.
    pub fn stored(rows: &[StoredStatus], now: u64, away: u64) -> Self {
        let held = rows.iter().take(MAX_STATUSES).filter_map(|row| {
            let left = row.left.map(|left| u64::from(left).saturating_sub(away));
            Some(Held {
                name: ContentName::new(&row.status)?,
                times: row.times,
                until: left.map(|left| now.saturating_add(left)),
            })
        });
        Self {
            held: held.collect(),
            ..Self::default()
        }
    }

    /// The rows of them as they are at `now`, in the order of their names.
    pub fn rows(&self, now: u64) -> Vec<StoredStatus> {
        let left = |until: u64| {
            let left = u32::try_from(until.saturating_sub(now)).unwrap_or(MAX_STATUS_LEFT);
            left.clamp(1, MAX_STATUS_LEFT)
        };
        let mut rows: Vec<StoredStatus> = (self.held.iter())
            .map(|held| StoredStatus {
                status: held.name.as_str().to_owned(),
                times: held.times.max(1),
                left: held.until.map(left),
            })
            .collect();
        rows.sort_unstable_by(|a, b| a.status.cmp(&b.status));
        rows
    }

    /// What raises the highest values of the gauges of one of `rules`, and nothing that moves them: what one
    /// that comes back holds is read within these before any time goes by.
    pub fn raises(&self, rules: &Rules, statuses: &StatusKinds) -> Sway {
        let mut sway = self.on_gauges(rules, statuses);
        sway.moves.clear();
        sway
    }

    /// How they move and raise the gauges of one of `rules`.
    fn on_gauges(&self, rules: &Rules, statuses: &StatusKinds) -> Sway {
        let mut sway = Sway::default();
        for held in &self.held {
            let Some(status) = statuses.of_name(held.name.as_str()) else {
                continue;
            };
            let times = i32::from(held.times);
            for gauge in status.on_gauges() {
                let mut own = rules.measures.iter();
                let Some(number) = own.position(|(name, _)| **name == *gauge.gauge) else {
                    continue;
                };
                if gauge.each_s != 0 {
                    sway.moves.push(Move {
                        gauge: number,
                        each_s: gauge.each_s.saturating_mul(times),
                        harm: gauge.harm.as_deref().map(Into::into),
                    });
                }
                if gauge.max != 0 {
                    sway.raises.push((number, gauge.max.saturating_mul(times)));
                }
            }
        }
        sway
    }
}

impl Creatures {
    /// `lasts` are those of `id` from now on, as it takes them up from another or from its row: what they come
    /// to is worked out at the next tick.
    pub(super) fn takes_up(&mut self, id: CreatureId, mut lasts: Lasts) {
        let now = self.now;
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        lasts.next_end = (!lasts.is_empty()).then_some(now);
        if lasts.next_end.is_some() {
            self.ends.insert((now, id));
        }
        creature.lasts = lasts;
    }

    /// Gives `id` the status `status` for `lasts` ticks, or for as long as its file says.
    pub(crate) fn give_status(
        &mut self,
        id: CreatureId,
        (status, lasts): (&str, Option<u32>),
        (bodies, kinds): (&BodyRules, &Kinds),
    ) -> Result<(), &'static str> {
        let number = bodies.statuses.number(status);
        let number = number.ok_or("no pack has that status")?;
        self.give_numbered(id, (number, lasts), (bodies, kinds))
    }

    fn give_numbered(
        &mut self,
        id: CreatureId,
        (number, lasts): (u16, Option<u32>),
        (bodies, kinds): (&BodyRules, &Kinds),
    ) -> Result<(), &'static str> {
        if self.dying.contains_key(&id) {
            return Err("the creature is dying");
        }
        let status = bodies
            .statuses
            .get(number)
            .ok_or("no pack has that status")?;
        let now = self.now;
        let creature = self.all.get_mut(&id).ok_or(GONE)?;
        let ticks = lasts.or(status.lasts());
        let until = ticks.map(|ticks| now.saturating_add(u64::from(ticks)));
        creature.lasts.give(status, until, now)?;
        self.counts_anew(id, bodies, kinds);
        self.at_once(id, status, (bodies, kinds));
        Ok(())
    }

    /// Gives `id` the status `status`, which where it is goes on giving it, or has it last its whole time again: once a second at
    /// most, and never less than it had, as a player's.
    pub(super) fn renew_status(
        &mut self,
        id: CreatureId,
        status: &str,
        (bodies, kinds): (&BodyRules, &Kinds),
    ) {
        let now = self.now;
        let Some(kind) = bodies.statuses.of_name(status) else {
            return;
        };
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        let mut held = creature.lasts.held.iter_mut();
        let Some(held) = held.find(|held| held.name == *kind.name()) else {
            // Nothing is done if it cannot be had.
            self.give_status(id, (status, None), (bodies, kinds)).ok();
            return;
        };
        let Some((until, lasts)) = held.until.zip(kind.lasts().map(u64::from)) else {
            return;
        };
        let left = until.saturating_sub(now);
        if left.saturating_add(u64::from(TICK_HZ).min(lasts / 2).max(1)) > lasts {
            return;
        }
        // What it does is the same: neither a row nor a thought for it.
        held.until = Some(now.saturating_add(lasts));
        self.notes_end(id);
    }

    /// Notes when the first of its statuses that end is over.
    fn notes_end(&mut self, id: CreatureId) {
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        let next = creature.lasts.held.iter().filter_map(|held| held.until);
        let next = next.min();
        if let Some(noted) = std::mem::replace(&mut creature.lasts.next_end, next) {
            self.ends.remove(&(noted, id));
        }
        if let Some(next) = next {
            self.ends.insert((next, id));
        }
    }

    /// Takes the status `status` off `id`.
    pub(crate) fn take_status(
        &mut self,
        id: CreatureId,
        status: &str,
        (bodies, kinds): (&BodyRules, &Kinds),
    ) -> Result<(), &'static str> {
        let creature = self.all.get_mut(&id).ok_or(GONE)?;
        let held = &mut creature.lasts.held;
        let before = held.len();
        held.retain(|held| held.name.as_str() != status);
        if held.len() == before {
            return Err("it does not have that status");
        }
        self.counts_anew(id, bodies, kinds);
        Ok(())
    }

    /// Whether `id` has the status `status`, and if it does the seconds left of it, if it ends by itself.
    pub(crate) fn status_of(&self, id: CreatureId, status: &str) -> Option<Option<f64>> {
        let held = &self.all.get(&id)?.lasts.held;
        let held = held.iter().find(|held| held.name.as_str() == status)?;
        let left = |until: u64| until.saturating_sub(self.now) as f64 / f64::from(TICK_HZ);
        Some(held.until.map(left))
    }

    /// Gives what the harms that struck since the last call do, then ends those whose time is over, and gives what follows them.
    pub(super) fn end_due_statuses(&mut self, bodies: &BodyRules, kinds: &Kinds) {
        let now = self.now;
        for (id, status) in std::mem::take(&mut self.harm_gives) {
            // Nothing is done if it cannot be had.
            self.give_status(id, (&status, None), (bodies, kinds)).ok();
        }
        for (id, status) in std::mem::take(&mut self.renews) {
            self.renew_status(id, &status, (bodies, kinds));
        }
        while let Some(&(at, id)) = self.ends.first() {
            if at > now {
                break;
            }
            self.ends.pop_first();
            let Some(creature) = self.all.get_mut(&id) else {
                continue;
            };
            creature.lasts.next_end = None;
            let goes_on = |held: &Held| held.until.is_none_or(|until| until > now);
            let over: Vec<ContentName> = (creature.lasts.held.iter())
                .filter(|held| !goes_on(held))
                .map(|held| held.name.clone())
                .collect();
            creature.lasts.held.retain(goes_on);
            self.counts_anew(id, bodies, kinds);
            for name in over {
                let status = bodies.statuses.of_name(name.as_str());
                if let Some(then) = status.and_then(StatusKind::then) {
                    // It lasts a tick at least: a loop of them only turns. Nothing is done if it cannot be had.
                    self.give_numbered(id, (then, None), (bodies, kinds)).ok();
                }
            }
        }
    }

    /// Works out again what its statuses come to.
    fn counts_anew(&mut self, id: CreatureId, bodies: &BodyRules, kinds: &Kinds) {
        let now = self.now;
        let Some(creature) = self.all.get_mut(&id) else {
            return;
        };
        let Some(kind) = kinds.get(creature.kind) else {
            return;
        };
        let rules = &kind.rules;
        for held in &mut creature.lasts.held {
            if let Some(status) = bodies.statuses.of_name(held.name.as_str()) {
                // Its file may count it less often, or give it an end, since it was saved.
                held.times = held.times.min(status.most());
                let ends = || {
                    status
                        .lasts()
                        .map(|lasts| now.saturating_add(u64::from(lasts)))
                };
                held.until = held.until.or_else(ends);
            }
        }
        let mut sway = creature.lasts.on_gauges(rules, &bodies.statuses);
        let (mut body, mut fights) = (BodyChange::default(), Fights::default());
        for held in &creature.lasts.held {
            let Some(status) = bodies.statuses.of_name(held.name.as_str()) else {
                continue;
            };
            let times = i32::from(held.times);
            for &(harm, percent) in status.resisted() {
                let Some(harm) = bodies.kind(harm) else {
                    continue;
                };
                let more = u8::try_from(i32::from(percent).saturating_mul(times).min(100));
                let more = more.unwrap_or(100);
                let name = &*harm.name;
                match sway.resists.iter_mut().find(|(other, _)| &**other == name) {
                    Some((_, held)) => *held = held.saturating_add(more).min(100),
                    None => sway.resists.push((name.into(), more)),
                }
            }
            body = body.and(status.body_of(held.times));
            fights = fights.and(status.fights(), held.times);
        }
        creature.lasts.resists.clone_from(&sway.resists);
        (creature.lasts.body, creature.lasts.fights) = (body, fights);
        creature.mind.sway(rules, sway, now);
        self.notes_end(id);
        // Its row says what it had.
        self.write_by(id, now);
        self.thinks_soon(id);
    }

    /// What `status` does to the gauges of `id` as it is given.
    fn at_once(
        &mut self,
        id: CreatureId,
        status: &StatusKind,
        (bodies, kinds): (&BodyRules, &Kinds),
    ) {
        for gauge in status.on_gauges().iter().filter(|gauge| gauge.once != 0) {
            let harm =
                (gauge.harm.as_deref()).and_then(|name| bodies.kind(bodies.touch.kind(name)?));
            match harm {
                Some(harm) if gauge.once < 0 => {
                    let amount = gauge.once.saturating_neg();
                    self.harm_by(id, (harm, amount), (None, DiesOf::Itself), kinds);
                }
                // Refused when its kind has no such gauge: the status does nothing to it there.
                _ => {
                    self.add_to_gauge(id, (&gauge.gauge, gauge.once), kinds)
                        .ok();
                }
            }
        }
    }
}

/// Gives the statuses of the harms of the last tick, and ends those whose time is over, before the creatures think.
pub(super) fn end_statuses(
    mut realms: Realms<'_, '_, &'static mut Creatures>,
    (bodies, kinds): (Res<'_, BodyRules>, Res<'_, Kinds>),
) {
    for &realm in &*realms.numbers() {
        if let Some(mut creatures) = realms.get_mut(realm) {
            let creatures = creatures.bypass_change_detection();
            creatures.end_due_statuses(&bodies, &kinds);
        }
    }
}

#[cfg(test)]
pub(super) mod tests;
