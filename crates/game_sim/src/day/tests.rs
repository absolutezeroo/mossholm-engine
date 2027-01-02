//! The hour goes on without a jump: across the parts, midnight and the days, a change of rate and a
//! new length of day; and nothing asked of it at any clock fails.

use proptest::prelude::*;

use super::*;

/// A thousandth of an hour, in hours' units.
const fn at(thousandths: u32) -> u32 {
    thousandths * HOURS_PER_THOUSANDTH
}

fn parts(list: &[(u16, u32)]) -> DayParts {
    let list: Vec<DayPart> = list
        .iter()
        .map(|&(from, ticks)| DayPart { from, ticks })
        .collect();
    DayParts::try_from(list).unwrap()
}

/// Dawn at 5:00, day at 7:30, dusk at 17:00, night at 19:30: 180, 900, 180 and 540 seconds.
fn four() -> DayParts {
    parts(&[
        (5_000, 5_400),
        (7_500, 27_000),
        (17_000, 5_400),
        (19_500, 16_200),
    ])
}

fn anchor(parts: DayParts) -> DayAnchor {
    DayAnchor::first_day(parts, at(7_500), 1_000)
}

/// Any day a pack may write.
fn any_parts() -> impl Strategy<Value = DayParts> {
    let part = (0_u16..24_000, 1..=MAX_PART_TICKS);
    proptest::collection::btree_map(part.0, part.1, 1..=MAX_DAY_PARTS).prop_map(|list| {
        let list: Vec<(u16, u32)> = list.into_iter().collect();
        parts(&list)
    })
}

/// Every hour a pack may write, at any clock.
#[test]
fn an_hour_that_stands_still_is_the_one_written() {
    for hour in [0, 1, 7_501, 12_000, 23_999] {
        let still = DayAnchor::still(at(hour));
        for clock in [0, 1_000, u64::MAX] {
            assert_eq!(still.hour(clock), at(hour));
            assert_eq!(still.moment(clock).day, 0);
        }
    }
}

/// Each part spreads its hours over its own time, midnight is an hour like another, and the number
/// of the day goes up with its first part.
#[test]
fn the_hours_pass_as_the_parts_say() {
    let day = four();
    assert_eq!(day.ticks(), 54_000);
    for (ticks, hour, part) in [
        (0, 5_000, 0),
        (2_700, 6_250, 0),
        (5_400, 7_500, 1),
        (5_400 + 13_500, 12_250, 1),
        (32_400, 17_000, 2),
        (37_800, 19_500, 3),
        // The night's 9.5 hours last 16,200 ticks: midnight is 4.5 of them in.
        (37_800 + 16_200 * 9 / 19 + 1, 0, 3),
    ] {
        let found = day.hour(ticks);
        // To the thousandth the pack writes.
        assert_eq!(found / HOURS_PER_THOUSANDTH, hour, "{ticks}");
        assert_eq!(day.part_at(ticks), Some(part), "{ticks}");
    }
    let sky = anchor(four());
    let days = |clock: u64| sky.moment(clock).day;
    // From 7:30 to 5:00.
    let left = 54_000 - 5_400;
    assert_eq!((days(1_000), days(1_000 + left - 1)), (0, 0));
    assert_eq!(days(1_000 + left), 1);
    assert_eq!(sky.hour(1_000 + left), at(5_000));
    assert_eq!(days(1_000 + left + 54_000), 2);
}

/// A sky without parts is at noon for ever, whatever is asked of it.
#[test]
fn a_sky_without_parts_stays_at_noon() {
    let sky = anchor(DayParts::default());
    for sky in [
        sky.clone(),
        sky.forward_to(5_000, at(3_000)),
        sky.at_rate(5_000, MAX_RATE),
    ] {
        assert_eq!(sky.hour(u64::MAX), 12 * HOUR);
        assert_eq!(sky.moment(u64::MAX), DayMoment::default());
        assert_eq!(sky.hours_lived(u64::MAX), 0);
    }
    assert_eq!(DayParts::default().part_at(3), None);
}

/// An hour is always reached forwards: later today, else tomorrow. Asked again at once, it is
/// already that hour and no day is lost.
#[test]
fn an_hour_is_set_forwards() {
    let sky = anchor(four());
    let evening = sky.forward_to(1_000, at(18_000));
    assert_eq!(evening.moment(1_000).day, 0);
    assert_eq!(evening.hour(1_000), at(18_000));
    assert_eq!(evening.forward_to(1_000, at(18_000)), evening);
    let morning = evening.forward_to(1_000, at(7_500));
    assert_eq!(morning.moment(1_000).day, 1);
    assert_eq!(morning.hour(1_000), at(7_500));
    // The hour the day begins at is the next day's.
    let dawn = evening.forward_to(1_000, at(5_000));
    assert_eq!(dawn.moment(1_000), DayMoment { day: 1, ticks: 0 });
}

/// At rate 0 the hour stands still, and goes on from there.
#[test]
fn the_hour_stands_still_and_goes_on() {
    let sky = anchor(four());
    let still = sky.at_rate(2_000, 0);
    assert_eq!(still.hour(2_000), sky.hour(2_000));
    assert_eq!(still.moment(u64::MAX), still.moment(2_000));
    let again = still.at_rate(1 << 40, NORMAL_RATE);
    assert_eq!(again.moment((1 << 40) + 500), sky.moment(2_500));
}

#[test]
fn a_list_that_is_no_day_is_refused() {
    let refused = |list: &[(u16, u32)]| {
        let list: Vec<DayPart> = list
            .iter()
            .map(|&(from, ticks)| DayPart { from, ticks })
            .collect();
        DayParts::try_from(list).unwrap_err()
    };
    assert_eq!(refused(&[(24_000, 1)]), DayPartsError::Hour(0));
    assert_eq!(refused(&[(5, 1), (5, 1)]), DayPartsError::Order(1));
    assert_eq!(refused(&[(5, 1), (4, 1)]), DayPartsError::Order(1));
    assert_eq!(refused(&[(5, 0)]), DayPartsError::Length(0));
    assert_eq!(
        refused(&[(5, MAX_PART_TICKS + 1)]),
        DayPartsError::Length(0)
    );
    let nine: Vec<(u16, u32)> = (0..9).map(|from| (from, 1)).collect();
    assert_eq!(refused(&nine), DayPartsError::TooMany(9));
}

proptest! {
    /// A tick later is never an earlier hour, and never farther than the fastest part goes in a
    /// tick: across parts, midnight and the end of the day.
    #[test]
    fn the_hour_never_jumps(parts in any_parts(), ticks in any::<u32>()) {
        let whole = parts.ticks();
        let ticks = ticks % whole;
        let fastest = parts.spans().map(|(_, hours, lasts)| hours.div_ceil(lasts)).max().unwrap();
        let (now, next) = (parts.hours_since(ticks), parts.hours_since(ticks + 1));
        prop_assert!(now < DAY_HOURS);
        prop_assert!(now <= next && next - now <= fastest, "{now} then {next}, {fastest} a tick");
        prop_assert_eq!(parts.hours_since(whole), DAY_HOURS);
    }

    /// What `ticks_at` says is the first tick that late in the day.
    #[test]
    fn an_hour_is_found_at_its_first_tick(parts in any_parts(), hour in 0..DAY_HOURS) {
        let ticks = parts.ticks_at(hour);
        let since = (hour + DAY_HOURS - parts.first()) % DAY_HOURS;
        prop_assert!(ticks <= parts.ticks());
        prop_assert!(parts.hours_since(ticks) >= since);
        if let Some(before) = ticks.checked_sub(1) {
            prop_assert!(parts.hours_since(before) < since);
        }
    }

    /// Whatever is asked of an anchor, at any clock, it answers, and the day never goes back.
    #[test]
    fn an_anchor_answers_at_any_clock(
        parts in any_parts(),
        (clock, day, ticks, rate) in any::<(u64, u32, u32, u32)>(),
        (first, second) in any::<(u64, u64)>(),
    ) {
        let sky = DayAnchor { clock, day, ticks, rate, parts };
        let (early, late) = (first.min(second), first.max(second));
        prop_assert!(sky.moment(early) <= sky.moment(late));
        prop_assert!(sky.hour(late) < DAY_HOURS);
        prop_assert!(sky.forward_to(late, first as u32).moment(late) >= sky.moment(late));
        prop_assert!(sky.at_rate(late, rate).rate <= MAX_RATE);
        let _ = sky.hours_lived(late);
    }

    /// A change of rate, and a day of another length, leave the hour where it was; the hour of the
    /// new day is late by its own tick at most.
    #[test]
    fn a_new_rate_or_a_new_day_moves_no_hour(
        parts in any_parts(),
        other in any_parts(),
        (after, rate) in (0_u64..1 << 40, 0..=MAX_RATE),
    ) {
        let sky = DayAnchor::first_day(parts, 9 * HOUR, 1_000).at_rate(1_000, rate);
        let clock = 1_000 + after;
        prop_assert_eq!(sky.at_rate(clock, NORMAL_RATE).moment(clock), sky.moment(clock));
        let changed = sky.with_parts(clock, other.clone(), 0);
        let (before, found) = (sky.hour(clock), changed.hour(clock));
        let fastest = other.spans().map(|(_, hours, lasts)| hours.div_ceil(lasts)).max().unwrap();
        let late = (found + DAY_HOURS - before) % DAY_HOURS;
        prop_assert!(late <= fastest, "{before} then {found}");
        let days = changed.moment(clock).day - sky.moment(clock).day;
        prop_assert!(days == 0 || (days == 1 && changed.moment(clock).ticks == 0));
    }

    /// The parts read back are those written, and a list that is no day is not read.
    #[test]
    fn a_saved_anchor_reads_back(parts in any_parts(), clock in any::<u64>()) {
        let list: Vec<DayPart> = parts.clone().into();
        prop_assert_eq!(DayParts::try_from(list), Ok(parts.clone()));
        let sky = DayAnchor::first_day(parts, 0, clock);
        prop_assert_eq!(sky.moment(clock).day, 0);
    }
}
