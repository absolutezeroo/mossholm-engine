use std::collections::{HashMap, HashSet, VecDeque};

use super::*;

/// Chunks along x from -3 to 3 at y = z = 0, with the given connectivity; others unknown.
fn line(faces: &[(i32, FaceConnectivity)]) -> HashMap<ChunkPos, FaceConnectivity> {
    faces
        .iter()
        .map(|&(x, f)| (ChunkPos::new(x, 0, 0), f))
        .collect()
}

/// [`reachable`] through `faces`.
fn walk(start: ChunkPos, faces: &HashMap<ChunkPos, FaceConnectivity>) -> Seen {
    reachable(start, faces.iter().map(|(&pos, &faces)| (pos, faces)))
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
    let seen = walk(ChunkPos::new(0, 0, 0), &air);
    assert!(seen.contains(&ChunkPos::new(2, 0, 0)));
    // Unknown chunks are reached (their face neighbours are seen) but not crossed.
    assert!(seen.contains(&ChunkPos::new(3, 0, 0)));
    assert!(!seen.contains(&ChunkPos::new(4, 0, 0)));

    let stone = line(&[
        (0, FaceConnectivity::ALL),
        (1, FaceConnectivity::NONE),
        (2, FaceConnectivity::ALL),
    ]);
    let seen = walk(ChunkPos::new(0, 0, 0), &stone);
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
    let seen = walk(ChunkPos::new(0, 0, 0), &faces);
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
    let seen = walk(ChunkPos::new(0, 0, 0), &faces);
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
    let seen = walk(origin, &faces);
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
            let seen = walk(origin, &faces);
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

/// The walk as it was first written, by look-ups: what the one over flat lists must reach.
fn by_look_ups(start: ChunkPos, known: &HashMap<ChunkPos, FaceConnectivity>) -> HashSet<ChunkPos> {
    let mut seen = HashSet::from([start]);
    let mut entries = HashSet::new();
    let mut queue = VecDeque::from([(start, None::<Face>, 0_u8)]);
    while let Some((pos, entered, taken)) = queue.pop_front() {
        let Some(faces) = known.get(&pos) else {
            continue;
        };
        for face in Face::ALL {
            let turns_back = taken & (1 << face.opposite() as u8) != 0;
            if turns_back || entered.is_some_and(|entered| !faces.connects(entered, face)) {
                continue;
            }
            let next = pos.adjacent(face);
            seen.insert(next);
            if entries.insert((next, face as u8)) {
                queue.push_back((next, Some(face.opposite()), taken | 1 << face as u8));
            }
        }
    }
    seen
}

/// Lands of every kind of chunk, some missing, seen from chunks in and beside them: the same chunks
/// are reached as by look-ups, none more and none less.
#[test]
fn the_flat_walk_reaches_what_look_ups_do() {
    // A fixed sequence (a linear congruence), so that a failure comes again.
    let mut state = 12_345_u32;
    let mut draw = || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        state >> 16
    };
    for land in 0..60 {
        let mut known = HashMap::new();
        for x in -4..=4 {
            for y in -2..=2 {
                for z in -4..=4 {
                    let faces = match draw() % 8 {
                        0 => continue,
                        1 | 2 => FaceConnectivity::NONE,
                        3 | 4 => FaceConnectivity::ALL,
                        _ => FaceConnectivity::from_bits(draw() as u16),
                    };
                    known.insert(ChunkPos::new(x, y, z), faces);
                }
            }
        }
        for start in [
            ChunkPos::new(0, 0, 0),
            ChunkPos::new(4, 2, -4),
            ChunkPos::new(5, 0, 0),
        ] {
            let wanted = by_look_ups(start, &known);
            let seen = walk(start, &known);
            for x in -6..=6 {
                for y in -4..=4 {
                    for z in -6..=6 {
                        let pos = ChunkPos::new(x, y, z);
                        assert_eq!(
                            seen.contains(&pos),
                            wanted.contains(&pos),
                            "{land}: {pos:?}"
                        );
                    }
                }
            }
        }
    }
}

/// Chunks left behind far away (a jump to another land) make no box that spans both: they are
/// shown, and the walk around the camera is what it would be without them.
#[test]
fn chunks_too_far_to_walk_to_are_shown_and_cost_nothing() {
    let start = ChunkPos::new(0, 0, 0);
    let far = ChunkPos::new(100_000, 0, -100_000);
    let mut known = line(&[(0, FaceConnectivity::ALL), (1, FaceConnectivity::NONE)]);
    known.insert(far, FaceConnectivity::ALL);
    let seen = walk(start, &known);
    assert!(seen.contains(&far));
    assert!(
        seen.reached.values.len() < 100,
        "{}",
        seen.reached.values.len()
    );
}
