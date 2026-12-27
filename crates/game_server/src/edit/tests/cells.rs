//! Cells that hold more than one block: two parts, or a fluid.

use std::collections::BTreeMap;

use game_protocol::{Edit, EditResult};
use game_sim::BodyMotion;
use game_voxel::{BlockId, BlockRegistry, Cell, ChunkRevision, Face};

use super::{Fixture, NO_CAP, NOW, editor, fixture, fixture_with};
use crate::edit::outcome::block_changed;
use crate::edit::*;
use crate::world::{ChunkResidency, chunk_data};

/// The shipped packs plus an oak slab: two slabs of different materials.
fn registry_with_two_slabs() -> BlockRegistry {
    let slab = "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, \
                16)]))])";
    let mut files =
        game_content::test_support::without_mining(&game_content::test_support::GAME_BLOCK_FILES);
    files.push(("test_oak_slab.ron".to_owned(), slab.to_owned()));
    game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry
}

/// ADR 0036 amendment: a cell holding two slabs is sent with its second layer, a
/// plain break of it is refused and its refusal carries both parts, a `BreakPart` breaks
/// the part its hit lands on, leaving the other one (a single block again: `BlockChanged`,
/// the layer gone); a change that leaves two parts is sent as `CellChanged`.
#[test]
fn a_mixed_cell_is_broken_a_part_at_a_time_and_sent_as_cells() {
    let mut f = fixture_with(registry_with_two_slabs());
    let id = |key: &str| {
        f.registry
            .resolve_name(key)
            .and_then(|full| f.registry.id_of(&full))
            .unwrap()
    };
    let (stone, oak) = (
        id("mossholm_survival:cobblestone_slab[half_cell=bottom]"),
        id("mossholm_survival:test_oak_slab[half_cell=top]"),
    );
    let mixed = Cell {
        first: stone,
        second: oak,
    };
    let cell = BlockPos::new(3, 1, 0);
    f.world.set_cell(cell, mixed);
    let chunk = cell.chunk();
    assert!(
        crate::world::layer_payload(f.world.second_layer(chunk))
            .unwrap()
            .is_some(),
        "a chunk with a mixed cell is sent with its second layer"
    );
    let mut messages = ChunkMessages(BTreeMap::from([(
        chunk,
        chunk_data(chunk, f.world.chunk(chunk).unwrap()).unwrap(),
    )]));
    let link = Entity::from_raw_u32(1).unwrap();
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut frame = FrameEdits::default();
    for (seq, edit) in [
        (1, Edit::Break { block: cell }),
        (
            2,
            Edit::BreakPart {
                block: cell,
                face: Face::PosY,
                hit: [128, 255, 128],
            },
        ),
    ] {
        frame.request(
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &[BodyMotion::DEFAULT.aabb(f.feet)],
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now: NOW,
                scheduled: None,
                timed: None,
                worked: None,
            },
            &mut messages,
            Requester {
                areas: None,
                judge: None,
                cooldown: None,
                holds: None,
                stocked: true,
                asked_at: NOW,
                link,
                host: false,
                editor: editor(f.feet),
                limiter: &mut limiter,
            },
            seq,
            edit,
        );
    }
    assert_eq!((limiter.rejected, limiter.accepted), (1, 1));
    assert_eq!(f.world.cell(cell), Some(Cell::single(stone)));
    assert_eq!(
        frame.records.iter().map(block_changed).collect::<Vec<_>>(),
        [WorldToClient::BlockChanged {
            pos: cell,
            block: stone,
            revision: ChunkRevision(1)
        }]
    );
    frame.encode(&mut messages, &f.world);
    assert!(matches!(
        messages.0.get(&chunk),
        Some(WorldToClient::ChunkData { parts: None, .. })
    ));
    // The refusal is read after the frame: the cell then holds the stone half alone.
    let acks: Vec<_> = frame.acks(&f.world, |_, _| true).collect();
    assert!(matches!(
        acks.first(),
        Some((
            _,
            WorldToClient::EditAck {
                seq: 1,
                result: EditResult::Rejected { actual, actual_second, .. },
            }
        )) if *actual == stone && *actual_second == BlockId::AIR
    ));
    // A refusal on a cell still mixed names both parts.
    f.world.set_cell(cell, mixed);
    let mut frame = FrameEdits::default();
    frame.acks.push((link, 3, Some(cell)));
    let acks: Vec<_> = frame.acks(&f.world, |_, _| true).collect();
    assert!(matches!(
        acks.first(),
        Some((
            _,
            WorldToClient::EditAck {
                result: EditResult::Rejected { actual, actual_second, .. },
                ..
            }
        )) if *actual == stone && *actual_second == oak
    ));
    let record = EditRecord {
        pos: cell,
        revision: ChunkRevision(4),
        block: stone,
        second: oak,
        fluid: BlockId::AIR,
    };
    assert_eq!(
        block_changed(&record),
        WorldToClient::CellChanged {
            pos: cell,
            first: stone,
            second: oak,
            revision: ChunkRevision(4),
        }
    );
}

/// The source state of the shipped sea's fluid.
fn source(registry: &BlockRegistry) -> BlockId {
    registry
        .resolve_name("mossholm_survival:water")
        .and_then(|full| registry.id_of(&full))
        .unwrap()
}

/// ADR 0047: a block placed into a fluid that cannot share its cell displaces it, a
/// block broken under a fluid leaves it: the record, the cached `ChunkData` and a refusal all
/// carry the cell's fluid, and the `BlockChanged` alone tells the clients.
#[test]
fn an_edit_carries_its_cells_fluid() {
    let mut f = fixture();
    let fluid = source(&f.registry);
    let (dry, wet) = (BlockPos::new(-2, 1, 0), BlockPos::new(3, 0, 0));
    let chunks = [dry.chunk(), wet.chunk()];
    // A fluid over the ground at `dry`; at `wet`, one in the ground's own cell cannot be.
    f.world.set_fluid(dry, fluid);
    let mut messages = ChunkMessages(
        chunks
            .iter()
            .map(|&at| (at, chunk_data(at, f.world.chunk(at).unwrap()).unwrap()))
            .collect(),
    );
    let link = Entity::from_raw_u32(1).unwrap();
    let mut frame = FrameEdits::default();
    let place = Edit::Place {
        against: BlockPos::new(-2, 0, 0),
        face: Face::PosY,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    let mut request = |f: &mut Fixture, frame: &mut FrameEdits, seq, edit| {
        // A fresh limiter: the cooldown is not what is tested.
        let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
        frame.request(
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &[BodyMotion::DEFAULT.aabb(f.feet)],
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now: NOW,
                scheduled: None,
                timed: None,
                worked: None,
            },
            &mut messages,
            Requester {
                areas: None,
                judge: None,
                cooldown: None,
                holds: None,
                stocked: true,
                asked_at: NOW,
                link,
                host: false,
                editor: editor(f.feet),
                limiter: &mut limiter,
            },
            seq,
            edit,
        );
        frame.encode(&mut messages, &f.world);
        let Some(WorldToClient::ChunkData { fluids, .. }) = messages.0.get(&dry.chunk()) else {
            panic!("the chunk is cached");
        };
        fluids.is_some()
    };
    assert!(!request(&mut f, &mut frame, 1, place), "displaced");
    assert_eq!(f.world.fluid(dry), Some(BlockId::AIR));
    let last = *frame.records.last().unwrap();
    assert_eq!((last.pos, last.fluid), (dry, BlockId::AIR));

    // The placed block broken with a fluid in its cell (a block that shares it, in play).
    f.world.set_fluid(dry, fluid);
    let still_wet = request(&mut f, &mut frame, 2, Edit::Break { block: dry });
    assert!(still_wet, "the emptied cell keeps its fluid");
    let last = *frame.records.last().unwrap();
    assert_eq!(
        (last.pos, last.block, last.fluid),
        (dry, BlockId::AIR, fluid)
    );
    assert_eq!(
        frame.records.iter().map(block_changed).count(),
        2,
        "one message per change, none for the fluid"
    );
    // A refusal names the cell's fluid, or nothing of a chunk its editor does not hold.
    frame.acks.push((link, 3, Some(dry)));
    for (held, named) in [(true, fluid), (false, BlockId::AIR)] {
        let last = frame.acks(&f.world, |_, _| held).last();
        let Some((_, WorldToClient::EditAck { result, .. })) = last else {
            panic!("an ack");
        };
        assert!(
            matches!(result, EditResult::Rejected { actual_fluid, .. } if actual_fluid == named),
            "{result:?}"
        );
    }
}
