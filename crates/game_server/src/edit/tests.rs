//! One rejection test per handler rule (INV-02), plus the accepted path and the cache bump.
//! The network path (two clients) is tested in `game_client`'s `net` tests.

use std::collections::BTreeMap;

use super::*;
use crate::streaming::{Availability, ChunkState, Interest, StreamingLimits};
use crate::world::ChunkResidency;
use crate::world::chunk_data;
use game_protocol::ChunkPayload;
use game_sim::PLAYER_HEIGHT;
use game_voxel::LocalPos;
use game_voxel::{ChunkStorage, Face, WORLD_MAX_Y};

const U: i32 = SUB_BLOCK_UNITS;
const NOW: Tick = Tick(1_000);

fn registry() -> BlockRegistry {
    game_content::load_core_pack(
        game_content::test_support::CORE_DIR,
        game_content::test_support::CORE_MANIFEST,
        game_content::test_support::CORE_BLOCK_FILES,
    )
    .unwrap()
}

/// Chunks (-1..=1, 0, -1..=1) loaded: stone at y < 1 (a floor), air above; bedrock at
/// (2, 0, 2). The player stands at the centre of block (0, 1, 0).
struct Fixture {
    world: VoxelWorld,
    registry: BlockRegistry,
    stone: BlockId,
    bedrock: BlockId,
    feet: SubBlockPos,
}

fn fixture() -> Fixture {
    let registry = registry();
    let stone = registry.id_of("core:stone").unwrap();
    let bedrock = registry.id_of("core:bedrock").unwrap();
    let mut world = VoxelWorld::default();
    for x in -1..=1 {
        for z in -1..=1 {
            world.insert_chunk(ChunkPos::new(x, 0, z), ChunkStorage::default());
            world.insert_chunk(ChunkPos::new(x, -1, z), ChunkStorage::Uniform(stone));
        }
    }
    for x in -32..64 {
        for z in -32..64 {
            world.set_block(BlockPos::new(x, 0, z), stone);
        }
    }
    world.set_block(BlockPos::new(2, 0, 2), bedrock);
    let feet = SubBlockPos::new(U / 2, U, U / 2);
    Fixture {
        world,
        registry,
        stone,
        bedrock,
        feet,
    }
}

impl Fixture {
    fn edit(&mut self, edit: Edit, limiter: &mut EditLimiter) -> Result<Applied, EditRejection> {
        let players = [player_aabb(self.feet)];
        check_and_apply(
            &mut self.world,
            &self.registry,
            edit,
            Some(self.feet),
            &players,
            limiter,
            NOW,
            |_| true,
        )
    }

    /// `edit` is refused with `expected` and the world is unchanged.
    fn assert_rejected(&mut self, edit: Edit, expected: EditRejection) {
        let before = self.world.clone();
        let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
        assert_eq!(self.edit(edit, &mut limiter), Err(expected));
        assert_eq!(self.world, before, "world changed on rejection");
        assert_eq!(limiter.cooldown, EditCooldown::default(), "cooldown armed");
    }
}

fn brk(x: i32, y: i32, z: i32) -> Edit {
    Edit::Break {
        block: BlockPos::new(x, y, z),
    }
}

#[test]
fn valid_break_and_place_are_applied() {
    let mut f = fixture();
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let pos = BlockPos::new(3, 0, 0);
    let applied = f.edit(brk(3, 0, 0), &mut limiter).unwrap();
    assert_eq!(
        (applied.pos, applied.old, applied.new),
        (pos, f.stone, BlockId::AIR)
    );
    assert_eq!(f.world.block(pos), Some(BlockId::AIR));

    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let place = Edit::Place {
        against: BlockPos::new(-2, 0, 0),
        face: Face::PosY,
        block: f.stone,
    };
    let applied = f.edit(place, &mut limiter).unwrap();
    assert_eq!(applied.pos, BlockPos::new(-2, 1, 0));
    assert_eq!(f.world.block(applied.pos), Some(f.stone));
}

#[test]
fn rate_limit_rejects_past_the_burst_then_refills() {
    let mut f = fixture();
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    // Every request takes a token, even one the rules refuse (breaking air here).
    for _ in 0..EDIT_BURST {
        assert_eq!(
            f.edit(brk(0, 5, 0), &mut limiter),
            Err(EditRejection::Rule(EditError::BreakAir))
        );
    }
    let before = f.world.clone();
    assert_eq!(
        f.edit(brk(3, 0, 0), &mut limiter),
        Err(EditRejection::RateLimited)
    );
    assert_eq!(f.world, before);
    // One token back per EDIT_REFILL_TICKS.
    let players = [player_aabb(f.feet)];
    let later = Tick(NOW.0 + EDIT_REFILL_TICKS);
    let mut run = |now| {
        check_and_apply(
            &mut f.world,
            &f.registry,
            brk(3, 0, 0),
            Some(f.feet),
            &players,
            &mut limiter,
            now,
            |_| true,
        )
    };
    assert!(run(later).is_ok());
    assert_eq!(run(later), Err(EditRejection::RateLimited));
}

#[test]
fn configured_limits_size_and_refill_the_bucket() {
    let limits = EditLimits {
        burst: 2,
        refill_ticks: 30,
        ..EditLimits::default()
    };
    let mut limiter = EditLimiter::new(NOW, &limits);
    assert!(limiter.take_token(NOW));
    assert!(limiter.take_token(NOW));
    assert!(!limiter.take_token(NOW));
    assert!(!limiter.take_token(Tick(NOW.0 + 29)));
    assert!(limiter.take_token(Tick(NOW.0 + 30)));
    // A long pause refills up to the configured burst only.
    let much_later = Tick(NOW.0 + 3_000);
    assert!(limiter.take_token(much_later));
    assert!(limiter.take_token(much_later));
    assert!(!limiter.take_token(much_later));
    // A zero refill period would divide by zero: clamped to 1.
    let mut limiter = EditLimiter::new(
        NOW,
        &EditLimits {
            refill_ticks: 0,
            ..limits
        },
    );
    assert!(limiter.take_token(Tick(NOW.0 + 1)));
}

#[test]
fn bucket_survives_tick_wrap_around() {
    let mut limiter = EditLimiter::new(Tick(u32::MAX - 1), &EditLimits::default());
    for _ in 0..EDIT_BURST {
        assert!(limiter.take_token(Tick(u32::MAX - 1)));
    }
    assert!(!limiter.take_token(Tick(u32::MAX)));
    // u32::MAX - 1 + 6 wraps to 4.
    assert!(limiter.take_token(Tick(4)));
    assert!(!limiter.take_token(Tick(4)));
}

#[test]
fn connection_without_player_is_rejected() {
    let mut f = fixture();
    let before = f.world.clone();
    let result = check_and_apply(
        &mut f.world,
        &f.registry,
        brk(3, 0, 0),
        None,
        &[],
        &mut EditLimiter::new(NOW, &EditLimits::default()),
        NOW,
        |_| true,
    );
    assert_eq!(result, Err(EditRejection::NoPlayer));
    assert_eq!(f.world, before);
}

#[test]
fn out_of_world_is_rejected() {
    let mut f = fixture();
    let above = BlockPos::new(0, WORLD_MAX_Y, 0);
    f.assert_rejected(
        Edit::Break { block: above },
        EditRejection::OutOfWorld(above),
    );
    // The targeted block is fine, the changed cell wraps past i32::MAX.
    let edge = BlockPos::new(i32::MAX, 0, 0);
    let place = Edit::Place {
        against: edge,
        face: Face::PosX,
        block: f.stone,
    };
    f.assert_rejected(place, EditRejection::OutOfWorld(edge));
}

#[test]
fn unloaded_chunk_is_rejected() {
    let mut f = fixture();
    // Chunk (2, 0, 0) is not loaded; the player's reach is irrelevant here.
    let far = BlockPos::new(64, 0, 0);
    f.assert_rejected(Edit::Break { block: far }, EditRejection::NotLoaded(far));
    // Placing from a loaded block into an unloaded chunk (above y = 31: chunk (0, 1, 0)).
    let top = BlockPos::new(0, 31, 0);
    f.world.set_block(top, f.stone);
    let place = Edit::Place {
        against: top,
        face: Face::PosY,
        block: f.stone,
    };
    f.assert_rejected(place, EditRejection::NotLoaded(BlockPos::new(0, 32, 0)));
}

#[test]
fn reach_is_measured_from_the_server_eye_with_one_block_of_slack() {
    let mut f = fixture();
    // Eye at (0.5, 1 + 1.62, 0.5). Floor block (x, 0, 0): closest point (x, 1, 0.5), so the
    // distance is sqrt((x - 0.5)² + 1.62²); 6 blocks of reach + slack reaches x = 6, not 7.
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    assert!(f.edit(brk(6, 0, 0), &mut limiter).is_ok());
    let far = BlockPos::new(7, 0, 0);
    f.assert_rejected(Edit::Break { block: far }, EditRejection::OutOfReach(far));
    // Placing: reach is measured to the block placed against, not to the new cell.
    let place = Edit::Place {
        against: far,
        face: Face::NegX,
        block: f.stone,
    };
    f.assert_rejected(place, EditRejection::OutOfReach(far));
}

#[test]
fn shared_rules_are_applied_after_the_server_checks() {
    let mut f = fixture();
    f.assert_rejected(brk(2, 0, 2), EditRejection::Rule(EditError::Unbreakable));
    // Placing into the editor's own body.
    let into_player = Edit::Place {
        against: BlockPos::new(0, 0, 0),
        face: Face::PosY,
        block: f.stone,
    };
    f.assert_rejected(
        into_player,
        EditRejection::Rule(EditError::ObstructedByPlayer),
    );
    let not_placeable = Edit::Place {
        against: BlockPos::new(1, 0, 0),
        face: Face::PosY,
        block: f.bedrock,
    };
    f.assert_rejected(
        not_placeable,
        EditRejection::Rule(EditError::NotPlaceable(f.bedrock)),
    );
    // The cooldown is the connection's, in server ticks.
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    assert!(f.edit(brk(3, 0, 0), &mut limiter).is_ok());
    assert_eq!(
        f.edit(brk(4, 0, 0), &mut limiter),
        Err(EditRejection::Rule(EditError::Cooldown))
    );
}

#[test]
fn within_reach_is_exact_at_the_bound() {
    let eye = [0, 0, 0];
    // Block (5, 0, 0): closest point at x = 5 blocks exactly.
    assert!(within_reach(eye, BlockPos::new(5, 0, 0), 5 * U));
    assert!(!within_reach(eye, BlockPos::new(5, 0, 0), 5 * U - 1));
    // Inside the block: distance 0. Negative side: the far face is the closest one.
    assert!(within_reach(eye, BlockPos::new(0, 0, 0), 0));
    assert!(within_reach(eye, BlockPos::new(-6, 0, 0), 5 * U));
    assert!(!within_reach(eye, BlockPos::new(-7, 0, 0), 5 * U));
    // Extreme inputs do not overflow.
    assert!(!within_reach(
        [i64::from(i32::MAX); 3],
        BlockPos::new(i32::MIN, i32::MIN, i32::MIN),
        i32::MAX
    ));
}

#[test]
fn eye_is_above_the_feet_inside_the_player_box() {
    let feet = SubBlockPos::new(3, -7, 11);
    assert_eq!(eye(feet), [3, -7 + i64::from(EYE_HEIGHT), 11]);
    const { assert!(EYE_HEIGHT > 0 && EYE_HEIGHT < PLAYER_HEIGHT) };
}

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
    let chunk = ChunkStorage::decode(bytes.as_bytes()).unwrap();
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

/// Modified chunks cannot be unloaded before chunk persistence: past the cap, an edit that
/// would modify one more chunk is refused (typed, counted, the world unchanged), while edits
/// in chunks already modified keep working.
#[test]
fn the_modified_chunks_cap_refuses_new_chunks_only() {
    let mut f = fixture();
    // Two floor chunks within reach: (0, 0, 0) and (-1, 0, 0).
    let (inside, other) = (BlockPos::new(3, 0, 0), BlockPos::new(-3, 0, 0));
    let mut messages = ChunkMessages(
        [inside.chunk(), other.chunk()]
            .into_iter()
            .map(|pos| (pos, chunk_data(pos, f.world.chunk(pos).unwrap()).unwrap()))
            .collect(),
    );
    let mut residency = ChunkResidency::default();
    let players = [player_aabb(f.feet)];
    let link = Entity::from_raw_u32(1).unwrap();
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut frame = FrameEdits::default();
    let mut request = |frame: &mut FrameEdits,
                       world: &mut VoxelWorld,
                       residency: &mut ChunkResidency,
                       limiter: &mut EditLimiter,
                       now: Tick,
                       block: BlockPos| {
        frame.request(
            world,
            &f.registry,
            (&mut messages, residency, 1),
            &players,
            now,
            (link, Some(f.feet), limiter),
            0,
            Edit::Break { block },
        );
    };
    // The first edit modifies a chunk: the cap of 1 is reached.
    request(
        &mut frame,
        &mut f.world,
        &mut residency,
        &mut limiter,
        NOW,
        inside,
    );
    assert_eq!(limiter.accepted, 1);
    assert!(residency.is_modified(inside.chunk()));
    // Another chunk: refused, nothing changes, warned once.
    let before = f.world.clone();
    let later = Tick(NOW.0 + EDIT_REFILL_TICKS);
    request(
        &mut frame,
        &mut f.world,
        &mut residency,
        &mut limiter,
        later,
        other,
    );
    assert_eq!((limiter.accepted, limiter.rejected), (1, 1));
    assert_eq!(f.world, before);
    assert!(!residency.is_modified(other.chunk()));
    assert!(limiter.warned_modified_cap);
    let pure = check_and_apply(
        &mut f.world.clone(),
        &f.registry,
        Edit::Break { block: other },
        Some(f.feet),
        &players,
        &mut EditLimiter::new(NOW, &EditLimits::default()),
        NOW,
        |chunk| residency.may_modify(chunk, 1),
    );
    assert_eq!(
        pure,
        Err(EditRejection::TooManyModifiedChunks(other.chunk()))
    );
    // The same chunk again: accepted.
    let later = Tick(later.0 + EDIT_REFILL_TICKS);
    let next = BlockPos::new(4, 0, 0);
    request(
        &mut frame,
        &mut f.world,
        &mut residency,
        &mut limiter,
        later,
        next,
    );
    assert_eq!(limiter.accepted, 2);
    assert_eq!(f.world.block(next), Some(BlockId::AIR));
    assert_eq!(residency.modified_len(), 1);
}

/// Memory bound: a player walking over many chunks and editing one block in each never
/// leaves more than the cap of modified chunks behind.
#[test]
fn edits_over_many_chunks_never_exceed_the_modified_chunks_cap() {
    let mut f = fixture();
    let cap = 4;
    let mut messages = ChunkMessages::default();
    let mut floor_chunks = Vec::new();
    for x in -1..=1 {
        for z in -1..=1 {
            let pos = ChunkPos::new(x, 0, z);
            messages
                .0
                .insert(pos, chunk_data(pos, f.world.chunk(pos).unwrap()).unwrap());
            floor_chunks.push(pos);
        }
    }
    let mut residency = ChunkResidency::default();
    let link = Entity::from_raw_u32(1).unwrap();
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut frame = FrameEdits::default();
    let mut now = NOW;
    for (i, &chunk) in floor_chunks.iter().enumerate() {
        // The player walks to the chunk and breaks a floor block two blocks away.
        let block = chunk.block(LocalPos::new(10, 0, 10).unwrap());
        let feet = SubBlockPos::new((block.x - 2) * U + U / 2, U, block.z * U + U / 2);
        frame.request(
            &mut f.world,
            &f.registry,
            (&mut messages, &mut residency, cap),
            &[player_aabb(feet)],
            now,
            (link, Some(feet), &mut limiter),
            u32::try_from(i).unwrap(),
            Edit::Break { block },
        );
        now = Tick(now.0 + EDIT_REFILL_TICKS);
        assert!(residency.modified_len() <= cap);
    }
    assert_eq!(residency.modified_len(), cap);
    assert_eq!(limiter.accepted, 4);
    assert_eq!(limiter.rejected, 5, "every chunk past the cap");
    assert_eq!(frame.changes.len(), 4);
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
    let players = [player_aabb(f.feet), player_aabb(near)];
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
            &mut f.world,
            &f.registry,
            (&mut messages, &mut ChunkResidency::default(), usize::MAX),
            &players,
            NOW,
            (link, Some(feet), limiter),
            seq,
            edit,
        );
    }
    assert_eq!((limiter_a.rejected, limiter_b.accepted), (1, 1));
    assert_eq!(
        frame.changes,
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
                        actual: BlockId::AIR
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
fn stream_holding(centre: ChunkPos) -> ChunkStream {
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
        &mut f.world,
        &f.registry,
        (&mut messages, &mut ChunkResidency::default(), usize::MAX),
        &[player_aabb(f.feet)],
        NOW,
        (link, Some(f.feet), &mut limiter),
        0,
        brk(3, 0, 0),
    );
    assert_eq!(frame.changes.len(), 1);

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
