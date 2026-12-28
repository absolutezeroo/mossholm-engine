//! The local player's controls: the jump, flying and its speed, the block in hand.

use std::time::Duration;

use bevy::camera_controller::free_camera::FreeCameraState;
use game_protocol::CommandOutcome;
use game_sim::{EditCooldown, MoveAbilities, MoveState, Tick};
use lightyear::prelude::LocalTimelineShift;

use super::*;
use crate::player::aim::TargetedBlock;

/// Q and E step through every placeable block, wrapping both ways; nothing to select, slot
/// 0; a digit past the blocks there are steps from the last one.
#[test]
fn the_block_bar_steps_through_every_block_and_wraps() {
    assert_eq!(super::editing::step_slot(0, 13, true), 1);
    assert_eq!(super::editing::step_slot(12, 13, true), 0);
    assert_eq!(super::editing::step_slot(0, 13, false), 12);
    assert_eq!(super::editing::step_slot(5, 13, false), 4);
    assert_eq!(
        super::editing::step_slot(8, 4, false),
        2,
        "from the last one, 3"
    );
    assert_eq!(super::editing::step_slot(8, 4, true), 0);
    assert_eq!(super::editing::step_slot(3, 0, true), 0);
    assert_eq!(super::editing::step_slot(0, 1, false), 0);
}

/// The client's clock jumping back (it ran too far ahead) moves the last edit with it: a
/// click a cooldown later is accepted, never sooner. Failed before: the last edit stayed at a
/// tick to come, and every click passed here that the server then refused.
#[test]
fn the_edit_cooldown_follows_the_clocks_jump() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::app_state::plugin, plugin))
        .insert_resource(LocalEditCooldown(EditCooldown::armed_at(Tick(25))));
    app.world_mut().trigger(LocalTimelineShift { delta: -20 });
    let cooldown = app.world().resource::<LocalEditCooldown>().0;
    assert_eq!(cooldown.last_edit(), Some(Tick(5)));
    assert!(!cooldown.is_ready(Tick(5 + game_sim::EDIT_COOLDOWN_TICKS - 1)));
    assert!(cooldown.is_ready(Tick(5 + game_sim::EDIT_COOLDOWN_TICKS)));
}

#[test]
fn a_tap_is_read_by_exactly_one_tick() {
    let mut latch = JumpLatch::default();
    latch.press();
    // Frames without a tick read nothing: the press waits.
    assert!(latch.take(), "the next tick jumps");
    assert!(!latch.take(), "the tick after does not");
}

/// During a rollback lightyear replays recorded inputs: sampling there would consume a
/// tap for a replayed tick that is never sent.
#[test]
fn rollback_ticks_neither_sample_nor_consume_the_jump() {
    let mut app = App::new();
    app.init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<TargetedBlock>()
        .add_plugins(plugin);
    app.world_mut().spawn(OrbitCamera::default());
    let player = app
        .world_mut()
        .spawn((MoveActionState::default(), LocalInputMarker::default()))
        .id();
    let jump = |app: &App| {
        app.world()
            .get::<MoveActionState>(player)
            .unwrap()
            .0
            .0
            .buttons
            & MoveInput::JUMP
    };
    app.world_mut().resource_mut::<JumpLatch>().press();

    app.insert_resource(lightyear::prelude::Rollback::FromState);
    app.world_mut().run_schedule(FixedPreUpdate);
    assert_eq!(jump(&app), 0, "not sampled during a rollback");
    assert!(
        app.world_mut().resource_mut::<JumpLatch>().take(),
        "tap kept"
    );

    app.world_mut().resource_mut::<JumpLatch>().press();
    app.world_mut()
        .remove_resource::<lightyear::prelude::Rollback>();
    app.world_mut().run_schedule(FixedPreUpdate);
    assert_eq!(jump(&app), MoveInput::JUMP);
}

const WINDOW: Duration = Duration::from_millis(300);
const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn a_double_tap_toggles_flight_only_when_allowed() {
    let mut fly = FlyToggle::default();
    assert!(!fly.tap(ms(1000), WINDOW, true), "a single tap is a jump");
    assert!(
        fly.tap(ms(1250), WINDOW, true),
        "second tap within the window"
    );
    assert!(fly.wanted(true));
    // A third tap starts a new double tap; too slow a second one does not toggle.
    assert!(!fly.tap(ms(1400), WINDOW, true));
    assert!(!fly.tap(ms(1800), WINDOW, true));
    assert!(fly.wanted(true));
    assert!(fly.tap(ms(2000), WINDOW, true), "toggles back off");
    assert!(!fly.wanted(true));
    // Without the ability, a double tap does nothing.
    assert!(!fly.tap(ms(3000), WINDOW, false));
    assert!(!fly.tap(ms(3100), WINDOW, false));
    assert!(!fly.wanted(false));
}

#[test]
fn a_revoked_ability_turns_the_toggle_off_for_good() {
    let mut fly = FlyToggle::default();
    fly.tap(ms(0), WINDOW, true);
    fly.tap(ms(100), WINDOW, true);
    assert!(fly.wanted(true));
    assert!(!fly.wanted(false), "revoked");
    assert!(!fly.wanted(true), "granted again: off until toggled");
}

/// The FLY bit follows the toggle and the replicated ability, and is sent even while the
/// F4 free camera owns the keys; so is the requested fly speed level.
#[test]
fn the_fly_bit_is_sent_with_the_ability_even_with_the_free_camera() {
    let mut app = App::new();
    app.init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<TargetedBlock>()
        .add_plugins(plugin);
    let camera = app.world_mut().spawn(OrbitCamera::default()).id();
    let player = app
        .world_mut()
        .spawn((
            MoveActionState::default(),
            LocalInputMarker::default(),
            MoveAbilities {
                fly: true,
                ..MoveAbilities::default()
            },
        ))
        .id();
    let mut fly = app.world_mut().resource_mut::<FlyToggle>();
    fly.tap(ms(0), WINDOW, true);
    fly.tap(ms(100), WINDOW, true);
    let sent = |app: &mut App| {
        app.world_mut().run_schedule(FixedPreUpdate);
        app.world().get::<MoveActionState>(player).unwrap().0.0
    };
    let buttons = |app: &mut App| sent(app).buttons;
    assert_eq!(buttons(&mut app), MoveInput::FLY);
    assert_eq!(sent(&mut app).fly_speed, 0, "the base level by default");
    app.world_mut()
        .resource_mut::<FlySpeed>()
        .scroll(3.0, game_sim::FLY_SPEED_MAX);
    assert_eq!(sent(&mut app).fly_speed, 3);
    // A private field: no struct literal.
    let mut free = FreeCameraState::default();
    free.enabled = true;
    app.world_mut().entity_mut(camera).insert(free);
    assert_eq!(
        sent(&mut app),
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY,
            fly_speed: 3,
            modes: 0,
            pitch: OrbitCamera::default().move_pitch(),
        },
        "free camera: still flying, at the same speed"
    );
    app.world_mut()
        .entity_mut(player)
        .insert(MoveAbilities::default());
    assert_eq!(buttons(&mut app), 0, "revoked: not sent");

    // A status lets it, up to the tick it ends.
    let winged = game_sim::Status {
        name: game_protocol::ContentName::new("m:winged").unwrap(),
        times: 1,
        until: Some(5),
        body: game_sim::BodyChange {
            can: game_sim::BodyChange::CAN_FLY,
            ..Default::default()
        },
        hands: game_sim::HandsChange::default(),
    };
    let winged = game_protocol::BoundedList::new(vec![winged]).unwrap();
    app.world_mut()
        .entity_mut(player)
        .insert(game_sim::Statuses(winged));
    app.insert_resource(game_sim::Tick(4));
    app.world_mut().resource_mut::<FlyToggle>().seed(true);
    assert_eq!(buttons(&mut app), MoveInput::FLY);
    app.insert_resource(game_sim::Tick(5));
    assert_eq!(buttons(&mut app), 0, "over: not sent");
}

/// A local player that appears flying (restored by the server) starts with the
/// toggle on, so the fly bit is sent from the first tick and it does not fall; one that
/// appears on the ground starts with it off, whatever an earlier session left.
/// ADR 0031: the server's answer to `/noclip` turns the toggle; `on` also
/// turns flight on; a refusal changes nothing; without the ability nothing is sent.
#[test]
fn the_answer_to_noclip_turns_the_noclip_toggle() {
    use game_protocol::{CommandFailure, ReplyText};

    let mut app = App::new();
    app.init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<TargetedBlock>()
        .add_plugins(plugin);
    app.world_mut().spawn(OrbitCamera::default());
    let player = app
        .world_mut()
        .spawn((
            MoveState::default(),
            LocalPlayer,
            MoveActionState::default(),
            LocalInputMarker::default(),
            MoveAbilities {
                fly: true,
                noclip: true,
                ..MoveAbilities::default()
            },
        ))
        .id();
    let reply = |app: &mut App, outcome: CommandOutcome| {
        app.world_mut().write_message(CommandReplied {
            request_id: 1,
            outcome,
        });
        app.world_mut().run_schedule(FixedPreUpdate);
        app.world().get::<MoveActionState>(player).unwrap().0.0
    };
    let done = |key: &str| CommandOutcome::Done(ReplyText::new(key, &[]));
    let sent = reply(&mut app, done("mossholm.noclip.on"));
    assert_eq!(
        (sent.buttons, sent.modes),
        (MoveInput::FLY, MoveInput::NOCLIP)
    );
    let refused = CommandOutcome::Failed {
        failure: CommandFailure::Refused(ReplyText::new("mossholm.noclip.off", &[])),
        start: 0,
        end: 0,
    };
    let sent = reply(&mut app, refused);
    assert_eq!(sent.modes, MoveInput::NOCLIP, "a refusal changes nothing");
    let sent = reply(&mut app, done("mossholm.noclip.off"));
    assert_eq!(
        (sent.buttons, sent.modes),
        (MoveInput::FLY, 0),
        "flight kept"
    );
    // Without the ability the toggle turns off and stays off.
    let _ = reply(&mut app, done("mossholm.noclip.on"));
    app.world_mut()
        .get_mut::<MoveAbilities>(player)
        .unwrap()
        .noclip = false;
    app.world_mut().run_schedule(FixedPreUpdate);
    app.world_mut()
        .get_mut::<MoveAbilities>(player)
        .unwrap()
        .noclip = true;
    app.world_mut().run_schedule(FixedPreUpdate);
    let sent = app.world().get::<MoveActionState>(player).unwrap().0.0;
    assert_eq!(sent.modes, 0, "a revoked ability does not come back on");
}

#[test]
fn the_fly_toggle_starts_from_the_appearing_players_flying_mode() {
    let mut app = App::new();
    app.init_resource::<ButtonInput<KeyCode>>()
        .init_resource::<ButtonInput<MouseButton>>()
        .init_resource::<TargetedBlock>()
        .add_plugins(plugin);
    app.world_mut().spawn(OrbitCamera::default());
    let flying = MoveState {
        prev_buttons: MoveInput::FLY,
        ..MoveState::default()
    };
    let player = app
        .world_mut()
        .spawn((
            flying,
            LocalPlayer,
            MoveActionState::default(),
            LocalInputMarker::default(),
            MoveAbilities {
                fly: true,
                ..MoveAbilities::default()
            },
        ))
        .id();
    app.world_mut().run_schedule(FixedPreUpdate);
    let sent = app.world().get::<MoveActionState>(player).unwrap().0.0;
    assert_eq!(sent.buttons, MoveInput::FLY, "flying from the first tick");

    // A later appearance on the ground (a reconnection): the toggle starts off.
    app.world_mut().despawn(player);
    let grounded = app
        .world_mut()
        .spawn((
            MoveState::default(),
            LocalPlayer,
            MoveActionState::default(),
            LocalInputMarker::default(),
            MoveAbilities {
                fly: true,
                ..MoveAbilities::default()
            },
        ))
        .id();
    app.world_mut().run_schedule(FixedPreUpdate);
    let sent = app.world().get::<MoveActionState>(grounded).unwrap().0.0;
    assert_eq!(sent.buttons, 0);
}

/// Failed before: a game started at the fly speed of the one before.
#[test]
fn the_fly_speed_is_forgotten_with_the_session() {
    use crate::app_state::AppState;

    let mut app = App::new();
    app.add_plugins((MinimalPlugins, crate::app_state::plugin, plugin));
    app.world_mut()
        .resource_mut::<FlySpeed>()
        .scroll(3.0, game_sim::FLY_SPEED_MAX);
    app.world_mut().run_schedule(OnExit(AppState::Session));
    assert_eq!(*app.world().resource::<FlySpeed>(), FlySpeed::default());
}

#[test]
fn the_fly_speed_level_steps_per_whole_line_within_the_grant() {
    let mut speed = FlySpeed::default();
    assert_eq!(speed.level(), 0);
    assert!(!speed.scroll(0.4, 6), "less than a line");
    assert!(speed.scroll(0.6, 6), "a whole line");
    assert_eq!(speed.level(), 1);
    assert!(!speed.scroll(3.0, 1), "already at the grant");
    assert!(speed.scroll(-2.5, 1));
    assert_eq!(speed.level(), -1);
    // Junk deltas change nothing.
    for junk in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(!speed.scroll(junk, 6));
        assert_eq!(speed.level(), -1);
    }
    // The half line left over from -2.5 still counts.
    assert!(speed.scroll(-0.5, 6));
    assert_eq!(speed.level(), -2);
}
