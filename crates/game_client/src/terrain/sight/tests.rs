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
