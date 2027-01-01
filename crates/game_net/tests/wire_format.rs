//! Golden wire format of what `game_net` puts on the wire besides `game_protocol`'s messages:
//! the replicated `game_sim` components (lightyear serializes them with postcard), the input
//! type, and lightyear's registration order (channels, messages and components are numbered
//! in that order, and the type names are hashed into lightyear's protocol check).
//!
//! If a snapshot here changes, the wire format changed: bump `PROTOCOL_VERSION`, add a
//! `PROTOCOL_CHANGELOG.md` entry, and have a human review the snapshot
//! (`cargo xtask protocol-check` enforces it).

#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test]: encoding fixed-size values into a Vec cannot fail"
)]

use bevy::prelude::*;
use game_net::{
    Act, EmotePlayed, MoveAction, NetClientPlugin, NetServerPlugin, PRE_GAME_RESEND_MIN_DELAY,
    PlayerAction, PlayerEmote, PlayerGaze, PlayerHand, PlayerHurt, PlayerWorn,
};
use game_protocol::{ContentName, EmoteName, MoveInput};
use game_sim::{
    BodyChange, BodyId, BodyState, HandsChange, MoveAbilities, MoveState, PlayerMode, Posture,
    SimPos, SimVel, Status, Statuses,
};
use game_voxel::{ItemTypeId, SUB_BLOCK_UNITS, SubBlockPos};
use lightyear::prelude::{ChannelMode, ChannelRegistry, ComponentRegistry, MessageRegistry};
use serde::Serialize;

fn hex<T: Serialize>(value: &T) -> String {
    let bytes = postcard::to_stdvec(value).unwrap();
    let hex: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    hex.join(" ")
}

/// Representative positions: origin, one block, negative coordinates (zigzag), and the
/// `i32` extremes (5-byte varints).
const POSITIONS: [SubBlockPos; 5] = [
    SubBlockPos::new(0, 0, 0),
    SubBlockPos::new(SUB_BLOCK_UNITS, 64 * SUB_BLOCK_UNITS, -SUB_BLOCK_UNITS),
    SubBlockPos::new(-1, -64, 63),
    SubBlockPos::new(-123_456_789, 2_000, -2_049),
    SubBlockPos::new(i32::MAX, i32::MIN, -i32::MAX),
];

#[test]
fn golden_component_bytes() {
    let mut dump = String::new();
    for pos in POSITIONS {
        dump += &format!("SimPos({pos:?}) -> {}\n", hex(&SimPos(pos)));
    }
    for vel in POSITIONS {
        dump += &format!("SimVel({vel:?}) -> {}\n", hex(&SimVel(vel)));
    }
    let states = [
        MoveState::default(),
        MoveState {
            on_ground: true,
            coyote_ticks: 3,
            jump_buffer_ticks: 4,
            prev_buttons: MoveInput::FORWARD | MoveInput::JUMP,
            prev_modes: 0,
            jumping: false,
        },
        MoveState {
            on_ground: true,
            coyote_ticks: u8::MAX,
            jump_buffer_ticks: u8::MAX,
            prev_buttons: u8::MAX,
            prev_modes: 0,
            // v20 (ADR 0055): rising from a jump that letting go cuts short.
            jumping: true,
        },
        // v13 (ADR 0031): the modes in effect, one raw byte (noclip = bit 0).
        MoveState {
            on_ground: false,
            coyote_ticks: 0,
            jump_buffer_ticks: 0,
            prev_buttons: MoveInput::FLY,
            prev_modes: MoveInput::NOCLIP,
            jumping: false,
        },
    ];
    for state in states {
        dump += &format!("{state:?} -> {}\n", hex(&state));
    }
    let abilities = [
        MoveAbilities::default(),
        MoveAbilities {
            fly: true,
            max_fly_speed: 0,
            noclip: false,
            inert: false,
            aloft: false,
        },
        // v6 (ADR 0026 amendment): the granted maximum fly speed level, one raw byte.
        MoveAbilities {
            fly: true,
            max_fly_speed: game_sim::FLY_SPEED_MAX,
            noclip: false,
            inert: false,
            aloft: false,
        },
        MoveAbilities {
            fly: false,
            max_fly_speed: game_sim::FLY_SPEED_MIN,
            noclip: false,
            inert: false,
            aloft: false,
        },
        // v13 (ADR 0031): may noclip, one byte.
        MoveAbilities {
            fly: true,
            max_fly_speed: game_sim::FLY_SPEED_MAX,
            noclip: true,
            inert: false,
            aloft: false,
        },
        // v57 (ADR 0099): flies all the time, one byte.
        MoveAbilities {
            fly: true,
            aloft: true,
            ..MoveAbilities::default()
        },
    ];
    for abilities in abilities {
        dump += &format!("{abilities:?} -> {}\n", hex(&abilities));
    }
    // v20 (ADR 0055): the body's id, a varint, and the posture's index.
    let bodies = [
        BodyState::default(),
        BodyState {
            body: BodyId(1),
            posture: Posture::Sneaking,
        },
        BodyState {
            body: BodyId(300),
            posture: Posture::Swimming,
        },
        BodyState {
            body: BodyId(u16::MAX),
            posture: Posture::Flying,
        },
    ];
    for body in bodies {
        dump += &format!("{body:?} -> {}\n", hex(&body));
    }
    let inputs = [
        MoveInput::default(),
        MoveInput {
            yaw: 128,
            buttons: MoveInput::FORWARD | MoveInput::SPRINT,
            fly_speed: 0,
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: u16::MAX,
            buttons: u8::MAX,
            fly_speed: i8::MIN,
            modes: 0,
            pitch: 0,
        },
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY | MoveInput::JUMP,
            fly_speed: 0,
            modes: 0,
            pitch: 0,
        },
        // v6: a requested fly speed level (ADR 0026 amendment).
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY | MoveInput::FORWARD,
            fly_speed: -3,
            modes: 0,
            pitch: 0,
        },
        // v13 (ADR 0031): held modes, one raw byte (noclip = bit 0).
        MoveInput {
            yaw: 0,
            buttons: MoveInput::FLY,
            fly_speed: 0,
            modes: MoveInput::NOCLIP,
            pitch: 0,
        },
        // v23 (ADR 0074): the camera's pitch, one raw byte.
        MoveInput {
            yaw: 0,
            buttons: 0,
            fly_speed: 0,
            modes: 0,
            pitch: -127,
        },
    ];
    for input in inputs {
        // `serde(transparent)`: the input lightyear sends is exactly a `MoveInput`.
        assert_eq!(hex(&MoveAction(input)), hex(&input));
        dump += &format!("MoveAction({input:?}) -> {}\n", hex(&MoveAction(input)));
    }
    // The look as the server replicates it (ADR 0043 amendment of 2026-12-21): a newtype, so
    // exactly the bytes of the `Appearance` inside.
    let name = |text: &str| game_protocol::LookName::new(text).unwrap();
    let look = game_net::PlayerAppearance(game_protocol::Appearance {
        shape: name("slim"),
        layers: game_protocol::BoundedList::new(vec![game_protocol::LayerChoice {
            category: name("hair"),
            layer: name("hair/long"),
        }])
        .unwrap(),
        colors: game_protocol::BoundedList::new(vec![game_protocol::ColorChoice {
            channel: name("hair"),
            entry: 3,
        }])
        .unwrap(),
        parts: game_protocol::BoundedList::new(vec![name("my_mod:wings")]).unwrap(),
    });
    dump += &format!(
        "PlayerAppearance(slim, hair: hair/long, hair: 3, my_mod:wings) -> {}\n",
        hex(&look)
    );
    // v23 (ADR 0074): where a player looks, two raw bytes, and what it does.
    let looks = [
        PlayerGaze::default(),
        PlayerGaze {
            yaw: 255,
            pitch: -127,
        },
    ];
    for look in looks {
        dump += &format!("{look:?} -> {}\n", hex(&look));
    }
    let actions = [
        PlayerAction::default(),
        PlayerAction {
            act: Act::Mining {
                since: 300,
                needed: 45,
            },
            broken: 200,
            used: 130,
            consumed: 7,
            struck: 9,
        },
        PlayerAction {
            act: Act::Mining {
                since: u32::MAX,
                needed: u16::MAX,
            },
            broken: u8::MAX,
            used: u8::MAX,
            consumed: u8::MAX,
            struck: u8::MAX,
        },
        // v48 (ADR 0086).
        PlayerAction {
            act: Act::Consuming {
                since: 300,
                needed: 48,
            },
            broken: 1,
            used: 2,
            consumed: 3,
            struck: 4,
        },
        // v82 (ADR 0106).
        PlayerAction {
            act: Act::Drawing {
                since: 300,
                needed: 30,
            },
            broken: 1,
            used: 2,
            consumed: 3,
            struck: 4,
        },
    ];
    for action in actions {
        dump += &format!("{action:?} -> {}\n", hex(&action));
    }
    // v83 (ADR 0107): whether it is improved, one raw byte.
    for (item, improved) in [
        (None, false),
        (Some(ItemTypeId(300)), false),
        (Some(ItemTypeId(300)), true),
    ] {
        let hand = PlayerHand { item, improved };
        dump += &format!("{hand:?} -> {}\n", hex(&hand));
    }
    // v64 (ADR 0100): what a player wears, a count and the items' numbers.
    // v84 (ADR 0107): then which are improved, a bit each.
    for numbers in [Vec::new(), vec![2, 300]] {
        let worn = PlayerWorn::of(numbers.iter().map(|&item| (ItemTypeId(item), item == 300)));
        let each = worn.each().map(|(item, improved)| (item.0, improved));
        assert!(each.eq(numbers.iter().map(|&item| (item, item == 300))));
        dump += &format!("PlayerWorn {numbers:?} -> {}\n", hex(&worn));
    }
    let played = |since, still| EmotePlayed {
        emote: EmoteName::new("my_mod:bow").unwrap(),
        since,
        still,
    };
    for played in [None, Some(played(300, false)), Some(played(u32::MAX, true))] {
        let emote = PlayerEmote { played };
        dump += &format!("{emote:?} -> {}\n", hex(&emote));
    }
    // v57 (ADR 0099): the mode's number, one raw byte.
    for mode in [PlayerMode(0), PlayerMode(200)] {
        dump += &format!("{mode:?} -> {}\n", hex(&mode));
    }
    // v45 (ADR 0086): what lasts on a player.
    let status = |times, until, body, hands| Status {
        name: ContentName::new("my_mod:slow").unwrap(),
        times,
        until,
        body,
        hands,
    };
    let slower = BodyChange {
        walk: -30,
        sprint: 1,
        jump: 100,
        gravity: -80,
        climb: 2,
        swim: 3,
        fly: -4,
        cannot: BodyChange::NO_SPRINT | BodyChange::NO_FLY,
        // v65: gliding, and what it may do.
        glide: 25,
        glide_fall: -20,
        can: BodyChange::CAN_GLIDE,
    };
    // v63: and of the hands; v74: how fast they strike, its last.
    let defter = HandsChange {
        mine: 30,
        reach: -4096,
        recover: -20,
    };
    let held = [
        status(1, None, BodyChange::default(), HandsChange::default()),
        status(3, Some(300), slower, defter),
    ];
    for held in [Vec::new(), held.to_vec()] {
        let names = held.len();
        let held = Statuses(game_protocol::BoundedList::new(held).unwrap());
        dump += &format!("Statuses, {names} of them -> {}\n", hex(&held));
    }
    // v47 (ADR 0086): the harm that struck a player.
    let struck = PlayerHurt {
        by: ContentName::new("my_mod:burn"),
        times: 200,
    };
    for hurt in [PlayerHurt::default(), struck] {
        dump += &format!("{hurt:?} -> {}\n", hex(&hurt));
    }
    insta::assert_snapshot!(dump);
}

/// Every type lightyear numbers, in net id order, as `ProtocolPlugin` (after lightyear's own
/// plugins) actually registered it. Read from the registries, so it cannot drift from the code.
fn registration_order(mut app: App) -> String {
    app.finish();
    app.cleanup();
    let world = app.world();
    // Net ids are dense from 0: stop at the first unknown one.
    let ids = || 0..=u16::MAX;
    let mut dump = String::from("channels:\n");
    let channels = world.resource::<ChannelRegistry>();
    let map = channels.kind_map();
    for (id, kind) in ids().map_while(|id| map.kind(id).map(|k| (id, *k))) {
        let mode = format!("{:?}", channels.settings(kind).unwrap().mode);
        let mode = mode.split('(').next().unwrap();
        dump += &format!("  {id}: {} {mode}\n", map.name(&kind).unwrap());
    }
    dump += "messages:\n";
    let map = &world.resource::<MessageRegistry>().kind_map;
    for (id, kind) in ids().map_while(|id| map.kind(id).map(|k| (id, k))) {
        dump += &format!("  {id}: {}\n", map.name(kind).unwrap());
    }
    dump += "components:\n";
    let map = &world.resource::<ComponentRegistry>().kind_map;
    for (id, kind) in ids().map_while(|id| map.kind(id).map(|k| (id, k))) {
        dump += &format!("  {id}: {}\n", map.name(kind).unwrap());
    }
    dump
}

#[test]
fn golden_registration_order() {
    let mut server = App::new();
    server.add_plugins((MinimalPlugins, NetServerPlugin));
    let mut client = App::new();
    client.add_plugins((MinimalPlugins, NetClientPlugin));
    let server = registration_order(server);
    // Both peers must number everything identically, or they decode each other's ids wrongly.
    assert_eq!(registration_order(client), server);
    insta::assert_snapshot!(server);
}

/// The pre-game channel keeps its minimum resend delay (protocol v9): without it, a handshake
/// message lost before the first pong waits for the RTT estimate to be resent.
#[test]
fn the_pre_game_channel_has_its_minimum_resend_delay() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, NetServerPlugin));
    app.finish();
    app.cleanup();
    let channels = app.world().resource::<ChannelRegistry>();
    let map = channels.kind_map();
    let kind = (0..=u16::MAX)
        .map_while(|id| map.kind(id).copied())
        .find(|kind| {
            map.name(kind)
                .is_some_and(|name| name.ends_with("::PreGameChannel"))
        })
        .unwrap();
    let ChannelMode::OrderedReliable(reliable) = &channels.settings(kind).unwrap().mode else {
        panic!("the pre-game channel is ordered reliable");
    };
    assert_eq!(reliable.rtt_resend_min_delay, PRE_GAME_RESEND_MIN_DELAY);
}
