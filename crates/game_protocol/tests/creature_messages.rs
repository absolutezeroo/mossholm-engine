//! Wire format tests for the creatures (ADR 0096): `CreaturesToClient`; round trip, golden bytes, maximum
//! size, rejection.

#[path = "support/wire.rs"]
mod wire;

use game_protocol::{
    ActName, BoundedList, CreatureEvent, CreatureId, CreatureName, CreatureState,
    CreaturesToClient, Looked, MAX_ACT_NAME_BYTES, MAX_CONTENT_NAME_BYTES, MAX_CREATURE_EVENTS,
    MAX_TAKEN_ITEMS, MoveInput, WirePosture,
};
use game_voxel::{ItemTypeId, SubBlockPos};
use proptest::prelude::*;
use wire::{encode, hex};

/// The protocol's rule: one packet.
const MAX_ENCODED_SIZE: usize = 1200;

#[expect(
    clippy::unwrap_used,
    reason = "test helper: the count is checked by the caller"
)]
fn message(events: Vec<CreatureEvent>) -> CreaturesToClient {
    CreaturesToClient::Events {
        events: BoundedList::new(events).unwrap(),
    }
}

#[expect(clippy::unwrap_used, reason = "test helper: the name is one")]
fn kind(name: &str) -> CreatureName {
    CreatureName::new(name).unwrap()
}

#[expect(clippy::unwrap_used, reason = "test helper: the name is one")]
fn act(name: &str) -> ActName {
    ActName::new(name).unwrap()
}

#[expect(
    clippy::unwrap_used,
    reason = "test helper: the count is checked by the caller"
)]
fn takes(name: &str, items: &[u16], bare: bool) -> CreaturesToClient {
    CreaturesToClient::Takes {
        kind: kind(name),
        items: BoundedList::new(items.iter().map(|&item| ItemTypeId(item)).collect()).unwrap(),
        bare,
    }
}

fn place() -> impl Strategy<Value = SubBlockPos> {
    (any::<i32>(), any::<i32>(), any::<i32>()).prop_map(|(x, y, z)| SubBlockPos::new(x, y, z))
}

fn state() -> impl Strategy<Value = CreatureState> {
    let posture = prop_oneof![
        Just(WirePosture::Standing),
        Just(WirePosture::Sneaking),
        Just(WirePosture::Swimming),
        Just(WirePosture::Flying),
    ];
    let bytes = any::<[u8; 4]>();
    (place(), place(), posture, any::<(bool, bool)>(), bytes).prop_map(
        |(pos, vel, posture, (on_ground, jumping), [coyote, buffer, buttons, modes])| {
            CreatureState {
                pos,
                vel,
                posture,
                on_ground,
                jumping,
                coyote_ticks: coyote,
                jump_buffer_ticks: buffer,
                prev_buttons: buttons,
                prev_modes: modes,
            }
        },
    )
}

fn input() -> impl Strategy<Value = MoveInput> {
    let fields = (any::<u16>(), any::<(u8, i8, u8, i8)>());
    fields.prop_map(|(yaw, (buttons, fly_speed, modes, pitch))| MoveInput {
        yaw,
        buttons,
        fly_speed,
        modes,
        pitch,
    })
}

fn looked() -> impl Strategy<Value = Option<Looked>> {
    prop::option::of(prop_oneof![
        place().prop_map(Looked::Player),
        any::<u32>().prop_map(|id| Looked::Creature(CreatureId(id))),
    ])
}

fn event() -> impl Strategy<Value = CreatureEvent> {
    let id = || any::<u32>().prop_map(CreatureId);
    prop_oneof![
        (
            id(),
            "[a-z]{1,8}:[a-z_]{1,8}",
            any::<u16>(),
            state(),
            input(),
            any::<u8>()
        )
            .prop_map(|(id, name, body, state, input, own)| CreatureEvent::Here {
                id,
                kind: kind(&name),
                body,
                state,
                input,
                own,
            }),
        (id(), state(), input()).prop_map(|(id, state, input)| CreatureEvent::Does {
            id,
            state,
            input
        }),
        id().prop_map(|id| CreatureEvent::Gone { id }),
        (id(), prop::option::of("[a-z0-9_]{1,32}"), looked()).prop_map(|(id, name, looks_at)| {
            CreatureEvent::Acts {
                id,
                act: name.map(|name| act(&name)),
                looks_at,
            }
        }),
        (id(), "[a-z0-9_]{1,32}").prop_map(|(id, name)| CreatureEvent::Calls {
            id,
            call: act(&name)
        }),
        (id(), "[a-z]{1,8}:[a-z_]{1,8}").prop_map(|(id, name)| CreatureEvent::Hurt {
            id,
            by: kind(&name)
        }),
        id().prop_map(|id| CreatureEvent::Dies { id }),
        (id(), prop::option::of("[a-z0-9_]{1,32}")).prop_map(|(id, name)| CreatureEvent::Shows {
            id,
            what: name.map(|name| act(&name)),
        }),
    ]
}

proptest! {
    #[test]
    fn creature_messages_round_trip(events in prop::collection::vec(event(), 0..=MAX_CREATURE_EVENTS)) {
        let message = message(events);
        let bytes = encode(&message);
        prop_assert!(bytes.len() <= MAX_ENCODED_SIZE);
        prop_assert_eq!(postcard::from_bytes::<CreaturesToClient>(&bytes).unwrap(), message);
    }

    #[test]
    fn what_a_kind_takes_round_trips(
        name in "[a-z]{1,8}:[a-z_]{1,8}",
        items in prop::collection::vec(any::<u16>(), 0..=MAX_TAKEN_ITEMS),
        bare in any::<bool>(),
    ) {
        let message = takes(&name, &items, bare);
        let bytes = encode(&message);
        prop_assert!(bytes.len() <= CreaturesToClient::takes_bytes(items.len()));
        prop_assert_eq!(postcard::from_bytes::<CreaturesToClient>(&bytes).unwrap(), message);
    }

    #[test]
    fn the_mark_of_a_realm_round_trips(epoch in any::<u32>()) {
        let message = CreaturesToClient::EnterRealm { epoch };
        let bytes = encode(&message);
        prop_assert_eq!(postcard::from_bytes::<CreaturesToClient>(&bytes).unwrap(), message);
    }

    /// Arbitrary bytes never panic.
    #[test]
    fn arbitrary_bytes_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..256)) {
        let _ = postcard::from_bytes::<CreaturesToClient>(&bytes);
    }
}

fn largest() -> CreatureEvent {
    let name = format!("a:{}", "b".repeat(MAX_CONTENT_NAME_BYTES - 2));
    let far = SubBlockPos::new(i32::MIN, i32::MIN, i32::MIN);
    CreatureEvent::Here {
        id: CreatureId(u32::MAX),
        kind: kind(&name),
        body: u16::MAX,
        state: CreatureState {
            pos: far,
            vel: far,
            posture: WirePosture::Flying,
            on_ground: true,
            jumping: true,
            coyote_ticks: u8::MAX,
            jump_buffer_ticks: u8::MAX,
            prev_buttons: u8::MAX,
            prev_modes: u8::MAX,
        },
        input: MoveInput {
            yaw: u16::MAX,
            buttons: u8::MAX,
            fly_speed: i8::MIN,
            modes: u8::MAX,
            pitch: i8::MIN,
        },
        own: u8::MAX,
    }
}

/// The largest message is one packet; one event more is refused at decode.
#[test]
fn the_events_are_bounded() {
    let mut bytes = encode(&message(vec![largest(); MAX_CREATURE_EVENTS]));
    assert!(bytes.len() <= MAX_ENCODED_SIZE, "{} bytes", bytes.len());
    assert!(postcard::from_bytes::<CreaturesToClient>(&bytes).is_ok());
    // After the variant: how many events, one byte.
    bytes[1] += 1;
    bytes.extend(encode(&largest()));
    assert!(postcard::from_bytes::<CreaturesToClient>(&bytes).is_err());
    assert_eq!(
        BoundedList::<_, MAX_CREATURE_EVENTS>::new(vec![largest(); 11]),
        None
    );
}

/// What a kind takes is one packet too, and counts for what the largest takes.
#[test]
fn what_a_kind_takes_is_bounded() {
    let name = format!("a:{}", "b".repeat(MAX_CONTENT_NAME_BYTES - 2));
    let bytes = encode(&takes(&name, &[u16::MAX; MAX_TAKEN_ITEMS], true));
    assert!(bytes.len() <= MAX_ENCODED_SIZE, "{} bytes", bytes.len());
    assert_eq!(bytes.len(), CreaturesToClient::takes_bytes(MAX_TAKEN_ITEMS));
    // One item more than there may be: 257, on two bytes as 256 is.
    let mut more = encode(&takes("a:b", &[1; MAX_TAKEN_ITEMS], true));
    assert_eq!(more[5..7], [0x80, 0x02]);
    more[5] = 0x81;
    more.insert(7, 1);
    assert!(postcard::from_bytes::<CreaturesToClient>(&more).is_err());
}

/// What an event counts against a link's budget is what the largest like it takes.
#[test]
fn no_event_takes_more_than_it_counts_for() {
    let here = largest();
    let CreatureEvent::Here {
        id, state, input, ..
    } = here.clone()
    else {
        panic!("the largest is one that comes");
    };
    for event in [
        here,
        CreatureEvent::Does { id, state, input },
        CreatureEvent::Gone { id },
        CreatureEvent::Acts {
            id,
            act: Some(act(&"a".repeat(MAX_ACT_NAME_BYTES))),
            looks_at: Some(Looked::Player(state.pos)),
        },
        CreatureEvent::Calls {
            id,
            call: act(&"a".repeat(MAX_ACT_NAME_BYTES)),
        },
        CreatureEvent::Hurt {
            id,
            by: kind(&format!("a:{}", "b".repeat(MAX_CONTENT_NAME_BYTES - 2))),
        },
        CreatureEvent::Dies { id },
        CreatureEvent::Shows {
            id,
            what: Some(act(&"a".repeat(MAX_ACT_NAME_BYTES))),
        },
    ] {
        assert_eq!(encode(&event).len(), event.most_bytes(), "{event:?}");
    }
}

#[test]
fn what_no_server_says_is_refused() {
    let refused = |bytes: &[u8]| postcard::from_bytes::<CreaturesToClient>(bytes).is_err();
    // An unknown message, an unknown event, one cut short.
    assert!(!refused(&[2, 0]));
    assert!(refused(&[3, 0]));
    // A kind without a name takes nothing.
    assert!(refused(&[1, 0, 0, 0]));
    assert!(refused(&[0, 1, 8, 1]));
    assert!(refused(&[0, 1, 2]));
    // A kind that is no `pack:name`.
    let mut bytes = encode(&message(vec![largest()]));
    let colon = bytes.iter().position(|byte| *byte == b':').unwrap();
    bytes[colon] = b'/';
    assert!(refused(&bytes));
    // An act that is no name, or too long; someone looked at that is neither a player nor a creature.
    assert!(!refused(&[0, 1, 3, 1, 1, 1, b'a', 0]));
    assert!(refused(&[0, 1, 3, 1, 1, 1, b'A', 0]));
    assert!(refused(&[0, 1, 3, 1, 1, 0, 0]));
    let mut long = vec![0, 1, 3, 1, 1, 33];
    long.extend([b'a'; 33]);
    long.push(0);
    assert!(refused(&long));
    assert!(refused(&[0, 1, 3, 1, 0, 1, 2, 1]));
    // A call that is no name, or that says nothing.
    assert!(!refused(&[0, 1, 4, 1, 1, b'a']));
    assert!(refused(&[0, 1, 4, 1, 1, b'A']));
    assert!(refused(&[0, 1, 4, 1, 0]));
    // A harm that is no `pack:name`.
    assert!(!refused(&[0, 1, 5, 1, 3, b'a', b':', b'b']));
    assert!(refused(&[0, 1, 5, 1, 3, b'a', b'/', b'b']));
    // What is seen of one that is no name, or too long; that nothing is seen of it is no error.
    assert!(!refused(&[0, 1, 7, 1, 0]));
    assert!(!refused(&[0, 1, 7, 1, 1, 1, b'a']));
    assert!(refused(&[0, 1, 7, 1, 1, 1, b'A']));
    assert!(refused(&[0, 1, 7, 1, 1, 0]));
    let mut long = vec![0, 1, 7, 1, 1, 33];
    long.extend([b'a'; 33]);
    assert!(refused(&long));
    // A posture there is not: the byte after the two places.
    let mut bytes = encode(&message(vec![CreatureEvent::Does {
        id: CreatureId(1),
        state: CreatureState::default(),
        input: MoveInput::default(),
    }]));
    // The message, how many, the event, the id, six zeros.
    assert_eq!(bytes[10], 0);
    bytes[10] = 4;
    assert!(refused(&bytes));
}

/// Golden bytes: if this snapshot changes, the wire format changed. Bump PROTOCOL_VERSION,
/// add a PROTOCOL_CHANGELOG.md entry, and have a human review the snapshot.
#[test]
fn golden_wire_format() {
    let state = CreatureState {
        pos: SubBlockPos::new(4096, -8192, 2048),
        vel: SubBlockPos::new(-100, 0, 64),
        posture: WirePosture::Standing,
        on_ground: true,
        jumping: false,
        coyote_ticks: 3,
        jump_buffer_ticks: 0,
        prev_buttons: MoveInput::FORWARD,
        prev_modes: 0,
    };
    let input = MoveInput {
        yaw: 300,
        buttons: MoveInput::FORWARD | MoveInput::SPRINT,
        ..MoveInput::default()
    };
    let id = CreatureId(300);
    let messages = [
        (
            "a creature 300 of kind my_mod:deer and of body 2, walking",
            message(vec![CreatureEvent::Here {
                id,
                kind: kind("my_mod:deer"),
                body: 2,
                state,
                input,
                own: 200,
            }]),
        ),
        (
            "it goes on, swimming, then 5 is gone",
            message(vec![
                CreatureEvent::Does {
                    id,
                    state: CreatureState {
                        posture: WirePosture::Swimming,
                        ..state
                    },
                    input,
                },
                CreatureEvent::Gone { id: CreatureId(5) },
            ]),
        ),
        ("nothing", message(Vec::new())),
        (
            "300 plays `graze`, 5 looks at the player who is there, then at 300",
            message(vec![
                CreatureEvent::Acts {
                    id,
                    act: Some(act("graze")),
                    looks_at: None,
                },
                CreatureEvent::Acts {
                    id: CreatureId(5),
                    act: None,
                    looks_at: Some(Looked::Player(state.pos)),
                },
                CreatureEvent::Acts {
                    id: CreatureId(5),
                    act: None,
                    looks_at: Some(Looked::Creature(id)),
                },
            ]),
        ),
        (
            "300 calls `alarm`",
            message(vec![CreatureEvent::Calls {
                id,
                call: act("alarm"),
            }]),
        ),
        (
            "my_mod:deer takes the items 4 and 300, and no empty hand",
            takes("my_mod:deer", &[4, 300], false),
        ),
        ("a:b takes an empty hand", takes("a:b", &[], true)),
        (
            "the land of the epoch 300 from here on",
            CreaturesToClient::EnterRealm { epoch: 300 },
        ),
        (
            "a `my_mod:cut` hurts 300, which dies",
            message(vec![
                CreatureEvent::Hurt {
                    id,
                    by: kind("my_mod:cut"),
                },
                CreatureEvent::Dies { id },
            ]),
        ),
        (
            "`bare` is seen of 300, and nothing of 5",
            message(vec![
                CreatureEvent::Shows {
                    id,
                    what: Some(act("bare")),
                },
                CreatureEvent::Shows {
                    id: CreatureId(5),
                    what: None,
                },
            ]),
        ),
    ];
    let dump: String = (messages.iter())
        .map(|(name, message)| format!("{name}: {}\n", hex(message)))
        .collect();
    insta::assert_snapshot!(dump);
}
