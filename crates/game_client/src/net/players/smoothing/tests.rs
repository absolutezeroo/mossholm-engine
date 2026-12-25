//! The states a player's updates give, drawn frame by frame: a clock and one player, without
//! any app. The end-to-end side is `net/tests/players.rs`.

use game_voxel::SUB_BLOCK_UNITS;

use super::*;

/// Walking speed, 1/4096 of a block per tick.
const WALK: i32 = 600;
/// Frames per tick.
const FRAMES: u32 = 4;
/// The first tick heard, and one by which the clock has settled.
const FIRST: u32 = 100;
const SETTLED: u32 = 120;

fn body(x: i32, vel: i32) -> Body {
    Body {
        pos: SimPos(SubBlockPos::new(x, 0, 0)),
        vel: SimVel(SubBlockPos::new(vel, 0, 0)),
        movement: MoveState::default(),
        held: None,
    }
}

/// Walking since tick 0 at `speed`.
fn moving(tick: u32, speed: i32) -> Body {
    body(tick as i32 * speed, speed)
}

/// One frame drawn.
#[derive(Clone, Copy, Debug)]
struct Frame {
    tick: u32,
    x: i32,
    vel: i32,
}

/// Draws ticks `FIRST..end`: at the first frame of each one arrives the state `sent` gives, if
/// any. `ticking`: the server's tick is heard even without a state, as when nobody moves.
fn watch(
    settings: &OtherPlayersSettings,
    end: u32,
    ticking: bool,
    sent: impl Fn(u32) -> Option<Body>,
) -> Vec<Frame> {
    let (mut clock, mut player) = (DrawnClock::default(), OtherPlayer::default());
    let (elapsed, delay) = (1.0 / f64::from(FRAMES), settings.delay_ticks());
    let mut frames = Vec::new();
    for tick in FIRST..end {
        for frame in 0..FRAMES {
            let arrived = (frame == 0).then(|| sent(tick)).flatten();
            if let Some(body) = arrived {
                player.hear(tick, body);
            }
            let heard = (arrived.is_some() || ticking).then_some(tick);
            let now = clock.advance(elapsed, heard, delay).unwrap();
            let drawn = player
                .draw(now, elapsed, delay, settings.jump_blocks)
                .unwrap();
            assert_eq!(player.drawn(), Some(drawn));
            frames.push(Frame {
                tick,
                x: drawn.pos.0.x,
                vel: drawn.vel.0.x,
            });
        }
    }
    frames
}

/// [`watch`] with the default settings, hearing only of states.
fn watch_default(end: u32, sent: impl Fn(u32) -> Option<Body>) -> Vec<Frame> {
    watch(&OtherPlayersSettings::default(), end, false, sent)
}

/// The least and greatest move from one frame to the next, from tick `from` on.
fn moves(frames: &[Frame], from: u32) -> (i32, i32) {
    let moves = frames
        .windows(2)
        .filter(|pair| pair[0].tick >= from)
        .map(|pair| pair[1].x - pair[0].x);
    (moves.clone().min().unwrap(), moves.max().unwrap())
}

/// Whether every frame's move from `SETTLED` on is a frame's share of `speed`, within a tenth.
fn is_even(frames: &[Frame], speed: i32) -> bool {
    let share = speed / FRAMES as i32;
    let (least, most) = moves(frames, SETTLED);
    least >= share * 9 / 10 && most <= share * 11 / 10
}

/// How many ticks behind the server a player walking since tick 0 is drawn at the last frame.
fn behind(frames: &[Frame]) -> f64 {
    let last = frames.last().unwrap();
    f64::from(last.tick) - f64::from(last.x) / f64::from(WALK)
}

#[test]
fn a_walk_moves_by_an_even_share_every_frame() {
    let frames = watch_default(200, |tick| Some(moving(tick, WALK)));
    assert!(is_even(&frames, WALK), "{:?}", moves(&frames, SETTLED));
    assert!((2.0..4.0).contains(&behind(&frames)), "{}", behind(&frames));
    assert!(
        frames
            .iter()
            .filter(|frame| frame.tick >= SETTLED)
            .all(|frame| frame.vel == WALK),
        "the walk's clip plays at the walk's speed"
    );
}

/// The fastest flight and the terminal fall are moves, not teleports.
#[test]
fn a_fast_move_is_as_even_as_a_walk() {
    for speed in [2_980, 2 * SUB_BLOCK_UNITS] {
        let frames = watch_default(200, |tick| Some(moving(tick, speed)));
        assert!(is_even(&frames, speed), "{:?}", moves(&frames, SETTLED));
    }
}

#[test]
fn updates_every_other_tick_are_even_too() {
    let settings = OtherPlayersSettings::default();
    let frames = watch(&settings, 200, true, |tick| {
        tick.is_multiple_of(2).then(|| moving(tick, WALK))
    });
    assert!(is_even(&frames, WALK), "{:?}", moves(&frames, SETTLED));
}

/// Two updates lost in a row never stop the player: that is what the delay is for.
#[test]
fn lost_updates_are_passed_over() {
    for lost in 1..=2 {
        let frames = watch_default(200, |tick| {
            (!(130..130 + lost).contains(&tick)).then(|| moving(tick, WALK))
        });
        let (least, most) = moves(&frames, SETTLED);
        assert!(least > 100 && most < 170, "{lost} lost: {least} to {most}");
    }
}

#[test]
fn a_stalled_link_stops_the_player_where_it_was_last_seen() {
    let frames = watch_default(180, |tick| (tick < 130).then(|| moving(tick, WALK)));
    let last_seen = 129 * WALK;
    assert!(frames.iter().all(|frame| frame.x <= last_seen));
    let stopped: Vec<_> = frames.iter().filter(|frame| frame.tick >= 140).collect();
    assert!(
        stopped
            .iter()
            .all(|frame| (frame.x, frame.vel) == (last_seen, 0)),
        "at rest, not walking on the spot: {stopped:?}"
    );
}

/// After a cut, what was held back arrives together: the last state of it is what the client
/// sees. The player joins it without going back nor leaping, and is as late as before.
#[test]
fn updates_bunched_after_a_cut_are_caught_up() {
    for cut in [4, 6, 10] {
        let frames = watch_default(200, |tick| {
            (!(130..130 + cut).contains(&tick)).then(|| moving(tick, WALK))
        });
        let (least, most) = moves(&frames, SETTLED);
        assert!(least >= 0, "{cut} ticks cut: back by {least}");
        assert!(most < SUB_BLOCK_UNITS / 5, "{cut} ticks cut: {most}");
        assert!((2.0..4.0).contains(&behind(&frames)), "{cut} ticks cut");
    }
}

/// Too far for the cut to be a walk seen late: shown at its new place, never on the way.
#[test]
fn a_long_cut_is_not_crossed_in_a_glide() {
    let frames = watch_default(200, |tick| {
        (!(130..160).contains(&tick)).then(|| moving(tick, WALK))
    });
    let crossed = 129 * WALK + 1..160 * WALK;
    assert!(frames.iter().all(|frame| !crossed.contains(&frame.x)));
    assert!((2.0..4.0).contains(&behind(&frames)));
}

/// A player at rest is not sent: its last state may be seconds old when it starts to walk.
#[test]
fn a_player_long_at_rest_starts_to_walk_without_a_leap() {
    let settings = OtherPlayersSettings::default();
    let frames = watch(&settings, 440, true, |tick| match tick {
        FIRST => Some(body(0, 0)),
        ..400 => None,
        _ => Some(body((tick - 399) as i32 * WALK, WALK)),
    });
    assert!(
        frames
            .iter()
            .filter(|frame| frame.tick < 400)
            .all(|frame| frame.x == 0)
    );
    let (least, most) = moves(&frames, FIRST);
    assert!(least >= 0 && most < 170, "{least} to {most}");
    let expected = f64::from(439 - 399) - f64::from(frames.last().unwrap().x) / f64::from(WALK);
    assert!((2.0..4.0).contains(&expected), "{expected} ticks behind");
}

#[test]
fn a_teleport_is_never_drawn_on_the_way() {
    let far = 30 * SUB_BLOCK_UNITS;
    let frames = watch_default(200, |tick| {
        let mut body = moving(tick, WALK);
        if tick >= 130 {
            body.pos.0.x += far;
        }
        Some(body)
    });
    let crossed = 129 * WALK + 1..130 * WALK + far;
    assert!(frames.iter().all(|frame| !crossed.contains(&frame.x)));
    assert!(frames.last().unwrap().x > far, "it is there");
}

/// The clock is behind the first state of a player that appears: it waits there.
#[test]
fn a_player_that_appears_starts_at_its_place() {
    let frames = watch_default(110, |tick| Some(moving(tick, WALK)));
    assert_eq!(frames[0].x, FIRST as i32 * WALK);
    assert!(moves(&frames, FIRST).0 >= 0);
}

#[test]
fn without_a_delay_each_state_is_drawn_as_it_arrives() {
    let settings = OtherPlayersSettings {
        delay_ms: 0,
        ..OtherPlayersSettings::default()
    };
    let frames = watch(&settings, 130, false, |tick| Some(moving(tick, WALK)));
    assert!(
        frames
            .iter()
            .all(|frame| frame.x == frame.tick as i32 * WALK)
    );
}

/// The delay changed in the options while the game runs: the clock slows down or hurries, and
/// never goes back.
#[test]
fn a_changed_delay_never_turns_the_clock_back() {
    let mut clock = DrawnClock::default();
    let mut last = f64::MIN;
    for tick in FIRST..FIRST + 90 {
        let delay = match tick - FIRST {
            ..30 => 3.0,
            30..60 => 15.0,
            _ => 0.0,
        };
        let now = clock.advance(1.0, Some(tick), delay).unwrap();
        assert!(now >= last && now <= f64::from(tick), "{last} then {now}");
        last = now;
    }
}

#[test]
fn an_older_state_is_ignored_and_one_of_the_same_tick_replaces() {
    let mut player = OtherPlayer::default();
    player.hear(10, body(1, 0));
    player.hear(9, body(2, 0));
    player.hear(10, body(3, 0));
    assert_eq!(player.heard.len(), 1);
    assert_eq!(player.draw(20.0, 1.0, 3.0, 1.5), Some(body(3, 0)));
}

#[test]
fn the_states_kept_are_bounded() {
    let mut player = OtherPlayer::default();
    for tick in 0..10_000 {
        player.hear(tick, moving(tick, 1));
    }
    assert_eq!(player.heard.len(), MAX_HEARD);
}

/// The ground is left when the state that says so is reached, not on the way to it; a body lies
/// down then too. Failed before: the posture drawn was the last one received, on a place in the
/// past.
#[test]
fn the_movement_state_and_the_posture_change_at_their_own_tick() {
    let mut landed = body(100, 0);
    landed.movement.on_ground = true;
    landed.held = Some(BodyState {
        posture: game_sim::Posture::Swimming,
        ..BodyState::default()
    });
    let mut player = OtherPlayer::default();
    player.hear(10, body(0, 0));
    player.hear(11, landed);
    let half_way = player.draw(10.5, 0.5, 3.0, 1.5).unwrap();
    assert_eq!(half_way.pos.0.x, 50);
    assert!(!half_way.movement.on_ground);
    assert_eq!(half_way.held, None);
    assert_eq!(player.draw(11.0, 0.5, 3.0, 1.5), Some(landed));
}

#[test]
fn positions_far_from_the_origin_do_not_overflow() {
    let corner = |at: i32| SubBlockPos::new(at, at, at);
    assert_eq!(
        mix(corner(i32::MIN), corner(i32::MAX), 0.0),
        corner(i32::MIN)
    );
    assert_eq!(
        mix(corner(i32::MIN), corner(i32::MAX), 1.0),
        corner(i32::MAX)
    );
    assert!(distance(corner(i32::MIN), corner(i32::MAX)).is_finite());
}
