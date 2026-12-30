//! What statuses change of a body, up to the tick each ends at.

use game_protocol::MoveInput;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::*;
use crate::physics::movement::{PlayerInput, SimPos, player_bundle};
use crate::physics::player::tests::{floor_world, input};
use crate::physics::player::{MoveAbilities, MoveState, VERTICAL_DRAG, damp};
use crate::test_app::sim_app;

fn status(name: &str, until: Option<u32>, body: BodyChange) -> Status {
    Status {
        name: ContentName::new(name).unwrap(),
        times: 1,
        until,
        body,
        hands: HandsChange::default(),
    }
}

fn statuses(list: Vec<Status>) -> Statuses {
    Statuses(BoundedList::new(list).unwrap())
}

#[test]
fn a_status_holds_until_its_tick_even_across_the_wrap() {
    let still = BodyChange::default();
    let last = status("m:a", Some(3), still);
    assert!(last.holds(Tick(u32::MAX)));
    assert_eq!(last.left(Tick(u32::MAX)), Some(4));
    assert!(last.holds(Tick(2)));
    assert!(!last.holds(Tick(3)));
    // A stamp long past is over, not ahead.
    assert_eq!(last.left(Tick(50)), Some(0));
    let endless = status("m:a", None, still);
    assert!(endless.holds(Tick(3)) && endless.left(Tick(3)).is_none());
}

#[test]
fn those_that_hold_add_up_whatever_their_order() {
    let of = |walk, cannot| BodyChange {
        walk,
        cannot,
        ..BodyChange::default()
    };
    let list = vec![
        status("m:a", Some(10), of(20, BodyChange::NO_SPRINT)),
        status("m:b", None, of(-50, BodyChange::NO_FLY)),
        status("m:c", Some(5), of(100, 0)),
    ];
    let mut turned = list.clone();
    turned.reverse();
    let expected = of(-30, BodyChange::NO_SPRINT | BodyChange::NO_FLY);
    assert_eq!(statuses(list).body(Tick(7)), expected);
    assert_eq!(statuses(turned).body(Tick(7)), expected);
}

#[test]
fn nothing_changed_is_the_body_itself_and_the_bounds_hold() {
    let body = &BodyMotion::DEFAULT;
    assert_eq!(BodyChange::default().on(body), *body);

    let halved = BodyChange {
        walk: -50,
        ..BodyChange::default()
    };
    let slow = halved.on(body);
    assert_eq!(slow.walk.accel, body.walk.accel / 2);
    assert_eq!(slow.walk.sprint_speed, body.walk.sprint_speed / 2);
    assert_eq!(slow.jump, body.jump);

    // Four times as high is twice as fast.
    let high = BodyChange {
        jump: 300,
        ..BodyChange::default()
    };
    assert_eq!(high.on(body).jump.velocity, body.jump.velocity * 2);

    // What slows a climb, or forbids it, does so to one that holds on to blocks too.
    let holds = BodyMotion {
        can: body.can.with(Modes::CLING),
        ..*body
    };
    let hinders = BodyChange {
        climb: -50,
        cannot: BodyChange::NO_CLIMB,
        ..BodyChange::default()
    };
    let hindered = hinders.on(&holds);
    assert_eq!(hindered.cling.speed, holds.cling.speed / 2);
    assert!(!hindered.can.has(Modes::CLING));

    // Any sum of them leaves a body whose moves can be followed, and never a value under 0.
    for all in [i16::MIN, -101, -100, 1, 399, i16::MAX] {
        let extreme = BodyChange {
            walk: all,
            sprint: all,
            jump: all,
            gravity: all,
            climb: all,
            swim: all,
            fly: all,
            cannot: u8::MAX,
            glide: all,
            glide_fall: all,
            can: u8::MAX,
        };
        let changed = extreme.on(body);
        assert!(changed.worst_sweep() <= MAX_BODY_SWEEP, "{all}");
        assert!(changed.walk.accel >= 0 && changed.jump.velocity >= 0);
        // It still comes down, and lands.
        assert!(changed.fall.gravity >= LEAST_GRAVITY.min(body.fall.gravity));
        assert!(damp(changed.fall.falling, VERTICAL_DRAG) > 0);
        assert!(changed.glide.accel >= 0 && changed.glide.fall > 0);
        assert!(changed.glide.fall <= 5 * body.glide.fall);
        // Only the server's grant makes a flight faster.
        assert!(changed.fly.accel <= body.fly.accel);
        assert!(!changed.can.has(Modes::JUMP) && changed.can.has(Modes::WALK));
    }
    // Fast on foot, and slow at a sprint: held to its walk, which the bound counts.
    let walks = BodyChange {
        walk: 400,
        sprint: -100,
        ..BodyChange::default()
    };
    let walks = walks.on(body);
    assert_eq!(walks.walk.sprint_accel, 0);
    assert!(walks.walk.sprint_speed >= body.walk.sprint_speed);
    assert!(walks.worst_sweep() <= MAX_BODY_SWEEP);
    let fast = BodyChange {
        walk: 400,
        ..BodyChange::default()
    };
    assert_eq!(fast.times(u8::MAX).walk, i16::MAX);
}

/// The simulation reads the component: a player held still walks from the very tick its status ends at.
#[test]
fn a_player_moves_as_its_statuses_say_up_to_their_last_tick() {
    let mut app = sim_app();
    app.insert_resource(floor_world());
    let feet = SubBlockPos::new(SUB_BLOCK_UNITS / 2, 0, SUB_BLOCK_UNITS / 2);
    let ends = app.world().resource::<Tick>().0 + 10;
    let held = BodyChange {
        walk: -100,
        ..BodyChange::default()
    };
    let player = app
        .world_mut()
        .spawn((
            player_bundle(feet),
            statuses(vec![status("m:held", Some(ends), held)]),
        ))
        .id();
    app.world_mut().get_mut::<PlayerInput>(player).unwrap().0 = input(0, MoveInput::FORWARD);
    let mut moved = Vec::new();
    for _ in 0..12 {
        app.update();
        let at = app.world().get::<SimPos>(player).unwrap().0;
        moved.push((at.x, at.z) != (feet.x, feet.z));
    }
    // The ticks 1 to 9 after the first hold it, the tenth lets it go.
    assert_eq!(moved.iter().position(|moved| *moved), Some(9), "{moved:?}");
}

/// ADR 0031: one that goes through blocks and may no longer fly is not left in them; it goes on until it
/// is out, then falls.
#[test]
fn a_status_that_ends_a_flight_leaves_no_one_in_the_blocks() {
    let mut app = sim_app();
    app.insert_resource(floor_world());
    let grounded = BodyChange {
        fly: -100,
        cannot: BodyChange::NO_FLY,
        ..BodyChange::default()
    };
    // Its feet a quarter of a block under the top of the floor.
    let feet = SubBlockPos::new(
        SUB_BLOCK_UNITS / 2,
        -SUB_BLOCK_UNITS / 4,
        SUB_BLOCK_UNITS / 2,
    );
    let player = app
        .world_mut()
        .spawn((
            player_bundle(feet),
            statuses(vec![status("m:grounded", None, grounded)]),
        ))
        .insert(MoveAbilities {
            fly: true,
            noclip: true,
            ..MoveAbilities::default()
        })
        .insert(MoveState {
            prev_buttons: MoveInput::FLY,
            prev_modes: MoveInput::NOCLIP,
            ..MoveState::default()
        })
        .id();
    app.update();
    let movement = |app: &App| *app.world().get::<MoveState>(player).unwrap();
    assert!(movement(&app).noclipping(), "still in the floor");
    app.world_mut().get_mut::<PlayerInput>(player).unwrap().0 =
        input(0, MoveInput::FLY | MoveInput::JUMP);
    for _ in 0..90 {
        app.update();
    }
    assert!(!movement(&app).flying());
    let at = app.world().get::<SimPos>(player).unwrap().0;
    assert_eq!((at.y, movement(&app).on_ground), (0, true));
}

/// What one lets the body do holds up to its last tick, and what another keeps it from doing wins.
#[test]
fn a_status_lends_a_flight_and_a_glide_until_it_ends() {
    let lends = |can, cannot| BodyChange {
        can,
        cannot,
        ..BodyChange::default()
    };
    let both = BodyChange::CAN_FLY | BodyChange::CAN_GLIDE;
    let held = statuses(vec![status("m:winged", Some(5), lends(both, 0))]);
    let bodies = Bodies::default();
    let body = |now| body_with(&bodies, None, Some(&held), Tick(now));
    for mode in [Modes::FLY, Modes::GLIDE] {
        assert!(body(4).lent.has(mode) && !body(5).lent.has(mode));
    }
    assert!(held.lend_flight(Tick(4)) && !held.lend_flight(Tick(5)));
    assert_eq!(body(5), BodyMotion::DEFAULT);
    assert_eq!(body_with(&bodies, None, None, Tick(4)), BodyMotion::DEFAULT);

    let grounded = lends(0, BodyChange::NO_FLY | BodyChange::NO_GLIDE);
    let held = statuses(vec![
        status("m:winged", None, lends(both, 0)),
        status("m:grounded", None, grounded),
    ]);
    let body = body_with(&bodies, None, Some(&held), Tick(4));
    assert!(!MoveAbilities::default().within(&body).fly);
    assert!(!body.can.has(Modes::GLIDE));
}

/// Hands that are changed mine and reach by the sum of their statuses, until each ends.
#[test]
fn the_hands_are_changed_by_all_that_holds() {
    let with = |mine, reach, until| Status {
        hands: HandsChange {
            mine,
            reach,
            recover: 2 * mine,
        },
        ..status("m:a", until, BodyChange::default())
    };
    let held = statuses(vec![with(50, SUB_BLOCK_UNITS, None), with(50, 0, Some(5))]);
    assert_eq!(hands_of(Some(&held), Tick(4)).mining(30), 15);
    assert_eq!(hands_of(Some(&held), Tick(5)).mining(30), 20);
    assert_eq!(hands_of(Some(&held), Tick(4)).striking(30), 10);
    assert_eq!(hands_of(Some(&held), Tick(5)).striking(30), 15);
    assert_eq!(hands_of(None, Tick(5)), HandsChange::default());
    let body = BodyMotion::DEFAULT;
    let further = hands_of(Some(&held), Tick(5)).on(body);
    assert_eq!(further.reach, body.reach + SUB_BLOCK_UNITS);
    assert_eq!(HandsChange::default().on(body), body);
}

/// What takes no time still takes none, what takes some always does, and no sum of statuses stops hands, nor
/// makes them reach across the world.
#[test]
fn the_hands_are_never_changed_past_their_bounds() {
    let body = BodyMotion::DEFAULT;
    for all in [i16::MIN, -100, -99, 0, 400, i16::MAX] {
        let hands = HandsChange {
            mine: all,
            reach: i32::from(all) * SUB_BLOCK_UNITS,
            recover: all,
        };
        assert_eq!(hands.mining(0), 0);
        // A blow that lands before the next one may begin still does.
        for (lands, every) in [(0, 1), (5, 15), (8, 24), (15, 15)] {
            let (lands, next) = (hands.striking(lands), hands.striking(every));
            assert!(lands <= next && next >= 1, "{all}: {lands}, {next}");
        }
        assert!((60..=3_000).contains(&hands.striking(300)), "{all}");
        assert!((1..=10).contains(&hands.mining(1)), "{all}");
        assert!((60..=3_000).contains(&hands.mining(300)), "{all}");
        let reach = hands.on(body).reach;
        assert!((SUB_BLOCK_UNITS..=body.reach + MAX_MORE_REACH).contains(&reach));
    }
    let most = HandsChange {
        mine: 400,
        reach: 8 * SUB_BLOCK_UNITS,
        recover: -90,
    };
    assert_eq!(most.times(u8::MAX).mine, i16::MAX);
    assert_eq!(most.times(3).reach, 24 * SUB_BLOCK_UNITS);
    assert_eq!(most.times(3).recover, -270);
}
