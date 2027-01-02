//! What an item does to who consumes it: when it may begin, how long it takes, and what is gone, left, moved, given and
//! ended then.
//!
//! Gauges move by themselves meanwhile. So each case is played twice, for as many ticks: once by someone who only holds
//! the item, and what the item does is what the other one has more.

use std::collections::{BTreeMap, BTreeSet};

use game_content::items::ConsumedRules;
use game_sim::TICK_HZ;

use super::{Asked, failed, judged, worn};
use crate::pack_lab::Outcome;
use crate::pack_lab::bench::{Bench, Lies};

/// How far over the value it must be under a gauge is put, in thousandths: more than it loses in a tick.
const OVER: i32 = 10;

/// An item, and how its player is to be when it consumes it.
struct Meal<'a> {
    asked: &'a Asked<'a>,
    does: &'a ConsumedRules,
    /// Where the gauges that count are put, in thousandths.
    starts: Vec<(&'a str, i32)>,
    /// The statuses that it ends, its player having them.
    ends: Vec<&'a str>,
    /// How many ticks it takes.
    needed: u32,
}

/// What a tick is of `ms` milliseconds: whole ones, one at least.
fn ticks(ms: i32) -> u32 {
    let ticks = u64::from(ms.unsigned_abs()) * u64::from(TICK_HZ) / 1000;
    u32::try_from(ticks).unwrap_or(u32::MAX).max(1)
}

/// So many thousandths in words.
fn units(thousandths: i32) -> f64 {
    f64::from(thousandths) / 1000.0
}

/// It does what its file says, once its time is over and not before, and it does not begin when it may not.
pub(super) fn does(bench: &mut Bench, asked: &Asked<'_>) -> Result<(), Outcome> {
    let meal = Meal::of(bench, asked)?;
    let moved: BTreeSet<&str> = (meal.does.gauges.iter())
        .map(|moved| moved.gauge.as_str())
        .collect();

    meal.serve(bench, 0)?;
    bench.tick(meal.needed);
    meal.give_what_it_ends(bench)?;
    bench.tick(1);
    let by_itself: BTreeMap<&str, Option<i32>> = (moved.iter())
        .map(|&gauge| (gauge, bench.gauge(gauge)))
        .collect();
    if let Some(status) = meal.ends.iter().find(|name| bench.status(name).is_none()) {
        return Err(Outcome::Blocked(format!(
            "the status `{status}`, which it ends, ends by itself"
        )));
    }
    let had: BTreeSet<&str> = (meal.does.gives.iter())
        .map(|given| given.status.as_str())
        .filter(|status| bench.status(status).is_some())
        .collect();

    meal.serve(bench, 0)?;
    meal.eat(bench)?;
    meal.judge_stacks(bench)?;
    for (gauge, by_itself) in by_itself {
        meal.judge_gauge(bench, gauge, by_itself)?;
    }
    // The dead have none.
    if !bench.is_dead() {
        meal.judge_statuses(bench, &had)?;
    }
    meal.judge_its_conditions(bench)
}

/// One that wears loses a use each time, and ends as its file says at the last.
pub(super) fn wears(bench: &mut Bench, asked: &Asked<'_>) -> Result<(), Outcome> {
    let meal = Meal::of(bench, asked)?;
    let durability = (asked.item.durability.as_ref()).ok_or(Outcome::Missing)?;
    for wear in BTreeSet::from([0, durability.max.saturating_sub(1)]) {
        meal.serve(bench, wear)?;
        meal.eat(bench)?;
        let expected = worn(asked.item, durability, wear, 1).or_else(|| meal.leaves(0));
        judged(
            &format!("one consumed with {wear} uses taken"),
            expected.as_slice(),
            bench.slot(0).as_slice(),
        )?;
    }
    Ok(())
}

impl<'a> Meal<'a> {
    fn of(bench: &Bench, asked: &'a Asked<'a>) -> Result<Self, Outcome> {
        let does = asked.consumed.ok_or(Outcome::Missing)?;
        // The two come at the same instant.
        let twice = (does.gives.iter()).find_map(|given| {
            let (_, status) =
                (asked.rules.statuses.iter()).find(|(name, _)| *name == given.status)?;
            let both = (status.gauges.iter())
                .filter(|by_status| by_status.once != 0)
                .find(|by_status| does.gauges.iter().any(|by| by.gauge == by_status.gauge))?;
            Some((&given.status, &both.gauge))
        });
        if let Some((status, gauge)) = twice {
            return Err(Outcome::Blocked(format!(
                "the status `{status}` that it gives moves `{gauge}` at once too"
            )));
        }
        let gauges: BTreeSet<&str> = (does.while_under.iter().map(|under| &under.gauge))
            .chain(does.gauges.iter().map(|moved| &moved.gauge))
            .map(String::as_str)
            .collect();
        let starts = (gauges.into_iter())
            .map(|gauge| Some((gauge, start(bench, does, gauge)?)))
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| Outcome::Blocked("a gauge it names is not there".to_owned()))?;
        // Any will do for what ends them all. One that it gives again is there after all.
        let any = (asked.rules.statuses.iter()).filter(|_| does.ends_all);
        let ends = (does.ends.iter().map(String::as_str))
            .chain(any.map(|(name, _)| name).take(1))
            .filter(|ended| does.gives.iter().all(|given| given.status != *ended))
            .collect();
        Ok(Self {
            asked,
            does,
            starts,
            ends,
            needed: ticks(does.takes_s),
        })
    }

    /// Someone new has two of the item, or one with `wear` uses taken when it wears, and its gauges where they start.
    fn serve(&self, bench: &mut Bench, wear: u16) -> Result<(), Outcome> {
        bench.someone_new().map_err(Outcome::Blocked)?;
        for &(gauge, value) in &self.starts {
            bench.set_gauge(gauge, value);
        }
        let item = self.asked.item;
        if item.durability.is_some() {
            return bench.hold(&item.name, wear).map_err(Outcome::Blocked);
        }
        bench.give(&item.name, 2);
        Ok(())
    }

    /// Late, for one that lasts little.
    fn give_what_it_ends(&self, bench: &mut Bench) -> Result<(), Outcome> {
        let refused = (self.ends.iter()).find(|status| !bench.give_status(status));
        refused.map_or(Ok(()), |status| {
            Err(Outcome::Blocked(format!(
                "the status `{status}`, which it ends, cannot be given"
            )))
        })
    }

    /// The player consumes one, all of which is still there a tick before the end.
    fn eat(&self, bench: &mut Bench) -> Result<(), Outcome> {
        let before = bench.stacks();
        if !bench.consume() {
            return Err(failed(
                "it begins",
                format!("refused{}", self.told_starts()),
            ));
        }
        bench.tick(self.needed - 1);
        judged(
            &format!("{} of {} ticks", self.needed - 1, self.needed),
            &before,
            &bench.stacks(),
        )?;
        self.give_what_it_ends(bench)?;
        bench.tick(1);
        Ok(())
    }

    /// Where the gauges were put, in words.
    fn told_starts(&self) -> String {
        let told =
            (self.starts.iter()).map(|&(gauge, value)| format!(", `{gauge}` at {}", units(value)));
        told.collect()
    }

    /// What it leaves, in `slot`.
    fn leaves(&self, slot: u16) -> Option<Lies> {
        Some(Lies {
            slot,
            name: self.does.leaves.clone()?,
            count: 1,
            wear: 0,
        })
    }

    /// One is gone, and what it leaves is there, in whatever slot.
    fn judge_stacks(&self, bench: &Bench) -> Result<(), Outcome> {
        let item = self.asked.item;
        let mut expected = Vec::new();
        let kept = match &item.durability {
            Some(durability) => worn(item, durability, 0, 1),
            None => Some(Lies {
                slot: 0,
                name: item.name.clone(),
                count: 1,
                wear: 0,
            }),
        };
        let goes = item.durability.is_none() || kept.is_none();
        expected.extend(kept);
        expected.extend(self.leaves(0).filter(|_| goes));
        let counted = |stacks: &[Lies]| {
            let mut counts: BTreeMap<String, u32> = BTreeMap::new();
            for lies in stacks {
                *counts.entry(lies.name.clone()).or_default() += u32::from(lies.count);
            }
            counts
        };
        let found = bench.stacks();
        if counted(&expected) == counted(&found) {
            return Ok(());
        }
        judged("one consumed", &expected, &found)
    }

    /// The gauge has moved by what the file says from what it would be `by_itself`, within its bounds.
    fn judge_gauge(
        &self,
        bench: &Bench,
        gauge: &str,
        by_itself: Option<i32>,
    ) -> Result<(), Outcome> {
        let expected = by_itself.zip(bench.bounds(gauge)).map(|(value, bounds)| {
            let moves = self.does.gauges.iter().filter(|moved| moved.gauge == gauge);
            moves.fold(value, |value, moved| {
                value
                    .saturating_add(moved.by)
                    .min(bounds.max)
                    .max(bounds.min)
            })
        });
        let found = bench.gauge(gauge);
        if expected == found {
            return Ok(());
        }
        let told = |value: Option<i32>| {
            let value = value.map_or("nothing".to_owned(), |value| units(value).to_string());
            format!("`{gauge}` at {value}")
        };
        Err(failed(told(expected), told(found)))
    }

    /// The player has the statuses that always come, for as long as the file says, and no more those that it ends. `had`:
    /// those it has without consuming anything.
    fn judge_statuses(&self, bench: &Bench, had: &BTreeSet<&str>) -> Result<(), Outcome> {
        let gives = &self.does.gives;
        for given in gives.iter().filter(|given| given.chance >= 100) {
            let status = &given.status;
            let left = (bench.status(status))
                .ok_or_else(|| failed(format!("the status `{status}`"), "it is not there"))?;
            // Given twice, how long it lasts is for its own file to say.
            let once = gives.iter().filter(|other| other.status == *status).count() == 1;
            let lasts = given
                .lasts_s
                .filter(|_| once && !had.contains(status.as_str()));
            if let Some(lasts) = lasts.map(ticks)
                && left != Some(lasts)
            {
                let found = left.map_or("no end".to_owned(), |left| format!("{left} ticks"));
                return Err(failed(format!("`{status}` for {lasts} ticks"), found));
            }
        }
        let still = (self.ends.iter()).find(|status| bench.status(status).is_some());
        still.map_or(Ok(()), |status| {
            Err(failed(
                format!("the end of the status `{status}`"),
                "it is still there",
            ))
        })
    }

    /// It does not begin while one of the gauges it asks about is not under its value.
    fn judge_its_conditions(&self, bench: &mut Bench) -> Result<(), Outcome> {
        for under in &self.does.while_under {
            let Some(bounds) = bench.bounds(&under.gauge) else {
                continue;
            };
            self.serve(bench, 0)?;
            bench.set_gauge(
                &under.gauge,
                under.value.saturating_add(OVER).min(bounds.max),
            );
            let began = bench.consume();
            // Full, it may have come under the value in that very tick.
            let value = bench
                .gauge(&under.gauge)
                .filter(|value| *value >= under.value);
            if let Some(value) = value.filter(|_| began) {
                return Err(failed(
                    format!(
                        "it waits for `{}` under {}",
                        under.gauge,
                        units(under.value)
                    ),
                    format!("it begins at {}", units(value)),
                ));
            }
        }
        Ok(())
    }
}

/// Where the gauge `gauge` is put for all that the item does to it to be seen: where the whole move fits, and under the
/// value it must be under. `None` when there is no such gauge.
fn start(bench: &Bench, does: &ConsumedRules, gauge: &str) -> Option<i32> {
    let bounds = bench.bounds(gauge)?;
    let by = (does.gauges.iter())
        .filter(|moved| moved.gauge == gauge)
        .fold(0_i32, |all, moved| all.saturating_add(moved.by));
    let under = (does.while_under.iter())
        .filter(|under| under.gauge == gauge)
        .map(|under| under.value.saturating_sub(1))
        .min()
        .unwrap_or(bounds.max);
    let lowest = bounds.min.saturating_sub(by.min(0));
    let highest = bounds.max.saturating_sub(by.max(0)).min(under);
    let middle = i32::midpoint(bounds.min, bounds.max);
    Some(if lowest > highest {
        middle.min(under)
    } else if does.while_under.iter().any(|under| under.gauge == gauge) {
        highest
    } else {
        middle.clamp(lowest, highest)
    })
}
