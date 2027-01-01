//! Functions that grow over days written for the test.

use super::super::compare::compare;
use super::super::compare::tests::{function, module};
use super::*;

const FILE: &str = "crates/one/src/a.rs";

/// A function `f` of `lines` lines, `branches` of them an `if`.
fn of(lines: usize, branches: usize) -> String {
    let plain = function("f", "x", lines - branches);
    plain.replacen(
        "{\n",
        &format!("{{\n{}", "    if y {}\n".repeat(branches)),
        1,
    )
}

/// The days before, the last first, all the way to the seventh: the oldest text given stays from there on.
fn days(texts: &[String]) -> Vec<Day> {
    let text = |ago: u64| texts.get(ago as usize - 1).or(texts.last());
    (1..=DAYS)
        .map(|ago| Day {
            ago,
            files: (text(ago).into_iter())
                .map(|text| (FILE.to_owned(), scan(text)))
                .collect(),
        })
        .collect()
}

/// What is told of a change from `before` to `after`, `texts` being the days before it.
fn told(before: &str, after: &str, texts: &[String]) -> Comparison {
    let mut found = compare(&module(before), &module(after));
    tell(&mut found, &days(texts));
    found
}

fn signals(found: &Comparison) -> Vec<(Level, &str)> {
    (found.signals.iter())
        .map(|signal| (signal.level, signal.what.as_str()))
        .collect()
}

/// Each step is under what one change is told for.
#[test]
fn one_that_creeps_is_told() {
    let past = [of(260, 4), of(250, 3), of(240, 2)];
    let found = told(&of(265, 4), &of(271, 5), &past);
    let what = "`one::a::f` grew by 31 lines in 3 days: 240 -> 271, branches 2 -> 5";
    assert_eq!(signals(&found), [(Level::Review, what)]);
    assert!(found.unknown.is_empty(), "{:?}", found.unknown);
}

/// The first day would hide it: it was longer then.
#[test]
fn one_that_was_cut_grows_from_where_it_was_cut() {
    let past = [of(250, 0), of(238, 0), of(353, 0)];
    let found = told(&of(265, 0), &of(271, 0), &past);
    let what = "`one::a::f` grew by 33 lines in 2 days: 238 -> 271, branches 0 -> 0";
    assert_eq!(signals(&found), [(Level::Review, what)]);
}

/// A list that gets longer is no harder to read, until it is long.
#[test]
fn a_list_that_grows_is_only_said() {
    let found = told(&of(178, 1), &of(185, 1), &[of(140, 1)]);
    assert_eq!(signals(&found)[0].0, Level::Info);
    let found = told(&of(178, 1), &of(185, 2), &[of(140, 1)]);
    assert_eq!(signals(&found)[0].0, Level::Review);
}

#[test]
fn what_did_not_grow_enough_or_not_now_is_not_told() {
    let none = |before: usize, after: usize, past: usize| {
        let found = told(&of(before, 0), &of(after, 1), &[of(past, 0)]);
        let more = (found.signals.iter()).filter(|signal| signal.level > Level::Info);
        assert_eq!(more.count(), 0, "{:?}", found.signals);
    };
    none(265, 269, 240);
    // Long ago it grew; this change cuts some of it.
    none(300, 290, 240);
    // Too short to be followed.
    none(140, 149, 60);
}

/// Forty changes of a few lines are not forty questions: one for each thirty lines they bring.
#[test]
fn one_that_grows_at_each_change_is_asked_about_now_and_then() {
    let lengths: Vec<usize> = (0..=20).map(|n| 200 + 5 * n).collect();
    let asked = lengths.windows(2).filter(|step| {
        let found = told(&of(step[0], 0), &of(step[1], 0), &[of(150, 0)]);
        // The step past 200 lines is another question.
        step[0] > 200 && signals(&found)[0].0 == Level::Review
    });
    let asked: Vec<usize> = asked.map(|step| step[1]).collect();
    assert_eq!(asked, [210, 240, 270, 300]);
    // In between, what it came to is said all the same.
    let found = told(&of(215, 0), &of(220, 0), &[of(150, 0)]);
    let what = "`one::a::f` grew by 70 lines since the day before: 150 -> 220, branches 0 -> 0";
    assert_eq!(signals(&found), [(Level::Info, what)]);
}

/// One thing is told once, with its week after it.
#[test]
fn a_change_that_is_told_already_gets_its_week() {
    let found = told(&of(195, 0), &of(205, 0), &[of(160, 0)]);
    let what = "`one::a::f` goes past 200 lines: 195 -> 205, branches 0 -> 0; \
                `one::a::f` grew by 45 lines since the day before: 160 -> 205, branches 0 -> 0";
    assert_eq!(signals(&found), [(Level::Review, what)]);
}

/// Two of one name, or a file that was not there: the days that say something are enough.
#[test]
fn a_past_that_cannot_be_read_is_left_out() {
    let two = of(100, 0) + &of(100, 0);
    let found = told(&of(265, 0), &of(271, 0), &[two, of(241, 0)]);
    assert!(signals(&found)[0].1.contains("in 2 days: 241 -> 271"));
    let found = told(&of(160, 0), &of(165, 0), &[]);
    assert!(found.signals.is_empty(), "{:?}", found.signals);
}

#[test]
fn a_history_cut_short_is_said() {
    let mut found = compare(&module(&of(265, 0)), &module(&of(271, 0)));
    tell(&mut found, &days(&[of(240, 0)])[..2]);
    assert_eq!(signals(&found).len(), 1);
    assert_eq!(
        found.unknown,
        ["what grew in 7 days: git has 2 of them here"]
    );
}

#[test]
fn only_the_files_of_what_gets_longer_are_read() {
    let of_change = |before: usize, after: usize| {
        let found = compare(&module(&of(before, 0)), &module(&of(after, 0)));
        files(&found).len()
    };
    assert_eq!(of_change(160, 161), 1);
    assert_eq!(of_change(161, 160), 0);
    assert_eq!(of_change(20, 40), 0);
}
