//! The states a player's updates give, drawn frame by frame: a clock and one player, without
//! any app. The end-to-end side is `net/tests/players.rs`.

use game_protocol::{BoundedList, ContentName};
use game_sim::{BodyChange, HandsChange, Status};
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

fn mining(since: u32, needed: u16, broken: u8) -> PlayerAction {
    PlayerAction {
        act: Act::Mining { since, needed },
        broken,
        used: 255,
        consumed: 0,
        struck: 0,
    }
}

/// However often looks come and however late they are drawn, the head turns by an even share each
/// frame, the shorter way round. Failed before for any delay longer than the time between two: half
/// of each turn came at once.
#[test]
fn a_look_turns_evenly_between_two_updates_across_the_back() {
    for (every, delay) in [(3, 3.0), (3, 6.0), (3, 15.0), (1, 3.0), (2, 3.0)] {
        // Past 255 at the eighth step.
        let look = |tick: u32| PlayerGaze {
            yaw: 200_u8.wrapping_add((tick / every * 8) as u8),
            pitch: (tick / every) as i8,
        };
        let mut player = OtherPlayer::default();
        let mut last: Option<DrawnGaze> = None;
        for quarter in 0..4 * 60 {
            let tick = quarter / 4;
            player.gazes.hear(tick, look(tick));
            player.act(f64::from(quarter) / 4.0 - delay, delay);
            let drawn = player.gaze().unwrap();
            if let Some(last) = last.filter(|_| quarter > 4 * 20) {
                let turn = (drawn.yaw - last.yaw + PI).rem_euclid(TAU) - PI;
                let share = 8.0 / 256.0 * TAU / (4 * every) as f32;
                assert!(
                    (turn - share).abs() < 1e-3,
                    "every {every}, delay {delay}: {turn} at {quarter}"
                );
                assert!(drawn.pitch >= last.pitch);
            }
            last = Some(drawn);
        }
    }
}

/// A look long the same turns only when the next one comes, not over the seconds between.
#[test]
fn a_look_long_the_same_turns_late() {
    let mut player = OtherPlayer::default();
    let turned = PlayerGaze { yaw: 64, pitch: 0 };
    player.gazes.hear(0, PlayerGaze::default());
    player.gazes.hear(300, turned);
    let mut yaw = |now| {
        player.act(now, 3.0);
        player.gaze().unwrap().yaw
    };
    assert_eq!(yaw(297.0), 0.0);
    assert!((yaw(298.5) - FRAC_PI_2 / 2.0).abs() < 1e-5);
    assert_eq!(yaw(300.0), FRAC_PI_2);
}

/// What it does changes at its own tick, as the block does; a block that went before the first
/// state drawn, or during a cut, is one swing at most.
#[test]
fn an_action_is_drawn_at_its_tick_and_ends_past_its_time() {
    let mut player = OtherPlayer::default();
    player.actions.hear(100, mining(100, 20, 7));
    player.act(97.0, 3.0);
    assert!(!player.broke(), "gone before anything was drawn");
    assert_eq!(player.mining().unwrap().elapsed, 0.0);
    player.act(110.5, 3.0);
    let half_way = DrawnAct {
        start: 100,
        elapsed: 10.5,
        needed: 20,
    };
    assert_eq!(player.mining(), Some(half_way));

    let gone = PlayerAction {
        act: Act::Nothing,
        broken: 9,
        used: 0,
        consumed: 0,
        struck: 0,
    };
    player.actions.hear(120, gone);
    player.act(119.0, 3.0);
    assert!(player.mining().is_some() && !player.broke() && !player.used());
    player.act(120.0, 3.0);
    assert!(player.mining().is_none() && player.broke() && player.used());
    player.act(121.0, 3.0);
    assert!(!player.broke() && !player.used(), "once");

    player.actions.hear(130, mining(130, 20, 9));
    let end = 150.0 + f64::from(Act::MINING_KEPT_TICKS);
    player.act(end, 3.0);
    assert!(player.mining().is_some());
    player.act(end + 0.5, 3.0);
    assert_eq!(player.mining(), None);
}

/// An item is consumed for as long as it is drawn so, and is gone once.
#[test]
fn what_is_consumed_is_drawn_at_its_tick() {
    let mut player = OtherPlayer::default();
    let act = |act, consumed| PlayerAction {
        act,
        consumed,
        ..PlayerAction::default()
    };
    let consuming = Act::Consuming {
        since: 100,
        needed: 48,
    };
    player.actions.hear(100, act(consuming, 255));
    player.act(112.0, 3.0);
    let drawn = player.consuming().unwrap();
    assert_eq!((drawn.elapsed, drawn.needed), (12.0, 48));
    assert!(player.mining().is_none() && !player.consumed());
    player.actions.hear(148, act(Act::Nothing, 0));
    player.act(148.0, 3.0);
    assert!(player.consuming().is_none() && player.consumed());
    player.act(149.0, 3.0);
    assert!(!player.consumed(), "once");
}

#[test]
fn the_changes_kept_are_in_order_and_bounded() {
    let mut changes = Changes::default();
    for (tick, value) in [(5, 1), (4, 2), (6, 1), (7, 3), (7, 4)] {
        changes.hear(tick, value);
    }
    assert_eq!(changes.0, [(5, 1), (7, 4)]);
    for tick in 10..10_000 {
        changes.hear(tick, tick);
    }
    assert_eq!(changes.0.len(), MAX_HEARD);
}

/// The blows of another player, as its server counts them: each lands once, when the item in its hand says, and the
/// third of a chain at the third's time.
#[test]
fn a_blow_is_drawn_until_it_lands() {
    blows_are_drawn(HandsChange::default());
}

/// A status that slows the hands is told with its player: the others draw them as slow.
#[test]
fn slowed_blows_are_drawn_as_slow() {
    blows_are_drawn(HandsChange {
        recover: -50,
        ..HandsChange::default()
    });
}

fn blows_are_drawn(hands: HandsChange) {
    let status = Status {
        name: ContentName::new("a:tired").unwrap(),
        times: 1,
        until: None,
        body: BodyChange::default(),
        hands,
    };
    let statuses = BoundedList::new(vec![status]).map(Statuses);
    let items = Items(game_content::test_support::shipped().items.clone());
    let sword = items.id_of("mossholm_survival:iron_sword").unwrap();
    let strikes = items.get(sword).unwrap().strikes.clone().unwrap();
    let lands = |number: usize| hands.striking(blow_ticks(strikes.blows[number].lands_ms));
    assert_ne!(lands(0), lands(2), "or this proves nothing");
    let mut player = OtherPlayer::default();
    let hand = PlayerHand {
        item: Some(sword),
        improved: false,
    };
    player.hands.hear(90, hand);
    player.statuses.hear(90, statuses.unwrap());
    let struck = |struck| PlayerAction {
        struck,
        ..PlayerAction::default()
    };
    player.actions.hear(90, struck(254));
    let mut since = 100;
    let mut begins = Vec::new();
    for (number, count) in [255, 0, 1].into_iter().enumerate() {
        player.actions.hear(since, struck(count));
        begins.push((since, lands(number)));
        since += hands.striking(blow_ticks(strikes.blows[number].every_ms));
    }
    let mut landed = Vec::new();
    for tick in 90..since {
        player.act(f64::from(tick), 3.0);
        player.strike(Some(&items));
        if player.landed() {
            landed.push(tick);
        }
        let on_its_way =
            (begins.iter()).find(|(since, lands)| (*since..since + lands).contains(&tick));
        let drawn = player
            .striking()
            .map(|act| (act.start, u32::from(act.needed)));
        assert_eq!(drawn, on_its_way.copied(), "at {tick}");
    }
    let expected: Vec<u32> = begins.iter().map(|(since, lands)| since + lands).collect();
    assert_eq!(landed, expected);
}

/// What was struck with a thing that strikes nobody here, or before it was seen, draws nothing.
#[test]
fn a_blow_that_nothing_here_explains_is_not_drawn() {
    let mut player = OtherPlayer::default();
    let struck = |struck| PlayerAction {
        struck,
        ..PlayerAction::default()
    };
    player.actions.hear(100, struck(9));
    player.actions.hear(110, struck(10));
    for now in [100.0, 110.0, 111.0] {
        player.act(now, 3.0);
        player.strike(None);
        assert!(player.striking().is_none() && !player.landed());
    }
}

/// The two delays a blow is told with: the players' drawing, and the newest word of the server.
#[test]
fn how_late_the_others_are_drawn_is_counted_from_ones_own_tick() {
    let mut clock = DrawnClock::default();
    assert_eq!(clock.behind(Tick(100)), (0, 0), "nothing heard yet");
    clock.advance(0.5, Some(94), 3.0);
    assert_eq!(clock.behind(Tick(100)), (9, 6));
    assert_eq!(clock.behind(Tick(80)), (0, 0), "never ahead");
    assert_eq!(clock.behind(Tick(5000)), (255, 255));
}
