use std::collections::BTreeMap;

use proptest::prelude::*;

use super::*;

/// Full chunks that hide no level.
const NEAR: i32 = 10;

/// How many of `tiles` cover each chunk column they touch.
fn coverage(tiles: &[TileKey]) -> BTreeMap<(i32, i32), u32> {
    let mut covered = BTreeMap::new();
    for &key in tiles {
        let ((x0, z0), (x1, z1)) = tile_columns(key);
        for x in x0..=x1 {
            for z in z0..=z1 {
                *covered.entry((x, z)).or_insert(0) += 1;
            }
        }
    }
    covered
}

/// The chunk columns within `radius` of `centre` inside the world.
fn disc(centre: (i32, i32), radius: u8) -> Vec<(i32, i32)> {
    let r = i32::from(radius);
    let half = game_voxel::WORLD_HALF_EXTENT / game_voxel::CHUNK_SIZE;
    let mut columns = Vec::new();
    for dx in -r..=r {
        for dz in -r..=r {
            let (x, z) = (centre.0 + dx, centre.1 + dz);
            let inside = (-half..half).contains(&x) && (-half..half).contains(&z);
            if inside && dx * dx + dz * dz <= r * r {
                columns.push((x, z));
            }
        }
    }
    columns
}

#[test]
fn a_tile_spans_two_to_the_level_chunk_columns() {
    let key = TileKey::new(1, -1, 3).unwrap();
    assert_eq!(tile_columns(key), ((-2, 6), (-1, 7)));
    let key = TileKey::new(4, 2, -1).unwrap();
    assert_eq!(tile_columns(key), ((32, -16), (47, -1)));
    assert_eq!(nearest_distance_squared(key, (40, -5)), 0);
    assert_eq!(nearest_distance_squared(key, (30, 2)), 4 + 9);
}

#[test]
fn children_partition_their_parent_and_find_it_back() {
    let key = TileKey::new(3, -3, 5).unwrap();
    let four: Vec<TileKey> = children(key).collect();
    assert_eq!(four.len(), 4);
    let covered = coverage(&four);
    assert_eq!(covered, coverage(&[key]));
    assert!(covered.values().all(|&n| n == 1));
    for child in four {
        assert_eq!(child.level(), 2);
        assert_eq!(parent(child), Some(key));
    }
    assert_eq!(children(TileKey::new(1, 0, 0).unwrap()).count(), 0);
    assert_eq!(parent(TileKey::new(4, 0, 0).unwrap()), None);
}

#[test]
fn no_far_view_is_no_tile() {
    assert!(desired_tiles((0, 0), 0, NEAR).is_empty());
}

#[test]
fn near_tiles_are_fine_and_far_tiles_coarse() {
    let tiles = desired_tiles((0, 0), 128, NEAR);
    for &key in &tiles {
        let distance = nearest_distance_squared(key, (0, 0));
        // A tile is never finer than its ring: its parent was split only nearer than its
        // split distance.
        if let Some(parent) = parent(key) {
            let split = SPLIT_DISTANCES[usize::from(parent.level())];
            assert!(
                nearest_distance_squared(parent, (0, 0)) < split * split,
                "{key:?} at {distance}"
            );
        }
        // And never coarser: it would have been split.
        let split = SPLIT_DISTANCES[usize::from(key.level())];
        assert!(key.level() == 1 || distance >= split * split, "{key:?}");
    }
    // The player's own column is in a level 1 tile.
    assert_eq!(tiles[0].level(), 1);
    assert_eq!(nearest_distance_squared(tiles[0], (0, 0)), 0);
}

/// Under full chunks that hide all of level 1 there is none of it, and nothing changes past them.
#[test]
fn a_level_that_nobody_would_see_is_left_out() {
    let farthest = |key: TileKey| {
        let ((x0, z0), (x1, z1)) = tile_columns(key);
        let (dx, dz) = (x0.abs().max(x1.abs()), z0.abs().max(z1.abs()));
        i64::from(dx * dx + dz * dz)
    };
    let all = desired_tiles((0, 0), 128, NEAR);
    for drawn in 0..=40 {
        let tiles = desired_tiles((0, 0), 128, drawn);
        let seen = |tiles: &[TileKey]| -> Vec<TileKey> {
            let out = |key: &&TileKey| farthest(**key) > i64::from(drawn * drawn);
            tiles.iter().filter(out).copied().collect()
        };
        assert_eq!(seen(&tiles), seen(&all), "seen past {drawn} chunks");
        assert_eq!(
            tiles.iter().any(|key| key.level() == 1),
            drawn < 29,
            "level 1 under {drawn} chunks"
        );
        let covered = coverage(&tiles);
        assert!(covered.values().all(|&n| n == 1));
        let whole = disc((0, 0), 128);
        assert!(whole.iter().all(|column| covered.contains_key(column)));
    }
}

#[test]
fn the_largest_far_view_stays_well_under_the_cap() {
    for centre in [(0, 0), (7, -9), (-1000, 1000), (1023, -1024)] {
        let tiles = desired_tiles(centre, game_protocol::FAR_VIEW_MAX, NEAR);
        assert!(
            tiles.len() <= MAX_DESIRED_TILES / 2,
            "{} tiles at {centre:?}",
            tiles.len()
        );
    }
    // The estimate of the research notes (about 1,200 tiles in the open).
    let open = desired_tiles((0, 0), game_protocol::FAR_VIEW_MAX, NEAR).len();
    assert!((1_000..2_000).contains(&open), "{open} tiles");
}

#[test]
fn tiles_come_nearest_first() {
    let centre = (5, -3);
    let tiles = desired_tiles(centre, 60, NEAR);
    let keys: Vec<_> = tiles
        .iter()
        .map(|&key| (nearest_distance_squared(key, centre), key.level(), key))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Every chunk column within the radius is covered by exactly one tile; no two tiles
    /// overlap; every tile reaches the disc (so none lies beyond the radius plus a tile).
    #[test]
    fn the_tiles_cover_the_disc_once(
        x in -1_030i32..1_030,
        z in -1_030i32..1_030,
        // Radius 0 is no far view at all (`no_far_view_is_no_tile`).
        radius in 1u8..=128,
        drawn in 0i32..=32,
    ) {
        let centre = (x, z);
        let tiles = desired_tiles(centre, radius, drawn);
        let covered = coverage(&tiles);
        prop_assert!(covered.values().all(|&n| n == 1), "overlapping tiles");
        for column in disc(centre, radius) {
            prop_assert_eq!(covered.get(&column).copied(), Some(1), "column {:?}", column);
        }
        let within = i64::from(radius) * i64::from(radius);
        for &key in &tiles {
            prop_assert!(nearest_distance_squared(key, centre) <= within, "{:?} outside", key);
        }
        prop_assert!(tiles.len() <= MAX_DESIRED_TILES);
    }
}
