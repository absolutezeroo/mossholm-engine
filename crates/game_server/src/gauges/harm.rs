//! How a player is harmed (ADR 0086): by the blocks it touches, the fluid it is in and the falls that
//! end, each by its kind's rules, and never twice by one kind before its time ([`Harmed`]). All of it
//! takes from a gauge through [`Harmed::take`], what a command does included.

use std::sync::Arc;

use bevy::prelude::*;
use game_content::improvements::PackImprovements;
use game_content::items::{ConsumedItems, HeldItems};
use game_content::realms::PackRealms;
use game_content::statuses::PackStatuses;
use game_protocol::{ContentName, PlayerId};
use game_sim::{
    BodyMotion, Doing, Fall, GaugeNames, Gauges, GaugesHeld, MoveState, TICK_HZ, VoxelWorld,
    climbs_at, landed_on, touched,
};
use game_voxel::{BlockId, BlockRegistry, SUB_BLOCK_UNITS, SubBlockPos};

use super::consumed::ConsumedKinds;
use super::given::GivenKinds;
use super::news::{self, News, Source};
use super::past::Past;
use super::status::{StatusKind, StatusKinds};
use crate::mechanisms::{FlowRules, HarmKind, TouchRules};
use crate::ticks::ticks_of_ms;

/// What the content does to bodies: its fluids, its blocks, and the kinds of harm.
#[derive(Resource, Debug, Default)]
pub(crate) struct BodyRules {
    pub flow: Arc<FlowRules>,
    pub touch: Arc<TouchRules>,
    /// The number of the gauge each kind of harm takes from.
    takes_from: Vec<Option<usize>>,
    pub statuses: StatusKinds,
    /// The status each kind of harm gives, when there is one; empty when none does.
    gives: Vec<Option<u16>>,
    /// What the items that are consumed do.
    pub consumed: ConsumedKinds,
    /// What the items give for as long as they are held.
    pub given: GivenKinds,
}

impl BodyRules {
    pub fn new(flow: Arc<FlowRules>, touch: Arc<TouchRules>, names: &GaugeNames) -> Self {
        let kinds = touch.kinds().iter();
        let takes_from = kinds.map(|kind| names.number(&kind.takes_from)).collect();
        Self {
            flow,
            touch,
            takes_from,
            statuses: StatusKinds::default(),
            gives: Vec::new(),
            consumed: ConsumedKinds::default(),
            given: GivenKinds::default(),
        }
    }

    /// These, with the packs' statuses.
    #[must_use]
    pub fn with_statuses(mut self, packs: &PackStatuses, names: &GaugeNames) -> Self {
        self.statuses = StatusKinds::new(packs, &self.touch, names);
        let kinds = self.touch.kinds().iter();
        self.gives = kinds
            .map(|kind| self.statuses.number(kind.gives.as_deref()?))
            .collect();
        self
    }

    /// These, with what the packs' items do as they are consumed: after the statuses, which they name.
    #[must_use]
    pub fn with_consumed(mut self, packs: &ConsumedItems, names: &GaugeNames) -> Self {
        self.consumed = ConsumedKinds::new(packs, &self.touch, &self.statuses, names);
        self
    }

    /// These, with what the packs' items give whoever holds them: after the statuses, which they name.
    #[must_use]
    pub fn with_held(mut self, packs: &HeldItems) -> Self {
        self.given = GivenKinds::new(packs, &self.statuses);
        self
    }

    /// These, with what the improvements of stacks give: after what the items do.
    #[must_use]
    pub fn with_improvements(mut self, packs: &PackImprovements) -> Self {
        self.given = self.given.and_improvements(packs, &self.statuses);
        self
    }

    /// What the packs' realms give whoever is in them is theirs and the items' alone to give.
    pub fn give_realms(&mut self, packs: &PackRealms) {
        self.given.add_realms(packs, &self.statuses);
    }

    pub fn kind(&self, kind: u16) -> Option<&HarmKind> {
        self.touch.kinds().get(usize::from(kind))
    }

    /// The part of each kind of harm the status `status` takes away, in hundredths.
    pub(super) fn resists(&self, status: u16) -> &[(u16, u8)] {
        (self.statuses.get(status).map(StatusKind::resisted)).unwrap_or_default()
    }

    /// The number of the gauge the harm `kind` takes from.
    pub(super) fn gauge_of(&self, kind: u16) -> Option<usize> {
        self.takes_from.get(usize::from(kind)).copied().flatten()
    }

    /// Whether the fluid may be breathed; what is no fluid may.
    pub fn breathable(&self, fluid: BlockId) -> bool {
        (self.flow.contact(fluid)).is_none_or(|contact| contact.breathable)
    }
}

/// One harm: its kind, how much it takes in thousandths, and the ticks before the same kind may harm
/// again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Hit {
    pub kind: u16,
    pub amount: i32,
    pub every: u32,
    pub source: Source,
}

/// Where a body is, and what it does.
pub(crate) struct Where<'a> {
    pub world: &'a VoxelWorld,
    pub registry: &'a BlockRegistry,
    pub body: &'a BodyMotion,
    /// Where its feet were before the tick, and are.
    pub places: (SubBlockPos, SubBlockPos),
    pub movement: &'a MoveState,
    pub sneaks: bool,
    pub fluid: Option<BlockId>,
}

/// What last struck a player, and what came of it: for who asks ([`super::explain`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct LastHarm {
    pub kind: u16,
    pub source: Source,
    /// In thousandths, before anything was left out of it.
    pub asked: i32,
    pub taken: i32,
    /// The part its statuses left out, in hundredths.
    pub resisted: u8,
    /// Where nothing harms.
    pub safe: bool,
    /// Its player's mode spared it all.
    pub of_mode: bool,
    /// The world's clock then.
    pub at: u64,
}

/// What a player dies of: a kind of harm, when it is one, and the player whose blow it was.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) struct Killer {
    pub harm: Option<u16>,
    pub by: Option<PlayerId>,
}

/// What a player took, and what it may take next.
#[derive(Clone, Default, Debug)]
pub(crate) struct Harmed {
    fall: Fall,
    /// It was flying as it lost the right to: the fall that follows does nothing ([`Self::spare_fall`]).
    spared: bool,
    waits: HarmWaits,
    /// The part of each kind of harm its statuses take away, in hundredths.
    pub(super) resists: Vec<(u16, u8)>,
    /// The statuses its harms give, each once, until they are given.
    pub(super) gives: Vec<u16>,
    /// The harm that emptied a gauge that kills, until the death is told.
    pub(super) killer: Option<Killer>,
    /// The first kind that took from it since its clients were last told ([`Self::struck`]).
    struck: Option<u16>,
    /// What became of the player, until it is told ([`super::news`]).
    pub(super) news: Vec<News>,
    /// The kinds that took something, until the server's own rules are told ([`super::news::Struck`]).
    pub(super) dealt: Vec<u16>,
    /// The last harm, one that took nothing included.
    pub(super) last: Option<LastHarm>,
    /// What harmed it lately, for its death to say.
    pub(super) past: Past,
}

impl Harmed {
    /// What it took is behind it; what it resists stays, what is still to be told, and what struck it last.
    pub(super) fn forget(&mut self) {
        *self = Self {
            resists: std::mem::take(&mut self.resists),
            news: std::mem::take(&mut self.news),
            dealt: std::mem::take(&mut self.dealt),
            // What one died of is worth asking.
            last: self.last,
            ..Self::default()
        };
    }

    /// The fall that begins, of one that flew and may not any more, ends without harm.
    pub(crate) fn spare_fall(&mut self) {
        self.spared = true;
    }

    pub(super) fn note(&mut self, what: News) {
        news::note(&mut self.news, what);
    }

    /// Harms a player who holds `held` for the tick `now` it spent there; whether it took any.
    pub(super) fn step(
        &mut self,
        rules: &BodyRules,
        gauges: &Gauges,
        held: &mut GaugesHeld,
        at: &Where<'_>,
        now: u64,
    ) -> bool {
        self.waits.end(now);
        let mut took = false;
        for hit in self.fallen(rules, at) {
            took |= self.take(rules, gauges, held, hit, now, false);
        }
        for hit in hits(rules, at) {
            if self.waits.until(hit.into()).is_some() {
                continue;
            }
            if self.take(rules, gauges, held, hit, now, false) {
                self.waits.begin(hit.into(), now);
                took = true;
            }
        }
        took
    }

    /// Takes what `hit` does, but for what is resisted; whether it took any. `whoever`: from one whose
    /// mode spares it, or who is where nothing harms, too.
    pub fn take(
        &mut self,
        rules: &BodyRules,
        gauges: &Gauges,
        held: &mut GaugesHeld,
        hit: Hit,
        now: u64,
        whoever: bool,
    ) -> bool {
        let Hit {
            kind,
            amount,
            source,
            ..
        } = hit;
        let mut last = LastHarm {
            kind,
            source,
            asked: amount,
            taken: 0,
            resisted: 0,
            safe: !whoever && held.doing().has(Doing::SAFE),
            of_mode: false,
            at: now,
        };
        // What a cushion took all of struck nobody.
        if last.safe {
            if last.asked > 0 {
                self.last = Some(last);
            }
            return false;
        }
        let resisted = (self.resists.iter())
            .find(|(resisted, _)| *resisted == kind)
            .map_or(0, |(_, percent)| (*percent).min(100));
        let left = i64::from(amount) * i64::from(100 - resisted) / 100;
        let amount = i32::try_from(left).unwrap_or(amount);
        let from = rules.gauge_of(kind);
        let before = from.and_then(|gauge| gauges.value(held, gauge, now));
        let took = from.is_some_and(|gauge| {
            if whoever {
                gauges.take(held, gauge, amount, now)
            } else {
                gauges.harm(held, gauge, amount, now)
            }
        });
        last.resisted = resisted;
        last.of_mode = !whoever && !took && held.doing().has(Doing::UNHARMED);
        // The first to empty it is what killed.
        if took && self.killer.is_none() && gauges.emptied(held, now) {
            self.past.stops(now);
            self.killer = Some(Killer {
                harm: Some(kind),
                by: match source {
                    Source::Player { by, .. } => Some(by),
                    _ => None,
                },
            });
        }
        if took {
            self.struck.get_or_insert(kind);
            let after = from.and_then(|gauge| gauges.value(held, gauge, now));
            let taken = before
                .zip(after)
                .map_or(0, |(before, after)| before - after);
            last.taken = taken;
            // A gauge with nothing left gives nothing more.
            if taken > 0 {
                self.past.took(kind, taken, now);
                news::note_struck(&mut self.dealt, kind);
                self.note(News::Dealt {
                    harm: kind,
                    amount: taken,
                    source,
                });
            }
        }
        if last.asked > 0 {
            self.last = Some(last);
        }
        if took
            && let Some(status) = rules.gives.get(usize::from(kind)).copied().flatten()
            && !self.gives.contains(&status)
        {
            self.gives.push(status);
        }
        took
    }

    /// The kind of harm that struck it since the last call, for all who see it to be told: a hit, or, each
    /// second, what takes from it as time passes.
    pub(super) fn struck(
        &mut self,
        rules: &BodyRules,
        gauges: &Gauges,
        held: &GaugesHeld,
        now: u64,
    ) -> Option<ContentName> {
        let over_time = || {
            let due = now.is_multiple_of(u64::from(TICK_HZ));
            let drained = due.then(|| gauges.drained_by(held, now)).flatten()?;
            rules.touch.kind(drained)
        };
        let kind = self.struck.take().or_else(over_time)?;
        ContentName::new(&rules.kind(kind)?.name)
    }

    /// The harms of the fall that ends in this tick.
    fn fallen(&mut self, rules: &BodyRules, at: &Where<'_>) -> Vec<Hit> {
        let ends = ends_fall(rules, at);
        let fell = self.fall.step(at.places, at.movement.on_ground, ends);
        // Until the ground, or what ends a fall as well.
        let spared = self.spared;
        self.spared &= !(ends || at.movement.on_ground);
        fell.filter(|_| !spared)
            .map_or_else(Vec::new, |fell| landed(rules, at, fell))
    }
}

/// One harm of the world to a body that is not a player's: its kind, how much it takes in thousandths, and the ticks before
/// the same kind may harm it again.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct WorldHarm {
    pub kind: u16,
    pub amount: i32,
    pub every: u32,
}

impl WorldHarm {
    /// Whether it takes more than `other` as time passes; of two that take as much, whether it takes more at once.
    fn outdoes(self, other: Self) -> bool {
        // So much each so many ticks, the two brought to the same number of ticks.
        let over = |harm: Self, ticks: u32| i64::from(harm.amount) * i64::from(ticks.max(1));
        (over(self, other.every), self.amount) > (over(other, self.every), other.amount)
    }

    /// The first tick it may harm again, once it has in `now`.
    pub(crate) fn next(self, now: u64) -> u64 {
        now + u64::from(self.every.max(1))
    }
}

/// The harms of the world that struck a body, each with the first tick it may again. Of one kind, each outdoes those before
/// it: no more are kept than differ in what they take.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct HarmWaits(Vec<(WorldHarm, u64)>);

impl HarmWaits {
    /// Those over by `now` are kept no longer.
    pub(crate) fn end(&mut self, now: u64) {
        self.0.retain(|(_, next)| now < *next);
    }

    /// The first tick `harm` may strike, if it waits: for those of its kind that struck, but for one it outdoes. A block
    /// that seldom harms would else shield, for as long as it waits, whoever goes from it into a fluid that does it often.
    pub(crate) fn until(&self, harm: WorldHarm) -> Option<u64> {
        (self.0.iter())
            .filter(|(struck, _)| struck.kind == harm.kind && !harm.outdoes(*struck))
            .map(|(_, next)| *next)
            .max()
    }

    /// `harm` strikes in `now`, and waits from then on. What it came through waits on as well, or going to and fro
    /// between the two would have both strike at the pace of the faster.
    pub(crate) fn begin(&mut self, harm: WorldHarm, now: u64) {
        self.0.push((harm, harm.next(now)));
    }
}

impl From<Hit> for WorldHarm {
    fn from(hit: Hit) -> Self {
        Self {
            kind: hit.kind,
            amount: hit.amount,
            every: hit.every,
        }
    }
}

/// What the fluid a body is in and the blocks it touches do to it, as to a player.
pub(crate) fn harms_there(
    rules: &BodyRules,
    at: &Where<'_>,
) -> impl Iterator<Item = WorldHarm> + use<> {
    hits(rules, at).into_iter().map(Into::into)
}

/// What `fall` does to a body as it ends in this tick, if it does: as to a player.
pub(crate) fn harms_landing(
    rules: &BodyRules,
    at: &Where<'_>,
    fall: &mut Fall,
) -> impl Iterator<Item = WorldHarm> + use<> {
    let fell = fall.step(at.places, at.movement.on_ground, ends_fall(rules, at));
    let hits = fell.map_or_else(Vec::new, |fell| landed(rules, at, fell));
    hits.into_iter().map(Into::into)
}

/// Whether what a body is in, or how it goes, ends its fall without harm.
fn ends_fall(rules: &BodyRules, at: &Where<'_>) -> bool {
    let (before, feet) = at.places;
    // Once it is held up, not as it opens: too low, that does not save it.
    let glides = at.movement.gliding() && before.y.saturating_sub(feet.y) <= at.body.glide.fall;
    at.movement.flying()
        || at.movement.clinging()
        || glides
        || (at.fluid.and_then(|fluid| rules.flow.contact(fluid)))
            .is_some_and(|contact| contact.resets_fall)
        || climbs_at(at.world, at.registry, feet)
            .flatten()
            .is_some_and(|_| at.body.can.has(game_sim::Modes::CLIMB))
}

/// The harms of a fall of `fell` units onto what the body stands on.
fn landed(rules: &BodyRules, at: &Where<'_>, fell: i32) -> Vec<Hit> {
    let (_, feet) = at.places;
    let blocks = fell / SUB_BLOCK_UNITS;
    let mut hits: Vec<Hit> = (0..)
        .zip(rules.touch.kinds())
        .filter_map(|(kind, harm)| {
            let fall = harm.fall?;
            let past = blocks.saturating_sub(i32::from(fall.free_blocks));
            Some(Hit {
                kind,
                amount: past.max(0).saturating_mul(fall.each_block),
                every: 0,
                source: Source::Fall,
            })
        })
        .filter(|hit| hit.amount > 0)
        .collect();
    if hits.is_empty() {
        return hits;
    }
    let mut cushion = 0;
    landed_on(at.world, at.registry, at.body.aabb(feet), |block| {
        cushion = cushion.max(rules.touch.cushion(block));
    });
    for hit in &mut hits {
        let felt = i64::from(hit.amount) * i64::from(100_u8.saturating_sub(cushion)) / 100;
        hit.amount = i32::try_from(felt).unwrap_or(i32::MAX);
    }
    hits
}

/// What the fluid a body is in and the blocks it touches do to it: of each kind, what takes the most as time passes, so
/// that a block that seldom harms shields nobody from a fluid that does it often.
fn hits(rules: &BodyRules, at: &Where<'_>) -> Vec<Hit> {
    let mut hits: Vec<Hit> = Vec::new();
    // Through blocks, it touches nothing.
    if at.movement.noclipping() {
        return hits;
    }
    let mut add = |hit: Hit| match hits.iter_mut().find(|other| other.kind == hit.kind) {
        Some(other) if WorldHarm::from(hit).outdoes((*other).into()) => *other = hit,
        Some(_) => {}
        None => hits.push(hit),
    };
    if let Some(contact) = at.fluid.and_then(|fluid| rules.flow.contact(fluid))
        && contact.damage > 0
        && let Some(kind) = (contact.harm.as_deref()).and_then(|harm| rules.touch.kind(harm))
    {
        let every = ticks_of_ms(contact.every_ms);
        // What the ticks waited are worth, in thousandths, so that no pace takes less in a second than another: they are
        // whole, and may last longer than the file says.
        let amount = i64::from(contact.damage) * 1000 * i64::from(every) / i64::from(TICK_HZ);
        add(Hit {
            kind,
            amount: i32::try_from(amount).unwrap_or(i32::MAX),
            every,
            source: Source::Fluid,
        });
    }
    if rules.touch.any_hurts() {
        let (_, feet) = at.places;
        touched(at.world, at.registry, at.body.aabb(feet), |block| {
            if let Some(hurt) = rules.touch.hurt(block)
                && !(hurt.sneaking_safe && at.sneaks)
            {
                add(Hit {
                    kind: hurt.kind,
                    amount: hurt.amount,
                    every: hurt.every,
                    source: Source::Block,
                });
            }
        });
    }
    hits
}
