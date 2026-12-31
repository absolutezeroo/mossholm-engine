//! What lasts on a player (ADR 0086): the packs' statuses on the world's numbers ([`StatusKinds`]), and
//! what becomes of a player's as they are given, last and end ([`Lasting`]). Its `Statuses`, replicated
//! and predicted, says which it has; what they do to its gauges and to what harms it is worked out
//! again only when they change.

use bevy::prelude::*;
use game_content::blocks::{BodyDeed, FluidContact};
use game_content::statuses::{
    Again, Allows, Cannot, PackStatuses, StatusBody, StatusGauge, StatusRules,
};
use game_persistence::{MAX_SAVED_STATUSES, StoredStatus};
use game_protocol::{BoundedList, ContentName};
use game_sim::{
    BodyChange, GaugeNames, Gauges, HandsChange, MAX_STATUS_TICKS, MAX_STATUSES, Move, Status,
    Statuses, Sway, TICK_HZ, Tick, status_ticks,
};

use super::harm::{BodyRules, Hit};
use super::{News, PlayerGauges, Source, Why};
use crate::mechanisms::{HarmKind, TouchRules};
use crate::world::WorldClock;

/// The most statuses kept for a player that no pack here has.
const MAX_STRANGERS: usize = MAX_SAVED_STATUSES - MAX_STATUSES;

/// A status of the packs, on the world's numbers.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) struct StatusKind {
    pub name: ContentName,
    /// In ticks; `None`: until something ends it.
    lasts: Option<u32>,
    again: Again,
    /// What it moves as time passes, counted once.
    pub(super) moves: Vec<Move>,
    /// How much the highest value of a gauge goes up, by the gauge's number, in thousandths, counted once.
    pub(super) raises: Vec<(usize, i32)>,
    /// What it adds to a gauge as it is given, in thousandths, and the kind of harm that is.
    once: Vec<(usize, i32, Option<u16>)>,
    /// What it changes of the body, counted once.
    body: BodyChange,
    /// What it changes of the hands, counted once.
    hands: HandsChange,
    /// The part of each kind of harm it takes away, in hundredths, counted once.
    resists: Vec<(u16, u8)>,
    /// How it changes the blows of its player and those that strike it, counted once.
    fights: Fights,
    survives_death: bool,
    then: Option<u16>,
    /// What it does to gauges as its file says it, by their names: for a body whose gauges are its own.
    on_gauges: Vec<StatusGauge>,
}

impl StatusKind {
    pub(crate) fn name(&self) -> &ContentName {
        &self.name
    }

    /// In ticks; `None`: until something ends it.
    pub(crate) fn lasts(&self) -> Option<u32> {
        self.lasts
    }

    pub(crate) fn again(&self) -> Again {
        self.again
    }

    /// The status that follows once its time is over.
    pub(crate) fn then(&self) -> Option<u16> {
        self.then
    }

    pub(crate) fn on_gauges(&self) -> &[StatusGauge] {
        &self.on_gauges
    }

    /// What it changes of a body that has it `times` times.
    pub(crate) fn body_of(&self, times: u8) -> BodyChange {
        self.body.times(times)
    }

    /// How it changes blows, counted once.
    pub(crate) fn fights(&self) -> Fights {
        self.fights
    }

    /// The part of each kind of harm it takes away, in hundredths, counted once.
    pub(crate) fn resisted(&self) -> &[(u16, u8)] {
        &self.resists
    }

    /// How many times it may count.
    pub(crate) fn most(&self) -> u8 {
        match self.again {
            Again::Stack(most) => most.max(1),
            Again::Replace | Again::Extend | Again::Ignore => 1,
        }
    }

    /// As a player has it `times` times, or as many as its file allows, until it is taken off.
    pub(super) fn held_on(&self, times: u8) -> Status {
        let times = times.min(self.most()).max(1);
        Status {
            name: self.name.clone(),
            times,
            until: None,
            body: self.body.times(times),
            hands: self.hands.times(times),
        }
    }
}

/// What the statuses of a player do to blows, each in percent. The server's alone: a client predicts none of it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(crate) struct Fights {
    /// How much more its own take, under 0 for less.
    strike: i32,
    /// The part of the push of the others' that it does not feel.
    resists_push: i32,
}

impl Fights {
    /// The most of a blow's own harm its player's take, in percent: as for the rest of what statuses change.
    const MOST: i32 = 500;

    /// This and `other`, `times` over.
    pub(crate) fn and(self, other: Self, times: u8) -> Self {
        let times = i32::from(times);
        Self {
            strike: (self.strike).saturating_add(other.strike.saturating_mul(times)),
            resists_push: (self.resists_push)
                .saturating_add(other.resists_push.saturating_mul(times)),
        }
    }

    /// What a blow that takes `amount` takes from this player's hands.
    pub fn strikes(self, amount: i32) -> i32 {
        let percent = self.strike.saturating_add(100).clamp(0, Self::MOST);
        i32::try_from(i64::from(amount) * i64::from(percent) / 100).unwrap_or(i32::MAX)
    }

    /// What this player feels of a push of `speed`.
    pub fn feels(self, speed: u16) -> u16 {
        let left = 100 - self.resists_push.clamp(0, 100);
        let felt = i32::from(speed) * left / 100;
        u16::try_from(felt).unwrap_or(speed)
    }
}

/// The packs' statuses, sorted by name: the place of one is its number.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub(crate) struct StatusKinds(Vec<StatusKind>);

impl StatusKinds {
    /// What names a gauge or a harm that is not there does nothing: the content's loader checked them.
    pub fn new(packs: &PackStatuses, touch: &TouchRules, gauges: &GaugeNames) -> Self {
        let named: Vec<(ContentName, &StatusRules)> = packs
            .iter()
            .filter_map(|(name, rules)| Some((ContentName::new(name)?, rules)))
            .collect();
        let number = |name: &str| {
            let at = named.binary_search_by(|(other, _)| other.as_str().cmp(name));
            u16::try_from(at.ok()?).ok()
        };
        let kinds = named.iter().map(|(name, rules)| {
            let moved = |harm: &Option<String>| harm.as_deref().map(Into::into);
            StatusKind {
                name: name.clone(),
                lasts: rules
                    .lasts_s
                    .map(|ms| status_ticks(u32::try_from(ms).unwrap_or(1))),
                again: rules.again,
                moves: (rules.gauges.iter())
                    .filter(|gauge| gauge.each_s != 0)
                    .filter_map(|gauge| {
                        Some(Move {
                            gauge: gauges.number(&gauge.gauge)?,
                            each_s: gauge.each_s,
                            harm: moved(&gauge.harm),
                        })
                    })
                    .collect(),
                raises: (rules.gauges.iter())
                    .filter(|gauge| gauge.max != 0)
                    .filter_map(|gauge| Some((gauges.number(&gauge.gauge)?, gauge.max)))
                    .collect(),
                once: (rules.gauges.iter())
                    .filter(|gauge| gauge.once != 0)
                    .filter_map(|gauge| {
                        let harm = gauge.harm.as_deref().and_then(|harm| touch.kind(harm));
                        Some((gauges.number(&gauge.gauge)?, gauge.once, harm))
                    })
                    .collect(),
                body: change(rules.body, &rules.cannot, &rules.allows),
                hands: HandsChange {
                    mine: rules.hands.mine,
                    reach: rules.hands.reach_units(),
                    recover: rules.hands.recover,
                },
                fights: Fights {
                    strike: rules.hands.strike.into(),
                    resists_push: rules.resists_push.min(100).into(),
                },
                resists: (0..)
                    .zip(touch.kinds())
                    .filter_map(|(number, kind)| {
                        let resisted = family(touch, kind)
                            .filter_map(|kind| rules.resists.get(&kind.name))
                            .max()?;
                        Some((number, *resisted))
                    })
                    .collect(),
                survives_death: rules.survives_death,
                then: rules.then.as_deref().and_then(number),
                on_gauges: rules.gauges.clone(),
            }
        });
        Self(kinds.collect())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn get(&self, kind: u16) -> Option<&StatusKind> {
        self.0.get(usize::from(kind))
    }

    /// The status of that full name.
    pub fn of_name(&self, name: &str) -> Option<&StatusKind> {
        self.get(self.number(name)?)
    }

    /// The number of the status of that full name.
    pub fn number(&self, name: &str) -> Option<u16> {
        let at = (self.0).binary_search_by(|kind| kind.name.as_str().cmp(name));
        u16::try_from(at.ok()?).ok()
    }

    /// The number of the status `name` names: its full name, or the part after the pack when one
    /// status alone has it.
    pub fn named(&self, name: &str) -> Option<u16> {
        if let Some(kind) = self.number(name) {
            return Some(kind);
        }
        let mut found = (0..).zip(&self.0).filter(|(_, kind)| {
            (kind.name.as_str().split_once(':')).is_some_and(|(_, path)| path == name)
        });
        let (kind, _) = found.next()?;
        found.next().is_none().then_some(kind)
    }

    pub(super) fn of(&self, held: &Status) -> Option<&StatusKind> {
        self.get(self.number(held.name.as_str())?)
    }
}

/// `kind` and the kinds of harm it is one of, from the nearest.
fn family<'a>(
    touch: &'a TouchRules,
    kind: &'a HarmKind,
) -> impl Iterator<Item = &'a HarmKind> + 'a {
    std::iter::successors(Some(kind), |kind| {
        let parent = touch.kind(kind.kind_of.as_deref()?)?;
        touch.kinds().get(usize::from(parent))
    })
    // The loader refuses a loop; one would still end here.
    .take(touch.kinds().len())
}

fn change(body: StatusBody, cannot: &[Cannot], allows: &[Allows]) -> BodyChange {
    let StatusBody {
        walk,
        sprint,
        jump,
        gravity,
        climb,
        swim,
        fly,
        glide,
        glide_fall,
    } = body;
    BodyChange {
        walk,
        sprint,
        jump,
        gravity,
        climb,
        swim,
        fly,
        cannot: cannot.iter().fold(0, |bits, cannot| {
            bits | match cannot {
                Cannot::Sprint => BodyChange::NO_SPRINT,
                Cannot::Sneak => BodyChange::NO_SNEAK,
                Cannot::Jump => BodyChange::NO_JUMP,
                Cannot::Climb => BodyChange::NO_CLIMB,
                Cannot::Swim => BodyChange::NO_SWIM,
                Cannot::Fly => BodyChange::NO_FLY,
                Cannot::Glide => BodyChange::NO_GLIDE,
            }
        }),
        glide,
        glide_fall,
        can: allows.iter().fold(0, |bits, allowed| {
            bits | match allowed {
                Allows::Fly => BodyChange::CAN_FLY,
                Allows::Glide => BodyChange::CAN_GLIDE,
            }
        }),
    }
}

/// When something becomes of a player's statuses: between two ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Moment {
    /// The world's clock, which gauges go by.
    pub(super) clock: u64,
    /// The first tick the player moves in after it.
    pub(super) next: Tick,
}

impl Moment {
    /// Once the tick `tick` is over.
    pub fn after(tick: Tick, clock: WorldClock) -> Self {
        Self {
            clock: clock.ticks(),
            next: Tick(tick.0.wrapping_add(1)),
        }
    }

    #[cfg(test)]
    pub(super) const fn clock(self) -> u64 {
        self.clock
    }

    /// How many ticks it is after `earlier`.
    const fn since(self, earlier: Self) -> u32 {
        self.next.0.wrapping_sub(earlier.next.0)
    }

    /// The first tick after `ticks` of them.
    fn plus(self, ticks: u32) -> u32 {
        self.next.0.wrapping_add(ticks.min(MAX_STATUS_TICKS))
    }
}

/// A player's statuses with all they act on.
pub(crate) struct Lasting<'a, 'w> {
    pub bodies: &'a BodyRules,
    pub rules: &'a Gauges,
    pub gauges: &'a mut PlayerGauges,
    /// Written only when they change: each write is sent to the clients.
    pub statuses: &'a mut Mut<'w, Statuses>,
    pub at: Moment,
}

impl Lasting<'_, '_> {
    /// Gives the status `kind` for `lasts` ticks, or for as long as its file says; `false` when that
    /// does nothing: no such status, one that is not given again, or one too many.
    pub fn give(&mut self, kind: u16, lasts: Option<u32>) -> bool {
        let bodies = self.bodies;
        let Some(kind) = bodies.statuses.get(kind) else {
            return false;
        };
        let at = self.at;
        let lasts = lasts.or(kind.lasts);
        let until = lasts.map(|lasts| at.plus(lasts));
        let mut list = self.statuses.iter().cloned().collect::<Vec<_>>();
        let mut started = false;
        if let Some(held) = list.iter_mut().find(|held| held.name == kind.name) {
            match kind.again {
                Again::Ignore => return false,
                Again::Replace => held.until = until,
                Again::Extend => {
                    held.until = (held.left(at.next).zip(lasts))
                        .map(|(left, lasts)| at.plus(left.saturating_add(lasts)));
                }
                Again::Stack(most) => {
                    held.until = until;
                    held.times = held.times.saturating_add(1).min(most.max(1));
                    held.body = kind.body.times(held.times);
                    held.hands = kind.hands.times(held.times);
                }
            }
        } else if list.len() < MAX_STATUSES {
            started = true;
            list.push(Status {
                name: kind.name.clone(),
                times: 1,
                until,
                body: kind.body,
                hands: kind.hands,
            });
        } else {
            return false;
        }
        self.write(list);
        // Told before what it does at once.
        if started && let Some(status) = self.bodies.statuses.number(kind.name.as_str()) {
            self.gauges.harmed.note(News::Started { status });
        }
        self.move_gauges(&kind.once, Source::Status);
        true
    }

    /// Has the player have the status `kind`, `times` times or as many as its file allows, until it is taken
    /// off. With as many statuses as there may be, it waits for one to go.
    pub(super) fn hold(&mut self, kind: u16, times: u8) {
        let bodies = self.bodies;
        let Some((number, kind)) = Some(kind).zip(bodies.statuses.get(kind)) else {
            return;
        };
        let status = kind.held_on(times);
        let held = self.statuses.iter().find(|held| held.name == kind.name);
        if held.is_some_and(|held| held.times == status.times && held.until.is_none()) {
            return;
        }
        let started = held.is_none();
        if started && self.statuses.iter().len() >= MAX_STATUSES {
            return;
        }
        let mut list = self.statuses.iter().cloned().collect::<Vec<_>>();
        match list.iter_mut().find(|held| held.name == kind.name) {
            Some(held) => *held = status,
            None => list.push(status),
        }
        self.write(list);
        if started {
            self.gauges.harmed.note(News::Started { status: number });
        }
    }

    /// What the rule of a block does to the player. A harm or a status that is not there does nothing: the
    /// content's loader checked them.
    pub(super) fn struck(&mut self, does: &BodyDeed) {
        let bodies = self.bodies;
        match does {
            BodyDeed::Harm { harm, amount } => {
                if let Some(kind) = bodies.touch.kind(harm) {
                    self.deal(kind, *amount, Source::Block);
                }
            }
            BodyDeed::Give { status, lasts_ms } => {
                if let Some(status) = bodies.statuses.number(status) {
                    self.give(status, lasts_ms.map(status_ticks));
                }
            }
            BodyDeed::End { status } => {
                if let Some(status) = bodies.statuses.number(status) {
                    self.end(status);
                }
            }
        }
    }

    /// Harms the player by `kind` for `amount` thousandths, from `source`: one whose mode spares it or who is
    /// where nothing harms loses nothing. With the statuses the harm gives. Whether it took any.
    pub fn deal(&mut self, kind: u16, amount: i32, source: Source) -> bool {
        let hit = Hit {
            kind,
            amount,
            every: 0,
            source,
        };
        let now = self.at.clock;
        let PlayerGauges {
            held, harmed, told, ..
        } = &mut *self.gauges;
        let took = harmed.take(self.bodies, self.rules, held, hit, now, false);
        *told &= !took;
        self.give_harms();
        took
    }

    /// Gives the statuses that harms brought.
    pub(super) fn give_harms(&mut self) {
        for kind in std::mem::take(&mut self.gauges.harmed.gives) {
            self.give(kind, None);
        }
    }

    /// Takes the status `kind` off; whether the player had it.
    pub fn end(&mut self, kind: u16) -> bool {
        let bodies = self.bodies;
        let name = bodies.statuses.get(kind).map(|kind| &kind.name);
        self.keep(Why::Taken, |held| Some(&held.name) != name)
    }

    /// Takes every status off.
    pub(super) fn end_all(&mut self) {
        self.keep(Why::Taken, |_| false);
    }

    /// The player died: it keeps those that say so.
    pub(super) fn die(&mut self) {
        let bodies = self.bodies;
        let kinds = &bodies.statuses;
        self.keep(Why::Death, |held| {
            kinds.of(held).is_some_and(|kind| kind.survives_death)
        });
    }

    /// The player entered at `entered`, and was being placed until the tick that is over: what did
    /// nothing to its gauges meanwhile loses none of its time.
    pub(super) fn placed(&mut self, entered: Moment) {
        let waited = self.at.since(entered).saturating_sub(1);
        if waited == 0 || waited > MAX_STATUS_TICKS {
            return;
        }
        let mut list = self.statuses.iter().cloned().collect::<Vec<_>>();
        let mut moved = false;
        for held in &mut list {
            if let Some(until) = &mut held.until {
                *until = until.wrapping_add(waited);
                moved = true;
            }
        }
        if moved {
            self.write(list);
        }
    }

    /// What the tick that is over does to them, its player being in the fluid of `contact`: those whose
    /// time is over end, then come those that follow them, and what the fluid and harms give.
    pub(super) fn step(&mut self, contact: Option<&FluidContact>) {
        let bodies = self.bodies;
        let next = self.at.next;
        let over: Vec<u16> = (self.statuses.iter())
            .filter(|held| !held.holds(next))
            .filter_map(|held| bodies.statuses.of(held)?.then)
            .collect();
        self.keep(Why::Time, |held| held.holds(next));
        for kind in over {
            self.give(kind, None);
        }
        if let Some(contact) = contact {
            self.keep(Why::Fluid, |held| {
                !(contact.ends.iter()).any(|name| name == held.name.as_str())
            });
            let gives = contact.gives.as_deref();
            if let Some(kind) = gives.and_then(|name| bodies.statuses.number(name)) {
                self.renew(kind);
            }
        }
        self.give_harms();
    }

    /// Gives and takes off those the gauges decide of, as they were last worked out.
    pub(super) fn follow_gauges(&mut self) {
        let (bodies, rules) = (self.bodies, self.rules);
        let changed: Vec<(&str, bool)> = (rules.given(&self.gauges.held))
            .filter(|(name, wanted)| {
                *wanted != self.statuses.iter().any(|held| held.name.as_str() == *name)
            })
            .collect();
        for (name, wanted) in changed {
            let Some(kind) = bodies.statuses.number(name) else {
                continue;
            };
            if wanted {
                self.give(kind, None);
            } else {
                self.end(kind);
            }
        }
    }

    /// Gives the status `kind`, or has it last its whole time again if it is held: once a second at
    /// most, as each change of a status is sent, and never less than it had.
    fn renew(&mut self, kind: u16) {
        let bodies = self.bodies;
        let Some(status) = bodies.statuses.get(kind) else {
            return;
        };
        let Some(held) = self.statuses.iter().find(|held| held.name == status.name) else {
            self.give(kind, None);
            return;
        };
        let Some((left, lasts)) = held.left(self.at.next).zip(status.lasts) else {
            return;
        };
        if left.saturating_add(TICK_HZ.min(lasts / 2).max(1)) > lasts {
            return;
        }
        let until = Some(self.at.plus(lasts));
        let mut list = self.statuses.iter().cloned().collect::<Vec<_>>();
        for held in &mut list {
            if held.name == status.name {
                held.until = until;
            }
        }
        self.write(list);
    }

    /// Keeps those `kept` says, the others ending for `why`; whether one went.
    pub(super) fn keep(&mut self, why: Why, kept: impl Fn(&Status) -> bool) -> bool {
        if self.statuses.iter().all(&kept) {
            return false;
        }
        for held in self.statuses.iter().filter(|held| !kept(held)) {
            if let Some(status) = self.bodies.statuses.number(held.name.as_str()) {
                self.gauges.harmed.note(News::Ended { status, why });
            }
        }
        let list = self.statuses.iter().filter(|held| kept(held)).cloned();
        let list = list.collect();
        self.write(list);
        true
    }

    fn write(&mut self, list: Vec<Status>) {
        let Some(list) = BoundedList::new(list) else {
            return;
        };
        self.statuses.0 = list;
        self.settle();
    }

    /// Works out again what all of them do to the gauges, to what harms and to blows.
    pub(super) fn settle(&mut self) {
        let mut moves: Vec<Move> = Vec::new();
        let mut raises: Vec<(usize, i32)> = Vec::new();
        let mut resists: Vec<(u16, u8)> = Vec::new();
        let mut fights = Fights::default();
        for held in self.statuses.iter() {
            let Some(kind) = self.bodies.statuses.of(held) else {
                continue;
            };
            moves.extend(kind.moves.iter().map(|one| Move {
                each_s: one.each_s.saturating_mul(i32::from(held.times)),
                ..one.clone()
            }));
            fights = fights.and(kind.fights, held.times);
            raises.extend(
                (kind.raises.iter())
                    .map(|&(gauge, by)| (gauge, by.saturating_mul(i32::from(held.times)))),
            );
            for &(harm, percent) in &kind.resists {
                let percent = percent.saturating_mul(held.times);
                match resists.iter_mut().find(|(other, _)| *other == harm) {
                    Some((_, all)) => *all = all.saturating_add(percent).min(100),
                    None => resists.push((harm, percent.min(100))),
                }
            }
        }
        let named = resists.iter().filter_map(|&(harm, percent)| {
            let kind = self.bodies.kind(harm)?;
            Some((kind.name.as_str().into(), percent))
        });
        let sway = Sway {
            moves,
            raises,
            resists: named.collect(),
            paces: Vec::new(),
        };
        self.gauges.sway(self.rules, sway, self.at.clock);
        self.gauges.harmed.resists = resists;
        self.gauges.fights = fights;
    }

    /// Adds to gauges at once, in thousandths, or takes from them by a kind of harm or by none, what comes
    /// from `source`; one whose mode spares it loses nothing.
    pub(super) fn move_gauges(&mut self, moves: &[(usize, i32, Option<u16>)], source: Source) {
        let (bodies, rules, now) = (self.bodies, self.rules, self.at.clock);
        let PlayerGauges {
            held, harmed, told, ..
        } = &mut *self.gauges;
        for &(gauge, amount, harm) in moves {
            let moved = match harm {
                _ if amount > 0 => rules.add(held, gauge, amount, now).is_some(),
                Some(kind) => {
                    let hit = Hit {
                        kind,
                        amount: amount.saturating_neg(),
                        every: 0,
                        source,
                    };
                    harmed.take(bodies, rules, held, hit, now, false)
                }
                None => rules.harm(held, gauge, amount.saturating_neg(), now),
            };
            *told &= !moved;
        }
    }
}

/// The statuses a player whose rows are `stored` enters the world with, `dead` or not, and the rows to
/// keep as they are: those of packs that are not here.
pub(crate) fn entering(
    kinds: &StatusKinds,
    stored: &[StoredStatus],
    dead: bool,
    at: Moment,
) -> (Statuses, Vec<StoredStatus>) {
    let mut held = Vec::new();
    let mut strangers = Vec::new();
    for row in stored {
        let Some(kind) = kinds.number(&row.status).and_then(|kind| kinds.get(kind)) else {
            if strangers.len() < MAX_STRANGERS {
                strangers.push(row.clone());
            }
            continue;
        };
        if held.len() >= MAX_STATUSES || (dead && !kind.survives_death) {
            continue;
        }
        let times = row.times.min(kind.most()).max(1);
        held.push(Status {
            name: kind.name.clone(),
            times,
            // One whose file has given it an end since gets it.
            until: row.left.or(kind.lasts).map(|left| at.plus(left)),
            body: kind.body.times(times),
            hands: kind.hands.times(times),
        });
    }
    let held = BoundedList::new(held).unwrap_or_default();
    (Statuses(held), strangers)
}

/// The rows of the statuses `held`, with `strangers`, by name.
pub(super) fn rows(held: &Statuses, strangers: &[StoredStatus], at: Moment) -> Vec<StoredStatus> {
    let held = held.iter().filter(|held| held.holds(at.next));
    let mut rows: Vec<StoredStatus> = held
        .map(|held| StoredStatus {
            status: held.name.as_str().to_owned(),
            times: held.times.max(1),
            left: held.left(at.next),
        })
        .chain(strangers.iter().cloned())
        .collect();
    rows.sort_unstable_by(|a, b| a.status.cmp(&b.status));
    rows
}
