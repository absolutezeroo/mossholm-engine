//! How many chunks a player, and everyone, may have modified in memory.

use crate::mechanisms::{RevertRules, ScheduledChanges};
use game_protocol::Edit;
use game_sim::BodyMotion;
use game_voxel::{BlockId, Cell, Face, LocalPos, SubBlockPos};

use super::{
    NO_CAP, NOW, Quotas, U, editor, editor_of, fixture, fixture_with, floor_chunks, player,
};
use crate::edit::*;
use crate::world::{ChunkResidency, ModifiedCaps};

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
            worked: None,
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
            players: &[BodyMotion::DEFAULT.aabb(feet)],
            residency: &mut q.residency,
            caps: q.caps,
            now: Tick(NOW.0 + EDIT_REFILL_TICKS),
            scheduled: None,
            timed: None,
            worked: None,
        },
        &mut q.messages,
        Requester {
            areas: None,
            judge: None,
            cooldown: None,
            holds: None,
            stocked: true,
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

/// INV-20: the quota is the player's, not the connection's: a player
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

/// ADR 0035: the modified-chunk caps are counted on the chunk the placement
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
            players: &[BodyMotion::DEFAULT.aabb(feet)],
            residency: &mut residency,
            caps: ModifiedCaps {
                global: 100,
                per_client: 1,
            },
            now: NOW,
            scheduled: None,
            timed: None,
            worked: None,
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

/// ADR 0052: a press whose change back its chunk cannot hold is refused, the block untouched;
/// with room for it, the same press is made.
#[test]
fn a_press_is_refused_when_its_chunk_holds_no_more_changes() {
    let packs = game_content::test_support::shipped();
    let mut f = fixture_with(packs.registry);
    let state = |pressed: bool| {
        let key =
            format!("mossholm_survival:stone_button[facing=north,mount=behind,pressed={pressed}]");
        f.registry.id_of(&key).unwrap()
    };
    let (rest, pressed) = (state(false), state(true));
    let (held, cell) = (BlockPos::new(1, 1, 2), BlockPos::new(2, 1, 2));
    f.world.set_block(held, pressed);
    f.world.set_block(cell, rest);
    let mut scheduled = ScheduledChanges::default();
    scheduled.reverts = RevertRules::new(&packs.rules.reverts, &f.registry).into();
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
            worked: None,
        };
        let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
        check_and_apply(&mut ctx, press, editor(f.feet), &mut limiter)
    };
    assert_eq!(run(1), Err(EditRejection::ScheduleFull(chunk)));
    assert_eq!(run(2).map(|made| made.new), Ok(Cell::single(pressed)));
}
