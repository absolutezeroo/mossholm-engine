//! A capture as a page of text: what a terminal or an agent reads first, before any query. Tables
//! are short and sorted by what costs most; a figure that would need another tool to be believed
//! (events lost, no system times) is said so.

use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};

use crate::record::{Event, Kind, Work};
use crate::{Capture, HistogramSnapshot, Measure};

/// Slowest turns of a loop looked into, and scopes named in each.
const SLOWEST: usize = 5;
const NAMED: usize = 10;
/// Systems named, those that took the most time.
const SYSTEMS: usize = 40;

/// A duration in ns, in the unit that suits it.
struct Time(u64);

impl Display for Time {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let ns = self.0 as f64;
        let text = match self.0 {
            0 => "0".to_owned(),
            1..10_000 => format!("{:.1} µs", ns / 1e3),
            10_000..1_000_000 => format!("{:.0} µs", ns / 1e3),
            1_000_000..100_000_000 => format!("{:.2} ms", ns / 1e6),
            100_000_000..10_000_000_000 => format!("{:.0} ms", ns / 1e6),
            _ => format!("{:.1} s", ns / 1e9),
        };
        f.pad(&text)
    }
}

impl Capture {
    /// The page: each loop and its slowest turns, the scopes, the pools, the journeys, the
    /// system's times of the threads.
    #[must_use]
    pub fn report(&self) -> String {
        self.to_string()
    }

    /// The turns of `measure` still held, the slowest first.
    fn slowest(&self, measure: &'static Measure) -> Vec<(u64, u64)> {
        let mut turns: Vec<(u64, u64)> = self
            .spans()
            .filter(|&(of, ..)| std::ptr::eq(of, measure.work()))
            .map(|(_, from, to)| (from, to))
            .collect();
        turns.sort_by_key(|(from, to)| std::cmp::Reverse(to - from));
        turns.truncate(SLOWEST);
        turns
    }

    /// Every scope held: its work, its beginning, its end.
    fn spans(&self) -> impl Iterator<Item = (&'static Work, u64, u64)> {
        self.threads
            .iter()
            .flat_map(|thread| &thread.events)
            .filter_map(|event| match *event {
                Event::Span {
                    work,
                    started,
                    duration,
                    ..
                } => Some((work, started, started + duration)),
                Event::Count { .. } => None,
            })
    }

    /// The scopes that ran between `from` and `to`, every thread together, the longest first.
    fn during(&self, from: u64, to: u64) -> Vec<(&'static str, u64)> {
        let mut names: BTreeMap<&'static str, u64> = BTreeMap::new();
        for (work, began, ended) in self.spans() {
            let shared = ended.min(to).saturating_sub(began.max(from));
            if work.kind != Kind::Turn && shared > 0 {
                *names.entry(work.name).or_default() += shared;
            }
        }
        let mut names: Vec<(&str, u64)> = names.into_iter().collect();
        names.sort_by_key(|&(_, time)| std::cmp::Reverse(time));
        names.truncate(NAMED);
        names
    }

    fn write_loops(&self, f: &mut Formatter<'_>) -> fmt::Result {
        for (measure, times) in &self.measures {
            if !measure.is_turn() {
                continue;
            }
            writeln!(
                f,
                "\n{}: {} in {:.1} s",
                measure.name(),
                times.count(),
                self.seconds()
            )?;
            writeln!(
                f,
                "  mean {}, p50 {}, p95 {}, p99 {}, longest {}",
                Time(times.mean()),
                Time(times.percentile(50.0)),
                Time(times.percentile(95.0)),
                Time(times.percentile(99.0)),
                Time(times.percentile(100.0)),
            )?;
            for (from, to) in self.slowest(measure) {
                let after = from.saturating_sub(self.started) as f64 / 1e9;
                write!(f, "  {:>9} at {after:.2} s:", Time(to - from))?;
                for (name, time) in self.during(from, to) {
                    write!(f, " {name} {},", Time(time))?;
                }
                writeln!(f)?;
            }
        }
        Ok(())
    }

    /// The measures of `kind`, the `most` that took the most time, under `title`.
    fn write_scopes(
        &self,
        f: &mut Formatter<'_>,
        kind: Kind,
        title: &str,
        most: usize,
    ) -> fmt::Result {
        let mut scopes: Vec<&(&'static Measure, HistogramSnapshot)> = self
            .measures
            .iter()
            .filter(|(measure, _)| measure.kind() == kind)
            .collect();
        if scopes.is_empty() {
            return Ok(());
        }
        scopes.sort_by_key(|(_, times)| std::cmp::Reverse(times.total()));
        writeln!(
            f,
            "\n{title:<29} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}",
            "count", "total", "mean", "p50", "p99", "longest"
        )?;
        let others = scopes.split_off(most.min(scopes.len()));
        for (measure, times) in scopes {
            writeln!(
                f,
                "{:<29} {:>9} {:>9} {:>9} {:>9} {:>9} {:>9}",
                measure.name(),
                times.count(),
                Time(times.total()),
                Time(times.mean()),
                Time(times.percentile(50.0)),
                Time(times.percentile(99.0)),
                Time(times.percentile(100.0)),
            )?;
        }
        if !others.is_empty() {
            let total = others.iter().map(|(_, times)| times.total()).sum();
            writeln!(f, "({} others: {})", others.len(), Time(total))?;
        }
        Ok(())
    }

    fn write_pools(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.pools.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "\n{:<20} {:>7} {:>6} {:>8} {:>8} {:>8} {:>9} {:>9} {:>9}",
            "pools",
            "threads",
            "busy",
            "per s",
            "ended",
            "given up",
            "queued",
            "wait p50",
            "wait p99"
        )?;
        for pool in &self.pools {
            writeln!(
                f,
                "{:<20} {:>7} {:>5.0}% {:>8.0} {:>8} {:>8} {:>9.1} {:>9} {:>9}",
                pool.name,
                pool.threads,
                pool.busy_share() * 100.0,
                pool.finished as f64 / self.seconds().max(f64::EPSILON),
                pool.finished,
                pool.given_up,
                pool.mean_queued(),
                Time(pool.wait.percentile(50.0)),
                Time(pool.wait.percentile(99.0)),
            )?;
        }
        Ok(())
    }

    fn write_journeys(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let list = |f: &mut Formatter<'_>, title: &str, counts: Vec<(&str, u64)>| {
            write!(f, "  {title}:")?;
            for (name, count) in counts {
                write!(f, " {name} {count},")?;
            }
            writeln!(f)
        };
        for journey in &self.journeys {
            writeln!(f, "\n{}: {} ended", journey.journey.name(), journey.count())?;
            list(f, "ended as", journey.endings())?;
            list(f, "wanted for", journey.reasons())?;
            writeln!(
                f,
                "  {:<28} {:>9} {:>9} {:>9} {:>9}",
                "stage (of the first ending)", "mean", "p50", "p99", "longest"
            )?;
            let stages = journey.journey.stages().iter().copied().zip(&journey.times);
            let first = journey.journey.first_drawn();
            let whole = match journey.journey.stages().get(first) {
                Some(stage) if first > 0 => format!("from `{stage}` to the end"),
                _ => "whole".to_owned(),
            };
            for (name, times) in stages.chain([(whole.as_str(), &journey.whole)]) {
                writeln!(
                    f,
                    "  {name:<28} {:>9} {:>9} {:>9} {:>9}",
                    Time(times.mean()),
                    Time(times.percentile(50.0)),
                    Time(times.percentile(99.0)),
                    Time(times.percentile(100.0)),
                )?;
            }
        }
        Ok(())
    }

    fn write_threads(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if self.cpu.is_empty() {
            return writeln!(f, "\nthreads: the system gives no time per thread here");
        }
        writeln!(
            f,
            "\n{:<20} {:>7} {:>12} {:>20}",
            "threads", "count", "cores used", "waiting for a core"
        )?;
        let length = self.nanos().max(1) as f64;
        for group in &self.cpu {
            // A thread that did nothing says nothing.
            if group.on_cpu as f64 / length < 0.005 {
                continue;
            }
            writeln!(
                f,
                "{:<20} {:>7} {:>12.2} {:>20.2}",
                group.name,
                group.threads,
                group.on_cpu as f64 / length,
                group.ready as f64 / length,
            )?;
        }
        Ok(())
    }
}

impl Display for Capture {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        writeln!(f, "capture of {:.1} s", self.seconds())?;
        if self.lost() > 0 {
            writeln!(
                f,
                "the timeline lost its {} oldest events (the limit per thread); the figures below \
                 are whole, but for what the slowest turns were made of",
                self.lost()
            )?;
        }
        self.write_loops(f)?;
        self.write_scopes(f, Kind::Scope, "scopes (one may hold another)", usize::MAX)?;
        self.write_scopes(f, Kind::System, "systems", SYSTEMS)?;
        self.write_scopes(f, Kind::Pass, "graphics card, by pass", usize::MAX)?;
        self.write_pools(f)?;
        self.write_journeys(f)?;
        self.write_threads(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThreadTime;
    use crate::capture::empty;
    use crate::record::ThreadEvents;
    use crate::{Histogram, Journey, MAX_STAGES, Pool, PoolSnapshot, Trip};

    static FRAME: Measure = Measure::turn_of("frames", "report frame");
    static MESH: Measure = Measure::new("report.mesh");
    static TRIPS: Journey = Journey::new(
        "report.trip",
        &["wait", "work"],
        &["new"],
        &["used", "lost"],
    );
    static POOL: Pool = Pool::new("report pool");

    fn durations(of: &[u64]) -> HistogramSnapshot {
        let histogram = Histogram::new();
        for &nanos in of {
            histogram.record(nanos);
        }
        histogram.snapshot()
    }

    #[test]
    fn times_are_in_the_unit_that_suits_them() {
        let text = |nanos| Time(nanos).to_string();
        assert_eq!(
            [0, 1_500, 250_000, 2_340_000, 340_000_000, 61_000_000_000].map(text),
            ["0", "1.5 µs", "250 µs", "2.34 ms", "340 ms", "61.0 s"]
        );
        assert_eq!(format!("[{:>8}]", Time(1_500)), "[  1.5 µs]", "padded");
    }

    #[test]
    fn the_page_tells_what_the_slowest_turn_was_made_of() {
        crate::set_on(true);
        let span = |measure: &'static Measure, started, duration| Event::Span {
            work: measure.work(),
            started,
            duration,
            item: None,
        };
        let mut moments = [0; MAX_STAGES + 1];
        (moments[0], moments[1], moments[2]) = (1, 1_000_001, 3_000_001);
        TRIPS.ended(Trip {
            item: [0; 3],
            reason: 0,
            ending: 0,
            moments,
        });
        let capture = Capture {
            ended: 2_000_000_000,
            threads: vec![ThreadEvents {
                name: "main".to_owned(),
                events: vec![
                    span(&FRAME, 0, 5_000_000),
                    // Half of it in the slow turn.
                    span(&MESH, 4_000_000, 2_000_000),
                    span(&FRAME, 5_000_000, 40_000_000),
                ],
                lost: 7,
            }],
            measures: vec![
                (&FRAME, durations(&[5_000_000, 40_000_000])),
                (&MESH, durations(&[2_000_000])),
                (
                    Measure::of_system("client report::system"),
                    durations(&[3_000_000]),
                ),
                (Measure::of_pass("report pass"), durations(&[4_000_000])),
            ],
            pools: vec![PoolSnapshot {
                threads: 2,
                busy: 3_000_000_000,
                waited: 1_000_000_000,
                at: 2_000_000_000,
                finished: 100,
                given_up: 4,
                ..POOL.snapshot()
            }],
            journeys: vec![TRIPS.snapshot()],
            cpu: vec![ThreadTime {
                name: "worker".to_owned(),
                threads: 2,
                on_cpu: 1_000_000_000,
                ready: 500_000_000,
            }],
            ..empty()
        };
        let page = capture.report();
        let line = |start: &str| {
            page.lines()
                .find(|line| line.trim_start().starts_with(start))
                .unwrap_or_else(|| panic!("no line `{start}` in:\n{page}"))
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        assert!(line("the timeline lost its 7").contains("whole"));
        assert_eq!(line("report frame:"), "report frame: 2 in 2.0 s");
        assert_eq!(line("40.00 ms"), "40.00 ms at 0.01 s: report.mesh 1.00 ms,");
        assert!(line("report.mesh").starts_with("report.mesh 1 "));
        assert!(line("client report::system").starts_with("client report::system 1 3.00 ms"));
        assert!(line("report pass").starts_with("report pass 1 4.00 ms"));
        assert!(line("report pool").starts_with("report pool 2 75% 50 100 4 0.5"));
        assert_eq!(line("ended as"), "ended as: used 1, lost 0,");
        assert!(line("wait ").starts_with("wait 1.00 ms"));
        assert_eq!(line("worker"), "worker 2 0.50 0.25");
    }
}
