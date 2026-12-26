//! What statuses change of a body, up to the tick each ends at.

use game_protocol::MoveInput;
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

use super::*;
use crate::physics::movement::{PlayerInput, SimPos, player_bundle};
use crate::physics::player::tests::{floor_world, input};
use crate::test_app::sim_app;

fn status(name: &str, until: Option<u32>, body: BodyChange) -> Status {
    Status {
        name: ContentName::new(name).unwrap(),
        times: 1,
        until,
        body,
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
        };
        let changed = extreme.on(body);
        assert!(changed.worst_sweep() <= MAX_BODY_SWEEP, "{all}");
        assert!(changed.walk.accel >= 0 && changed.jump.velocity >= 0);
        assert!(changed.fall.gravity >= 0);
        // Only the server's grant makes a flight faster.
        assert!(changed.fly.accel <= body.fly.accel);
        assert!(!changed.can.has(Modes::JUMP) && changed.can.has(Modes::WALK));
    }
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
