use game_content::{
    gauges::{GaugeSource, load_gauges},
    pack::parse_manifest,
};
use proptest::prelude::*;

use super::*;

const BREATH: &str = "(max: 15, changes: [
    (each_s: -1, when: breathless),
    (each_s: 4, when: not(breathless)),
])";

fn gauges(files: &[(&str, &str)]) -> Gauges {
    let manifest = parse_manifest(r#"(id: "m", version: "0.1.0", api_version: 1)"#).unwrap();
    let source = GaugeSource {
        dir: "content/m",
        manifest: &manifest,
        files,
    };
    Gauges::new(&load_gauges(&[source]).unwrap())
}

const fn seconds(count: u64) -> u64 {
    count * TICK_HZ as u64
}

#[test]
fn a_gauge_goes_as_its_rules_say_and_stops_at_its_bounds() {
    let gauges = gauges(&[("breath.ron", BREATH)]);
    let mut held = gauges.held(100, |_| None);
    let under = Doing::default().with(Doing::BREATHLESS, true);
    assert!(gauges.step(&mut held, under, 100));
    let value = |held: &GaugesHeld, now| gauges.value(held, 0, now).unwrap();
    assert_eq!(value(&held, 100), 15_000);
    assert_eq!(value(&held, 100 + seconds(5)), 10_000);
    assert_eq!(value(&held, 100 + seconds(60)), 0);
    // Out of it, five seconds in.
    let out = 100 + seconds(5);
    assert!(gauges.step(&mut held, Doing::default(), out));
    assert_eq!(value(&held, out + seconds(1)), 14_000);
    assert_eq!(value(&held, out + seconds(9)), 15_000);
}

#[test]
fn nothing_is_worked_out_while_nothing_changes() {
    let gauges = gauges(&[("breath.ron", BREATH)]);
    let mut held = gauges.held(0, |_| None);
    let under = Doing::default().with(Doing::BREATHLESS, true);
    gauges.step(&mut held, under, 0);
    let before = held.clone();
    for now in 1..seconds(60) {
        assert!(!gauges.step(&mut held, under, now));
    }
    assert_eq!(held, before);
    assert_eq!(held.due, None);
}

#[test]
fn a_gauge_that_asks_about_another_changes_at_the_tick_it_gets_there() {
    // Food falls by 1 a second from 20; life comes back while there are 18 or more of it.
    let gauges = gauges(&[
        ("food.ron", "(max: 20, changes: [(each_s: -1)])"),
        (
            "life.ron",
            r#"(max: 20, start: 5, changes: [
                (each_s: 1, when: gauge(name: "m:food", at_least: 18)),
                (each_s: -2, when: gauge(name: "m:food", under: 1)),
            ])"#,
        ),
    ]);
    let mut held = gauges.held(0, |_| None);
    let mut changes = Vec::new();
    for now in 0..=seconds(25) {
        if gauges.step(&mut held, Doing::default(), now) {
            changes.push((now, held.flows()[1].rate()));
        }
    }
    // Just under 18, then just under 1.
    let expected = [(0, 1_000), (seconds(2) + 1, 0), (seconds(19) + 1, -2_000)];
    assert_eq!(changes, expected);
}

#[test]
fn what_is_added_or_set_stays_within_the_bounds_and_is_asked_about_at_once() {
    let gauges = gauges(&[("life.ron", "(max: 20)")]);
    let mut held = gauges.held(0, |_| Some(5_000));
    gauges.step(&mut held, Doing::default(), 0);
    assert_eq!(gauges.add(&mut held, 0, 3_000, 10), Some(8_000));
    assert_eq!(held.due, Some(10));
    assert_eq!(gauges.add(&mut held, 0, i32::MAX, 10), Some(20_000));
    assert_eq!(gauges.add(&mut held, 0, i32::MIN, 10), Some(0));
    assert_eq!(gauges.set(&mut held, 0, 7_000, 11), Some(7_000));
    assert_eq!(gauges.set(&mut held, 0, -1, 11), Some(0));
    assert_eq!(gauges.set(&mut held, 1, 1, 11), None);
    assert_eq!(gauges.add(&mut held, 1, 1, 11), None);
}

#[test]
fn what_was_saved_past_new_bounds_comes_back_within_them() {
    let gauges = gauges(&[
        ("a.ron", "(min: 1, max: 20)"),
        ("b.ron", "(max: 3, start: 2)"),
    ]);
    let saved = |number| (number == 0).then_some(90_000);
    let held = gauges.held(7, saved);
    assert_eq!(gauges.value(&held, 0, 7), Some(20_000));
    assert_eq!(gauges.value(&held, 1, 7), Some(2_000));
    let low = gauges.held(7, |_| Some(-5));
    assert_eq!(gauges.value(&low, 0, 7), Some(1_000));
}

#[test]
fn a_player_who_builds_freely_loses_nothing_unless_the_gauge_says_so() {
    let gauges = gauges(&[
        (
            "a.ron",
            "(max: 9, start: 5, changes: [(each_s: -1), (each_s: 2)])",
        ),
        (
            "b.ron",
            "(max: 9, start: 5, drains_free_builders: true, changes: [(each_s: -1)])",
        ),
    ]);
    let mut held = gauges.held(0, |_| None);
    let freely = Doing::default().with(Doing::BUILDS_FREELY, true);
    gauges.step(&mut held, freely, 0);
    let rates: Vec<i32> = held.flows().iter().map(Flow::rate).collect();
    assert_eq!(rates, [2_000, -1_000]);
}

#[test]
fn a_clock_behind_or_far_ahead_gives_a_value_within_the_bounds() {
    let bounds = GaugeBounds { min: 0, max: 1_000 };
    let flow = Flow::moving(500, i32::MAX, 100);
    assert_eq!(flow.value(0, bounds), 500);
    assert_eq!(flow.value(u64::MAX, bounds), 1_000);
    let down = Flow::moving(500, i32::MIN, 100);
    assert_eq!(down.value(u64::MAX, bounds), 0);
}

proptest! {
    /// Stepped at every tick or only when due, a player's gauges hold the same.
    #[test]
    fn stepping_only_when_due_changes_nothing(
        food in 0..=20_000_i32,
        life in 0..=20_000_i32,
        spent in 1..=5_000_i32,
        gained in 1..=5_000_i32,
        mark in 1..=19_i32,
        ticks in 1..2_000_u64,
    ) {
        let food_file = format!("(max: 20, changes: [(each_s: -{}.{:03})])", spent / 1000, spent % 1000);
        let life_file = format!(
            r#"(max: 20, changes: [
                (each_s: {}.{:03}, when: gauge(name: "m:food", at_least: {mark})),
                (each_s: -1, when: gauge(name: "m:food", under: {mark})),
            ])"#,
            gained / 1000,
            gained % 1000,
        );
        let gauges = gauges(&[("food.ron", &food_file), ("life.ron", &life_file)]);
        let saved = |number| Some(if number == 0 { food } else { life });
        let mut often = gauges.held(0, saved);
        let mut seldom = often.clone();
        for now in 0..ticks {
            // Forced to work everything out.
            often.due = Some(now);
            gauges.step(&mut often, Doing::default(), now);
            gauges.step(&mut seldom, Doing::default(), now);
            for number in 0..2 {
                prop_assert_eq!(
                    gauges.value(&often, number, now),
                    gauges.value(&seldom, number, now)
                );
            }
        }
    }
}
