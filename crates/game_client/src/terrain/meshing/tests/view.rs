//! The order of the queue as the camera sees it.

use super::{MOST, ORIGIN, cube, queue_for, registry, speck, take};
use crate::terrain::meshing::*;

const NORTH: Vec3 = Vec3::NEG_Z;

/// At the same distance, the chunk ahead comes before the ones at the side and behind;
/// with no bonus or no direction, nearest first and ties by position.
#[test]
fn chunks_in_front_of_the_camera_come_first() {
    let ahead = ChunkPos::new(0, 0, -3);
    let behind = ChunkPos::new(0, 0, 3);
    let side = ChunkPos::new(3, 0, 0);
    let near_behind = ChunkPos::new(0, 0, 2);
    let far_ahead = ChunkPos::new(0, 0, -5);
    let mut chunks = vec![far_ahead, behind, side, near_behind, ahead];

    let view = ViewPoint::new(ORIGIN, NORTH, 0.5);
    chunks.sort_by_key(|&pos| view.rank(pos));
    // Ahead at 3 ranks as 1.5, near behind as 2, far ahead at 5 as 2.5, behind and side
    // as 3 (tied, by position).
    assert_eq!(chunks, [ahead, near_behind, far_ahead, behind, side]);

    for view in [
        ViewPoint::new(ORIGIN, NORTH, 0.0),
        ViewPoint::new(ORIGIN, Vec3::ZERO, 0.5),
        ViewPoint::nearest(ORIGIN),
    ] {
        chunks.sort_by_key(|&pos| view.rank(pos));
        // Distance 3 ties broken by `ChunkPos` order (x, then y, then z).
        assert_eq!(
            chunks,
            [near_behind, ahead, behind, side, far_ahead],
            "{view:?}"
        );
    }
}

/// The forward vector need not be normalised, the bonus is clamped (a NaN is none), and
/// the player's own chunk comes first even with the strongest bonus.
#[test]
fn view_rank_is_robust() {
    let ahead = ChunkPos::new(0, 0, -3);
    let scaled = ViewPoint::new(ORIGIN, NORTH * 40.0, 0.5);
    assert_eq!(
        scaled.rank(ahead),
        ViewPoint::new(ORIGIN, NORTH, 0.5).rank(ahead)
    );
    assert_eq!(ViewPoint::new(ORIGIN, NORTH, 5.0).bonus, MAX_VIEW_BONUS);
    assert_eq!(ViewPoint::new(ORIGIN, NORTH, f32::NAN).bonus, 0.0);
    assert_eq!(ViewPoint::new(ORIGIN, NORTH, -1.0).bonus, 0.0);
    assert_eq!(ViewPoint::new(ORIGIN, Vec3::NAN, 0.5).forward, Vec3::ZERO);

    let center = ChunkPos::new(-7, 2, 9);
    let forward = Vec3::new(1.0, -0.3, 0.2);
    let view = ViewPoint::new(center, forward, 5.0);
    let mut all: Vec<ChunkPos> = (-3..=3)
        .flat_map(|y| (-3..=3).flat_map(move |z| (-3..=3).map(move |x| center.offset(x, y, z))))
        .collect();
    all.sort_by_key(|&pos| view.rank(pos));
    assert_eq!(all[0], center);
    // The neighbour most nearly ahead ranks at 0.1² of 1 chunk² at most, still above 0.
    let next = view.rank(center.offset(1, 0, 0));
    assert!(next.0 > 0, "{next:?}");
}

/// The queue starts mesh tasks in view order: ahead before behind at equal distance.
#[test]
fn mesh_tasks_start_in_view_order() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let (ahead, behind) = (ChunkPos::new(0, 0, -1), ChunkPos::new(0, 0, 1));
    let mut queue = queue_for(&world, 1);
    queue.pend(ahead);
    queue.pend(behind);
    let view = ViewPoint::new(ORIGIN, NORTH, 0.5);
    assert_eq!(
        take(&mut queue, &world, &registry, &view),
        [NextChunk::Mesh(ahead)]
    );
    let mut queue = queue_for(&world, 1);
    queue.pend(ahead);
    queue.pend(behind);
    let view = ViewPoint::new(ORIGIN, -NORTH, 0.5);
    assert_eq!(
        take(&mut queue, &world, &registry, &view),
        [NextChunk::Mesh(behind)]
    );
}

/// The ready chunks are ranked once per view point: a turn below the re-rank angle keeps
/// the order (no work), a larger one or a new chunk re-ranks them.
#[test]
fn ready_chunks_are_reranked_only_when_the_view_moves() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let (ahead, behind) = (ChunkPos::new(0, 0, -1), ChunkPos::new(0, 0, 1));
    let min_cos = 10_f32.to_radians().cos();
    let mut queue = queue_for(&world, 0);
    queue.pend(ahead);
    queue.pend(behind);
    // No slot: nothing taken, the ranks are set from this view.
    let north = ViewPoint::new(ORIGIN, NORTH, 0.5);
    assert!(
        queue
            .take_ready(&world, &registry, &north, min_cos, MOST)
            .is_empty()
    );
    assert_eq!(queue.ready.view, Some(north));
    // 5° off: same ranks.
    let slight = ViewPoint::new(ORIGIN, Quat::from_rotation_y(0.087) * NORTH, 0.5);
    queue.take_ready(&world, &registry, &slight, min_cos, MOST);
    assert_eq!(queue.ready.view, Some(north), "not re-ranked");
    // Turned around: re-ranked, and the chunk behind (now ahead) comes first.
    let south = ViewPoint::new(ORIGIN, -NORTH, 0.5);
    queue.take_ready(&world, &registry, &south, min_cos, MOST);
    assert_eq!(queue.ready.view, Some(south));
    assert_eq!(queue.ready.peek(), Some(behind));
    // Another chunk: re-ranked whatever the turn.
    let moved = ViewPoint::new(ChunkPos::new(0, 0, -1), -NORTH, 0.5);
    queue.take_ready(&world, &registry, &moved, min_cos, MOST);
    assert_eq!(queue.ready.view, Some(moved));
}
