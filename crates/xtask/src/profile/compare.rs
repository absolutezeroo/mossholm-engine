//! Two captures side by side (`cargo xtask profile --compare`), from the summaries written beside
//! them: a capture made by an older build is read as well, whatever it does not hold being left out.
//!
//! Two captures never last as long: what adds up (the time of a scope, of a system) is compared per
//! second of capture, the rest (a frame, a wait, a stage) as it is.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display, Formatter};

/// Rows of one table; those that changed the most.
const ROWS: usize = 25;
/// Below this share, a change is not worth a sign: two flights are never the same.
const NOISE: f64 = 0.05;

/// The rows of a table, by name: their figures, in the order of its columns. Times are in ns.
type Table = BTreeMap<String, Vec<f64>>;

/// What a summary says.
#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    seconds: f64,
    /// The lines before the first figure: the build, the settings.
    about: BTreeMap<String, String>,
    /// Loops: mean, p50, p95, p99, longest.
    loops: Table,
    /// Scopes, systems, passes, by title: count, total, mean, p50, p99, longest.
    scopes: BTreeMap<String, Table>,
    /// Threads, busy (percent), per s, ended, given up, queued, wait p50, wait p99.
    pools: Table,
    /// Stages of the journeys, as `journey: stage`: mean, p50, p99, longest.
    stages: Table,
    /// Threads, cores used, cores waited for.
    threads: Table,
}

/// The table the lines are in, and how many figures end each of its rows.
enum Within {
    Nothing,
    Loop(String),
    Scopes(String),
    Pools,
    Journey(String),
    Threads,
}

impl Summary {
    pub fn read(text: &str) -> Result<Self, String> {
        let mut summary = Self::default();
        let mut within = Within::Nothing;
        for line in text.lines() {
            if line.trim().is_empty() {
                within = Within::Nothing;
                continue;
            }
            if let Some(length) = line.strip_prefix("capture of ") {
                let seconds = figures(length, 1).and_then(|(_, of)| of.first().copied());
                summary.seconds = seconds.unwrap_or_default() / 1e9;
                continue;
            }
            if summary.seconds == 0.0 {
                if let Some((name, value)) = line.split_once(": ") {
                    summary.about.insert(name.to_owned(), value.to_owned());
                }
                continue;
            }
            if let Some(next) = header(line) {
                within = next;
                continue;
            }
            summary.read_row(&within, line);
        }
        if summary.seconds > 0.0 {
            Ok(summary)
        } else {
            Err("not the summary of a capture: no line `capture of ... s`".to_owned())
        }
    }

    fn read_row(&mut self, within: &Within, line: &str) {
        let (table, columns, before) = match within {
            Within::Nothing => return,
            Within::Loop(name) => {
                // `  mean 7.91 ms, p50 6.82 ms, ...`; the slowest turns below it are not compared.
                if line.starts_with("  mean ") {
                    let times = line.split(',').filter_map(|part| figures(part, 1));
                    let times = times.filter_map(|(_, of)| of.first().copied()).collect();
                    self.loops.insert(name.clone(), times);
                }
                return;
            }
            Within::Scopes(title) => (self.scopes.entry(title.clone()).or_default(), 6, None),
            Within::Pools => (&mut self.pools, 8, None),
            Within::Journey(name) => (&mut self.stages, 4, Some(name)),
            Within::Threads => (&mut self.threads, 3, None),
        };
        // A line that is no row (`ended as: ...`) has not as many figures at its end.
        if let Some((name, of)) = figures(line, columns) {
            let name = before.map_or_else(|| name.clone(), |journey| format!("{journey}: {name}"));
            table.insert(name, of);
        }
    }
}

/// The table that `line` begins, if it begins one.
fn header(line: &str) -> Option<Within> {
    if line.starts_with(' ') {
        return None;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    if words.ends_with(&["count", "total", "mean", "p50", "p99", "longest"]) {
        let title = words.get(..words.len() - 6)?.join(" ");
        return Some(Within::Scopes(title));
    }
    match words.as_slice() {
        ["pools", "threads", "busy", ..] => return Some(Within::Pools),
        ["threads", "count", ..] => return Some(Within::Threads),
        _ => {}
    }
    let (name, rest) = line.split_once(": ")?;
    let rest: Vec<&str> = rest.split_whitespace().collect();
    match rest.as_slice() {
        [_, "ended"] => Some(Within::Journey(name.to_owned())),
        [_, "in", _, "s"] => Some(Within::Loop(name.to_owned())),
        _ => None,
    }
}

/// The last `count` figures of `line` and what is before them: a name may hold spaces and numbers, so
/// a row is read from its end.
fn figures(line: &str, count: usize) -> Option<(String, Vec<f64>)> {
    let mut words: Vec<&str> = line.split_whitespace().collect();
    let mut figures = Vec::with_capacity(count);
    for _ in 0..count {
        let last = words.pop()?;
        let unit = match last {
            "µs" => Some(1e3),
            "ms" => Some(1e6),
            "s" => Some(1e9),
            _ => None,
        };
        let (number, unit) = match unit {
            Some(unit) => (words.pop()?, unit),
            None => (last.trim_end_matches('%'), 1.0),
        };
        figures.push(number.parse::<f64>().ok()? * unit);
    }
    figures.reverse();
    Some((words.join(" "), figures))
}

/// How a figure is written.
#[derive(Clone, Copy)]
enum Unit {
    Time,
    /// Time spent per second of capture.
    Load,
    Percent,
    Number,
}

impl Unit {
    fn text(self, value: f64) -> String {
        match self {
            Self::Time if value >= 1e10 => format!("{:.1} s", value / 1e9),
            Self::Time if value >= 1e6 => format!("{:.2} ms", value / 1e6),
            Self::Time => format!("{:.1} µs", value / 1e3),
            Self::Load => format!("{:.2} ms/s", value / 1e6),
            Self::Percent => format!("{value:.0}%"),
            Self::Number => format!("{value:.2}"),
        }
    }
}

/// One figure before and after.
struct Change {
    name: String,
    unit: Unit,
    before: Option<f64>,
    after: Option<f64>,
}

impl Change {
    fn size(&self) -> f64 {
        (self.after.unwrap_or_default() - self.before.unwrap_or_default()).abs()
    }
}

impl Display for Change {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let text = |value: Option<f64>| value.map_or("-".to_owned(), |of| self.unit.text(of));
        let change = match (self.before, self.after) {
            (Some(before), Some(after)) if before > 0.0 => {
                let share = after / before - 1.0;
                if share.abs() < NOISE {
                    "=".to_owned()
                } else {
                    format!("{:+.0}%", share * 100.0)
                }
            }
            _ => String::new(),
        };
        let (before, after) = (text(self.before), text(self.after));
        write!(f, "{:<58} {before:>13} {after:>13} {change:>8}", self.name)
    }
}

/// The figure `column` of each row of two tables, divided by `per` of its capture.
fn changes(
    [before, after]: [&Table; 2],
    column: usize,
    (label, unit): (&str, Unit),
    per: [f64; 2],
) -> Vec<Change> {
    let names: BTreeSet<&String> = before.keys().chain(after.keys()).collect();
    let figure = |table: &Table, name: &String, per: f64| {
        let row = table.get(name)?;
        row.get(column).map(|value| value / per)
    };
    names
        .into_iter()
        .map(|name| Change {
            name: format!("{name}{label}"),
            unit,
            before: figure(before, name, per[0]),
            after: figure(after, name, per[1]),
        })
        .collect()
}

fn write_table(f: &mut Formatter<'_>, title: &str, changes: &[Change]) -> fmt::Result {
    if changes.is_empty() {
        return Ok(());
    }
    writeln!(
        f,
        "\n{title:<58} {:>13} {:>13} {:>8}",
        "before", "after", "change"
    )?;
    for change in changes.iter().take(ROWS) {
        writeln!(f, "{change}")?;
    }
    if let Some(others) = changes.len().checked_sub(ROWS).filter(|&n| n > 0) {
        writeln!(f, "({others} others changed less)")?;
    }
    Ok(())
}

/// Two summaries, the one before and the one after.
pub struct Comparison<'a>(pub &'a Summary, pub &'a Summary);

impl<'a> Display for Comparison<'a> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let Self(before, after) = self;
        writeln!(
            f,
            "captures of {:.1} s and {:.1} s",
            before.seconds, after.seconds
        )?;
        let names: BTreeSet<&String> = before.about.keys().chain(after.about.keys()).collect();
        for name in names {
            let of = |summary: &Summary| summary.about.get(name).cloned();
            let (was, is) = (of(before), of(after));
            if was != is {
                let text = |of: Option<String>| of.unwrap_or_else(|| "not told".to_owned());
                let (was, is) = (text(was), text(is));
                writeln!(f, "NOT ALIKE, {name}: {was}, then {is}")?;
            }
        }

        let whole = [1.0, 1.0];
        let length = [before.seconds, after.seconds];
        let several = |tables: [&Table; 2], columns: &[(usize, &str, Unit)]| {
            let of = columns
                .iter()
                .map(|&(column, label, unit)| changes(tables, column, (label, unit), whole));
            // Row by row, not figure by figure.
            let mut of: Vec<Change> = of.flatten().collect();
            of.sort_by(|a, b| a.name.cmp(&b.name));
            of
        };
        // Never cut: few rows, and the answer to "is it better?".
        for (title, tables, columns) in [
            (
                "loops",
                [&before.loops, &after.loops],
                &[
                    (0, ", mean", Unit::Time),
                    (1, ", p50", Unit::Time),
                    (2, ", p95", Unit::Time),
                    (3, ", p99", Unit::Time),
                    (4, ", worst", Unit::Time),
                ][..],
            ),
            (
                "pools",
                [&before.pools, &after.pools],
                &[
                    (1, ", busy", Unit::Percent),
                    (2, ", done per s", Unit::Number),
                    (6, ", wait p50", Unit::Time),
                    (7, ", wait p99", Unit::Time),
                ],
            ),
        ] {
            let rows = several(tables, columns);
            for part in rows.chunks(ROWS) {
                write_table(f, title, part)?;
            }
        }

        let biggest = |mut changes: Vec<Change>| {
            changes.sort_by(|a, b| b.size().total_cmp(&a.size()));
            changes
        };
        let stages = [&before.stages, &after.stages];
        let mut waits = changes(stages, 1, (", p50", Unit::Time), whole);
        waits.extend(changes(stages, 2, (", p99", Unit::Time), whole));
        write_table(f, "stages of the journeys", &biggest(waits))?;

        let none = Table::new();
        let titles: BTreeSet<&String> = before.scopes.keys().chain(after.scopes.keys()).collect();
        for title in titles {
            let of = |summary: &'a Summary| summary.scopes.get(title);
            let tables = [of(before).unwrap_or(&none), of(after).unwrap_or(&none)];
            let per_second = changes(tables, 1, ("", Unit::Load), length);
            write_table(f, &format!("{title}, time per s"), &biggest(per_second))?;
            // What one costs says whether the work or its amount changed.
            let each = changes(tables, 2, ("", Unit::Time), whole);
            let both = |change: &Change| change.before.is_some() && change.after.is_some();
            let each = biggest(each.into_iter().filter(both).collect());
            write_table(f, &format!("{title}, mean of one"), &each)?;
        }

        let threads = [&before.threads, &after.threads];
        let cores = changes(threads, 1, ("", Unit::Number), whole);
        write_table(f, "threads, cores used", &biggest(cores))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the captures of 2026-12-25 are written: no systems, no passes.
    const OLD: &str = "\
build: optimised
view distance: 32
capture of 100.0 s

client frame: 13611 in 100.0 s
  mean 8.00 ms, p50 6.82 ms, p95 14.16 ms, p99 17.30 ms, longest 29.36 ms
   28.92 ms at 46.73 s: mesh.chunk 61.20 ms, light.batch 20.90 ms,

scopes (one may hold another)     count     total      mean       p50       p99   longest
mesh.chunk                        78159   177.5 s   2.27 ms   1.70 ms  13.89 ms  32.51 ms
light.batch                        2567    80.0 s  32.01 ms  19.92 ms    138 ms    889 ms
mesh.upload                       13611    370 ms     27 µs         0    180 µs   1.90 ms

pools                threads   busy    per s    ended given up    queued  wait p50  wait p99
chunk mesh                 6    28%      726    78159        0       4.4   4.33 ms  30.93 ms

chunk mesh: 114970 ended
  ended as: shown 78159, replaced 0,
  wanted for: arrival 104675, neighbour 0,
  stage (of the first ending)       mean       p50       p99   longest
  thread                         6.07 ms   4.33 ms  30.93 ms  67.11 ms
  from `turn` to the end        17.83 ms  14.94 ms  56.62 ms  98.57 ms

threads                count   cores used   waiting for a core
Compute Task Po            8         2.09                 0.17
";

    #[test]
    fn a_summary_is_read_by_its_tables() {
        let read = Summary::read(OLD).unwrap();
        assert_eq!(read.seconds, 100.0);
        assert_eq!(read.about["view distance"], "32");
        assert_eq!(read.loops["client frame"][0], 8e6);
        assert_eq!(read.loops["client frame"].len(), 5);
        let scopes = &read.scopes["scopes (one may hold another)"];
        assert_eq!(scopes["light.batch"][1], 80e9);
        assert_eq!(scopes["mesh.upload"][3], 0.0);
        assert_eq!(scopes.len(), 3);
        assert_eq!(read.pools["chunk mesh"][1], 28.0);
        assert_eq!(read.stages["chunk mesh: thread"][1], 4_330_000.0);
        assert!(
            read.stages
                .contains_key("chunk mesh: from `turn` to the end")
        );
        assert_eq!(read.stages.len(), 2);
        assert_eq!(read.threads["Compute Task Po"], [8.0, 2.09, 0.17]);
        assert!(Summary::read("something else").is_err());
    }

    /// Per second, not in all: the second capture is twice as long, for the same load.
    #[test]
    fn two_captures_are_compared_per_second() {
        let new = OLD
            .replace("capture of 100.0 s", "capture of 200.0 s")
            .replace("177.5 s", "355.0 s")
            .replace("mean 8.00 ms", "mean 4.00 ms")
            .replace("view distance: 32", "view distance: 16")
            + "\nsystems     count     total      mean       p50       p99   longest
client game_client::net::apply      2567    2.0 s  32.01 ms  19.92 ms    138 ms    889 ms
";
        let (old, new) = (Summary::read(OLD).unwrap(), Summary::read(&new).unwrap());
        let text = Comparison(&old, &new).to_string();
        let line = |begins: &str| {
            let found = text.lines().find(|line| line.starts_with(begins));
            let words = found.unwrap_or_else(|| panic!("no {begins} in\n{text}"));
            words.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        assert_eq!(
            line("NOT ALIKE"),
            "NOT ALIKE, view distance: 32, then 16",
            "{text}"
        );
        assert_eq!(
            line("client frame, mean"),
            "client frame, mean 8.00 ms 4.00 ms -50%"
        );
        assert_eq!(line("mesh.chunk"), "mesh.chunk 1775.00 ms/s 1775.00 ms/s =");
        assert_eq!(
            line("light.batch"),
            "light.batch 800.00 ms/s 400.00 ms/s -50%"
        );
        assert_eq!(
            line("client game_client"),
            "client game_client::net::apply - 10.00 ms/s",
            "what only one holds is told, without a change"
        );
    }
}
