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
        changes: &[],
    };
    Gauges::new(&load_gauges(&[source]).unwrap().gauges)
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
fn a_player_whose_mode_spares_it_loses_nothing_unless_the_gauge_says_so() {
    let gauges = gauges(&[
        (
            "a.ron",
            "(max: 9, start: 5, changes: [(each_s: -1), (each_s: 2)])",
        ),
        (
            "b.ron",
            "(max: 9, start: 5, in_every_mode: true, changes: [(each_s: -1)])",
        ),
    ]);
    let mut held = gauges.held(0, |_| None);
    gauges.step(&mut held, Doing::UNDRAINED, 0);
    let rates: Vec<i32> = held.flows().iter().map(Flow::rate).collect();
    assert_eq!(rates, [2_000, -1_000]);
}

/// The two are apart: a mode may spare its player the harm and not the hunger, or the other way round.
#[test]
fn what_harms_and_what_goes_down_by_itself_are_spared_apart() {
    let gauges = gauges(&[(
        "a.ron",
        r#"(max: 9, start: 5, changes: [(each_s: -1), (each_s: -2, harm: "m:cold")], gives: [
            (status: "m:wet", when: in_fluid),
        ])"#,
    )]);
    let both = Doing::UNHARMED.with(Doing::UNDRAINED, true);
    for (spared, rate, harmed, given) in [
        (Doing::default(), -3_000, true, true),
        (Doing::UNHARMED, -1_000, false, true),
        (Doing::UNDRAINED, -2_000, true, false),
        (both, 0, false, false),
    ] {
        let mut held = gauges.held(0, |_| None);
        gauges.step(&mut held, spared.with(Doing::IN_FLUID, true), 0);
        assert_eq!(held.flows()[0].rate(), rate, "{spared:?}");
        assert_eq!(gauges.drained_by(&held, 0), harmed.then_some("m:cold"));
        assert_eq!(gauges.given(&held).next(), Some(("m:wet", given)));
        assert_eq!(gauges.harm(&mut held, 0, 1, 0), harmed);
        // What is taken whoever the player is.
        assert!(gauges.take(&mut held, 0, 1, 0));
    }
}

/// A gauge says which statuses its player has, at the tick its value passes the mark and not before; none to
/// one whose mode spares it.
#[test]
fn a_gauge_gives_a_status_from_the_tick_it_passes_its_mark() {
    let gauges = gauges(&[(
        "a.ron",
        r#"(max: 9, start: 2, changes: [(each_s: -1, when: still)], gives: [
            (status: "m:low", when: gauge(name: "m:a", under: 1)),
            (status: "m:wet", when: in_fluid),
        ])"#,
    )]);
    let mut held = gauges.held(0, |_| None);
    let given = |held: &GaugesHeld| -> Vec<(String, bool)> {
        let given = gauges.given(held);
        given.map(|(name, has)| (name.to_owned(), has)).collect()
    };
    let is = |low, wet| vec![("m:low".to_owned(), low), ("m:wet".to_owned(), wet)];
    assert!(given(&held).is_empty(), "not worked out yet");
    // One a second from 2: at 1 after a second, just under it a tick later.
    let second = u64::from(TICK_HZ);
    for now in 0..=second + 1 {
        gauges.step(&mut held, Doing::STILL, now);
        assert_eq!(given(&held), is(now > second, false), "{now}");
    }
    gauges.step(&mut held, Doing::IN_FLUID, second + 2);
    assert_eq!(given(&held), is(true, true));
    gauges.set(&mut held, 0, 5_000, second + 3);
    gauges.step(&mut held, Doing::IN_FLUID, second + 3);
    assert_eq!(given(&held), is(false, true));
    let free = Doing::IN_FLUID.with(Doing::UNDRAINED, true);
    gauges.step(&mut held, free, second + 4);
    assert_eq!(given(&held), is(false, false));
}

/// With `until`, a status stays between what gives it and what ends it, and starts again only from what gives it.
#[test]
fn a_gauge_s_status_stays_until_what_ends_it() {
    let gauges = gauges(&[(
        "a.ron",
        r#"(max: 9, changes: [(each_s: 1, when: still)], gives: [
            (status: "m:low", when: gauge(name: "m:a", under: 2), until: gauge(name: "m:a", at_least: 4)),
        ])"#,
    )]);
    let has = |held: &GaugesHeld| gauges.given(held).any(|(_, has)| has);
    let mut held = gauges.held(0, |_| Some(3_000));
    gauges.step(&mut held, Doing::default(), 0);
    assert!(!has(&held), "between the two, it was never given");
    gauges.set(&mut held, 0, 1_000, 1);
    // Up from 1 to 4 in three seconds: the end is known in advance, as its start is.
    let end = 1 + seconds(3);
    for now in 1..=end {
        gauges.step(&mut held, Doing::STILL, now);
        assert_eq!(has(&held), now < end, "{now}");
    }
    gauges.set(&mut held, 0, 3_000, end + 1);
    gauges.step(&mut held, Doing::default(), end + 1);
    assert!(!has(&held), "over, it waits for what gives it");
    // One whose mode spares it, or who comes back from death, has it no more.
    let spared = Doing::default().with(Doing::UNDRAINED, true);
    for lose in [true, false] {
        gauges.set(&mut held, 0, 1_000, end + 2);
        gauges.step(&mut held, Doing::default(), end + 2);
        assert!(has(&held));
        if lose {
            gauges.step(&mut held, spared, end + 2);
        } else {
            gauges.come_back(&mut held, end + 2);
        }
        gauges.set(&mut held, 0, 3_000, end + 2);
        gauges.step(&mut held, Doing::default(), end + 2);
        assert!(!has(&held));
    }
}

/// What harms is told one by one, until the gauge has nothing left or is full in spite of it; what is no harm is not.
#[test]
fn what_drains_a_gauge_is_told_with_its_end() {
    let gauges = gauges(&[(
        "a.ron",
        r#"(max: 9, changes: [
            (each_s: -2, harm: "m:cold", when: still),
            (each_s: -1, harm: "m:thirst"),
            (each_s: -1, when: sprinting),
            (each_s: 4, when: swimming),
            (each_s: 1, when: in_fluid),
        ])"#,
    )]);
    let of = |value: i32, doing: Doing| {
        let mut held = gauges.held(0, |_| Some(value));
        gauges.step(&mut held, doing, 0);
        assert_eq!(held.worked_out(), Some(0));
        let drains = gauges.drains(&held, 0);
        let told = drains
            .iter()
            .map(|one| (one.harm.to_owned(), one.takes, one.until));
        told.collect::<Vec<_>>()
    };
    let thirst = |until| ("m:thirst".to_owned(), 1_000, until);
    let cold = ("m:cold".to_owned(), 2_000, Some(seconds(2)));
    assert_eq!(of(6_000, Doing::STILL), [cold, thirst(Some(seconds(2)))]);
    assert_eq!(of(6_000, Doing::SPRINTING), [thirst(Some(seconds(3)))]);
    assert_eq!(of(0, Doing::default()), [thirst(Some(0))]);
    // Healed by 3 in all, it is full in a second; healed as fast as it is harmed, never, but where it is.
    assert_eq!(of(6_000, Doing::SWIMMING), [thirst(Some(seconds(1)))]);
    assert_eq!(of(6_000, Doing::IN_FLUID), [thirst(None)]);
    assert_eq!(of(9_000, Doing::IN_FLUID), [thirst(Some(0))]);
}

/// Where nothing harms, what goes down by a harm stays; the rest goes on, a status's too.
#[test]
fn what_a_harm_takes_as_time_passes_waits_where_its_player_is_safe() {
    let gauges = gauges(&[
        (
            "a.ron",
            r#"(max: 9, start: 5, changes: [(each_s: -1, harm: "m:cold"), (each_s: 2)])"#,
        ),
        ("b.ron", "(max: 9, start: 5, changes: [(each_s: -1)])"),
    ]);
    let mut held = gauges.held(0, |_| None);
    let rates = |held: &GaugesHeld| -> Vec<i32> { held.flows().iter().map(Flow::rate).collect() };
    gauges.step(&mut held, Doing::default(), 0);
    assert_eq!(rates(&held), [1_000, -1_000]);
    gauges.step(&mut held, Doing::default().with(Doing::SAFE, true), 1);
    assert_eq!(rates(&held), [2_000, -1_000]);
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

const LIFE: &str = r#"(max: 20, at_min: die, changes: [
    (each_s: -2, harm: "m:drowning", when: breathless),
    (each_s: -1, harm: "m:thirst", when: in_fluid),
    (each_s: -5, when: walking),
])"#;

#[test]
fn a_gauge_that_kills_tells_when_it_is_empty_and_which_harm_emptied_it() {
    let gauges = gauges(&[
        ("breath.ron", "(max: 15, after_death: keep)"),
        ("life.ron", LIFE),
    ]);
    let mut held = gauges.held(0, |_| None);
    // An empty gauge that does not kill.
    gauges.set(&mut held, 0, 0, 0);
    assert!(!gauges.emptied(&held, 0));
    let under = Doing::default()
        .with(Doing::BREATHLESS, true)
        .with(Doing::IN_FLUID, true)
        .with(Doing::WALKING, true);
    gauges.step(&mut held, under, 0);
    let last = seconds(20) / 8;
    assert!(!gauges.emptied(&held, last - 1));
    assert!(gauges.emptied(&held, last));
    // Seen as it takes, and no more once there is nothing left.
    assert_eq!(gauges.drained_by(&held, last - 1), Some("m:drowning"));
    assert_eq!(gauges.drained_by(&held, last), None);
    // What takes the most and names a harm, not what takes the most.
    assert_eq!(gauges.killed_by(&held, last), Some("m:drowning"));

    // Dead, nothing goes any more.
    gauges.stop(&mut held, last);
    assert!(!gauges.step(&mut held, under, last + seconds(9)));
    assert_eq!(gauges.value(&held, 1, last + seconds(9)), Some(0));
    // Back, a gauge that is kept is what it was.
    gauges.set(&mut held, 0, 4_000, last);
    gauges.come_back(&mut held, last);
    assert!(!gauges.emptied(&held, last));
    assert_eq!(gauges.value(&held, 0, last), Some(4_000));
    assert_eq!(gauges.value(&held, 1, last), Some(20_000));
    assert!(gauges.step(&mut held, under, last), "its rates start again");
}

/// What a hit empties between two ticks is still empty at the next, however fast it heals: else one who
/// heals could not be killed.
#[test]
fn a_gauge_that_kills_and_goes_up_by_itself_stays_empty_until_it_is_looked_at() {
    let gauges = gauges(&[
        ("life.ron", "(max: 20, at_min: die, changes: [(each_s: 4)])"),
        ("breath.ron", "(max: 15, changes: [(each_s: 4)])"),
    ]);
    // By their names: the breath is the first.
    let (breath, life) = (0, 1);
    let mut held = gauges.held(0, |_| None);
    gauges.step(&mut held, Doing::default(), 0);
    let mut set = held.clone();
    assert!(gauges.take(&mut held, life, i32::MAX, 5));
    assert_eq!(gauges.set(&mut set, life, 0, 5), Some(0));
    for mut held in [held.clone(), set] {
        assert!(gauges.emptied(&held, 6));
        gauges.step(&mut held, Doing::default(), 6);
        assert!(gauges.emptied(&held, 6), "in the tick that finds it dead");
        // Left alive, it heals again.
        assert_eq!(gauges.value(&held, life, 6 + seconds(1)), Some(4_000));
    }
    // One that does not kill goes on.
    assert!(gauges.take(&mut held, breath, i32::MAX, 5));
    assert!(gauges.value(&held, breath, 6).unwrap() > 0);
}

#[test]
fn a_harm_takes_from_a_gauge_and_spares_whom_its_mode_does() {
    let gauges = gauges(&[
        ("breath.ron", "(max: 15, in_every_mode: true)"),
        ("life.ron", LIFE),
    ]);
    let mut held = gauges.held(0, |_| None);
    assert!(gauges.harm(&mut held, 1, 1_500, 0));
    assert_eq!(gauges.value(&held, 1, 0), Some(18_500));
    // Nothing heals by a harm, nor is there a gauge past the last.
    assert!(!gauges.harm(&mut held, 1, 0, 0));
    assert!(!gauges.harm(&mut held, 1, -1, 0));
    assert!(!gauges.harm(&mut held, 2, 1, 0));
    // Past the lowest value, the lowest value.
    let mut dead = held.clone();
    assert!(gauges.harm(&mut dead, 1, i32::MAX, 0));
    assert!(gauges.emptied(&dead, 0));
    assert_eq!(gauges.killed_by(&dead, 0), None, "no change of its own did");

    gauges.step(&mut held, Doing::UNHARMED, 0);
    assert!(!gauges.harm(&mut held, 1, 1_500, 0));
    assert!(gauges.harm(&mut held, 0, 1_500, 0));
}

/// What a status moves adds to a gauge's own changes, from the tick it is there to the one it goes, and
/// says what killed.
/// A pace is of what a gauge does by itself: neither of a harm among its rules nor of what a status does to it.
#[test]
fn a_gauge_has_a_pace_of_its_own() {
    let rules = r#"(max: 100, start: 50, changes: [(each_s: -2), (each_s: -1, harm: "m:thirst")])"#;
    let gauges = gauges(&[("life.ron", rules)]);
    let after = |paces: Vec<(usize, i32)>, moves: Vec<Move>| {
        let mut held = gauges.held(0, |_| None);
        let sway = Sway {
            paces,
            moves,
            ..Sway::default()
        };
        gauges.set_sway(&mut held, sway, 0);
        gauges.step(&mut held, Doing::default(), 0);
        gauges.value(&held, 0, seconds(10))
    };
    let rain = Move {
        gauge: 0,
        each_s: 1000,
        harm: None,
    };
    assert_eq!(after(vec![], vec![]), Some(20_000));
    assert_eq!(after(vec![(0, 1500)], vec![]), Some(10_000));
    assert_eq!(after(vec![(0, 500)], vec![rain]), Some(40_000));
    assert_eq!(
        after(vec![(1, 0)], vec![]),
        Some(20_000),
        "of another gauge"
    );
}

#[test]
fn a_status_moves_a_gauge_until_it_is_taken_away() {
    let life = "(max: 10, at_min: die, changes: [(each_s: 1)])";
    let gauges = gauges(&[("life.ron", life)]);
    let mut held = gauges.held(0, |_| None);
    let poison = Move {
        gauge: 0,
        each_s: -3_000,
        harm: Some("m:poison".into()),
    };
    let sway = |moves| Sway {
        moves,
        ..Sway::default()
    };
    gauges.set_sway(&mut held, sway(vec![poison.clone()]), 0);
    assert!(gauges.step(&mut held, Doing::default(), 0));
    assert_eq!(gauges.value(&held, 0, seconds(1)), Some(8_000));
    // One its mode spares: what gives still does, what takes does not.
    assert_eq!(gauges.drained_by(&held, seconds(1)), Some("m:poison"));
    assert!(gauges.step(&mut held, Doing::UNHARMED, seconds(1)));
    assert_eq!(gauges.drained_by(&held, seconds(1)), None, "it goes up");
    assert_eq!(gauges.value(&held, 0, seconds(2)), Some(9_000));
    assert!(gauges.step(&mut held, Doing::default(), seconds(2)));
    // The same again changes nothing.
    gauges.set_sway(&mut held, sway(vec![poison.clone()]), seconds(2));
    assert!(!gauges.step(&mut held, Doing::default(), seconds(2)));
    assert_eq!(gauges.killed_by(&held, seconds(60)), Some("m:poison"));
    // Half resisted, then whole: it takes that much less, and is no longer what kills.
    for (percent, after) in [(50, 6_500), (100, 8_000)] {
        let mut held = held.clone();
        let resists = vec![("m:poison".into(), percent)];
        let moves = vec![poison.clone()];
        gauges.set_sway(
            &mut held,
            Sway {
                moves,
                resists,
                ..Sway::default()
            },
            seconds(3),
        );
        assert!(gauges.step(&mut held, Doing::default(), seconds(3)));
        assert_eq!(gauges.value(&held, 0, seconds(4)), Some(after), "{percent}");
    }
    // One for a gauge there is not moves none.
    let nowhere = Move { gauge: 7, ..poison };
    gauges.set_sway(&mut held, sway(vec![nowhere]), seconds(3));
    assert!(gauges.step(&mut held, Doing::default(), seconds(3)));
    assert_eq!(gauges.value(&held, 0, seconds(4)), Some(8_000));
}

/// A gauge's own change that is a harm is resisted as any other.
#[test]
fn a_gauge_s_own_harm_is_resisted_too() {
    let life = r#"(max: 10, changes: [(each_s: -2, harm: "m:thirst"), (each_s: -1)])"#;
    let gauges = gauges(&[("life.ron", life)]);
    let mut held = gauges.held(0, |_| None);
    let resists = vec![("m:thirst".into(), 100)];
    let moves = Vec::new();
    gauges.set_sway(
        &mut held,
        Sway {
            moves,
            resists,
            ..Sway::default()
        },
        0,
    );
    assert!(gauges.step(&mut held, Doing::default(), 0));
    assert_eq!(gauges.value(&held, 0, seconds(1)), Some(9_000));
}

/// Who asks why a gauge goes as it does is told each thing that moves it, or would, and their sum is how
/// fast it goes.
#[test]
fn what_moves_a_gauge_is_told_one_by_one() {
    let gauges = gauges(&[("breath.ron", BREATH)]);
    let mut held = gauges.held(0, |_| None);
    let moves = vec![Move {
        gauge: 0,
        each_s: -2_000,
        harm: Some("m:poison".into()),
    }];
    let resists = vec![("m:poison".into(), 25)];
    gauges.set_sway(
        &mut held,
        Sway {
            moves,
            resists,
            ..Sway::default()
        },
        0,
    );
    let told = |held: &mut GaugesHeld, doing, now| {
        gauges.step(held, doing, now);
        let pulls = gauges.pulls(held, 0, now);
        let comes: i32 = pulls.iter().map(|pull| pull.comes).sum();
        assert_eq!(comes, held.flows()[0].rate());
        let each = pulls.iter();
        each.map(|pull| (pull.by, pull.comes, pull.stopped))
            .collect::<Vec<_>>()
    };
    let (breathes, status) = (PulledBy::Change(1), PulledBy::Move(0));
    let waits = (PulledBy::Change(0), 0, Some(Stopped::When));
    assert_eq!(
        told(&mut held, Doing::default(), 0),
        [waits, (breathes, 4_000, None), (status, -1_500, None)]
    );
    assert_eq!(
        told(&mut held, Doing::SAFE, 1),
        [
            waits,
            (breathes, 4_000, None),
            (status, 0, Some(Stopped::Safe))
        ]
    );
    assert_eq!(
        told(&mut held, Doing::UNHARMED, 2),
        [
            waits,
            (breathes, 4_000, None),
            (status, 0, Some(Stopped::Mode))
        ]
    );
    assert!(gauges.pulls(&held, 9, 2).is_empty());
}

/// A sway that moves the highest value of the first gauge by so much, all of `raises` together.
fn raised(raises: &[i32]) -> Sway {
    Sway {
        raises: raises.iter().map(|by| (0, *by)).collect(),
        ..Sway::default()
    }
}

/// What is over a highest value that comes down is lost, and none comes back as it goes up again; a gauge
/// that shares stays as full as it was.
#[test]
fn a_highest_value_that_moves_leaves_what_the_gauge_says() {
    let stays = gauges(&[("life.ron", "(max: 20)")]);
    let shares = gauges(&[("life.ron", "(max: 20, when_max_moves: share)")]);
    for (gauges, up, down) in [(&stays, 10_000, 10_000), (&shares, 20_000, 10_000)] {
        let mut held = gauges.held(0, |_| Some(10_000));
        gauges.step(&mut held, Doing::default(), 0);
        assert!(gauges.set_sway(&mut held, raised(&[15_000, 5_000]), 1));
        assert_eq!(held.bounds(0).unwrap().max, 40_000);
        assert_eq!(gauges.value(&held, 0, 1), Some(up));
        assert!(
            !gauges.set_sway(&mut held, raised(&[20_000]), 1),
            "the same bound"
        );
        assert!(gauges.set_sway(&mut held, Sway::default(), 2));
        assert_eq!(gauges.value(&held, 0, 2), Some(down));
    }
    for (gauges, down) in [(&stays, 20_000), (&shares, 15_000)] {
        let mut held = gauges.held(0, |_| None);
        gauges.step(&mut held, Doing::default(), 0);
        gauges.set_sway(&mut held, raised(&[20_000]), 1);
        assert_eq!(gauges.set(&mut held, 0, 30_000, 1), Some(30_000));
        assert_eq!(gauges.add(&mut held, 0, 90_000, 1), Some(40_000));
        gauges.set(&mut held, 0, 30_000, 1);
        gauges.set_sway(&mut held, Sway::default(), 2);
        assert_eq!(gauges.value(&held, 0, 2), Some(down));
    }
}

/// What a gauge would have held past its highest value was never had: it does not come as that value goes up.
#[test]
fn a_gauge_that_goes_up_does_not_catch_up_past_its_bound() {
    let gauges = gauges(&[("life.ron", "(max: 10, changes: [(each_s: 1)])")]);
    let mut held = gauges.held(0, |_| Some(9_000));
    gauges.step(&mut held, Doing::default(), 0);
    assert_eq!(gauges.value(&held, 0, seconds(60)), Some(10_000));
    gauges.set_sway(&mut held, raised(&[10_000]), seconds(60));
    assert_eq!(gauges.value(&held, 0, seconds(60)), Some(10_000));
    gauges.step(&mut held, Doing::default(), seconds(60));
    assert_eq!(gauges.value(&held, 0, seconds(63)), Some(13_000));
    assert_eq!(gauges.value(&held, 0, seconds(600)), Some(20_000));
}

/// A highest value goes as low as one over the lowest and as far as any may, whatever is added up, and
/// lowering it kills nobody, however little was left.
#[test]
fn a_highest_value_stays_over_the_lowest_and_kills_nobody() {
    for shares in ["stay", "share"] {
        let life = format!("(min: 1, max: 20, at_min: die, when_max_moves: {shares})");
        let small = "(max: 0.5)";
        let gauges = gauges(&[("a.ron", &life), ("b.ron", small)]);
        let mut held = gauges.held(0, |_| None);
        gauges.step(&mut held, Doing::default(), 0);
        gauges.set(&mut held, 0, 1_001, 0);
        let mut sway = raised(&[i32::MIN, i32::MIN]);
        sway.raises.extend([(1, -400), (7, 1)]);
        assert!(gauges.set_sway(&mut held, sway, 0));
        assert_eq!(held.bounds(0).unwrap().max, 2_000);
        assert_eq!(held.bounds(1).unwrap().max, 500, "its own room is less");
        assert!(!gauges.emptied(&held, 0), "{shares}");
        gauges.set_sway(&mut held, raised(&[i32::MAX, i32::MAX]), 0);
        assert_eq!(held.bounds(0).unwrap().max, MAX_GAUGE_VALUE);
        assert!(!gauges.emptied(&held, 0), "{shares}");
    }
}

/// What was saved over the bounds of the file is kept when what moved them came back too, and cut when it did
/// not; what is as full as it was then is not shared again.
#[test]
fn a_player_comes_back_with_what_it_had_under_a_raised_bound() {
    for shares in ["stay", "share"] {
        let life = format!("(max: 20, when_max_moves: {shares})");
        let gauges = gauges(&[("life.ron", &life)]);
        let mut held = gauges.held(5, |_| Some(35_000));
        assert_eq!(gauges.value(&held, 0, 5), Some(20_000));
        let mut alone = held.clone();
        gauges.set_sway(&mut held, raised(&[20_000]), 5);
        gauges.step(&mut held, Doing::default(), 6);
        assert_eq!(gauges.value(&held, 0, 6), Some(35_000), "{shares}");
        gauges.step(&mut alone, Doing::default(), 6);
        gauges.set_sway(&mut alone, raised(&[20_000]), 7);
        let after = if shares == "stay" { 20_000 } else { 40_000 };
        assert_eq!(gauges.value(&alone, 0, 7), Some(after), "{shares}");
    }
}

/// Coming back from death, a player has what a new one has, never more than it now may.
#[test]
fn a_death_starts_again_within_what_the_bounds_are_now() {
    let gauges = gauges(&[("life.ron", "(max: 20, at_min: die)")]);
    let mut held = gauges.held(0, |_| None);
    gauges.step(&mut held, Doing::default(), 0);
    gauges.set(&mut held, 0, 0, 1);
    gauges.stop(&mut held, 1);
    gauges.set_sway(&mut held, raised(&[-8_000]), 1);
    assert!(gauges.emptied(&held, 1), "still dead");
    gauges.come_back(&mut held, 2);
    assert_eq!(gauges.value(&held, 0, 2), Some(12_000));
    let told: Vec<_> = gauges.told(&held, 2).collect();
    assert_eq!(told, [(0, 12_000, 0, 12_000)]);
}

#[test]
fn one_who_is_full_is_under_no_mark() {
    assert!(is_under(15_999, 20_000, 16_000));
    assert!(!is_under(16_000, 20_000, 16_000), "its bound came down");
    assert!(is_under(19_999, 20_000, 24_000));
    assert!(
        !is_under(20_000, 20_000, 24_000),
        "the mark stays the file's"
    );
}
