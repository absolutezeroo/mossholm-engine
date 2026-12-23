//! A process looked at whenever, however often and however late is where its stages say, and what
//! changes its speed takes nothing from what it has made.

use proptest::prelude::*;

use super::*;

/// Three ticks, in milliseconds.
const THREE_TICKS_MS: u64 = 100;

fn record(progress: u64, speed: u16) -> ProcessRecord {
    ProcessRecord {
        anchor: 1_000,
        progress,
        speed,
        seed: 7,
    }
}

/// `process` begun at 1000, at each of these ticks after.
fn seen(process: &Process, ticks: &[u64]) -> Vec<Reached> {
    let begun = process.begin(0, 1_000, FULL_SPEED, 7);
    let at = |&after: &u64| process.reached(&begun, 1_000 + after);
    ticks.iter().map(at).collect()
}

#[test]
fn splitmix64_is_the_reference_one() {
    // First output of the reference generator seeded with 0 (state += golden gamma).
    assert_eq!(splitmix64(0), 0xE220_A839_7B1D_CDAF);
}

/// The last stage of one that stops does not end, one that restarts is in the first again, and one
/// that leaves is over.
#[test]
fn a_process_goes_through_its_stages() {
    use Reached::{Over, Stage};
    let lasts = [THREE_TICKS_MS, 2 * THREE_TICKS_MS];
    let stops = Process::new(&lasts, 0, ProcessEnd::Stops);
    assert_eq!(
        seen(&stops, &[0, 2, 3, 8, 9, 1 << 40]),
        [Stage(0), Stage(0), Stage(1), Stage(1), Stage(2), Stage(2)]
    );
    let restarts = Process::new(&lasts, 0, ProcessEnd::Restarts);
    assert_eq!(
        seen(&restarts, &[0, 3, 8, 9, 11, 12, 9 * 1_000 + 3]),
        [
            Stage(0),
            Stage(1),
            Stage(1),
            Stage(0),
            Stage(0),
            Stage(1),
            Stage(1)
        ]
    );
    let leaves = Process::new(&lasts, 0, ProcessEnd::Leaves);
    assert_eq!(seen(&leaves, &[3, 8, 9]), [Stage(1), Stage(1), Over]);
    // Never shorter than written, nor than a tick.
    let short = Process::new(&[1, 34], 0, ProcessEnd::Stops);
    assert_eq!(seen(&short, &[0, 1, 2, 3]), [0, 1, 1, 2].map(Stage));
}

/// One that waits stands still, and nothing of it is due; one slowed down makes its part exactly.
#[test]
fn a_process_goes_at_its_speed() {
    let process = Process::new(&[10 * THREE_TICKS_MS], 0, ProcessEnd::Stops);
    let waiting = record(5, 0);
    assert_eq!(process.next(&waiting, 5_000), None);
    assert_eq!(waiting.progress_at(u64::MAX), 5);
    // A third of its speed, or as near: 30 ticks of progress take 91.
    let slow = record(0, 341);
    assert_eq!(process.next(&slow, 1_000), Some(1_091));
    assert_eq!(process.reached(&slow, 1_090), Reached::Stage(0));
    assert_eq!(process.reached(&slow, 1_091), Reached::Stage(1));
    assert_eq!(process.next(&slow, 1_091), None);
}

#[test]
fn what_is_around_makes_a_speed() {
    assert_eq!(speed_of([]), FULL_SPEED);
    assert_eq!(speed_of([200]), 2 * FULL_SPEED);
    assert_eq!(speed_of([200, 50]), FULL_SPEED);
    assert_eq!(speed_of([1; 8]), 1, "never still");
    assert_eq!(speed_of([1_000; 8]), u16::MAX);
    // Whatever the order: neither bound is met on the way.
    for percents in [[1_000, 1_000, 1], [1, 1_000, 1_000], [1_000, 1, 1_000]] {
        assert_eq!(speed_of(percents), FULL_SPEED, "{percents:?}");
    }
    assert_eq!(speed_of([1, 1, 1_000, 1_000]), 10);
    // Nothing that a pack may not write breaks it.
    assert_eq!(speed_of([u16::MAX; 40]), u16::MAX);
    assert_eq!(speed_of([0; 40]), 1);
}

/// One that leaves is over at the first tick that says so, whenever it is asked and whatever its
/// speed was; one that does not, or that waits, never is.
#[test]
fn a_process_is_over_at_one_tick() {
    let lasts = [THREE_TICKS_MS, 2 * THREE_TICKS_MS];
    let leaves = Process::new(&lasts, 0, ProcessEnd::Leaves);
    let begun = leaves.begin(0, 1_000, FULL_SPEED, 7);
    assert_eq!(leaves.over(&begun), Some(1_009));
    assert_eq!(leaves.over(&begun.at_speed(512, 1_005)), Some(1_013));
    assert_eq!(leaves.over(&begun.at_speed(0, 1_005)), None);
    // Past its end when its speed was last looked at: then, as near as is known.
    assert_eq!(leaves.over(&begun.at_speed(0, 1_020)), Some(1_020));
    for end in [ProcessEnd::Stops, ProcessEnd::Restarts] {
        assert_eq!(Process::new(&lasts, 0, end).over(&begun), None);
    }
    assert!(leaves.ends_stage(1) && !leaves.ends_stage(2));
}

/// A stage is drawn from where its block is, when it began and which world it is in, and from
/// nothing else.
#[test]
fn a_seed_is_of_one_block_begun_once() {
    let at = BlockPos::new(-3, 64, 900);
    let seed = process_seed(42, at, 10_000);
    assert_eq!(seed, process_seed(42, at, 10_000));
    let others = [
        process_seed(43, at, 10_000),
        process_seed(42, at, 10_001),
        process_seed(42, BlockPos::new(-3, 900, 64), 10_000),
        process_seed(42, BlockPos::new(64, -3, 900), 10_000),
        process_seed(42, BlockPos::new(3, 64, 900), 10_000),
    ];
    assert!(others.iter().all(|&other| other != seed), "{others:x?}");
}

/// What a clock that went back, or a record made up, does: nothing.
#[test]
fn a_time_to_come_is_nothing_yet() {
    let process = Process::new(&[THREE_TICKS_MS], 0, ProcessEnd::Stops);
    let ahead = ProcessRecord {
        anchor: 9_000,
        ..record(0, FULL_SPEED)
    };
    assert_eq!(ahead.progress_at(1_000), 0);
    assert_eq!(process.reached(&ahead, 1_000), Reached::Stage(0));
    // It is of now as soon as its speed is looked at.
    let now = ahead.at_speed(FULL_SPEED, 1_000);
    assert_eq!((now.anchor, now.progress), (1_000, 0));
    // The largest numbers a file could hold break nothing.
    let huge = ProcessRecord {
        anchor: 0,
        progress: u64::MAX,
        speed: u16::MAX,
        seed: u64::MAX,
    };
    for end in [ProcessEnd::Stops, ProcessEnd::Restarts, ProcessEnd::Leaves] {
        let process = Process::new(&[u64::MAX; 4], 50, end);
        let _ = process.reached(&huge, u64::MAX);
        let _ = process.next(&huge, u64::MAX);
        let _ = process.begin(usize::MAX, u64::MAX, u16::MAX, u64::MAX);
        let _ = process.over(&huge);
        let _ = huge.without(u64::MAX).at_speed(1, u64::MAX);
    }
}

fn an_end() -> impl Strategy<Value = ProcessEnd> {
    prop_oneof![
        Just(ProcessEnd::Stops),
        Just(ProcessEnd::Restarts),
        Just(ProcessEnd::Leaves),
    ]
}

prop_compose! {
    /// A process of a few stages of up to a hundred ticks.
    fn a_process()(
        lasts in prop::collection::vec(1_u64..3_334, 1..6),
        jitter in 0_u8..=50,
        end in an_end(),
    ) -> Process {
        Process::new(&lasts, jitter, end)
    }
}

proptest! {
    /// Each stage lasts what is written, give or take its part, the same each time it is asked.
    #[test]
    fn a_stage_lasts_as_long_as_it_may(
        lasts in prop::collection::vec(1_u64..100_000, 1..64),
        jitter in 0_u8..=50,
        seed: u64,
    ) {
        let process = Process::new(&lasts, jitter, ProcessEnd::Stops);
        let ends: Vec<u64> = process.ends(seed).collect();
        prop_assert_eq!(&ends, &process.ends(seed).collect::<Vec<_>>());
        let mut before = 0;
        for (&ticks, &end) in process.lasts.iter().zip(&ends) {
            let (whole, part) = (ticks * 1_024, u64::from(jitter));
            let lasted = end - before;
            prop_assert!(lasted >= whole * (100 - part) / 100, "{lasted} of {whole}");
            prop_assert!(lasted <= whole * (100 + part) / 100, "{lasted} of {whole}");
            before = end;
        }
    }

    /// Looked at every tick or once: the stages follow each other, each change comes at the tick
    /// `next` says, and nothing changes in between.
    #[test]
    fn what_comes_next_comes_when_it_is_said(
        process in a_process(),
        speed in 1_u16..4_096,
        seed: u64,
    ) {
        let record = process.begin(0, 500, speed, seed);
        let mut due = process.next(&record, 500);
        let mut at = process.reached(&record, 500);
        prop_assert_eq!(at, Reached::Stage(0));
        for now in 501..1_500 {
            let reached = process.reached(&record, now);
            if due == Some(now) {
                // One of a single stage restarts where it was.
                prop_assert!(reached != at || process.end == ProcessEnd::Restarts);
                due = process.next(&record, now);
            } else {
                prop_assert_eq!(reached, at, "{}", now);
            }
            if reached == Reached::Over && at != Reached::Over {
                prop_assert_eq!(process.over(&record), Some(now));
            }
            prop_assert!(due.is_none_or(|due| due > now));
            if process.end != ProcessEnd::Restarts {
                let order = |reached| match reached {
                    Reached::Stage(stage) => stage,
                    Reached::Over => usize::MAX,
                };
                prop_assert!(order(reached) >= order(at));
            }
            at = reached;
        }
    }

    /// However a time is cut, and whatever speeds it is cut at, what is made of it adds up: a
    /// change of speed keeps the progress, and one to the same speed changes nothing at all.
    #[test]
    fn a_change_of_speed_keeps_what_is_made(
        process in a_process(),
        cuts in prop::collection::vec((0_u64..200, 0_u16..4_096), 0..12),
        speed in 0_u16..4_096,
        seed: u64,
    ) {
        let whole = process.begin(0, 500, speed, seed);
        let (mut same, mut other) = (whole, whole);
        let (mut now, mut made) = (500, 0);
        for (ticks, next) in cuts {
            made += ticks * u64::from(other.speed);
            now += ticks;
            same = same.at_speed(speed, now);
            other = other.at_speed(next, now);
            prop_assert_eq!(other.progress_at(now), made);
        }
        for after in [now, now + 1, now + 77, now + 10_000] {
            prop_assert_eq!(same.progress_at(after), whole.progress_at(after));
            prop_assert_eq!(process.reached(&same, after), process.reached(&whole, after));
            prop_assert_eq!(process.next(&same, after), process.next(&whole, after));
        }
    }

    /// Begun at a stage, it is in it, from its beginning; time taken out is as if it never was.
    #[test]
    fn a_process_begins_at_any_stage(
        process in a_process(),
        stage in 0_usize..6,
        skipped in 0_u64..10_000,
        after in 0_u64..10_000,
        seed: u64,
    ) {
        let stage = stage.min(process.lasts.len() - 1);
        let record = process.begin(stage, 500, FULL_SPEED, seed);
        prop_assert_eq!(process.reached(&record, 500), Reached::Stage(stage));
        if stage > 0 {
            let before = ProcessRecord { progress: record.progress - 1, ..record };
            prop_assert_eq!(process.reached(&before, 500), Reached::Stage(stage - 1));
        }
        let later = record.without(skipped);
        prop_assert_eq!(
            process.reached(&later, 500 + skipped + after),
            process.reached(&record, 500 + after)
        );
    }
}
