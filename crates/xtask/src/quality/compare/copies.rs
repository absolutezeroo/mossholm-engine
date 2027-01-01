//! Runs of code that a change writes and that another function has already, word for word: a rule written again among
//! other lines, which two whole functions compared do not show.
//!
//! What is counted is how many functions have each [`RUN`] words in a row, before and after: code that moved, or that
//! was there as often, is no news. A list (names in a pattern, fields) has no `;`, and is no rule.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

use super::{Changed, Level, Named, Signal, TOLD_TWICE, View, written};
use crate::quality::scan::{Function, Word};

/// Words of code in a row, marks counted, from which the same ones are told. Of three rules that had been copied with
/// nothing to tell it, the shortest has 48.
const RUN: usize = 45;

/// What a function has in a row of another.
struct Run {
    /// Both by their places among the functions.
    new: usize,
    other: usize,
    /// Its words, in the first.
    words: Range<usize>,
}

/// Where each window is: the function, by its place among the others, and the word it starts at.
type Places = HashMap<u64, Vec<(usize, usize)>>;

/// One signal for each run that came, whatever the number of functions that have it.
pub(super) fn copied_runs(
    functions: &[Changed],
    before: &[Named<'_, Function>],
    after: &[Named<'_, Function>],
) -> Vec<Signal> {
    let written = written(functions);
    let fresh: Vec<(usize, &Named<'_, Function>)> = (after.iter().enumerate())
        .filter(|(_, named)| named.view == View::Shipped)
        .filter(|(_, named)| written.contains(&(named.file, named.of.first)))
        .collect();
    let wanted: HashSet<u64> = (fresh.iter())
        .flat_map(|(_, named)| windows(&named.of.words))
        .collect();
    if wanted.is_empty() {
        return Vec::new();
    }
    let (was, is) = (places(before, &wanted), places(after, &wanted));
    let count = |places: &Places, window: u64| places.get(&window).map_or(0, Vec::len);
    // Where each of two functions has what the other has too.
    let mut shared: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for &(new, named) in &fresh {
        for (at, window) in windows(&named.of.words).enumerate() {
            if count(&is, window) <= count(&was, window) {
                continue;
            }
            let here = is.get(&window).into_iter().flatten();
            let others: BTreeSet<usize> = here.map(|&(which, _)| which).collect();
            for other in others.into_iter().filter(|&other| other != new) {
                shared.entry((new, other)).or_default().push(at);
            }
        }
    }
    let mut runs: Vec<Run> = (shared.into_iter())
        .filter(|&((new, other), _)| {
            let (new, other) = (&after[new], &after[other]);
            !is_told_whole(new, other) && !is_inside(new, other) && !were_alike(before, new, other)
        })
        .filter_map(|((new, other), starts)| {
            let words = longest(&after[new].of.words, &starts)?;
            Some(Run { new, other, words })
        })
        .collect();
    // Stable: in the order of the functions when as long.
    runs.sort_by_key(|run| std::cmp::Reverse(run.words.len()));
    grouped(runs)
        .iter()
        .map(|(run, all)| told(run, all, after))
        .collect()
}

/// A number for each [`RUN`] words in a row of `words`, the same for the same words: each is worked out from the one
/// before, whatever their length.
fn windows(words: &[Word]) -> impl Iterator<Item = u64> {
    const BASE: u64 = 0x0100_0000_01b3;
    // What the first word of a window has come to count for when it leaves it.
    let first = (1..RUN).fold(1_u64, |power, _| power.wrapping_mul(BASE));
    let mut sum = 0_u64;
    words.iter().enumerate().filter_map(move |(at, word)| {
        if let Some(gone) = at.checked_sub(RUN).and_then(|gone| words.get(gone)) {
            sum = sum.wrapping_sub(gone.code.wrapping_mul(first));
        }
        sum = sum.wrapping_mul(BASE).wrapping_add(word.code);
        (at + 1 >= RUN).then_some(sum)
    })
}

/// Where the shipped `functions` have those of `wanted`.
fn places(functions: &[Named<'_, Function>], wanted: &HashSet<u64>) -> Places {
    let mut places = Places::new();
    for (which, named) in functions.iter().enumerate() {
        if named.view != View::Shipped {
            continue;
        }
        for (at, window) in windows(&named.of.words).enumerate() {
            if wanted.contains(&window) {
                places.entry(window).or_default().push((which, at));
            }
        }
    }
    places
}

/// Two whole functions that are the same have a signal of their own.
fn is_told_whole(one: &Named<'_, Function>, other: &Named<'_, Function>) -> bool {
    one.of.body == other.of.body && one.of.code.len() >= TOLD_TWICE
}

/// A function written in another is part of its text.
fn is_inside(one: &Named<'_, Function>, other: &Named<'_, Function>) -> bool {
    one.file == other.file && one.of.first <= other.of.last && other.of.first <= one.of.last
}

/// Whether the two had a run in common before, whose words alone changed in both.
fn were_alike(
    before: &[Named<'_, Function>],
    one: &Named<'_, Function>,
    other: &Named<'_, Function>,
) -> bool {
    let had = |id: &str| -> HashSet<u64> {
        (before.iter().filter(|named| named.id == id))
            .flat_map(|named| windows(&named.of.words))
            .collect()
    };
    !had(&one.id).is_disjoint(&had(&other.id))
}

/// The longest of the runs that the windows starting at `starts` make, among those with a `;`.
fn longest(words: &[Word], starts: &[usize]) -> Option<Range<usize>> {
    (starts.chunk_by(|a, b| a + 1 == *b))
        .filter_map(|run| Some(*run.first()?..*run.last()? + RUN))
        .filter(|run| (words.get(run.clone())).is_some_and(|run| run.iter().any(|word| word.ends)))
        .max_by_key(|run| (run.len(), std::cmp::Reverse(run.start)))
}

/// The longest run of each group of functions, with all of the group: one that ten of them have is told once.
fn grouped(runs: Vec<Run>) -> Vec<(Run, BTreeSet<usize>)> {
    let mut groups: Vec<(Run, BTreeSet<usize>)> = Vec::new();
    for run in runs {
        let both = [run.new, run.other];
        let known =
            (groups.iter_mut()).find(|(_, all)| both.iter().any(|function| all.contains(function)));
        match known {
            Some((_, all)) => all.extend(both),
            None => groups.push((run, both.into())),
        }
    }
    groups
}

fn told(run: &Run, all: &BTreeSet<usize>, after: &[Named<'_, Function>]) -> Signal {
    let (new, other) = (&after[run.new], &after[run.other]);
    let words = &new.of.words[run.words.clone()];
    let [first, last] = [words.first(), words.last()].map(|word| word.map_or(0, |word| word.line));
    let more = match all.len().saturating_sub(2) {
        0 => String::new(),
        1 => ", and so has 1 more function".to_owned(),
        more => format!(", and so have {more} more functions"),
    };
    Signal {
        kind: "copied run",
        level: Level::Review,
        of: new.id.clone(),
        at: format!("{}:{first}", new.file),
        what: format!(
            "`{}` has lines {first} to {last} of `{}` ({}:{}), {} words in a row{more}",
            new.id,
            other.id,
            other.file,
            other.of.first,
            words.len()
        ),
        sure: true,
    }
}

#[cfg(test)]
mod tests;
