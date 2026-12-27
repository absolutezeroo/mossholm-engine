//! ADR 0012: a client and a server simulate identically from the same registry
//! snapshot bytes, along the real path: the server plays with a world whose block ids differ
//! from the content's order, the client with the registry it verified from the snapshot and
//! the chunks it decoded from the server's encoded bytes.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test]: the values are small and known"
)]

use game_protocol::MoveInput;
use game_sim::{BodyMotion, PlayerState, VoxelWorld, step_player};
use game_voxel::{
    BlockId, BlockRegistry, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos,
    registry::{BlockDef, BlockFlags},
};

/// The chunks the test loads: `CHUNKS`² columns, two chunks high.
const CHUNKS: std::ops::RangeInclusive<i32> = -1..=1;

/// The shipped registry with its blocks after air in reverse order: a world's own ids
/// (ADR 0009), different from the content's.
fn server_registry() -> BlockRegistry {
    let core = game_content::test_support::shipped_registry();
    let mut defs: Vec<BlockDef> = core
        .iter()
        .map(|(_, name, flags, color)| BlockDef {
            name: name.to_owned(),
            flags,
            color,
        })
        .collect();
    defs[1..].reverse();
    let reordered = BlockRegistry::new(defs).unwrap();
    assert_ne!(reordered, core);
    reordered
}

/// The server's world: a floor of every solid block of `registry` in turn, with steps and holes,
/// so the player climbs, jumps and falls.
fn server_world(registry: &BlockRegistry) -> VoxelWorld {
    let blocks: Vec<BlockId> = (registry.ids())
        .filter(|&id| registry.is(id, BlockFlags::SOLID))
        .collect();
    let mut world = VoxelWorld::default();
    for cx in CHUNKS {
        for cz in CHUNKS {
            for cy in [-1, 0] {
                let chunk = ChunkStorage::from_fn(|local| {
                    let index = local.index();
                    let (x, y, z) = (index % 32, index / 1024, (index / 32) % 32);
                    let world_y = cy * 32 + i32::try_from(y).unwrap();
                    let column = (x * 7 + z * 13) % 11;
                    let height = i32::try_from(column % 3).unwrap();
                    let filled =
                        world_y < -1 || (world_y == -1 && column != 0) || world_y < height - 1;
                    if filled {
                        blocks[(x + z) % blocks.len()]
                    } else {
                        BlockId::AIR
                    }
                });
                world.insert_chunk(ChunkPos::new(cx, cy, cz), chunk);
            }
        }
    }
    world
}

/// The client's copy of `server`: each chunk encoded and compressed as the server sends it,
/// then decoded, its ids checked against the client's registry as `decode_chunk` does.
fn client_world(server: &VoxelWorld, registry: &BlockRegistry) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    for cx in CHUNKS {
        for cz in CHUNKS {
            for cy in [-1, 0] {
                let pos = ChunkPos::new(cx, cy, cz);
                let bytes = server.chunk(pos).unwrap().encode_compressed().unwrap();
                let chunk = ChunkStorage::decode_compressed(&bytes).unwrap();
                let ids = chunk.palette().unwrap_or_default();
                assert!(ids.iter().all(|&id| registry.contains(id)));
                world.insert_chunk(pos, chunk);
            }
        }
    }
    world
}

/// A fixed, varied input for tick `tick`: walking, turning, jumping, sprinting, sneaking.
fn input(tick: u32) -> MoveInput {
    let mut state = tick.wrapping_mul(2_654_435_761).rotate_left(7);
    state ^= state >> 13;
    let mut buttons = MoveInput::FORWARD;
    if state.is_multiple_of(29) {
        buttons |= MoveInput::JUMP;
    }
    if state.is_multiple_of(7) {
        buttons |= MoveInput::SPRINT;
    }
    if state.is_multiple_of(11) {
        buttons |= MoveInput::SNEAK;
    }
    if (tick / 40) % 2 == 1 {
        buttons |= MoveInput::LEFT;
    }
    MoveInput {
        // A full turn about every 4 seconds: the walk circles inside the loaded chunks.
        yaw: u16::try_from((tick * 546) % 65_536).unwrap(),
        buttons,
        fly_speed: 0,
        modes: 0,
        pitch: 0,
    }
}

#[test]
fn client_and_server_simulate_the_same_from_the_snapshot() {
    let server_registry = server_registry();
    let built = game_content::snapshot::build_snapshot(
        &server_registry,
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &Default::default(),
        &game_content::gauges::GaugeTable::default(),
        &Default::default(),
        &game_content::modes::ModeTable::default(),
    )
    .unwrap();
    let client_registry =
        game_content::snapshot::verify_snapshot(built.hash, built.preimage_len, &built.compressed)
            .unwrap()
            .into_registry();
    // Every flag and every shape. This registry is built from flags only (`BlockRegistry::new`),
    // so its shapes are the flags' cubes: the snapshot's partial shapes are covered by
    // `game_content`'s snapshot tests, not by this walk.
    assert_eq!(client_registry, server_registry);
    let server_world = server_world(&server_registry);
    let client_world = client_world(&server_world, &client_registry);

    let start = PlayerState {
        // The middle of the loaded chunks.
        pos: SubBlockPos::new(
            16 * SUB_BLOCK_UNITS,
            4 * SUB_BLOCK_UNITS,
            16 * SUB_BLOCK_UNITS,
        ),
        vel: SubBlockPos::new(0, 0, 0),
        movement: Default::default(),
        abilities: Default::default(),
        posture: Default::default(),
    };
    let (mut server, mut client) = (start, start);
    let (mut grounded, mut airborne) = (0, 0);
    for tick in 0..600 {
        let input = input(tick);
        step_player(
            &mut server,
            &BodyMotion::DEFAULT,
            input,
            &server_world,
            &server_registry,
        );
        step_player(
            &mut client,
            &BodyMotion::DEFAULT,
            input,
            &client_world,
            &client_registry,
        );
        assert_eq!(client, server, "tick {tick}");
        if server.movement.on_ground {
            grounded += 1;
        } else {
            airborne += 1;
        }
    }
    // The walk exercised the world: on the ground and in the air, and never left the loaded
    // chunks (where the player would freeze and both sides trivially agree).
    assert!(
        grounded > 100 && airborne > 10,
        "{grounded} / {airborne}, at {:?}",
        server.pos
    );
    let edge = 32 * SUB_BLOCK_UNITS;
    for axis in [server.pos.x, server.pos.z] {
        assert!(
            (-edge..2 * edge).contains(&axis),
            "left the loaded chunks: {:?}",
            server.pos
        );
    }
}
