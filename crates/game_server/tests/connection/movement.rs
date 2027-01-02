//! Movement on the server: walking, flying and noclip, each from the player's rights.

use game_persistence::IdentityKey;
use game_protocol::MoveInput;
use game_server::{DefaultRoleFlight, LinkIdentity, ServerRights, SpawnPoint};
use game_server::{MainState as _, RealmBlocks};
use game_sim::{BodyMotion, FLY_SPEED_MAX, MoveAbilities, MoveState, SimVel};

use crate::support::{Net, NetOptions, hold_buttons, hold_input, hold_move, server_player};

#[test]
fn forward_input_moves_the_player_on_the_server() {
    let mut net = Net::new();
    net.own_player();
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    hold_buttons(&mut net, MoveInput::FORWARD);
    net.steps(30);

    let players = net.server_players();
    let [(_, pos)] = players.as_slice() else {
        panic!("one player expected: {players:?}");
    };
    // Forward at yaw 0 is -z. The input arrives after a few ticks of input delay; the
    // terrain ahead may stop the player (seed 7: a step up after 0.2 block), so this checks
    // the direction, not the distance. Nothing else moves the player horizontally.
    assert!(pos.0.z < spawn.z, "{pos:?} from {spawn:?}");
    assert_eq!(pos.0.x, spawn.x);
}

/// ADR 0026: a client holding FLY without the server's permission does not fly: the server
/// simulates a plain jump (once, held JUMP never jumps again) and the player lands back.
#[test]
fn fly_bit_without_the_capability_does_not_fly() {
    let mut net = Net::new();
    let player = net.own_player();
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    hold_buttons(&mut net, MoveInput::FLY | MoveInput::JUMP);
    net.steps(90);

    let (pos, state, abilities) = server_player(&mut net);
    assert!(!abilities.fly, "not granted by default");
    assert!(!state.flying());
    assert_eq!(pos.0, spawn, "jumped once and landed back on the spawn");
    // The client's prediction agrees: it never had the capability either.
    assert_eq!(
        net.client.world().get::<MoveAbilities>(player),
        Some(&MoveAbilities::default())
    );
}

/// ADR 0026: with the server's permission, the same input flies up on the server, and the
/// capability is replicated to the client's predicted player.
#[test]
fn fly_bit_with_the_capability_flies_on_the_server() {
    let mut net = Net::with(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: 0,
        },
        allow_cheats: true,
        ..NetOptions::default()
    });
    let player = net.own_player();
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    assert_eq!(
        net.client.world().get::<MoveAbilities>(player),
        Some(&MoveAbilities {
            fly: true,
            max_fly_speed: 0,
            noclip: false,
            inert: false,
            aloft: false,
        }),
        "replicated with the player"
    );
    hold_buttons(&mut net, MoveInput::FLY | MoveInput::JUMP);
    net.steps(90);

    let (pos, state, abilities) = server_player(&mut net);
    assert!(abilities.fly);
    assert!(state.flying());
    // ≈ 7.5 blocks/s up for most of 3 s, minus the input delay: well above a jump.
    assert!(
        pos.0.y > spawn.y + 10 * game_voxel::SUB_BLOCK_UNITS,
        "{pos:?} from {spawn:?}"
    );
    assert_eq!((pos.0.x, pos.0.z), (spawn.x, spawn.z), "straight up");
}

/// ADR 0031: the owner of a world that allows cheats holds `mossholm.noclip` and
/// flies down through the ground on the server; a player that may fly but not noclip, sending
/// the same input (the noclip bit included), lands on it.
#[test]
fn noclip_goes_through_the_ground_on_the_server_with_its_capability_only() {
    for host_link in [true, false] {
        let mut net = Net::with(NetOptions {
            flight: DefaultRoleFlight {
                fly: true,
                max_fly_speed: 0,
            },
            allow_cheats: true,
            host_link,
            ..NetOptions::default()
        });
        let _ = net.own_player();
        let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
        hold_move(
            &mut net,
            MoveInput {
                yaw: 0,
                buttons: MoveInput::FLY | MoveInput::SNEAK,
                fly_speed: 0,
                modes: MoveInput::NOCLIP,
                pitch: 0,
            },
        );
        net.steps(90);
        let (pos, state, abilities) = server_player(&mut net);
        let u = game_voxel::SUB_BLOCK_UNITS;
        assert_eq!(abilities.noclip, host_link, "replicated grant");
        if host_link {
            assert!(state.noclipping());
            assert!(pos.0.y < spawn.y - 3 * u, "{pos:?} from {spawn:?}");
        } else {
            assert!(!state.noclipping());
            assert!(pos.0.y > spawn.y - u, "{pos:?} from {spawn:?}");
        }
    }
}

/// ADR 0031 (trap 2 of the research): the owner noclips down into the ground,
/// then loses noclip (its link's rights replaced by a guest's, as a `/role` would): the server
/// moves it out of the blocks at once, and it never ends a tick inside them again while it
/// flies on with the same input.
#[test]
fn a_noclipper_losing_noclip_underground_is_moved_out_on_the_server() {
    let mut net = Net::with(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: 0,
        },
        allow_cheats: true,
        host_link: true,
        ..NetOptions::default()
    });
    let _ = net.own_player();
    let spawn = net.server.world().main_state::<SpawnPoint>().unwrap().0;
    hold_move(
        &mut net,
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY | MoveInput::SNEAK,
            fly_speed: 0,
            modes: MoveInput::NOCLIP,
            pitch: 0,
        },
    );
    let inside = |net: &mut Net| {
        let (pos, _, _) = server_player(net);
        let world = net.server.world();
        game_sim::overlaps_solid(
            world.main_state::<RealmBlocks>().unwrap(),
            &world.resource::<game_sim::Blocks>().0,
            BodyMotion::DEFAULT.aabb(pos.0),
        )
    };
    net.step_until(|net| {
        let (pos, _, _) = server_player(net);
        pos.0.y < spawn.y - 4 * game_voxel::SUB_BLOCK_UNITS && inside(net)
    });
    let guest = net
        .server
        .world()
        .resource::<ServerRights>()
        .rights_of(game_persistence::IdentityProvider::DevClient);
    net.server.world_mut().entity_mut(net.link).insert(guest);
    net.steps(1);
    assert!(!inside(&mut net), "moved out in the tick of the change");
    for _ in 0..30 {
        net.steps(1);
        assert!(!inside(&mut net));
    }
    let (_, state, abilities) = server_player(&mut net);
    assert!(!abilities.noclip && !state.noclipping());
}

/// ADR 0026, integrated server: the link marked [`HostLink`] only,
/// resolved to the `local_host` identity, is the owner, which holds `mossholm.fly` at every speed
/// level without `allow_flight`, in a world that allows cheats only (flying is one). The test
/// client's netcode id is 1, what the host used to be recognised by: without the marker it is
/// a development client of the default role and does not fly.
#[test]
fn the_host_alone_may_fly() {
    for (host_link, allow_cheats, granted) in [
        (true, true, true),
        (false, true, false),
        (true, false, false),
    ] {
        let mut net = Net::with(NetOptions {
            allow_cheats,
            host_link,
            ..NetOptions::default()
        });
        let player = net.own_player();
        let identity = net.server.world().get::<LinkIdentity>(net.link).cloned();
        let expected = if host_link {
            IdentityKey::local_host()
        } else {
            IdentityKey::dev_client(1)
        };
        assert_eq!(
            identity,
            Some(LinkIdentity(expected)),
            "host link {host_link}"
        );
        let (_, _, abilities) = server_player(&mut net);
        let case = format!("host link {host_link}, cheats {allow_cheats}");
        assert_eq!(abilities.fly, granted, "{case}");
        // The host may fly at every speed level; the others keep the default abilities.
        let max = if granted { FLY_SPEED_MAX } else { 0 };
        assert_eq!(abilities.max_fly_speed, max, "{case}");
        assert_eq!(
            net.client.world().get::<MoveAbilities>(player),
            Some(&abilities),
            "replicated"
        );
    }
}

/// Holds FLY + JUMP requesting the fastest fly speed level for `ticks` ticks, and returns
/// the highest upward speed the **server** simulated for the player, and its final state.
fn fastest_climb(net: &mut Net, ticks: usize) -> (i32, MoveState) {
    hold_input(net, MoveInput::FLY | MoveInput::JUMP, i8::MAX);
    let mut fastest = 0;
    for _ in 0..ticks {
        net.steps(1);
        let world = net.server.world_mut();
        let speeds: Vec<i32> = world
            .query::<&SimVel>()
            .iter(world)
            .map(|vel| vel.0.y)
            .collect();
        fastest = speeds.into_iter().fold(fastest, i32::max);
    }
    let (_, state, _) = server_player(net);
    (fastest, state)
}

/// The base fly speed level's vertical top speed, the fixed point of the fly drag:
/// `a / (1 − momentum)`, in units per tick.
fn base_fly_top_speed() -> i32 {
    let fly = BodyMotion::DEFAULT.fly;
    fly.vertical_accel * (1 << 16) / ((1 << 16) - fly.momentum)
}

/// ADR 0026 amendment (fly speed levels): a client requesting a level above its grant flies
/// on the server at the granted maximum only. Here the grant is the base level, so the upward
/// speed never exceeds the base vertical top speed (≈ 1025 units/tick), although the input
/// asks for 8 times that.
#[test]
fn a_fly_speed_above_the_grant_flies_at_the_grant_only() {
    let mut net = Net::with(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: 0,
        },
        allow_cheats: true,
        ..NetOptions::default()
    });
    net.own_player();
    let (fastest, state) = fastest_climb(&mut net, 60);
    assert!(state.flying());
    let base_top = base_fly_top_speed();
    assert!(
        fastest > base_top * 9 / 10 && fastest <= base_top,
        "{fastest} against the base top speed {base_top}"
    );
}

/// The same request with the fastest level granted is honoured: the cap above is the grant,
/// not a lower ceiling elsewhere.
#[test]
fn a_granted_fly_speed_is_honoured_on_the_server() {
    let mut net = Net::with(NetOptions {
        flight: DefaultRoleFlight {
            fly: true,
            max_fly_speed: FLY_SPEED_MAX,
        },
        allow_cheats: true,
        ..NetOptions::default()
    });
    let player = net.own_player();
    assert_eq!(
        net.client
            .world()
            .get::<MoveAbilities>(player)
            .map(|abilities| abilities.max_fly_speed),
        Some(FLY_SPEED_MAX),
        "replicated with the player"
    );
    // A few ticks of the fastest climb (≈ 2 blocks per tick at its top) already exceed
    // twice the base top speed; few enough to stay in the generated spawn area.
    let (fastest, _) = fastest_climb(&mut net, 20);
    assert!(fastest > 2 * base_fly_top_speed(), "{fastest}");
}
