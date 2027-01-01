//! How much the functions that a change makes longer have grown in the last days. A change that adds ten lines is no
//! news; the third of them in a week is. Git remembers what each was: nothing is kept in a file, which every branch
//! would write and somebody would one day write again to silence it.

use std::collections::{BTreeMap, BTreeSet};

use super::compare::{Changed, Comparison, GROWS_BY, LONG_FUNCTION, Level, Measured, Signal, View};
use super::scan::{Scan, scan};
use crate::{Result, output};

/// How far back it looks, one commit a day.
pub const DAYS: u64 = 7;
/// Lines from which a function is followed: under that, thirty more are an ordinary week.
const WATCHED: usize = 150;
const SECONDS_A_DAY: u64 = 86_400;

/// Some files as they were, so many days before the commit the change is compared from.
pub struct Day {
    pub ago: u64,
    pub files: BTreeMap<String, Scan>,
}

/// The files whose past is to be read.
pub fn files(comparison: &Comparison) -> BTreeSet<&str> {
    (comparison.functions.iter())
        .filter_map(longer)
        .map(|(was, _)| was.file.as_str())
        .collect()
}

/// A shipped function that the change makes longer, before and after, if it is long enough to be followed.
fn longer(changed: &Changed) -> Option<(&Measured, &Measured)> {
    let (was, now) = (changed.before.as_ref()?, changed.after.as_ref()?);
    let followed = now.view == View::Shipped && now.lines >= WATCHED;
    (followed && now.lines > was.lines && !changed.same_code).then_some((was, now))
}

/// `files` on each of the days before the commit `from`; fewer days when the history git has is shorter.
pub fn read(from: &str, files: &BTreeSet<&str>) -> Result<Vec<Day>> {
    let time = output("git", &["show", "--no-patch", "--format=%ct", from])?;
    let time: u64 = (time.trim().parse())
        .map_err(|_| format!("the date of {from} is no number: {}", time.trim()))?;
    let mut days = Vec::new();
    for ago in 1..=DAYS {
        let until = format!("--min-age={}", time.saturating_sub(ago * SECONDS_A_DAY));
        // The line of the branch itself: what was merged later was not there yet.
        let commit = output(
            "git",
            &["rev-list", "--max-count=1", "--first-parent", &until, from],
        )?;
        let commit = commit.trim();
        if commit.is_empty() {
            break;
        }
        days.push(Day {
            ago,
            files: files_at(commit, files)?,
        });
    }
    Ok(days)
}

fn files_at(commit: &str, files: &BTreeSet<&str>) -> Result<BTreeMap<String, Scan>> {
    // Without a path it would list them all.
    if files.is_empty() {
        return Ok(BTreeMap::new());
    }
    let mut args = vec!["ls-tree", "-z", "--name-only", "--full-tree", commit, "--"];
    args.extend(files);
    let listed = output("git", &args)?;
    (listed.split('\0').filter(|path| !path.is_empty()))
        .map(|path| {
            let text = output("git", &["show", &format!("{commit}:{path}")])?;
            Ok((path.to_owned(), scan(&text)))
        })
        .collect()
}

/// Puts in `comparison` what grew over `days`. One is known by its file and its name, as they were before the change:
/// its past stops where it had others.
pub fn tell(comparison: &mut Comparison, days: &[Day]) {
    let mut told = Vec::new();
    for changed in &comparison.functions {
        let Some((was, now)) = longer(changed) else {
            continue;
        };
        let before = (days.iter()).filter_map(|day| {
            let (lines, branches) = at(day.files.get(&was.file)?, &was.within)?;
            Some((lines, day.ago, branches))
        });
        // The shortest, not the first: one that was cut in between grows from there. The latest of those.
        let shortest = before.chain([(was.lines, 0, was.branches)]).min();
        let Some((lines, ago, branches)) = shortest.filter(|(l, ..)| now.lines >= l + GROWS_BY)
        else {
            continue;
        };
        // Asked about once every so many lines, whatever the number of changes that bring them: one that grows all
        // week would be told of at each.
        let steps = now.lines / GROWS_BY > was.lines / GROWS_BY;
        let is_long = now.lines > LONG_FUNCTION;
        let level = if steps && (is_long || now.branches > branches) {
            Level::Review
        } else if steps || is_long {
            Level::Info
        } else {
            continue;
        };
        let since = match ago {
            0 => "in this change".to_owned(),
            1 => "since the day before".to_owned(),
            days => format!("in {days} days"),
        };
        let what = format!(
            "`{}` grew by {} lines {since}: {lines} -> {}, branches {branches} -> {}",
            now.id,
            now.lines - lines,
            now.lines,
            now.branches,
        );
        told.push(Signal {
            kind: "long function",
            level,
            of: now.id.clone(),
            at: format!("{}:{}", now.file, now.line),
            what,
            sure: changed.known != super::compare::Known::Likely,
        });
    }
    for signal in told {
        let known = (comparison.signals.iter_mut())
            .find(|known| (known.kind, &known.of) == (signal.kind, &signal.of));
        match known {
            // Told for what this change does: its week is said after it.
            Some(known) if known.level > Level::Info => {
                known.what.push_str("; ");
                known.what.push_str(&signal.what);
            }
            Some(known) => *known = signal,
            None => comparison.signals.push(signal),
        }
    }
    if (days.len() as u64) < DAYS {
        comparison.unknown.push(format!(
            "what grew in {DAYS} days: git has {} of them here",
            days.len()
        ));
    }
}

/// The lines and the branches of the function `within` a file, if it is the only one of that name.
fn at(scan: &Scan, within: &str) -> Option<(usize, usize)> {
    let mut of_name = (scan.functions.iter()).filter(|function| function.within() == within);
    let only = of_name.next()?;
    (of_name.next().is_none()).then(|| (only.lines(), only.branches))
}

#[cfg(test)]
mod tests;
