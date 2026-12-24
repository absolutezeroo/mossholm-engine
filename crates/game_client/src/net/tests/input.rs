//! The local player: the replicated player that becomes it, its input written each tick, and the
//! free camera that takes the keys.

use bevy::prelude::*;
use game_net::replicated_player;
use game_sim::{PlayerInput, PrevSimPos, SimPos, player_bundle};
use game_voxel::SubBlockPos;
use lightyear::prelude::{NetworkTarget, PeerId, Replicate};

use super::{CLIENT_ID, Net};
use crate::character::Character;
use crate::player::camera::CameraTarget;
use crate::player::control::LocalPlayer;

#[test]
fn the_predicted_player_becomes_the_local_player() {
    let mut net = Net::new();
    let feet = SubBlockPos::new(100, 200, 300);
    let link = net.link;
    let server_world = net.server.world_mut();
    server_world.spawn((
        player_bundle(feet),
        replicated_player(link, PeerId::Netcode(CLIENT_ID)),
    ));
    // Another client's player: replicated to us, not predicted.
    server_world.spawn((
        player_bundle(SubBlockPos::new(0, 0, 0)),
        Replicate::to_clients(NetworkTarget::All),
    ));

    let players = |net: &mut Net| {
        net.client
            .world_mut()
            .query_filtered::<Entity, With<SimPos>>()
            .iter(net.client.world())
            .collect::<Vec<_>>()
    };
    net.step_until(|net| players(net).len() == 2);
    let world = net.client.world_mut();
    let mut local = world.query_filtered::<(Entity, &PrevSimPos, &Transform), (
        With<Character>,
        With<LocalPlayer>,
        With<CameraTarget>,
        With<PlayerInput>,
    )>();
    let (local_entity, prev, transform) = local.single(world).unwrap();
    assert_eq!(prev.0, feet, "drawn from where it is, not from the origin");
    assert_eq!(
        transform.translation,
        crate::coords::sub_block_to_vec3(feet)
    );

    let remote = players(&mut net)
        .into_iter()
        .find(|&e| e != local_entity)
        .unwrap();
    let world = net.client.world();
    assert!(world.get::<Transform>(remote).is_some() && world.get::<Character>(remote).is_some());
    assert!(world.get::<LocalPlayer>(remote).is_none());
    assert!(
        world.get::<PlayerInput>(remote).is_none(),
        "only the local player is simulated on the client"
    );
}

/// Steps the apps and checks the client simulated exactly one tick: the input checks below
/// read the input of that tick.
fn one_tick(net: &mut Net) {
    let tick = |net: &Net| net.client.world().resource::<game_sim::Tick>().0;
    let before = tick(net);
    net.step();
    assert_eq!(tick(net), before.wrapping_add(1), "one tick per step");
}

/// The sampled input reaches the local player's networked input: a tap released before any
/// tick read the key (jump latch) jumps exactly once, a held jump is sent at every tick.
#[test]
fn input_is_written_for_the_local_player() {
    use game_net::{LocalInputMarker, MoveActionState};
    use game_protocol::MoveInput;

    use crate::player::camera::OrbitCamera;
    use crate::player::control::JumpLatch;

    let mut net = Net::with_client(|app| {
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<crate::player::aim::TargetedBlock>()
            // Read by `scroll_fly_speed` (fly speed level, ADR 0026 amendment); Bevy's
            // `InputPlugin` would insert them.
            .init_resource::<bevy::input::mouse::AccumulatedMouseScroll>()
            .init_resource::<bevy::input::mouse::MouseScrollPixelsPerLine>()
            .add_plugins(crate::player::control::plugin);
        app.world_mut().spawn(OrbitCamera::default());
    });
    let link = net.link;
    net.server.world_mut().spawn((
        player_bundle(SubBlockPos::new(0, 0, 0)),
        replicated_player(link, PeerId::Netcode(CLIENT_ID)),
    ));
    let find = |net: &mut Net| {
        net.client
            .world_mut()
            .query_filtered::<Entity, With<LocalInputMarker>>()
            .iter(net.client.world())
            .next()
    };
    net.step_until(|net| find(net).is_some());
    let player = find(&mut net).unwrap();

    // Pressed and released between two ticks: only the latch remembers it.
    net.client.world_mut().resource_mut::<JumpLatch>().press();
    one_tick(&mut net);
    let buttons = |net: &Net| {
        net.client
            .world()
            .get::<MoveActionState>(player)
            .unwrap()
            .0
            .0
            .buttons
    };
    assert_eq!(buttons(&net) & MoveInput::JUMP, MoveInput::JUMP);
    one_tick(&mut net);
    assert_eq!(buttons(&net) & MoveInput::JUMP, 0, "a tap jumps once");

    // Held: sent at every tick.
    net.client
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::Space);
    for _ in 0..3 {
        one_tick(&mut net);
        assert_eq!(buttons(&net) & MoveInput::JUMP, MoveInput::JUMP);
    }
}

/// F4 detaches the camera where the orbit camera is; while free, the movement keys move the
/// camera and the input is still sent each tick, with no button; F4 again puts the orbit
/// camera back.
#[test]
fn the_free_camera_takes_the_keys_and_gives_the_orbit_camera_back() {
    use bevy::camera_controller::free_camera::FreeCameraState;
    use bevy::input::mouse::{
        AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollPixelsPerLine,
    };
    use bevy::input::touch::Touches;
    use game_net::{LocalInputMarker, MoveActionState};
    use game_protocol::MoveInput;

    use crate::player::camera::OrbitCamera;

    let mut net = Net::with_client(|app| {
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseMotion>()
            .init_resource::<AccumulatedMouseScroll>()
            .init_resource::<MouseScrollPixelsPerLine>()
            .init_resource::<Touches>()
            .init_resource::<crate::player::aim::TargetedBlock>()
            .add_plugins((
                crate::player::camera::plugin,
                crate::player::control::plugin,
                crate::debug::free_camera::plugin,
            ));
        app.world_mut()
            .spawn((Camera::default(), OrbitCamera::default()));
    });
    let link = net.link;
    net.server.world_mut().spawn((
        player_bundle(SubBlockPos::new(0, 0, 0)),
        replicated_player(link, PeerId::Netcode(CLIENT_ID)),
    ));
    let find = |net: &mut Net| {
        net.client
            .world_mut()
            .query_filtered::<Entity, With<LocalInputMarker>>()
            .iter(net.client.world())
            .next()
    };
    net.step_until(|net| find(net).is_some());
    let player = find(&mut net).unwrap();
    let camera = net
        .client
        .world_mut()
        .query_filtered::<Entity, With<OrbitCamera>>()
        .single(net.client.world())
        .unwrap();
    let buttons = |net: &Net| {
        net.client
            .world()
            .get::<MoveActionState>(player)
            .unwrap()
            .0
            .0
            .buttons
    };
    let transform = |net: &Net| *net.client.world().get::<Transform>(camera).unwrap();
    let free = |net: &Net| {
        net.client
            .world()
            .get::<FreeCameraState>(camera)
            .unwrap()
            .enabled
    };
    let tap = |net: &mut Net, key| {
        net.client
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(key);
        one_tick(net);
        net.client
            .world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset(key);
    };

    // Attached: W walks.
    net.client
        .world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::KeyW);
    one_tick(&mut net);
    assert_eq!(buttons(&net), MoveInput::FORWARD);
    assert!(!free(&net));
    let orbit = transform(&net);
    assert_ne!(orbit, Transform::default(), "the orbit camera was placed");

    // F4 with W still held: the camera is free, the input empty, and W flies the camera.
    tap(&mut net, KeyCode::F4);
    assert!(free(&net));
    assert_eq!(buttons(&net), 0, "the player stands still");
    let state = net.client.world().get::<FreeCameraState>(camera).unwrap();
    let (yaw, pitch, _) = orbit.rotation.to_euler(EulerRot::YXZ);
    assert!((state.yaw - yaw).abs() < 1e-5 && (state.pitch - pitch).abs() < 1e-5);
    for _ in 0..3 {
        one_tick(&mut net);
        assert_eq!(buttons(&net), 0);
    }
    let flown = transform(&net);
    assert!(
        flown.translation.distance(orbit.translation) > 0.1,
        "the free camera moved: {flown:?}"
    );
    assert_eq!(flown.rotation, orbit.rotation, "no mouse, no turn");

    // F4 again: the orbit camera is back where it was (the player did not move), and W walks.
    tap(&mut net, KeyCode::F4);
    assert!(!free(&net));
    assert_eq!(buttons(&net), MoveInput::FORWARD);
    let back = transform(&net);
    assert!(
        back.translation.abs_diff_eq(orbit.translation, 1e-4),
        "{back:?} vs {orbit:?}"
    );
    assert!(back.rotation.abs_diff_eq(orbit.rotation, 1e-6));
}
