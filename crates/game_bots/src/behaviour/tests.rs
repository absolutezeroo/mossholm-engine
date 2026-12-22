//! The behaviours' decisions, pure: the same seed decides the same way, each profile keeps
//! its promise.

use super::*;

const FEET: BlockPos = BlockPos::new(3, 10, -4);

fn run(
    profile: Profile,
    seed: u64,
    index: u64,
    ticks: usize,
) -> Vec<(MoveInput, Option<(u32, Edit)>)> {
    let mut behaviour = Behaviour::new(profile, BotRng::for_bot(seed, index), 30);
    (0..ticks).map(|_| behaviour.next(Some(FEET))).collect()
}

#[test]
fn the_same_seed_decides_the_same_way_and_bots_differ() {
    for profile in Profile::ALL {
        assert_eq!(
            run(profile, 7, 3, 500),
            run(profile, 7, 3, 500),
            "{profile:?}"
        );
    }
    assert_ne!(
        run(Profile::Crowd, 7, 3, 500),
        run(Profile::Crowd, 7, 4, 500)
    );
    assert_ne!(
        run(Profile::Crowd, 7, 3, 500),
        run(Profile::Crowd, 8, 3, 500)
    );
}

#[test]
fn an_idle_bot_does_nothing() {
    assert!(
        run(Profile::Idle, 1, 1, 300)
            .iter()
            .all(|step| *step == (MoveInput::default(), None))
    );
}

#[test]
fn a_crowd_bot_walks_short_legs_in_changing_directions() {
    let steps = run(Profile::Crowd, 11, 0, 3_000);
    assert!(steps.iter().all(|(_, edit)| edit.is_none()));
    // Legs: runs of one input, 15 to 90 ticks long (two legs in a row may draw the same
    // input only by a 1 in 65,536 chance of the heading, or both standing).
    let mut legs = Vec::new();
    let mut length = 1;
    for pair in steps.windows(2) {
        if pair[0].0 == pair[1].0 {
            length += 1;
        } else {
            legs.push(length);
            length = 1;
        }
    }
    assert!(legs.len() > 20, "{} legs", legs.len());
    assert!(legs.iter().all(|&leg| leg >= 15), "{legs:?}");
    let headings: std::collections::BTreeSet<u16> =
        steps.iter().map(|(input, _)| input.yaw).collect();
    assert!(headings.len() > 10, "{} headings", headings.len());
    assert!(
        steps
            .iter()
            .any(|(input, _)| input.buttons == MoveInput::FORWARD)
    );
    assert!(steps.iter().any(|(input, _)| input.buttons == 0));
}

#[test]
fn a_spread_bot_keeps_one_heading_and_jumps_every_second() {
    let steps = run(Profile::Spread, 5, 2, 300);
    let heading = steps[0].0.yaw;
    for (tick, (input, edit)) in steps.iter().enumerate() {
        assert_eq!(input.yaw, heading);
        assert!(edit.is_none());
        let walk = MoveInput::FORWARD | MoveInput::SPRINT;
        let jump = if tick % 30 == 0 { MoveInput::JUMP } else { 0 };
        assert_eq!(input.buttons, walk | jump, "tick {tick}");
    }
}

#[test]
fn a_builder_breaks_the_block_under_its_feet_never_faster_than_its_interval() {
    let steps = run(Profile::Builder, 9, 1, 1_000);
    let edits: Vec<(usize, u32, Edit)> = steps
        .iter()
        .enumerate()
        .filter_map(|(tick, (input, edit))| {
            assert_eq!(*input, MoveInput::default());
            edit.map(|(seq, edit)| (tick, seq, edit))
        })
        .collect();
    // 1,000 ticks at one edit per 30: 33 or 34, depending on the first one's offset.
    assert!((33..=34).contains(&edits.len()), "{}", edits.len());
    for pair in edits.windows(2) {
        assert_eq!(pair[1].0 - pair[0].0, 30);
        assert_eq!(pair[1].1, pair[0].1.wrapping_add(1), "increasing sequence");
    }
    assert!(edits.iter().all(|(_, _, edit)| *edit
        == Edit::Break {
            block: BlockPos::new(3, 9, -4)
        }));
}

#[test]
fn a_builder_without_a_position_and_its_interval_floor() {
    let mut blind = Behaviour::new(Profile::Builder, BotRng::for_bot(1, 1), 30);
    assert!((0..200).all(|_| blind.next(None).1.is_none()));
    // Asked for an edit every tick: never faster than the server's edit cooldown.
    let mut eager = Behaviour::new(Profile::Builder, BotRng::for_bot(1, 1), 1);
    let ticks: Vec<usize> = (0..200)
        .filter_map(|tick| eager.next(Some(FEET)).1.map(|_| tick))
        .collect();
    for pair in ticks.windows(2) {
        assert_eq!(pair[1] - pair[0], EDIT_COOLDOWN_TICKS as usize);
    }
}

/// The draw goes through the list in order: a behaviour put before another one would give
/// every recorded seed other bots.
#[test]
fn the_list_only_grows_at_its_end() {
    let names = Profile::ALL.map(Profile::name);
    assert_eq!(names[..4], ["idle", "crowd", "spread", "builder"]);
    let mix = Mix::default();
    assert_eq!(
        [mix.idle, mix.crowd, mix.spread, mix.builder],
        [10, 50, 30, 10]
    );
    let played: u64 = Mix::default().total();
    assert_eq!(played, 100, "a new behaviour's default weight is 0");
}

#[test]
fn every_profile_plays_its_own_behaviour() {
    for profile in Profile::ALL {
        let behaviour = Behaviour::new(profile, BotRng::for_bot(1, 1), 30);
        assert_eq!(behaviour.profile(), profile);
    }
}
