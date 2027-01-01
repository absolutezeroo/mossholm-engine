//! When the fidgets of a creature come, and how they are seen.

use super::super::clips::Skeleton;
use super::*;

const FRAME: f32 = 1.0 / 60.0;

fn fidget(every: Between, moving: bool) -> PlayedFidget {
    PlayedFidget {
        clip: Clip::still(&Skeleton::default()),
        fade: 0.0,
        every,
        moving,
    }
}

/// The seconds at which each of `all` starts, in `seconds`, for the creature `own` that is `free` all the while.
fn starts(own: u8, all: &[PlayedFidget], seconds: f32, free: bool) -> Vec<Vec<f32>> {
    let mut fidgets = Fidgets::of(own, all);
    let mut found = vec![Vec::new(); all.len()];
    for frame in 0..(seconds / FRAME) as u32 {
        let before = fidgets.turns.clone();
        fidgets.advance(FRAME, free, all);
        for (at, (was, is)) in before.iter().zip(&fidgets.turns).enumerate() {
            if matches!((was, is), (Turn::Waits(_), Turn::Plays(..))) {
                found[at].push(frame as f32 * FRAME);
            }
        }
    }
    found
}

/// Each wait is drawn between the two it may be, and they are not all the same.
#[test]
fn a_fidget_comes_at_times_of_its_own() {
    let all = [fidget(Between::new(2.0, 6.0), true)];
    let length = all[0].clip.length();
    let times = &starts(7, &all, 600.0, true)[0];
    assert!(times.len() > 90, "{}", times.len());
    let waits: Vec<f32> = times
        .windows(2)
        .map(|two| two[1] - two[0] - length)
        .collect();
    let (least, most) = waits
        .iter()
        .fold((f32::MAX, f32::MIN), |(least, most), &wait| {
            (least.min(wait), most.max(wait))
        });
    assert!(least > 1.9 && least < 2.5, "{least}");
    assert!(most < 6.2 && most > 5.5, "{most}");
}

/// Of a group that is seen at once, hardly two start in the same quarter of a second, the first time nor later.
#[test]
fn a_group_is_never_in_step() {
    let all = [fidget(Between::new(4.0, 20.0), true)];
    let group: Vec<Vec<f32>> = (0..12)
        .map(|own| starts(own * 5, &all, 120.0, true).remove(0))
        .collect();
    for turn in 0..4 {
        let mut times: Vec<f32> = group.iter().map(|times| times[turn]).collect();
        times.sort_by(f32::total_cmp);
        let together = times
            .windows(2)
            .filter(|two| two[1] - two[0] < 0.25)
            .count();
        assert!(together <= 4, "{turn}: {times:?}");
    }
}

/// What takes the whole of it waits until it is free, and is one at a time; what may come on the move does not wait.
#[test]
fn one_that_is_busy_keeps_still() {
    let often = Between::one(0.2);
    let all = [
        fidget(often, false),
        fidget(often, false),
        fidget(often, true),
    ];
    let busy = starts(3, &all, 30.0, false);
    assert!(busy[0].is_empty() && busy[1].is_empty() && !busy[2].is_empty());

    let mut fidgets = Fidgets::of(3, &all);
    let mut seen = [false; 2];
    for _ in 0..1800 {
        fidgets.advance(FRAME, true, &all);
        let plays = |at: usize| matches!(fidgets.turns[at], Turn::Plays(..));
        assert!(!(plays(0) && plays(1)));
        seen = [seen[0] || plays(0), seen[1] || plays(1)];
    }
    assert_eq!(seen, [true, true]);
    // It sets off: what it did is soon gone, and does not start again.
    for _ in 0..30 {
        fidgets.advance(FRAME, false, &all[..2]);
    }
    assert!(
        !matches!(fidgets.turns[0], Turn::Plays(..))
            && !matches!(fidgets.turns[1], Turn::Plays(..))
    );
}
