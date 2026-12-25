use std::collections::HashMap;

use super::*;

/// Chunks along x from -3 to 3 at y = z = 0, with the given connectivity; others unknown.
fn line(faces: &[(i32, FaceConnectivity)]) -> HashMap<ChunkPos, FaceConnectivity> {
    faces
        .iter()
        .map(|&(x, f)| (ChunkPos::new(x, 0, 0), f))
        .collect()
}

/// Only the pair (west, east) connected: a horizontal tube.
fn tube() -> FaceConnectivity {
    (0..15)
        .map(|bit| FaceConnectivity::from_bits(1 << bit))
        .find(|f| f.connects(Face::NegX, Face::PosX))
        .unwrap()
}

#[test]
fn open_air_is_reached_and_stone_stops_the_walk() {
    let air = line(&[
        (0, FaceConnectivity::ALL),
        (1, FaceConnectivity::ALL),
        (2, FaceConnectivity::ALL),
    ]);
    let seen = reachable(ChunkPos::new(0, 0, 0), |p| air.get(&p).copied());
    assert!(seen.contains(&ChunkPos::new(2, 0, 0)));
    // Unknown chunks are reached (their face neighbours are seen) but not crossed.
    assert!(seen.contains(&ChunkPos::new(3, 0, 0)));
    assert!(!seen.contains(&ChunkPos::new(4, 0, 0)));

    let stone = line(&[
        (0, FaceConnectivity::ALL),
        (1, FaceConnectivity::NONE),
        (2, FaceConnectivity::ALL),
    ]);
    let seen = reachable(ChunkPos::new(0, 0, 0), |p| stone.get(&p).copied());
    // The stone chunk is seen (its face toward the camera), what lies behind it is not.
    assert!(seen.contains(&ChunkPos::new(1, 0, 0)));
    assert!(!seen.contains(&ChunkPos::new(2, 0, 0)));
}

/// A tube from west to east carries sight along x only: its chunk's north, south, up and down
/// neighbours behind it are not reached through it.
#[test]
fn a_tube_carries_sight_only_between_its_ends() {
    let faces: HashMap<ChunkPos, FaceConnectivity> = [
        (ChunkPos::new(0, 0, 0), FaceConnectivity::ALL),
        (ChunkPos::new(1, 0, 0), tube()),
        (ChunkPos::new(2, 0, 0), FaceConnectivity::ALL),
        (ChunkPos::new(2, 1, 0), FaceConnectivity::ALL),
        (ChunkPos::new(1, 1, 0), FaceConnectivity::ALL),
        (ChunkPos::new(1, 2, 0), FaceConnectivity::ALL),
    ]
    .into_iter()
    .collect();
    let seen = reachable(ChunkPos::new(0, 0, 0), |p| faces.get(&p).copied());
    assert!(seen.contains(&ChunkPos::new(2, 0, 0)), "through the tube");
    assert!(
        seen.contains(&ChunkPos::new(2, 1, 0)),
        "up from the far end"
    );
    // Above the tube's chunk: reached from the camera's chunk diagonally? Only through (0, 1,
    // 0), unknown here, so not crossed: the tube does not let sight turn up.
    assert!(!seen.contains(&ChunkPos::new(1, 2, 0)));
}

/// Sight never turns back: entering eastward, the walk cannot then go west, so a chunk west of
/// the camera behind a U-turn is not reached that way.
#[test]
fn sight_never_turns_back() {
    let mut faces: HashMap<ChunkPos, FaceConnectivity> = HashMap::new();
    for x in -2..=2 {
        for y in 0..=1 {
            faces.insert(ChunkPos::new(x, y, 0), FaceConnectivity::ALL);
        }
    }
    // West of the camera, a wall chunk: (-1, 0, 0) blocks; (-2, 0, 0) can only be reached by
    // going up, west, then down, and down after up is a turn back.
    faces.insert(ChunkPos::new(-1, 0, 0), FaceConnectivity::NONE);
    let seen = reachable(ChunkPos::new(0, 0, 0), |p| faces.get(&p).copied());
    assert!(seen.contains(&ChunkPos::new(-2, 1, 0)));
    assert!(!seen.contains(&ChunkPos::new(-2, 0, 0)));
}

#[test]
fn a_changed_connectivity_bumps_the_revision_only_when_it_changes() {
    let mut sight = ChunkSight::default();
    let pos = ChunkPos::new(0, 0, 0);
    sight.set(pos, Some(FaceConnectivity::ALL));
    let first = sight.revision;
    sight.set(pos, Some(FaceConnectivity::ALL));
    assert_eq!(sight.revision, first);
    sight.set(pos, Some(FaceConnectivity::NONE));
    assert_ne!(sight.revision, first);
    sight.set(pos, None);
    assert_eq!(sight.get(pos), None);
}

/// The X neighbour reaches the tube first through its closed Z side.
/// The Z neighbour sees the open end. Both routes must be considered.
#[test]
fn the_second_entrance_to_a_chunk_can_see_through_it() {
    let origin = ChunkPos::new(0, 0, 0);
    let far = ChunkPos::new(2, 0, 1);
    let faces = HashMap::from([
        (origin, FaceConnectivity::ALL),
        (ChunkPos::new(1, 0, 0), FaceConnectivity::ALL),
        (ChunkPos::new(0, 0, 1), FaceConnectivity::ALL),
        (ChunkPos::new(1, 0, 1), tube()),
        (far, FaceConnectivity::NONE),
    ]);
    let seen = reachable(origin, |p| faces.get(&p).copied());
    assert!(
        seen.contains(&far),
        "the far wall is visible through the tube"
    );
}

/// The scene above turned every way (24 orientations, half of which a walk
/// visiting each chunk once misses): the camera's chunk, its neighbours along `first` and
/// `second` open, the chunk at `first + second` a tube along `first`'s axis, and the wall one
/// chunk further along `first`. The tube's side faces the camera along `second` only: the wall
/// is seen through the tube's open end, never through its side.
#[test]
fn a_tube_entered_by_its_open_end_is_crossed_whatever_the_orientation() {
    let origin = ChunkPos::new(0, 0, 0);
    let mut cases = 0;
    for first in Face::ALL {
        for second in Face::ALL {
            if axis_of(first) == axis_of(second) {
                continue;
            }
            let along_first = origin.adjacent(first);
            let along_second = origin.adjacent(second);
            let tube_pos = along_second.adjacent(first);
            let wall = tube_pos.adjacent(first);
            let tube = (0..15)
                .map(|bit| FaceConnectivity::from_bits(1 << bit))
                .find(|f| f.connects(first, first.opposite()))
                .unwrap();
            let faces = HashMap::from([
                (origin, FaceConnectivity::ALL),
                (along_first, FaceConnectivity::ALL),
                (along_second, FaceConnectivity::ALL),
                (tube_pos, tube),
                (wall, FaceConnectivity::NONE),
            ]);
            let seen = reachable(origin, |p| faces.get(&p).copied());
            assert!(seen.contains(&wall), "first {first:?}, second {second:?}");
            cases += 1;
        }
    }
    assert_eq!(cases, 24);
}

/// The index of `face`'s axis: x 0, y 1, z 2.
fn axis_of(face: Face) -> usize {
    Face::ALL.iter().position(|&f| f == face).unwrap() / 2
}

/// The camera entering another chunk walks at once; changed chunks or entities walk only once
/// the interval has passed (streaming changes them every frame); nothing changed, no walk.
#[test]
fn walks_are_spaced_unless_the_camera_moves() {
    let here = ChunkPos::new(0, 0, 0);
    let there = ChunkPos::new(1, 0, 0);
    let interval = Duration::from_millis(250);
    let soon = Duration::from_millis(10);
    let later = Duration::from_millis(300);
    assert!(
        should_walk(None, here, 0, false, soon, interval),
        "first walk"
    );
    let walked = Some((here, 7));
    assert!(
        should_walk(walked, there, 7, false, soon, interval),
        "camera moved"
    );
    assert!(
        !should_walk(walked, here, 7, false, later, interval),
        "nothing changed"
    );
    assert!(
        !should_walk(walked, here, 8, false, soon, interval),
        "changed, too soon"
    );
    assert!(
        should_walk(walked, here, 8, false, later, interval),
        "changed, interval passed"
    );
    assert!(
        !should_walk(walked, here, 7, true, soon, interval),
        "entities, too soon"
    );
    assert!(
        should_walk(walked, here, 7, true, later, interval),
        "entities, interval passed"
    );
    assert!(
        should_walk(walked, here, 8, false, soon, Duration::ZERO),
        "no spacing at 0"
    );
}

/// The free camera above or below the world, or past the loaded chunks, sees the terrain: with
/// nothing known of its chunk, nothing is hidden. Failed before: everything was.
#[test]
fn a_camera_out_of_the_known_chunks_hides_nothing() {
    use super::super::chunks::{Bucket, MeshSize};

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(plugin)
        .init_resource::<ChunkEntities>();
    let inside = Vec3::splat(0.5);
    let camera = app
        .world_mut()
        .spawn((
            Camera3d::default(),
            GlobalTransform::from_translation(inside),
        ))
        .id();
    let far = app.world_mut().spawn(Visibility::default()).id();
    app.world_mut().resource_mut::<ChunkEntities>().insert(
        (ChunkPos::new(3, 0, 0), Bucket::Opaque),
        far,
        Handle::default(),
        MeshSize::default(),
    );
    app.world_mut()
        .resource_mut::<ChunkSight>()
        .set(ChunkPos::new(0, 0, 0), Some(FaceConnectivity::ALL));

    let above = Vec3::new(0.5, 1_000.0, 0.5);
    for (eye, wanted) in [
        (inside, Visibility::Hidden),
        (above, Visibility::Inherited),
        (inside, Visibility::Hidden),
    ] {
        app.world_mut()
            .entity_mut(camera)
            .insert(GlobalTransform::from_translation(eye));
        app.update();
        let shown = app.world().get::<Visibility>(far);
        assert_eq!(shown, Some(&wanted), "from {eye}");
    }
}

/// What is drawn up to a distance goes past it and comes back, though sight reaches its chunk.
#[test]
fn what_is_drawn_up_to_a_distance_is_hidden_past_it() {
    use super::super::chunks::{Bucket, MeshSize};

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(plugin)
        .init_resource::<ChunkEntities>();
    let camera = app.world_mut().spawn(Camera3d::default()).id();
    let mut spawn = |bucket, until: Option<DrawnUntil>| {
        let mut entity = app.world_mut().spawn(Visibility::default());
        if let Some(until) = until {
            entity.insert(until);
        }
        let entity = entity.id();
        app.world_mut().resource_mut::<ChunkEntities>().insert(
            (ChunkPos::new(3, 0, 0), bucket),
            entity,
            Handle::default(),
            MeshSize::default(),
        );
        entity
    };
    let land = spawn(Bucket::Cutout, None);
    let models = spawn(Bucket::Models, Some(DrawnUntil(Some(2))));
    // Nothing is known of the chunks: sight goes anywhere.
    for (x, wanted) in [
        (0.5, Visibility::Hidden),
        (32.5, Visibility::Inherited),
        (96.5, Visibility::Inherited),
        (192.5, Visibility::Hidden),
    ] {
        let eye = GlobalTransform::from_translation(Vec3::new(x, 0.5, 0.5));
        app.world_mut().entity_mut(camera).insert(eye);
        app.update();
        let shown = |entity| app.world().get::<Visibility>(entity).copied();
        assert_eq!(shown(models), Some(wanted), "from {x}");
        assert_eq!(shown(land), Some(Visibility::Inherited), "from {x}");
    }
}
