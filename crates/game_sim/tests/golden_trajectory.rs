//! The trajectories of scripted bodies, pinned (INV-05, ADR 0007): the simulation gives the same
//! state on every machine. The tests that run it twice in one process cannot see a result that
//! depends on the machine, since both runs share it; CI compares these with one
//! recorded value on Windows and on Linux.

#[path = "support/course.rs"]
mod course;

use course::{HALF_WIDTH, Leg};
use game_protocol::PROTOCOL_VERSION;
use game_sim::{BodyMotion, MoveState, PlayerState, fluid_contact};
use game_voxel::{SUB_BLOCK_UNITS, SubBlockPos};

/// GOLDEN: where each leg ends, and the hash of all its states. Update only on an intended
/// change of how bodies move, with human review: it changes what client and server must agree
/// on, so [`MOVEMENTS`] gets a line. A mismatch on one OS only means that a result depends on the
/// machine.
const GOLDEN: [(Leg, [i32; 3], u64); Leg::ALL.len()] = [
    (Leg::Flat, [20655, 2134, 8016], 0x4766_A1E8_50FC_D383),
    (Leg::Shapes, [3762, 4182, 44607], 0x5E82_DDF0_43A6_E180),
    (Leg::Surfaces, [1312, 2134, 20538], 0x985D_0731_D1D4_5BEB),
    (Leg::Passages, [27947, 4003, 49221], 0x0F43_D8DF_C8D4_7A33),
    (Leg::Fluid, [13080, -8301, 17597], 0x1824_3BBD_E3FA_C11F),
    (Leg::Flight, [-6883, -17015, 17606], 0x70DD_6345_FE1D_565D),
    (Leg::Glide, [5316, 0, 28629], 0xE9C5_CD1B_8139_C524),
];

/// Each way bodies have moved, oldest first: the [`PROTOCOL_VERSION`] it came with and the
/// fingerprint of [`GOLDEN`] then. Client and server exchange that version and no other sign of
/// how they move bodies: two builds of one version that move them otherwise would connect, and
/// the player would be pulled back at every step.
const MOVEMENTS: &[(u32, u64)] = &[
    (17, 0xFDA3_EE69_87DE_DFA2),
    // The others move as they did: gliding is new.
    (65, 0xA3B7_B0E0_0B99_B3D1),
];

/// FNV-1a 64: a fixed algorithm, the same on every platform and Rust version.
fn fnv1a_64(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3)
    })
}

/// The hash of every field of every state.
fn hash(states: &[PlayerState]) -> u64 {
    let mut bytes = Vec::new();
    for state in states {
        // Every field named: a new one does not compile until it is hashed.
        let PlayerState {
            pos,
            vel,
            movement:
                MoveState {
                    on_ground,
                    coyote_ticks,
                    jump_buffer_ticks,
                    prev_buttons,
                    prev_modes,
                    // Never set by the engine's body: letting go cuts no jump of its own.
                    jumping: _,
                },
            // What the server grants: the simulation never writes it.
            abilities: _,
            // The engine's body has one.
            posture: _,
        } = *state;
        for value in [pos.x, pos.y, pos.z, vel.x, vel.y, vel.z] {
            bytes.extend(value.to_le_bytes());
        }
        bytes.extend([
            u8::from(on_ground),
            coyote_ticks,
            jump_buffer_ticks,
            prev_buttons,
            prev_modes,
        ]);
    }
    fnv1a_64(&bytes)
}

#[test]
fn golden_trajectories() {
    let registry = course::registry();
    let actual = Leg::ALL.map(|leg| {
        let states = leg.states(&leg.world(&registry), &registry);
        let end = states.last().unwrap().pos;
        (leg, [end.x, end.y, end.z], hash(&states))
    });
    if actual != GOLDEN {
        for (leg, end, hash) in &actual {
            println!("    (Leg::{leg:?}, {end:?}, {hash:#018X}),");
        }
    }
    assert_eq!(GOLDEN, actual);
}

/// Bodies that move otherwise come with a new protocol version: nothing asked
/// for it before, since no byte on the wire changes.
#[test]
fn moved_trajectories_ask_for_a_new_protocol_version() {
    let hashes: Vec<u8> = GOLDEN
        .iter()
        .flat_map(|(_, _, hash)| hash.to_le_bytes())
        .collect();
    let fingerprint = fnv1a_64(&hashes);
    let &(version, recorded) = MOVEMENTS.last().unwrap();
    assert_eq!(
        recorded, fingerprint,
        "bodies no longer move as in protocol version {version}: raise `PROTOCOL_VERSION`, say in \
         PROTOCOL_CHANGELOG.md that no byte changes but the movement does, and add \
         `(PROTOCOL_VERSION, {fingerprint:#018X})` with its number to `MOVEMENTS` (while no build \
         of version {version} was given out, change its line instead)"
    );
    assert!(
        MOVEMENTS.is_sorted_by(|a, b| a.0 < b.0),
        "a line of `MOVEMENTS` for each version, never two ways of moving for one"
    );
    assert!(
        version <= PROTOCOL_VERSION,
        "`MOVEMENTS` names protocol version {version}, this build is {PROTOCOL_VERSION}"
    );
}

/// A golden is worth what its leg goes through: a body stuck, or frozen at the edge of the
/// loaded chunks, would pin nothing.
#[test]
fn the_legs_go_through_what_they_are_for() {
    let registry = course::registry();
    for leg in Leg::ALL {
        let world = leg.world(&registry);
        let states = leg.states(&world, &registry);
        let count = |what: &dyn Fn(&PlayerState) -> bool| {
            states.iter().filter(|&state| what(state)).count()
        };
        let inside = |SubBlockPos { x, y, z }: SubBlockPos| {
            let edge = (HALF_WIDTH - 2) * SUB_BLOCK_UNITS;
            [x, y, z].iter().all(|axis| (-edge..edge).contains(axis))
        };
        assert_eq!(count(&|state| !inside(state.pos)), 0, "{leg:?} went away");
        let moves = states
            .windows(2)
            .filter(|pair| pair[0].pos != pair[1].pos)
            .count();
        assert!(moves > states.len() / 2, "{leg:?}: {moves} moves");
        let standing = |state: &PlayerState| state.movement.on_ground;
        let seen = match leg {
            Leg::Flat | Leg::Surfaces | Leg::Passages => count(&standing),
            Leg::Shapes => count(&|state| standing(state) && state.pos.y > 0),
            Leg::Fluid => count(&|state| {
                matches!(
                    fluid_contact(&world, &registry, BodyMotion::DEFAULT.aabb(state.pos)),
                    Some(Some(_))
                )
            }),
            Leg::Flight => count(&|state| state.movement.noclipping()),
            Leg::Glide => count(&|state| state.movement.gliding()),
        };
        assert!(seen > 20, "{leg:?}: {seen}");
    }
}
