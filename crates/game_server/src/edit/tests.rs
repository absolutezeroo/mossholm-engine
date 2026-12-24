//! One rejection test per handler rule (INV-02), plus the accepted path and the cache bump,
//! through [`check_and_apply`] and [`FrameEdits`].
//! The network path (two clients) is tested in `game_client`'s `net` tests.

use std::collections::BTreeMap;

use super::*;
use crate::streaming::{Availability, ChunkState, Interest, StreamingLimits};
use crate::world::{ChunkResidency, ModifiedCaps};
use game_voxel::ChunkRevision;

/// Caps never reached in a test.
const NO_CAP: ModifiedCaps = ModifiedCaps {
    global: usize::MAX,
    per_client: usize::MAX,
};
use crate::world::chunk_data;
use game_protocol::PlayerId;

/// Player `raw`'s id.
fn player(raw: u32) -> PlayerId {
    PlayerId::new(raw).unwrap()
}

/// The player of link `link` (player `link`) standing at `feet`.
fn editor_of(link: u32, feet: SubBlockPos) -> Option<Editor> {
    Some(Editor {
        feet,
        player: player(link),
        may_build: true,
        may_interact: true,
    })
}

/// The first player standing at `feet`.
fn editor(feet: SubBlockPos) -> Option<Editor> {
    editor_of(1, feet)
}
use game_protocol::ChunkPayload;
use game_sim::{PLAYER_HEIGHT, player_aabb};
use game_voxel::LocalPos;
use game_voxel::{Cell, ChunkStorage, Face, WORLD_MAX_Y};

const U: i32 = SUB_BLOCK_UNITS;
const NOW: Tick = Tick(1_000);

fn registry() -> BlockRegistry {
    game_content::test_support::shipped_registry()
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
    fixture_with(registry())
}

fn fixture_with(registry: BlockRegistry) -> Fixture {
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let bedrock = registry.id_of("mossholm_survival:bedrock").unwrap();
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
            &mut EditContext {
                world: &mut self.world,
                registry: &self.registry,
                players: &players,
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now: NOW,
                scheduled: None,
                timed: None,
            },
            edit,
            editor(self.feet),
            limiter,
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
        (pos, Cell::single(f.stone), Cell::single(BlockId::AIR))
    );
    assert_eq!(f.world.block(pos), Some(BlockId::AIR));

    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let place = Edit::Place {
        against: BlockPos::new(-2, 0, 0),
        face: Face::PosY,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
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
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &players,
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now,
                scheduled: None,
                timed: None,
            },
            brk(3, 0, 0),
            editor(f.feet),
            &mut limiter,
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

/// Audit A23: the client measured its cooldown between its clicks; the packet of the first came
/// late. Measured between their arrivals, the second was refused.
#[test]
fn edits_rightly_spaced_are_accepted_however_close_they_arrive() {
    let at = |tick: u32| Tick(NOW.0 + tick);
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    // Made at 0, applied at 4; then made and applied at 6.
    for (asked, now) in [(0, 4), (6, 6), (12, 26), (18, 26), (24, 26)] {
        let made = limiter.made_at(at(asked), at(now));
        assert_eq!(made, at(asked));
        assert!(limiter.cooldown.is_ready(made), "made at {asked}");
        limiter.cooldown = EditCooldown::armed_at(made);
    }
    assert!(
        !limiter.cooldown.is_ready(limiter.made_at(at(29), at(35))),
        "made five ticks after the last"
    );
}

/// What lying about its ticks gains a client: the few edits of one lateness together after a
/// pause, then the same rate as everyone.
#[test]
fn backdated_edits_are_a_short_burst_never_a_faster_rate() {
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut accepted = |now: u32| {
        let now = Tick(NOW.0 + now);
        (0..=1_000)
            .rev()
            .filter(|&ago| {
                let made = limiter.made_at(Tick(now.0 - ago), now);
                let ready = limiter.cooldown.is_ready(made);
                if ready {
                    limiter.cooldown = EditCooldown::armed_at(made);
                }
                ready
            })
            .count()
    };
    assert_eq!(accepted(1_000), 3, "after a long pause");
    let ticks = 600;
    let after: usize = (1_001..=1_000 + ticks).map(&mut accepted).sum();
    assert_eq!(after, usize::try_from(ticks / EDIT_COOLDOWN_TICKS).unwrap());
}

/// The tick is the client's word: it never makes an edit sooner than it could have been.
#[test]
fn a_false_tick_never_shortens_the_cooldown() {
    let at = |tick: u32| Tick(NOW.0 + tick);
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    limiter.cooldown = EditCooldown::armed_at(at(100));
    // Before the last edit, to come, and absurd ones.
    for asked in [at(99), at(0), at(103), Tick(0), at(1 << 31), Tick(u32::MAX)] {
        let made = limiter.made_at(asked, at(102));
        assert!(
            (at(100).0..=at(102).0).contains(&made.0),
            "{asked:?}: {made:?}"
        );
        assert!(!limiter.cooldown.is_ready(made), "{asked:?}");
    }
    // A tick long gone counts for the oldest one allowed.
    assert_eq!(
        limiter.made_at(at(101), at(1_000)),
        at(1_000 - MAX_EDIT_LATENESS_TICKS)
    );
    // Across the wrap.
    let limiter = EditLimiter::new(Tick(u32::MAX), &EditLimits::default());
    assert_eq!(limiter.made_at(Tick(u32::MAX), Tick(3)), Tick(u32::MAX));
}

#[test]
fn connection_without_player_is_rejected() {
    let mut f = fixture();
    let before = f.world.clone();
    let result = check_and_apply(
        &mut EditContext {
            world: &mut f.world,
            registry: &f.registry,
            players: &[],
            residency: &mut ChunkResidency::default(),
            caps: NO_CAP,
            now: NOW,
            scheduled: None,
            timed: None,
        },
        brk(3, 0, 0),
        None,
        &mut EditLimiter::new(NOW, &EditLimits::default()),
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
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosX),
    };
    f.assert_rejected(place, EditRejection::OutOfWorld(edge));
}

#[test]
fn unloaded_chunk_is_rejected() {
    let mut f = fixture();
    // Chunk (2, 0, 0) is not loaded; the player's reach is irrelevant here.
    let far = BlockPos::new(64, 0, 0);
    f.assert_rejected(Edit::Break { block: far }, EditRejection::NotLoaded(far));
    // Placing from a loaded block into an unloaded chunk (above y = 31: chunk (0, 1, 0)); the
    // player stands within reach of the aimed block, which reach is measured to first (step
    // B3-2b: the destination is the resolver's, after the reach).
    let top = BlockPos::new(0, 31, 0);
    f.world.set_block(top, f.stone);
    f.feet = SubBlockPos::new(U / 2, 30 * U, U / 2);
    let place = Edit::Place {
        against: top,
        face: Face::PosY,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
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
        aim: game_protocol::PlaceAim::at_face_centre(Face::NegX),
    };
    f.assert_rejected(place, EditRejection::OutOfReach(far));
    // Breaking a part (step M4): measured to its cell, as a break.
    let part = Edit::BreakPart {
        block: far,
        face: Face::PosY,
        hit: [128, 255, 128],
    };
    f.assert_rejected(part, EditRejection::OutOfReach(far));
    let unloaded = BlockPos::new(0, 0, 200);
    f.assert_rejected(
        Edit::BreakPart {
            block: unloaded,
            face: Face::PosY,
            hit: [128, 255, 128],
        },
        EditRejection::NotLoaded(unloaded),
    );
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
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    f.assert_rejected(
        into_player,
        EditRejection::Rule(EditError::ObstructedByPlayer),
    );
    let not_placeable = Edit::Place {
        against: BlockPos::new(1, 0, 0),
        face: Face::PosY,
        block: f.bedrock,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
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

/// The nine floor chunks of the fixture, cached, and a request helper: the player of `link`
/// stands two blocks west of the block it breaks, in chunk `chunk`.
struct Quotas {
    f: Fixture,
    messages: ChunkMessages,
    residency: ChunkResidency,
    caps: ModifiedCaps,
    frame: FrameEdits,
    now: Tick,
}

impl Quotas {
    fn new(caps: ModifiedCaps) -> Self {
        let f = fixture();
        let mut messages = ChunkMessages::default();
        for pos in floor_chunks() {
            messages
                .0
                .insert(pos, chunk_data(pos, f.world.chunk(pos).unwrap()).unwrap());
        }
        Self {
            f,
            messages,
            residency: ChunkResidency::default(),
            caps,
            frame: FrameEdits::default(),
            now: NOW,
        }
    }

    /// Link `link` breaks the block at `local` (y = 0) of floor chunk `chunk`. Returns whether
    /// it was accepted.
    fn edit(
        &mut self,
        link: u32,
        limiter: &mut EditLimiter,
        chunk: ChunkPos,
        local: (u16, u16),
    ) -> bool {
        let block = chunk.block(LocalPos::new(local.0, 0, local.1).unwrap());
        let feet = SubBlockPos::new((block.x - 2) * U + U / 2, U, block.z * U + U / 2);
        let accepted = limiter.accepted;
        // One refill per request: rate and cooldown never interfere.
        self.now = Tick(self.now.0 + EDIT_REFILL_TICKS);
        self.frame.request(
            &mut EditContext {
                world: &mut self.f.world,
                registry: &self.f.registry,
                players: &[player_aabb(feet)],
                residency: &mut self.residency,
                caps: self.caps,
                now: self.now,
                scheduled: None,
                timed: None,
            },
            &mut self.messages,
            Requester {
                asked_at: self.now,
                link: Entity::from_raw_u32(link).unwrap(),
                host: false,
                editor: editor_of(link, feet),
                limiter: &mut *limiter,
            },
            0,
            Edit::Break { block },
        );
        limiter.accepted > accepted
    }
}

fn floor_chunks() -> Vec<ChunkPos> {
    let mut chunks = Vec::new();
    for x in -1..=1 {
        for z in -1..=1 {
            chunks.push(ChunkPos::new(x, 0, z));
        }
    }
    chunks
}

/// Modified chunks stay in memory until their edits are on disk, so each connection may
/// modify at most its quota of new chunks: one connection over its quota never blocks
/// another, and edits in chunks already modified (by anyone) keep working.
#[test]
fn a_client_over_its_quota_does_not_block_another() {
    let mut q = Quotas::new(ModifiedCaps {
        global: 100,
        per_client: 2,
    });
    let chunks = floor_chunks();
    let (mut a, mut b) = (
        EditLimiter::new(NOW, &EditLimits::default()),
        EditLimiter::new(NOW, &EditLimits::default()),
    );
    assert!(q.edit(1, &mut a, chunks[0], (10, 10)));
    assert!(q.edit(1, &mut a, chunks[1], (10, 10)));
    assert_eq!(q.residency.modified_by(player(1)), 2);
    // A third new chunk: refused for A, typed, the world unchanged, warned once.
    let before = q.f.world.clone();
    assert!(!q.edit(1, &mut a, chunks[2], (10, 10)));
    assert_eq!(q.f.world, before);
    assert!(q.residency.warned_quota(player(1)));
    assert!(!q.residency.is_modified(chunks[2]));
    let pure = check_and_apply(
        &mut EditContext {
            world: &mut q.f.world.clone(),
            registry: &q.f.registry,
            players: &[],
            residency: &mut q.residency,
            caps: q.caps,
            now: Tick(q.now.0 + EDIT_REFILL_TICKS),
            scheduled: None,
            timed: None,
        },
        Edit::Break {
            block: chunks[2].block(LocalPos::new(10, 0, 10).unwrap()),
        },
        editor_of(
            1,
            SubBlockPos::new(
                (chunks[2].block(LocalPos::default()).x + 8) * U,
                U,
                (chunks[2].block(LocalPos::default()).z + 10) * U,
            ),
        ),
        &mut a.clone(),
    );
    assert_eq!(pure, Err(EditRejection::ModifiedChunkQuota(chunks[2])));
    // B has its own quota: it modifies that chunk.
    assert!(q.edit(2, &mut b, chunks[2], (10, 10)));
    assert_eq!(q.residency.modified_by(player(2)), 1);
    // A may edit in it now (modified by B), and in its own chunks, without using its quota.
    assert!(q.edit(1, &mut a, chunks[2], (11, 10)));
    assert!(q.edit(1, &mut a, chunks[0], (11, 10)));
    assert_eq!(q.residency.modified_by(player(1)), 2);
    assert_eq!(q.residency.modified_len(), 3);
    assert!(
        !q.residency.warned_full(),
        "the global cap was never reached"
    );
}

/// An edit refused by any rule, the shared ones included, neither uses the quota nor marks
/// its chunk: only accepted edits count.
#[test]
fn a_refused_edit_in_a_new_chunk_uses_no_quota() {
    let mut q = Quotas::new(ModifiedCaps {
        global: 100,
        per_client: 1,
    });
    let chunk = floor_chunks()[0];
    let mut a = EditLimiter::new(NOW, &EditLimits::default());
    // Above the floor: air, which `try_edit` refuses to break.
    let air = chunk.block(LocalPos::new(10, 5, 10).unwrap());
    let feet = SubBlockPos::new((air.x - 2) * U + U / 2, U, air.z * U + U / 2);
    q.frame.request(
        &mut EditContext {
            world: &mut q.f.world,
            registry: &q.f.registry,
            players: &[player_aabb(feet)],
            residency: &mut q.residency,
            caps: q.caps,
            now: Tick(NOW.0 + EDIT_REFILL_TICKS),
            scheduled: None,
            timed: None,
        },
        &mut q.messages,
        Requester {
            asked_at: Tick(NOW.0 + EDIT_REFILL_TICKS),
            link: Entity::from_raw_u32(1).unwrap(),
            host: false,
            editor: editor_of(1, feet),
            limiter: &mut a,
        },
        0,
        Edit::Break { block: air },
    );
    assert_eq!(
        (a.accepted, a.rejected, q.residency.modified_by(player(1))),
        (0, 1, 0)
    );
    assert!(!q.residency.is_modified(chunk));
    // Its quota of one is intact.
    assert!(q.edit(1, &mut a, chunk, (10, 10)));
    assert_eq!(q.residency.modified_by(player(1)), 1);
}

/// The global cap is the memory bound: past it, nobody may modify a new chunk (one operator
/// alert), while edits in modified chunks keep working.
#[test]
fn the_global_cap_bounds_modified_chunks_for_everyone() {
    let mut q = Quotas::new(ModifiedCaps {
        global: 4,
        per_client: 3,
    });
    let chunks = floor_chunks();
    let mut limiters: Vec<_> = (0..3)
        .map(|_| EditLimiter::new(NOW, &EditLimits::default()))
        .collect();
    let mut accepted = 0;
    // Three clients, three new chunks each: 9 attempts, at most 4 modified chunks.
    for (i, &chunk) in chunks.iter().enumerate() {
        let link = i % 3;
        if q.edit(
            u32::try_from(link + 1).unwrap(),
            &mut limiters[link],
            chunk,
            (10, 10),
        ) {
            accepted += 1;
        }
        assert!(q.residency.modified_len() <= 4);
    }
    assert_eq!((accepted, q.residency.modified_len()), (4, 4));
    assert!(q.residency.warned_full());
    assert!(
        (1..=3).all(|link| !q.residency.warned_quota(player(link))),
        "the global cap, not quotas"
    );
    // Every client may still edit inside the modified chunks.
    for (link, limiter) in limiters.iter_mut().enumerate() {
        assert!(q.edit(
            u32::try_from(link + 1).unwrap(),
            limiter,
            chunks[0],
            (12 + u16::try_from(link).unwrap(), 10)
        ));
    }
    assert_eq!(q.residency.modified_len(), 4);
    assert_eq!(q.frame.records.len(), 4 + 3);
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
            &mut EditContext {
                world: &mut f.world,
                registry: &f.registry,
                players: &players,
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now: NOW,
                scheduled: None,
                timed: None,
            },
            &mut messages,
            Requester {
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
        &mut EditContext {
            world: &mut f.world,
            registry: &f.registry,
            players: &[player_aabb(f.feet)],
            residency: &mut ChunkResidency::default(),
            caps: NO_CAP,
            now: NOW,
            scheduled: None,
            timed: None,
        },
        &mut messages,
        Requester {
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

/// Step S4b-4: an accepted edit is journaled with its chunk's new revision; a frame that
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
    let players = [player_aabb(f.feet)];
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
            },
            &mut messages,
            Requester {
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
                [crate::world::EditRecord {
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

/// Step S4c-5c (INV-20): the quota is the player's, not the connection's: a player
/// reconnecting (a new link and limiter) keeps what it uses, so a reconnect loop cannot fill
/// the global cap.
#[test]
fn a_players_quota_survives_its_reconnection() {
    let mut q = Quotas::new(ModifiedCaps {
        global: 100,
        per_client: 2,
    });
    let chunks = floor_chunks();
    let mut first = EditLimiter::new(NOW, &EditLimits::default());
    assert!(q.edit(1, &mut first, chunks[0], (10, 10)));
    assert!(q.edit(1, &mut first, chunks[1], (10, 10)));
    // Reconnected: a fresh limiter, the same player.
    let mut again = EditLimiter::new(NOW, &EditLimits::default());
    assert!(
        !q.edit(1, &mut again, chunks[2], (10, 10)),
        "its quota is used up"
    );
    assert!(q.residency.warned_quota(player(1)), "refused for its quota");
    assert_eq!(q.residency.modified_by(player(1)), 2);
    assert!(!q.residency.is_modified(chunks[2]));
}

/// Step B3-2b (ADR 0035): the modified-chunk caps are counted on the chunk the placement
/// lands in, the resolver's destination, not the aimed block's: aimed in chunk (0, 0, 0),
/// already modified, the block goes across the border into chunk (1, 0, 0), new, past the
/// player's quota.
#[test]
fn the_caps_are_counted_on_the_destinations_chunk() {
    let mut f = fixture();
    let aimed = BlockPos::new(31, 1, 0);
    f.world.set_block(aimed, f.stone);
    let feet = SubBlockPos::new(29 * U + U / 2, U, U / 2);
    let mut residency = ChunkResidency::default();
    residency.mark_modified_by(ChunkPos::new(0, 0, 0), Some(player(1)));
    let place = Edit::Place {
        against: aimed,
        face: Face::PosX,
        block: f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosX),
    };
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let result = check_and_apply(
        &mut EditContext {
            world: &mut f.world,
            registry: &f.registry,
            players: &[player_aabb(feet)],
            residency: &mut residency,
            caps: ModifiedCaps {
                global: 100,
                per_client: 1,
            },
            now: NOW,
            scheduled: None,
            timed: None,
        },
        place,
        editor_of(1, feet),
        &mut limiter,
    );
    assert_eq!(
        result,
        Err(EditRejection::ModifiedChunkQuota(ChunkPos::new(1, 0, 0)))
    );
    assert_eq!(f.world.block(BlockPos::new(32, 1, 0)), Some(BlockId::AIR));
}

/// Review of B3-2b: a refusal before the reach is passed names the aimed cell, never the
/// resolver's destination. Otherwise an out-of-reach or rate-limited placement aimed at any
/// loaded block told the client whether that block is full and the cell beyond it free.
#[test]
fn a_refusal_before_the_reach_never_names_the_cell_beyond() {
    let mut q = Quotas::new(NO_CAP);
    // A full block far from the player, air above it: a placement on its top would resolve
    // to the cell above.
    let far = BlockPos::new(20, 0, 20);
    let place = Edit::Place {
        against: far,
        face: Face::PosY,
        block: q.f.stone,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    let feet = SubBlockPos::new(U / 2, U, U / 2);
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let request = |q: &mut Quotas, limiter: &mut EditLimiter, seq| {
        q.frame.request(
            &mut EditContext {
                world: &mut q.f.world,
                registry: &q.f.registry,
                players: &[player_aabb(feet)],
                residency: &mut q.residency,
                caps: q.caps,
                now: q.now,
                scheduled: None,
                timed: None,
            },
            &mut q.messages,
            Requester {
                asked_at: q.now,
                link: Entity::from_raw_u32(1).unwrap(),
                host: false,
                editor: editor_of(1, feet),
                limiter,
            },
            seq,
            place,
        );
    };
    // Out of reach.
    request(&mut q, &mut limiter, 0);
    // Rate limited: the bucket emptied first.
    while limiter.take_token(q.now) {}
    request(&mut q, &mut limiter, 1);
    let named: Vec<_> = q
        .frame
        .acks
        .iter()
        .map(|&(_, seq, pos)| (seq, pos))
        .collect();
    assert_eq!(named, [(0, Some(far)), (1, Some(far))]);
    // Within reach, a refusal after the destination is decided names it: saves off, a click
    // on top of a nearby block names the cell above it.
    let near = BlockPos::new(2, 0, 0);
    q.frame.not_saving = true;
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    q.frame.request(
        &mut EditContext {
            world: &mut q.f.world,
            registry: &q.f.registry,
            players: &[player_aabb(feet)],
            residency: &mut q.residency,
            caps: q.caps,
            now: q.now,
            scheduled: None,
            timed: None,
        },
        &mut q.messages,
        Requester {
            asked_at: q.now,
            link: Entity::from_raw_u32(1).unwrap(),
            host: false,
            editor: editor_of(1, feet),
            limiter: &mut limiter,
        },
        2,
        Edit::Place {
            against: near,
            face: Face::PosY,
            block: q.f.stone,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    assert_eq!(
        q.frame.acks.last().map(|&(_, seq, pos)| (seq, pos)),
        Some((2, Some(BlockPos::new(2, 1, 0))))
    );
}

/// The shipped packs plus an oak slab: two slabs of different materials (step M4).
fn registry_with_two_slabs() -> BlockRegistry {
    let slab = "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, \
                16)]))])";
    let files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES
        .iter()
        .copied()
        .chain([("test_oak_slab.ron", slab)])
        .collect();
    game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry
}

/// Step M4 (ADR 0036 amendment): a cell holding two slabs is sent with its second layer, a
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
                players: &[player_aabb(f.feet)],
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now: NOW,
                scheduled: None,
                timed: None,
            },
            &mut messages,
            Requester {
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

/// Step W5 (ADR 0047): a block placed into a fluid that cannot share its cell displaces it, a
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
                players: &[player_aabb(f.feet)],
                residency: &mut ChunkResidency::default(),
                caps: NO_CAP,
                now: NOW,
                scheduled: None,
                timed: None,
            },
            &mut messages,
            Requester {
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

/// ADR 0041: each edit needs its own capability: without `mossholm.build` placing and
/// breaking are refused while interacting is judged by the rules; without `mossholm.interact`,
/// the reverse. Refused before the reach, nothing changed.
#[test]
fn an_editor_without_the_capability_is_refused() {
    let interact = |f: &Fixture| Edit::Interact {
        block: BlockPos::new(3, 0, 0),
        face: game_voxel::Face::PosY,
        hit: [128, 255, 128],
        expected: f.stone,
    };
    for (may_build, may_interact) in [(false, true), (true, false)] {
        let mut f = fixture();
        let before = f.world.clone();
        let mut who = editor(f.feet).unwrap();
        who.may_build = may_build;
        who.may_interact = may_interact;
        for edit in [brk(3, 0, 0), interact(&f)] {
            let players = [player_aabb(f.feet)];
            let result = check_and_apply(
                &mut EditContext {
                    world: &mut f.world,
                    registry: &f.registry,
                    players: &players,
                    residency: &mut ChunkResidency::default(),
                    caps: NO_CAP,
                    now: NOW,
                    scheduled: None,
                    timed: None,
                },
                edit,
                Some(who),
                &mut EditLimiter::new(NOW, &EditLimits::default()),
            );
            let needs_build = matches!(edit, Edit::Break { .. });
            if needs_build != may_build {
                assert_eq!(result, Err(EditRejection::Forbidden), "{edit:?}");
            } else {
                // Allowed: judged by the rules (stone has no transition).
                assert_ne!(result, Err(EditRejection::Forbidden), "{edit:?}");
            }
        }
        if !may_build {
            assert_eq!(f.world, before);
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
    let players = [player_aabb(near)];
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
            },
            &mut messages,
            Requester {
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

/// Audit D12 O02-c: a decision keeps its typed reason and what the server read when it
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

/// ADR 0045: a collapse's records go to a client holding its chunk as one
/// `StructureCollapsed`, then `BlocksChanged` of at most `MAX_CHANGED_CELLS` cells, each with
/// the revision of its last cell, after the frame's other changes before it; a client holding
/// none of its chunks gets none of it.
#[test]
fn a_collapse_is_sent_as_one_event_and_batches_of_its_chunk() {
    let chunk = ChunkPos::new(0, 0, 0);
    let mut messages = ChunkMessages(BTreeMap::from([(
        chunk,
        chunk_data(chunk, &ChunkStorage::Uniform(BlockId::AIR)).unwrap(),
    )]));
    let mut frame = FrameEdits::default();
    let cut = BlockPos::new(1, 1, 1);
    frame.record(&mut messages, cut, Cell::single(BlockId::AIR), BlockId::AIR);
    let start = frame.records.len();
    let cells: Vec<BlockPos> = (0..130)
        .map(|i| BlockPos::new(i % 32, 2 + i / 32, 5))
        .collect();
    for &pos in &cells {
        frame.record(&mut messages, pos, Cell::single(BlockId::AIR), BlockId::AIR);
    }
    let event = WorldToClient::StructureCollapsed {
        cut,
        toward: Face::NegZ,
        seed: 7,
    };
    frame.collapsed(start, event.clone());
    let sent: Vec<WorldToClient> = frame.changes_for(Some(&stream_holding(chunk))).collect();
    assert_eq!(sent.len(), 4, "{sent:#?}");
    assert!(matches!(
        sent[0],
        WorldToClient::BlockChanged { pos, revision: ChunkRevision(1), .. } if pos == cut
    ));
    assert_eq!(sent[1], event);
    let batch = |message: &WorldToClient| match message {
        WorldToClient::BlocksChanged {
            chunk: at,
            revision,
            cells,
        } if *at == chunk => (revision.0, cells.as_slice().to_vec()),
        other => panic!("expected the chunk's changes, got {other:?}"),
    };
    let (first_revision, first) = batch(&sent[2]);
    let (last_revision, last) = batch(&sent[3]);
    assert_eq!((first.len(), first_revision), (MAX_CHANGED_CELLS, 129));
    assert_eq!((last.len(), last_revision), (2, 131));
    let indexes: Vec<u16> = first.iter().chain(&last).map(|cell| cell.index).collect();
    let expected: Vec<u16> = cells
        .iter()
        .map(|pos| u16::try_from(pos.split().1.index()).unwrap())
        .collect();
    assert_eq!(indexes, expected);
    assert_eq!(
        frame
            .changes_for(Some(&stream_holding(ChunkPos::new(50, 0, 0))))
            .count(),
        0
    );
}

/// Failed before: every client's messages were built from the collapse's records again, tens of
/// thousands of reads in one tick for a large structure with many players around. They are built
/// once; a client gets those of the chunks it holds, after the event.
#[test]
fn a_collapse_is_built_once_and_each_client_gets_the_chunks_it_holds() {
    let (left, right) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
    let air = |chunk| {
        let message = chunk_data(chunk, &ChunkStorage::Uniform(BlockId::AIR)).unwrap();
        (chunk, message)
    };
    let mut messages = ChunkMessages(BTreeMap::from([air(left), air(right)]));
    let mut frame = FrameEdits::default();
    let cut = BlockPos::new(30, 1, 1);
    for x in 30..34 {
        let pos = BlockPos::new(x, 2, 1);
        frame.record(&mut messages, pos, Cell::single(BlockId::AIR), BlockId::AIR);
    }
    let event = WorldToClient::StructureCollapsed {
        cut,
        toward: Face::PosX,
        seed: 1,
    };
    frame.collapsed(0, event.clone());
    // What a client is sent no longer reads them.
    frame.records.clear();
    for held in [left, right] {
        let sent: Vec<WorldToClient> = frame.changes_for(Some(&stream_holding(held))).collect();
        assert_eq!(sent.len(), 2, "{sent:#?}");
        assert_eq!(sent[0], event);
        assert!(matches!(
            &sent[1],
            WorldToClient::BlocksChanged { chunk, cells, .. }
                if *chunk == held && cells.as_slice().len() == 2
        ));
    }
    let far = stream_holding(ChunkPos::new(50, 0, 0));
    assert_eq!(frame.changes_for(Some(&far)).count(), 0);
}

/// ADR 0045: a collapse is all or nothing against the modified chunks' bound: when the chunks
/// it changes cannot all be admitted, nothing but the cut changes; with room, every cell goes
/// in the frame, each chunk marked modified.
#[test]
fn a_collapse_is_admitted_whole_or_not_at_all() {
    let loaded = game_content::test_support::shipped();
    let registry = loaded.registry.clone();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (stone, trunk, limb) = (
        id("mossholm_survival:stone"),
        id("mossholm_survival:oak_branch[radius=8]"),
        id("mossholm_survival:oak_branch[radius=1]"),
    );
    let (left, right) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
    let cut = BlockPos::new(31, 1, 5);
    let fallen = [BlockPos::new(31, 2, 5), BlockPos::new(32, 2, 5)];
    // `global` and `quota` the modified chunks' caps, the editor player 7, `cached` whether
    // the right chunk has its message.
    let run = |global: usize, quota: usize, cached: bool| {
        let mut world = VoxelWorld::default();
        for pos in [left, right] {
            world.insert_chunk(pos, ChunkStorage::Uniform(BlockId::AIR));
        }
        for x in 30..=33 {
            world.set_block(BlockPos::new(x, 0, 5), stone);
        }
        world.set_block(cut, trunk);
        world.set_block(fallen[0], trunk);
        world.set_block(fallen[1], limb);
        let mut messages = ChunkMessages(
            [left, right]
                .into_iter()
                .filter(|&pos| cached || pos == left)
                .map(|pos| (pos, chunk_data(pos, world.chunk(pos).unwrap()).unwrap()))
                .collect(),
        );
        let mut rules = CollapseRules::new(&loaded.collapse, &registry);
        let mut residency = ChunkResidency::default();
        // The cut, applied as the edit path applies it: its chunk marked first.
        world.set_block(cut, BlockId::AIR);
        let player = PlayerId::new(7).unwrap();
        residency.mark_modified_by(left, Some(player));
        let mut frame = FrameEdits::default();
        frame.record(&mut messages, cut, Cell::single(BlockId::AIR), BlockId::AIR);
        frame.collapse_from(
            &mut EditContext {
                world: &mut world,
                registry: &registry,
                players: &[],
                residency: &mut residency,
                caps: ModifiedCaps {
                    global,
                    per_client: quota,
                },
                now: NOW,
                scheduled: None,
                timed: None,
            },
            &mut messages,
            &mut rules,
            &Applied {
                pos: cut,
                old: Cell::single(trunk),
                new: Cell::single(BlockId::AIR),
                old_fluid: BlockId::AIR,
                new_fluid: BlockId::AIR,
                others: Vec::new(),
            },
            Some(Editor {
                feet: SubBlockPos::from_block(BlockPos::new(28, 1, 5)),
                player,
                may_build: true,
                may_interact: true,
            }),
            4096,
        );
        let blocks = fallen.map(|pos| world.block(pos));
        (
            blocks,
            frame.records.len(),
            rules.not_admitted,
            residency.is_modified(right),
        )
    };
    let refused = ([Some(trunk), Some(limb)], 1, 1, false);
    // One modified chunk at most: the right one cannot be admitted, nothing falls.
    assert_eq!(run(1, usize::MAX, true), refused);
    // The editor's quota of one: the same.
    assert_eq!(run(usize::MAX, 1, true), refused);
    // A chunk without its cached message (never expected): checked before anything changes.
    assert_eq!(run(usize::MAX, usize::MAX, false), refused);
    // Room for both: everything above the cut falls.
    assert_eq!(
        run(2, 2, true),
        ([Some(BlockId::AIR), Some(BlockId::AIR)], 3, 0, true)
    );
}

/// ADR 0045: a member that leaves another block in its place (ADR 0033, amendment of 2026-12-23)
/// was cut like any other: what is left holds up the rest or not, as that block does anywhere.
#[test]
fn a_cut_that_leaves_a_block_is_a_cut() {
    let pillar = |leaves: &str| {
        format!(
            "(color: (1, 1, 1), components: [collapse(structure: \"test:pillars\", cap: 8), becomes(on_break: \"mossholm_survival:{leaves}\")])"
        )
    };
    let (on_full, on_open) = (pillar("full"), pillar("open"));
    let loaded = game_content::test_support::shipped_with(&[
        ("full.ron", "(color: (1, 1, 1))"),
        ("on_full.ron", on_full.as_str()),
        ("on_open.ron", on_open.as_str()),
        (
            "open.ron",
            "(solid: false, opaque: false, color: (1, 1, 1))",
        ),
    ])
    .unwrap();
    let id = |name: &str| {
        let key = format!("mossholm_survival:{name}");
        loaded.registry.id_of(&key).unwrap()
    };
    let chunk = ChunkPos::new(0, 0, 0);
    let [ground, cut, over] = [0, 1, 2].map(|y| BlockPos::new(5, y, 5));
    for (pillar, left, falls) in [("on_full", "full", false), ("on_open", "open", true)] {
        let mut world = VoxelWorld::default();
        world.insert_chunk(chunk, ChunkStorage::Uniform(BlockId::AIR));
        world.set_block(ground, id("full"));
        world.set_block(cut, id(pillar));
        world.set_block(over, id(pillar));
        let mut messages = ChunkMessages(BTreeMap::from([(
            chunk,
            chunk_data(chunk, world.chunk(chunk).unwrap()).unwrap(),
        )]));
        let mut rules = CollapseRules::new(&loaded.collapse, &loaded.registry);
        let mut residency = ChunkResidency::default();
        let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
        let mut frame = FrameEdits::default();
        let mut ctx = EditContext {
            world: &mut world,
            registry: &loaded.registry,
            players: &[],
            residency: &mut residency,
            caps: ModifiedCaps {
                global: 10,
                per_client: 10,
            },
            now: NOW,
            scheduled: None,
            timed: None,
        };
        let editor = editor_of(1, SubBlockPos::from_block(BlockPos::new(5, 1, 7)));
        let from = Requester {
            asked_at: NOW,
            link: Entity::PLACEHOLDER,
            host: false,
            editor,
            limiter: &mut limiter,
        };
        let applied = frame
            .request(&mut ctx, &mut messages, from, 1, Edit::Break { block: cut })
            .unwrap();
        assert_eq!(applied.new, Cell::single(id(left)));
        frame.collapse_from(&mut ctx, &mut messages, &mut rules, &applied, editor, 4096);
        assert_eq!(world.block(cut), Some(id(left)), "what is left stays");
        let above = if falls { BlockId::AIR } else { id(pillar) };
        assert_eq!(world.block(over), Some(above), "over {left}");
    }
}

/// ADR 0041's amendment: presses have a bucket of their own, on top of the edits': an empty one
/// refuses a press before the world is looked at, and still lets the player break; it refills.
#[test]
fn presses_have_their_own_rate() {
    let mut f = fixture();
    let limits = EditLimits {
        interact_burst: 2,
        interact_refill_ticks: 30,
        ..EditLimits::default()
    };
    let mut limiter = EditLimiter::new(NOW, &limits);
    let who = editor(f.feet);
    let press = Edit::Interact {
        block: BlockPos::new(3, 0, 0),
        face: game_voxel::Face::PosY,
        hit: [128, 255, 128],
        expected: f.stone,
    };
    let mut run = |edit, now| {
        let mut ctx = EditContext {
            world: &mut f.world,
            registry: &f.registry,
            players: &[],
            residency: &mut ChunkResidency::default(),
            caps: NO_CAP,
            now,
            scheduled: None,
            timed: None,
        };
        check_and_apply(&mut ctx, edit, who, &mut limiter)
    };
    let judged = Err(EditRejection::Rule(EditError::NotInteractive));
    assert_eq!(run(press, NOW), judged);
    assert_eq!(run(press, NOW), judged);
    assert_eq!(run(press, NOW), Err(EditRejection::RateLimited));
    assert!(run(brk(3, 0, 0), NOW).is_ok(), "edits have their own");
    let later = Tick(NOW.0 + 30);
    assert_ne!(run(press, later), Err(EditRejection::RateLimited));
}

/// ADR 0041: a request sent again, or an older one, is no request; the number wraps.
#[test]
fn a_request_sent_again_is_not_new() {
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut new = |seq| limiter.is_new(seq);
    assert!(new(0), "the first, whatever it is");
    assert!(!new(0));
    assert!(new(1) && new(7), "a gap: requests dropped before");
    assert!(!new(7) && !new(1) && !new(u32::MAX));
    let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
    let mut new = |seq| limiter.is_new(seq);
    assert!(new(u32::MAX) && new(0) && !new(u32::MAX));
}

/// ADR 0052: a press whose change back its chunk cannot hold is refused, the block untouched;
/// with room for it, the same press is made.
#[test]
fn a_press_is_refused_when_its_chunk_holds_no_more_changes() {
    let packs = game_content::test_support::shipped();
    let mut f = fixture_with(packs.registry);
    let state = |pressed: bool| {
        let key = format!("mossholm_survival:stone_button[facing=north,pressed={pressed}]");
        f.registry.id_of(&key).unwrap()
    };
    let (rest, pressed) = (state(false), state(true));
    let (held, cell) = (BlockPos::new(1, 1, 2), BlockPos::new(2, 1, 2));
    f.world.set_block(held, pressed);
    f.world.set_block(cell, rest);
    let mut scheduled = ScheduledChanges::default();
    scheduled.reverts = RevertRules::new(&packs.reverts, &f.registry).into();
    let (chunk, local) = held.split();
    scheduled.integrated(chunk, &[local], |pos| f.world.block(pos), NOW.0);
    let press = Edit::Interact {
        block: cell,
        face: Face::NegZ,
        hit: [128, 128, 224],
        expected: rest,
    };
    let mut run = |most: usize| {
        let mut ctx = EditContext {
            world: &mut f.world,
            registry: &f.registry,
            players: &[],
            residency: &mut ChunkResidency::default(),
            caps: NO_CAP,
            now: NOW,
            scheduled: Some((&scheduled, most)),
            timed: None,
        };
        let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
        check_and_apply(&mut ctx, press, editor(f.feet), &mut limiter)
    };
    assert_eq!(run(1), Err(EditRejection::ScheduleFull(chunk)));
    assert_eq!(run(2).map(|made| made.new), Ok(Cell::single(pressed)));
}
