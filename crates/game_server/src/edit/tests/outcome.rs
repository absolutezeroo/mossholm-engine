//! What a frame gives: the cached messages, the changes and acks of each client, the journal, the
//! decisions.

use std::collections::BTreeMap;

use game_protocol::{ChunkPayload, Edit, EditResult, PlaceAim, PlayerId};
use game_sim::{Applied, BodyMotion, EditError};
use game_voxel::{BlockId, BlockPos, Cell, ChunkRevision, ChunkStorage, Face, SubBlockPos};

use super::{NO_CAP, NOW, U, brk, editor, fixture};
use crate::edit::outcome::block_changed;
use crate::edit::*;
use crate::streaming::{Availability, ChunkState, ChunkStream, Interest, StreamingLimits};
use crate::world::{ChunkResidency, chunk_data};

#[test]
fn cached_chunk_gets_the_next_revision_and_the_edited_content() {
    let mut f = fixture();
    let pos = ChunkPos::new(0, 0, 0);
    let other = ChunkPos::new(5, 5, 5);
    let mut messages = ChunkMessages(BTreeMap::from([
        (other, chunk_data(other, &ChunkStorage::default()).unwrap()),
        (pos, chunk_data(pos, f.world.chunk(pos).unwrap()).unwrap()),
    ]));
    f.world.set_block(BlockPos::new(1, 2, 3), f.stone);
    for expected in 1..=2 {
        assert_eq!(
            bump_cached_chunk(&mut messages, &f.world, pos),
            Some(ChunkRevision(expected))
        );
    }
    let WorldToClient::ChunkData {
        revision, payload, ..
    } = &messages.0[&pos]
    else {
        panic!("not a ChunkData: {:?}", messages.0[&pos]);
    };
    assert_eq!(*revision, ChunkRevision(2));
    let ChunkPayload::Encoded(bytes) = payload else {
        panic!("an edited floor chunk is not uniform");
    };
    let chunk = ChunkStorage::decode_compressed(bytes.as_bytes()).unwrap();
    assert_eq!(chunk.get(BlockPos::new(1, 2, 3).split().1), f.stone);
    // The other chunk is untouched; an uncached chunk gives no revision.
    assert!(matches!(
        messages.0[&other],
        WorldToClient::ChunkData {
            revision: ChunkRevision(0),
            ..
        }
    ));
    assert_eq!(
        bump_cached_chunk(&mut messages, &f.world, ChunkPos::new(1, 0, 0)),
        None
    );
}

/// Regression (review of N6): a refusal's ack is built after the whole frame. Here link A's
/// edit of a cell is refused (out of reach), then link B's edit of the same cell is accepted
/// in the same frame: B's `BlockChanged` reaches A before A's ack, so the ack must say air,
/// not the stone there at refusal time.
#[test]
fn a_refusal_ack_carries_the_block_after_the_whole_frame() {
    let mut f = fixture();
    let cell = BlockPos::new(20, 0, 0);
    let pos = cell.chunk();
    let mut messages = ChunkMessages(BTreeMap::from([(
        pos,
        chunk_data(pos, f.world.chunk(pos).unwrap()).unwrap(),
    )]));
    let near = SubBlockPos::new(19 * U + U / 2, U, U / 2);
    let players = [
        BodyMotion::DEFAULT.aabb(f.feet),
        BodyMotion::DEFAULT.aabb(near),
    ];
    let (a, b) = (
        Entity::from_raw_u32(1).unwrap(),
        Entity::from_raw_u32(2).unwrap(),
    );
    let (mut limiter_a, mut limiter_b) = (
        EditLimiter::new(NOW, &EditLimits::default()),
        EditLimiter::new(NOW, &EditLimits::default()),
    );
    let mut frame = FrameEdits::default();
    let edit = Edit::Break { block: cell };
    for (link, feet, limiter, seq) in [(a, f.feet, &mut limiter_a, 7), (b, near, &mut limiter_b, 9)]
    {
        frame.request(
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &players,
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
                holds: None,
                stocked: true,
                asked_at: NOW,
                link,
                host: false,
                editor: editor(feet),
                limiter,
            },
            seq,
            edit,
        );
    }
    assert_eq!((limiter_a.rejected, limiter_b.accepted), (1, 1));
    assert_eq!(
        frame.records.iter().map(block_changed).collect::<Vec<_>>(),
        [WorldToClient::BlockChanged {
            pos: cell,
            block: BlockId::AIR,
            revision: ChunkRevision(1)
        }]
    );
    let acks: Vec<_> = frame.acks(&f.world, |_, _| true).collect();
    assert_eq!(
        acks,
        [
            (
                a,
                WorldToClient::EditAck {
                    seq: 7,
                    result: EditResult::Rejected {
                        pos: cell,
                        actual: BlockId::AIR,
                        actual_second: BlockId::AIR,
                        actual_fluid: BlockId::AIR,
                    }
                }
            ),
            (
                b,
                WorldToClient::EditAck {
                    seq: 9,
                    result: EditResult::Accepted
                }
            ),
        ]
    );
}

/// A stream around chunk `centre` (radius 2, half-height 1) that was sent its nearest chunk.
pub(super) fn stream_holding(centre: ChunkPos) -> ChunkStream {
    let mut stream = ChunkStream::new(&StreamingLimits {
        interest: Interest::new(2, 1).unwrap(),
        window: 1,
        ..StreamingLimits::default()
    });
    stream.chunks_mut().set_centre(centre);
    let sent = stream
        .chunks_mut()
        .take_next(1, |_| Availability::Ready(ChunkRevision(0)));
    assert_eq!(sent, [(centre, ChunkRevision(0))]);
    stream
}

/// ADR 0014: a `BlockChanged` goes only to the clients holding (having or receiving) its
/// chunk, and a refusal's `actual` is air for an editor that does not hold the chunk.
#[test]
fn changes_and_acks_go_only_to_clients_holding_the_chunk() {
    let mut f = fixture();
    let cell = BlockPos::new(3, 0, 0);
    let chunk = cell.chunk();
    let mut messages = ChunkMessages(BTreeMap::from([(
        chunk,
        chunk_data(chunk, f.world.chunk(chunk).unwrap()).unwrap(),
    )]));
    let mut frame = FrameEdits::default();
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let link = Entity::from_raw_u32(1).unwrap();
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
            holds: None,
            stocked: true,
            asked_at: NOW,
            link,
            host: false,
            editor: editor(f.feet),
            limiter: &mut limiter,
        },
        0,
        brk(3, 0, 0),
    );
    assert_eq!(frame.records.len(), 1);

    let holder = stream_holding(chunk);
    // Queued only: it gets the chunk later, at its latest revision.
    let queued = {
        let mut s = stream_holding(ChunkPos::new(1, 0, 0));
        assert_eq!(s.chunks().state(chunk), Some(ChunkState::Queued));
        s.chunks_mut().ack(1);
        s
    };
    let far = stream_holding(ChunkPos::new(50, 0, 0));
    assert_eq!(frame.changes_for(Some(&holder)).count(), 1);
    assert_eq!(frame.changes_for(Some(&queued)).count(), 0);
    assert_eq!(frame.changes_for(Some(&far)).count(), 0);
    assert_eq!(frame.changes_for(None).count(), 0);

    // A refused edit of a stone cell: the actual block only for an editor holding it.
    let stone_cell = BlockPos::new(4, 0, 0);
    let mut frame = FrameEdits::default();
    frame.acks.push((link, 9, Some(stone_cell)));
    let actual = |holds: bool| {
        let acks: Vec<_> = frame.acks(&f.world, |_, _| holds).collect();
        match acks.as_slice() {
            [
                (
                    _,
                    WorldToClient::EditAck {
                        result: EditResult::Rejected { actual, .. },
                        ..
                    },
                ),
            ] => *actual,
            other => panic!("one rejected ack expected: {other:?}"),
        }
    };
    assert_eq!(actual(true), f.stone);
    assert_eq!(actual(false), BlockId::AIR);
}

/// An accepted edit is journaled with its chunk's new revision; a frame that
/// cannot save (`not_saving`) refuses every edit and journals nothing.
#[test]
fn accepted_edits_are_journaled_and_nothing_is_accepted_when_not_saving() {
    let mut f = fixture();
    let cell = BlockPos::new(1, 0, 0);
    let pos = cell.chunk();
    let mut messages = ChunkMessages(BTreeMap::from([(
        pos,
        chunk_data(pos, f.world.chunk(pos).unwrap()).unwrap(),
    )]));
    let players = [BodyMotion::DEFAULT.aabb(f.feet)];
    let link = Entity::from_raw_u32(1).unwrap();
    let edit = Edit::Break { block: cell };
    for not_saving in [true, false] {
        let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
        let mut frame = FrameEdits::new(not_saving);
        frame.request(
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &players,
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
                holds: None,
                stocked: true,
                asked_at: NOW,
                link,
                host: false,
                editor: editor(f.feet),
                limiter: &mut limiter,
            },
            3,
            edit,
        );
        if not_saving {
            assert_eq!(limiter.rejected, 1);
            assert!(frame.records.is_empty());
            assert_ne!(f.world.block(cell), Some(BlockId::AIR), "nothing applied");
        } else {
            assert_eq!(limiter.accepted, 1);
            assert_eq!(
                frame.records,
                [crate::mechanisms::EditRecord {
                    pos: cell,
                    revision: ChunkRevision(1),
                    block: BlockId::AIR,
                    second: game_voxel::BlockId::AIR,
                    fluid: game_voxel::BlockId::AIR,
                }]
            );
        }
    }
}

/// One frame for [`decisions_hold_what_the_server_read_when_it_decided`]: link A breaks X
/// (accepted), then C (refused by its cooldown), then link B breaks C (accepted). Returns the
/// frame, with its decisions recorded when `traced`.
fn frame_of_three(traced: bool) -> (FrameEdits, VoxelWorld, [Entity; 2]) {
    let mut f = fixture();
    let (x, c) = (BlockPos::new(21, 0, 0), BlockPos::new(20, 0, 0));
    let pos = c.chunk();
    let mut messages = ChunkMessages(BTreeMap::from([(
        pos,
        chunk_data(pos, f.world.chunk(pos).unwrap()).unwrap(),
    )]));
    let near = SubBlockPos::new(19 * U + U / 2, U, U / 2);
    let players = [BodyMotion::DEFAULT.aabb(near)];
    let links = [
        Entity::from_raw_u32(1).unwrap(),
        Entity::from_raw_u32(2).unwrap(),
    ];
    let mut limiters = [
        EditLimiter::new(NOW, &EditLimits::default()),
        EditLimiter::new(NOW, &EditLimits::default()),
    ];
    let mut frame = FrameEdits::default();
    if traced {
        frame.open(false, true);
    }
    for (who, seq, block) in [(0, 6, x), (0, 7, c), (1, 9, c)] {
        frame.request(
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &players,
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
                holds: None,
                stocked: true,
                asked_at: NOW,
                link: links[who],
                host: who == 0,
                editor: editor(near),
                limiter: &mut limiters[who],
            },
            seq,
            Edit::Break { block },
        );
    }
    (frame, f.world, links)
}

/// A decision keeps its typed reason and what the server read when it
/// decided (the cell and its chunk's revision then), which the ack cannot tell: A's second
/// edit is refused while C still holds stone at revision 1, though its ack, built after the
/// frame, says air. Recording decisions changes nothing else in the frame.
#[test]
fn decisions_hold_what_the_server_read_when_it_decided() {
    let (mut traced, world, [a, b]) = frame_of_three(true);
    let stone = traced
        .decisions
        .as_ref()
        .and_then(|decisions| decisions.first())
        .and_then(|decision| decision.observed)
        .map(|observed| observed.cell)
        .expect("the first decision read its cell");
    let (x, c) = (BlockPos::new(21, 0, 0), BlockPos::new(20, 0, 0));
    let observed = |pos, revision| {
        Some(ObservedEdit {
            pos,
            cell: stone,
            revision: Some(ChunkRevision(revision)),
        })
    };
    let acks: Vec<_> = traced.acks(&world, |_, _| true).collect();
    assert_eq!(
        acks.get(1),
        Some(&(
            a,
            WorldToClient::EditAck {
                seq: 7,
                result: EditResult::Rejected {
                    pos: c,
                    actual: BlockId::AIR,
                    actual_second: BlockId::AIR,
                    actual_fluid: BlockId::AIR,
                }
            }
        ))
    );
    assert_eq!(
        traced.take_decisions(),
        [
            EditDecision {
                link: a,
                host: true,
                seq: 6,
                edit: Edit::Break { block: x },
                refusal: None,
                observed: observed(x, 0),
                rank: 0,
            },
            EditDecision {
                link: a,
                host: true,
                seq: 7,
                edit: Edit::Break { block: c },
                refusal: Some(EditRejection::Rule(EditError::Cooldown)),
                observed: observed(c, 1),
                rank: 1,
            },
            EditDecision {
                link: b,
                host: false,
                seq: 9,
                edit: Edit::Break { block: c },
                refusal: None,
                observed: observed(c, 1),
                rank: 2,
            },
        ]
    );
    // Taken once.
    assert_eq!(traced.take_decisions(), []);
    // Untraced: nothing recorded, the same changes and acks.
    let (mut plain, plain_world, _) = frame_of_three(false);
    assert_eq!(plain.take_decisions(), []);
    assert_eq!(plain_world, world);
    assert_eq!(plain.records, traced.records);
    assert_eq!(
        plain.acks(&plain_world, |_, _| true).collect::<Vec<_>>(),
        traced.acks(&world, |_, _| true).collect::<Vec<_>>()
    );
}

/// A block used is told as the use left it, with what it was; one placed, with what it took the place
/// of; and the half that went of a mixed cell.
#[test]
fn what_a_player_did_is_told_with_what_was_there() {
    let (one, other) = (BlockId(3), BlockId(4));
    let applied = |old, new| Applied {
        pos: BlockPos::new(1, 2, 3),
        old,
        new,
        old_fluid: BlockId::AIR,
        new_fluid: BlockId::AIR,
        others: Vec::new(),
    };
    let told = |edit, old, new| {
        let applied = applied(old, new);
        let deed = Deed::of(edit, PlayerId::FIRST, &applied, ChunkRevision(7));
        assert_eq!((deed.pos, deed.revision), (applied.pos, ChunkRevision(7)));
        (deed.did, deed.was, deed.block)
    };
    let (block, face, hit) = (BlockPos::new(1, 2, 3), Face::PosY, [0; 3]);
    let single = Cell::single;
    let used = Edit::Interact {
        block,
        face,
        hit,
        expected: one,
    };
    let deed = told(used, single(one), single(other));
    assert_eq!(deed, (Did::Used, one, other));
    let placed = Edit::Place {
        against: block,
        face,
        block: other,
        aim: PlaceAim::default(),
    };
    let deed = told(placed, single(BlockId::AIR), single(other));
    assert_eq!(deed, (Did::Placed, BlockId::AIR, other));
    let deed = told(placed, single(one), single(other));
    assert_eq!(deed, (Did::Placed, one, other));
    let deed = told(Edit::Break { block }, single(one), single(BlockId::AIR));
    assert_eq!(deed, (Did::Broke, one, one));
    let mixed = Cell {
        first: one,
        second: other,
    };
    let part = Edit::BreakPart { block, face, hit };
    assert_eq!(
        told(part, mixed, single(one)),
        (Did::Broke, one, other),
        "the half that went, and what the cell read as"
    );
}

/// A fluid taken is told as a block broken, and one poured as a block placed, whatever stands in the cell.
#[test]
fn a_fluid_taken_or_poured_is_told_as_the_block_it_is() {
    let (stands, fluid) = (BlockId(3), BlockId(9));
    let pos = BlockPos::new(1, 2, 3);
    let told = |edit, old, new, old_fluid, new_fluid| {
        let applied = Applied {
            pos,
            old: Cell::single(old),
            new: Cell::single(new),
            old_fluid,
            new_fluid,
            others: Vec::new(),
        };
        let deed = Deed::of(edit, PlayerId::FIRST, &applied, ChunkRevision(7));
        assert_eq!((deed.pos, deed.revision), (pos, ChunkRevision(7)));
        (deed.did, deed.was, deed.block)
    };
    let scoop = Edit::Scoop {
        cell: pos,
        expected: fluid,
    };
    assert_eq!(
        told(scoop, stands, stands, fluid, BlockId::AIR),
        (Did::Broke, fluid, fluid)
    );
    let pour = Edit::Pour {
        against: pos,
        face: Face::PosY,
        fluid,
    };
    // In place of what it washes away.
    assert_eq!(
        told(pour, stands, BlockId::AIR, BlockId::AIR, fluid),
        (Did::Placed, stands, fluid)
    );
}
