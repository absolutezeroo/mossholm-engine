//! What harmed a player lately ([`Past`]), for its death to say what led to it: each kind of harm with all it took,
//! at once or as time passed, and the protections that ended. A few lines, kept by who is alive and forgotten once
//! told; nothing is saved of it.

use game_protocol::{BoundedList, ContentName, DeathLine, DeathPart, MAX_DEATH_LINES};
use game_sim::{Drain, Gauges, TICK_HZ};

use super::PlayerGauges;
use super::death::{DeathLines, DeathRecap};
use super::harm::{BodyRules, Killer};

/// The most kinds of harm kept for a player, and the most protections that ended: the oldest goes. More than a death
/// tells, since some are of another gauge than the one that kills.
const MOST: usize = 16;
/// A harm that comes again this long after is counted anew, in ticks: half a minute without it, and what it took
/// was of something else. No setting: how far back a death goes is one (`death_lines_s`), and this only tells two
/// harms of one kind apart.
const APART: u64 = 30 * TICK_HZ as u64;
/// Parts in a thousandth.
const PARTS: i64 = TICK_HZ as i64;

/// What one kind of harm took.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Took {
    kind: u16,
    /// In parts, [`PARTS`] to a thousandth: a rate of thousandths a second is as many a tick, and none is lost.
    parts: i64,
    /// The world's clock the last time it did.
    at: u64,
}

/// A harm that takes as time passes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct GoesOn {
    kind: u16,
    /// In a second, in thousandths.
    takes: i32,
    /// When nothing is left for it to take.
    until: Option<u64>,
}

/// What harmed a player lately, the last at the end of each list.
#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(super) struct Past {
    took: Vec<Took>,
    /// Those that take as time passes, and since when nothing of it was counted.
    goes_on: Vec<GoesOn>,
    since: u64,
    /// The statuses that protected it from a harm and ended, by their number.
    ended: Vec<(u16, u64)>,
}

impl Past {
    /// The harm `kind` took `taken` thousandths at `at`.
    pub fn took(&mut self, kind: u16, taken: i32, at: u64) {
        self.add(kind, i64::from(taken) * PARTS, (at, at));
    }

    /// The harm `kind` took `parts` from the first of these moments to the second.
    fn add(&mut self, kind: u16, parts: i64, (from, at): (u64, u64)) {
        if parts <= 0 {
            return;
        }
        let before = (self.took.iter()).position(|one| one.kind == kind);
        let before = before.map(|place| self.took.remove(place));
        let more = before.filter(|one| from.saturating_sub(one.at) <= APART);
        let parts = parts.saturating_add(more.map_or(0, |one| one.parts));
        if self.took.len() >= MOST {
            self.took.remove(0);
        }
        self.took.push(Took { kind, parts, at });
    }

    /// From `now` on `drains` take, in place of those that did until then.
    pub fn goes_on(&mut self, rules: &BodyRules, drains: &[Drain<'_>], now: u64) {
        self.count(now);
        self.goes_on.clear();
        let drains = drains.iter().filter_map(|drain| {
            Some(GoesOn {
                kind: rules.touch.kind(drain.harm)?,
                takes: drain.takes,
                until: drain.until,
            })
        });
        self.goes_on.extend(drains);
    }

    /// Nothing is left to take since `now`: those that did stop, until what moves the gauges is worked out again.
    pub fn stops(&mut self, now: u64) {
        self.count(now);
        self.goes_on.clear();
    }

    /// Counts what was taken as time passed until `now`.
    fn count(&mut self, now: u64) {
        let since = std::mem::replace(&mut self.since, now);
        for place in 0..self.goes_on.len() {
            let Some(&GoesOn { kind, takes, until }) = self.goes_on.get(place) else {
                break;
            };
            let end = until.map_or(now, |until| until.min(now));
            let ticks = i64::try_from(end.saturating_sub(since)).unwrap_or_default();
            self.add(kind, i64::from(takes).saturating_mul(ticks), (since, end));
        }
    }

    /// The status `status`, that protected from a harm, ended.
    pub fn ended(&mut self, status: u16, at: u64) {
        self.protects(status);
        if self.ended.len() >= MOST {
            self.ended.remove(0);
        }
        self.ended.push((status, at));
    }

    /// The status `status` is there again: what is said of its end no longer is.
    pub fn protects(&mut self, status: u16) {
        self.ended.retain(|(ended, _)| *ended != status);
    }

    /// What led to a death at `now` by the gauge `gauge`, `killer` being the kind of harm that emptied it: the last
    /// first, and of those of one moment the one that killed.
    fn lines(
        &self,
        rules: &BodyRules,
        (gauge, killer): (usize, Option<u16>),
        (now, recap): (u64, DeathRecap),
    ) -> DeathLines {
        let lately = |at: u64| now.saturating_sub(at) <= recap.ticks && recap.ticks > 0;
        let harms: Vec<&Took> = (self.took.iter())
            .filter(|one| lately(one.at) && rules.gauge_of(one.kind) == Some(gauge))
            .collect();
        // With whether it killed and whether it is a harm, which come first of one moment.
        let mut found: Vec<(u64, bool, bool, DeathPart)> = (harms.iter())
            .filter_map(|one| {
                let harm = ContentName::new(&rules.kind(one.kind)?.name)?;
                let taken = u32::try_from(one.parts / PARTS).unwrap_or(u32::MAX);
                let killed = killer == Some(one.kind);
                Some((one.at, killed, true, DeathPart::Harm { harm, taken }))
            })
            .collect();
        let ended = self.ended.iter().filter(|(_, at)| lately(*at));
        found.extend(ended.filter_map(|(status, at)| {
            let mut from = rules.resists(*status).iter();
            let missed = from.any(|(kind, _)| harms.iter().any(|one| one.kind == *kind));
            let status = rules.statuses.get(*status)?.name().clone();
            missed.then_some((*at, false, false, DeathPart::Ended { status }))
        }));
        // A stable sort: those of one moment stay as they came.
        found.sort_by_key(|(at, killed, harm, _)| std::cmp::Reverse((*at, *killed, *harm)));
        let lines = found.into_iter().take(MAX_DEATH_LINES);
        let lines = lines.map(|(at, .., what)| {
            let ago = now.saturating_sub(at) / u64::from(TICK_HZ);
            DeathLine {
                what,
                ago_s: u16::try_from(ago).unwrap_or(u16::MAX),
            }
        });
        BoundedList::new(lines.collect()).unwrap_or_default()
    }
}

impl PlayerGauges {
    /// What led to the death of its player at `now`, which `killer` did; nothing where the gauge that killed is not
    /// its player's to see.
    pub(super) fn led_to_death(
        &mut self,
        bodies: &BodyRules,
        rules: &Gauges,
        killer: &Killer,
        (now, recap): (u64, DeathRecap),
    ) -> DeathLines {
        let gauge = rules.killer(&self.held, now);
        let Some(gauge) = gauge.filter(|gauge| rules.is_told(*gauge)) else {
            return DeathLines::default();
        };
        let past = &mut self.harmed.past;
        past.count(now);
        past.lines(bodies, (gauge, killer.harm), (now, recap))
    }
}

#[cfg(test)]
mod tests;
