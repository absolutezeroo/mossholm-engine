//! The chunks of one server change, shown in the same frame.

use std::collections::BTreeSet;

use super::{
    MOST, ORIGIN, collect_until_finished, cube, queue_for, registry, some_mesh, speck, take, task,
};
use crate::terrain::meshing::*;

/// A set of chunks in a row along x.
fn row(xs: impl IntoIterator<Item = i32>) -> BTreeSet<ChunkPos> {
    xs.into_iter().map(|x| ChunkPos::new(x, 0, 0)).collect()
}

/// The chunks handed out, all to mesh; each gets a task.
fn started(
    queue: &mut MeshQueue,
    world: &VoxelWorld,
    registry: &BlockRegistry,
) -> BTreeSet<ChunkPos> {
    let next = take(queue, world, registry, &ViewPoint::nearest(ORIGIN));
    next.into_iter()
        .map(|next| {
            let NextChunk::Mesh(pos) = next else {
                panic!("{next:?} has no visible face");
            };
            queue.start(pos, task(some_mesh()));
            pos
        })
        .collect()
}

/// The next upload set, taken.
fn uploaded(queue: &mut MeshQueue) -> Option<BTreeSet<ChunkPos>> {
    let first = queue
        .upload_order(&ViewPoint::nearest(ORIGIN))
        .into_iter()
        .next()?;
    for &pos in &first {
        assert!(queue.take_finished(pos).is_some());
    }
    Some(first.into_iter().collect())
}

/// What the server changes is meshed off the frame. The chunks one change shows on
/// start in one frame, whatever the free slots, and are uploaded in one: a change seen on one
/// chunk and not on its neighbour would show a hole.
#[test]
fn the_chunks_of_a_server_change_start_and_show_together() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let mut queue = queue_for(&world, 1);
    queue.blocks_changed(row([0, 1]), 7);
    // Its light is on its way: nothing is meshed before it, or its new faces would show dark.
    queue.light_landed(6);
    assert!(started(&mut queue, &world, &registry).is_empty());
    queue.light_landed(7);
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));
    assert_eq!(queue.in_flight.len(), 2);
    // One of the two finished: neither shows.
    let slow = queue.in_flight.remove(&ChunkPos::new(1, 0, 0)).unwrap();
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), None);
    queue.in_flight.insert(ChunkPos::new(1, 0, 0), slow);
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([0, 1])));
    assert!(queue.is_idle() && queue.together.is_empty());
}

/// Changes that share a chunk are meshed from one state of the world: all their chunks start
/// together, those whose light has not landed too, up to what a frame shows; the rest follows.
#[test]
fn changes_that_share_a_chunk_start_together_up_to_a_frames_uploads() {
    let registry = registry();
    let world = cube(ORIGIN, 6, &speck(&registry));
    let mut queue = queue_for(&world, 1);
    queue.blocks_changed(row([0, 1]), 1);
    queue.blocks_changed(row([1, 2]), 2);
    queue.blocks_changed(row([4, 5]), 3);
    queue.light_landed(1);
    assert_eq!(started(&mut queue, &world, &registry), row(0..=2));
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row(0..=2)));
    // Asked again for its light alone, a chunk brings the change it is part of.
    queue.mesh_again(ChunkPos::new(5, 0, 0), Reason::Light);
    assert_eq!(started(&mut queue, &world, &registry), row([4, 5]));
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([4, 5])));
    queue.light_landed(3);
    assert!(queue.is_idle(), "nothing meshed twice");

    // A chain longer than a frame shows (8 here): in several sets, none lost.
    for x in -5..5 {
        queue.blocks_changed(row([x, x + 1]), 4);
    }
    queue.light_landed(4);
    let mut shown = BTreeSet::new();
    for _ in 0..20 {
        assert!(started(&mut queue, &world, &registry).len() <= MOST);
        collect_until_finished(&mut queue);
        while let Some(set) = uploaded(&mut queue) {
            assert!(set.len() <= MOST);
            shown.extend(set);
        }
    }
    assert_eq!(shown, row(-5..=5));
    assert!(queue.is_idle());
}

/// A chunk that changes again before its mesh is done keeps that mesh, and is meshed again once
/// it is shown. Failed before with the light's changes: each one cancelled the mesh, so a chunk
/// changing at every tick (a fluid flowing in it) never showed.
#[test]
fn a_chunk_that_keeps_changing_still_shows() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let mut queue = queue_for(&world, 2);
    queue.blocks_changed(row([0]), 1);
    queue.light_landed(1);
    assert_eq!(started(&mut queue, &world, &registry), row([0]));
    // While it is meshed: its light, then a block shared with its neighbour.
    queue.mesh_again(ORIGIN, Reason::Light);
    queue.blocks_changed(row([0, 1]), 2);
    queue.light_landed(2);
    assert!(started(&mut queue, &world, &registry).is_empty());
    assert_eq!(queue.in_flight.len(), 1, "not cancelled");
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([0])));
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));
    // One of a set waiting for the others is not started again either: they show together.
    let slow = queue.in_flight.remove(&ChunkPos::new(1, 0, 0)).unwrap();
    collect_until_finished(&mut queue);
    queue.in_flight.insert(ChunkPos::new(1, 0, 0), slow);
    queue.mesh_again(ORIGIN, Reason::Light);
    assert!(started(&mut queue, &world, &registry).is_empty());
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([0, 1])));
    assert_eq!(started(&mut queue, &world, &registry), row([0]));
}

/// The player edits a chunk the server changed: it shows at once, and the change's other chunks
/// do not wait for it. A chunk of a set loaded again starts the set again; one unloaded leaves.
#[test]
fn a_set_survives_the_loss_of_a_chunk() {
    let registry = registry();
    let world = cube(ORIGIN, 3, &speck(&registry));
    let mut queue = queue_for(&world, 4);
    queue.blocks_changed(row([0, 1]), 1);
    queue.meshed_now(ORIGIN);
    queue.light_landed(1);
    assert_eq!(started(&mut queue, &world, &registry), row([1]));
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([1])));

    // Remeshed at once while its set is being meshed.
    queue.blocks_changed(row([0, 1]), 2);
    queue.light_landed(2);
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));
    queue.meshed_now(ORIGIN);
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([1])));

    // The set starts again, whole, when a chunk of it is asked again from scratch.
    queue.blocks_changed(row([0, 1]), 3);
    queue.light_landed(3);
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));
    collect_until_finished(&mut queue);
    queue.pend(ORIGIN);
    assert_eq!(uploaded(&mut queue), None);
    assert_eq!(started(&mut queue, &world, &registry), row([0, 1]));

    // One leaves: the other shows, and a change of a chunk that left waits for nothing.
    queue.chunk_unloaded(ORIGIN);
    collect_until_finished(&mut queue);
    assert_eq!(uploaded(&mut queue), Some(row([1])));
    queue.blocks_changed(row([0]), 4);
    queue.light_landed(4);
    assert!(started(&mut queue, &world, &registry).is_empty());
    assert!(queue.is_idle(), "{:?}", queue.changes);
}
