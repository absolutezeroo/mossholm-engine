//! The hour shown: from the first one told on, without a jump, whatever is said and whenever.

use game_sim::{DayPart, NORMAL_RATE};

use super::*;

/// A day of 1,200 ticks and a night of 2,400, from 6 to 18 and back.
fn parts() -> DayParts {
    DayParts::try_from(vec![
        DayPart {
            from: 6_000,
            ticks: 1_200,
        },
        DayPart {
            from: 18_000,
            ticks: 2_400,
        },
    ])
    .unwrap()
}

/// Tick 100 at the clock's 5,000: `ticks` into day 3.
fn time(ticks: u32) -> DayTime {
    DayTime {
        tick: 100,
        clock: 5_000,
        day: 3,
        ticks,
        rate: NORMAL_RATE,
        running: true,
    }
}

const FRAME: f32 = 1.0 / 30.0;

/// The hour `tick` shows, a frame after the last.
fn at(sky: &mut SkyTime, tick: u32) -> Moment {
    sky.advance(Tick(tick), 0.0, FRAME, &HourSettings::default());
    sky.moment().unwrap()
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn the_first_hour_told_is_shown_at_once_and_goes_on_with_the_tick() {
    let mut sky = SkyTime::default();
    sky.advance(Tick(100), 0.0, FRAME, &HourSettings::default());
    assert_eq!(sky.moment(), None, "nothing is known");
    sky.tell(time(600), parts());
    // Told late: 20 ticks after it was true. A hundred ticks of the day are an hour.
    let moment = at(&mut sky, 120);
    assert!(close(moment.hour.into(), 12.2), "{moment:?}");
    assert!(close(moment.lived, 3.0 * 24.0 + 6.2), "{moment:?}");
    assert_eq!(moment.clock, 5_020);
    for tick in 121..1_000 {
        at(&mut sky, tick);
    }
    // 900 ticks on: 18:00 is past by 300 ticks of the night, 200 an hour.
    let moment = at(&mut sky, 1_000);
    assert!(close(moment.hour.into(), 19.5), "{moment:?}");
    // Between two ticks, between their hours.
    sky.advance(Tick(1_000), 0.5, FRAME, &HourSettings::default());
    assert!(close(sky.moment().unwrap().lived, moment.lived + 0.0025));
}

#[test]
fn a_night_skipped_is_seen_to_pass_and_ends_on_the_hour() {
    let mut sky = SkyTime::default();
    sky.tell(time(1_200), parts());
    let mut last = at(&mut sky, 100);
    assert!(close(last.hour.into(), 18.0));
    // The next day begins at once.
    let mut next = time(0);
    (next.tick, next.clock, next.day) = (101, 5_001, 4);
    sky.tell(next, parts());
    let mut most = 0.0_f64;
    for tick in 101..101 + 4 * 30 + 1 {
        let now = at(&mut sky, tick);
        assert!(now.lived >= last.lived, "never back: {last:?} {now:?}");
        most = most.max(now.lived - last.lived);
        last = now;
    }
    // 12 hours in 4 seconds: 4.5 a second at the fastest, over the 0.3 of the day itself.
    assert!(most < 4.9 / 30.0, "{most} hours in a frame");
    assert!(close(last.lived, 4.0 * 24.0 + 1.2), "{last:?}");
}

/// The tick jumps when lightyear synchronises again, or a frame takes seconds.
#[test]
fn a_tick_that_jumps_moves_the_sky_gently() {
    let mut sky = SkyTime::default();
    sky.tell(time(600), parts());
    let first = at(&mut sky, 100);
    for jump in [700, 90] {
        let before = sky.moment().unwrap();
        let now = at(&mut sky, jump);
        assert!(
            (now.lived - before.lived).abs() < 0.02,
            "{before:?} {now:?}"
        );
    }
    for _ in 0..200 {
        at(&mut sky, 90);
    }
    let rest = at(&mut sky, 90);
    assert!(close(rest.lived, first.lived), "{rest:?} {first:?}");
}

#[test]
fn a_clock_that_stands_still_stops_the_hour_and_starts_it_again() {
    let mut sky = SkyTime::default();
    sky.tell(
        DayTime {
            running: false,
            ..time(600)
        },
        parts(),
    );
    let still = at(&mut sky, 100);
    assert_eq!(at(&mut sky, 5_000), still);
    // Started again at the same clock, thousands of ticks later.
    sky.tell(
        DayTime {
            tick: 5_000,
            ..time(600)
        },
        parts(),
    );
    assert!(close(at(&mut sky, 5_000).lived, still.lived));
    assert!(at(&mut sky, 5_030).lived > still.lived);
}

/// The tick wraps after years: what is told just before is followed across.
#[test]
fn the_tick_may_wrap() {
    let mut sky = SkyTime::default();
    let mut told = time(600);
    told.tick = u32::MAX - 9;
    sky.tell(told, parts());
    assert_eq!(at(&mut sky, 10).clock, 5_020);
}

/// A server may say anything.
#[test]
fn nothing_told_fails() {
    for parts in [parts(), DayParts::default()] {
        for (clock, tick) in [(0, 50), (u64::MAX, 50), (u64::MAX, 150)] {
            let mut sky = SkyTime::default();
            sky.tell(
                DayTime {
                    tick,
                    clock,
                    day: u32::MAX,
                    ticks: u32::MAX,
                    rate: u32::MAX,
                    running: true,
                },
                parts.clone(),
            );
            for tick in [100, 101, 0, u32::MAX] {
                let hour = at(&mut sky, tick).hour;
                assert!((0.0..24.0).contains(&hour), "{hour}");
            }
        }
    }
}

/// `hour` hours after the first midnight, known and shown.
pub(in crate::skies) fn told(hour: f32) -> SkyTime {
    SkyTime {
        shown: Some(Moment {
            hour: hour % 24.0,
            lived: hour.into(),
            first: 0.0,
            clock: 0,
            between: 0.0,
        }),
        ..SkyTime::default()
    }
}
