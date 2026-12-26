use game_voxel::ChunkPos;

use super::*;

#[test]
fn an_eye_is_in_its_chunk() {
    let chunk = |place| Eyes::at(place).low;
    assert_eq!(chunk(Vec3::new(0.0, 31.9, 32.0)), [0, 0, 1]);
    assert_eq!(chunk(Vec3::new(-0.1, -32.0, -32.1)), [-1, -1, -2]);
    let two = Eyes::at(Vec3::new(-1.0, 0.0, 70.0)).and(Eyes::at(Vec3::ZERO));
    assert_eq!((two.low, two.high), ([-1, 0, 0], [0, 0, 2]));
}

/// An eye going from a chunk to the next changes what is seen of the two slices it goes between,
/// and of nothing else; one that stays in its chunk changes nothing.
#[test]
fn a_step_gives_the_runs_of_two_slices_again() {
    let mut turned = Turned::default();
    let mut world = World::new();
    for x in -4..=4 {
        for z in -4..=4 {
            let chunk = ChunkPos::new(x, 0, z);
            let sides = Sides {
                chunk,
                runs: Runs::default(),
            };
            turned.sides.insert(world.spawn_empty().id().into(), sides);
        }
    }
    let stale = |turned: &mut Turned| {
        let mut slices: Vec<i32> = turned
            .stale
            .drain()
            .map(|entity| turned.sides[&entity].chunk.x)
            .collect();
        slices.sort_unstable();
        slices.dedup();
        slices
    };
    turned.look_from(Eyes::at(Vec3::splat(5.0)));
    assert_eq!(stale(&mut turned), (-4..=4).collect::<Vec<_>>());
    turned.look_from(Eyes::at(Vec3::splat(25.0)));
    assert!(stale(&mut turned).is_empty());
    turned.look_from(Eyes::at(Vec3::new(33.0, 5.0, 5.0)));
    assert_eq!(stale(&mut turned), [0, 1]);
}
