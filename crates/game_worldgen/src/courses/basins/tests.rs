//! Fluid over the hollows: it ends where the land comes up to it, and never goes far from the
//! nodes that hold it.

use super::*;

const GRID: u32 = 64;
const BLEND: f32 = 24.0;

fn node(node: u32, (x, z): (i32, i32), level: i32) -> Hollow {
    Hollow {
        node,
        x,
        z,
        level: level * LEVEL_PARTS,
        ground: 0,
    }
}

/// The nodes of a bowl: every one whose land is under the level.
fn flooded(level: i32, land: impl Fn(i32, i32) -> f32) -> Vec<Hollow> {
    (-12..12)
        .flat_map(|row| (-12..12).map(move |column| (column * 64 + 32, row * 64 + 32)))
        .filter(|&(x, z)| land(x, z) < level as f32)
        .zip(0..)
        .map(|(at, i)| node(i, at, level))
        .collect()
}

fn basins(hollows: &[Hollow], land: impl Fn(i32, i32) -> f32) -> Basins {
    swaying(hollows, land, |_, _| 0.0)
}

fn swaying(
    hollows: &[Hollow],
    land: impl Fn(i32, i32) -> f32,
    sway: impl Fn(i32, i32) -> f32,
) -> Basins {
    let heights = |places: &[(i32, i32)]| places.iter().map(|&(x, z)| land(x, z)).collect();
    Basins::new(hollows, GRID, BLEND, &CourseShore::default(), heights, sway)
}

/// A bowl 200 blocks around, 10 deep.
fn bowl(x: i32, z: i32) -> f32 {
    let (x, z) = (x as f32, z as f32);
    30.0 + 10.0 * (x * x + z * z) / (200.0 * 200.0)
}

#[test]
fn the_shore_is_where_the_land_comes_up() {
    let basins = basins(&flooded(40, bowl), bowl);
    let mut beside = 0;
    for (x, z) in (-260..260).flat_map(|x| (-260..260).map(move |z| (x, z))) {
        let away = ((x * x + z * z) as f32).sqrt() - 200.0;
        let shore = basins.at((x, z));
        if away.abs() > 2.0 {
            let wet = shore.is_some_and(|shore| shore.edge < 0.0);
            assert_eq!(wet, away < 0.0, "({x}, {z}): {shore:?}");
        }
        let Some(shore) = shore else { continue };
        assert_eq!(shore.level, 40);
        if away < -2.0 {
            // Down to the land's own height.
            let depth = 40.0 - bowl(x, z);
            assert!(
                (shore.depth as f32 - depth).abs() <= 1.0,
                "{shore:?} for {depth}"
            );
        }
        if away.abs() < 20.0 {
            assert!((shore.edge - away).abs() < 3.0, "{shore:?} at {away}");
            beside += 1;
        }
    }
    assert!(beside > 40_000, "{beside}");
}

/// A valley that the pass took for closed: past the next node the fluid ends by itself, with
/// its shore said early enough for the land to come up to it.
#[test]
fn a_gap_the_pass_did_not_see_is_closed() {
    let flat = |_, _| 30.0;
    let basins = basins(&[node(1, (0, 0), 34)], flat);
    let mut last = f32::NEG_INFINITY;
    for x in 0..110 {
        let shore = basins.at((x, 0));
        let edge = shore.map_or(f32::INFINITY, |shore| shore.edge);
        // `gap` nodes away, give or take what lies between two places read.
        if !(81..=85).contains(&x) {
            assert_eq!(edge < 0.0, x < 83, "{x}: {shore:?}");
        }
        if x > 60 {
            // Its slope changes on the way, and with it what it says of the distance.
            assert!(edge >= last - 1.0, "{x}: {edge} after {last}");
            last = last.max(edge);
        }
    }
}

/// What closes a gap sways, but never comes near the nodes nor goes past the next one.
#[test]
fn what_closes_a_gap_sways() {
    let hollow = [node(1, (0, 0), 34)];
    let ends = [-9.0, -1.0, 0.0, 1.0, 9.0].map(|sway| {
        let basins = swaying(&hollow, |_, _| 30.0, |_, _| sway);
        let wet = |x: &i32| basins.at((*x, 0)).is_some_and(|shore| shore.edge < 0.0);
        (0..130).take_while(wet).count()
    });
    assert_eq!((ends[0], ends[4]), (ends[1], ends[3]));
    assert!(ends[1] >= 67 && ends[1] + 8 < ends[2], "{ends:?}");
    assert!(ends[2] + 8 < ends[3] && ends[3] <= 98, "{ends:?}");
}

/// A shore that the land makes strays by a block of height at most: far on a gentle slope, hardly
/// on a steep one.
#[test]
fn a_shore_strays_by_a_block_of_height() {
    for steep in [1, 2] {
        // A trough along `z`, its sides rising a block in 20, or in 10.
        let land = |x: i32, _: i32| 30.0 + x.abs() as f32 * steep as f32 / 20.0;
        let nodes = flooded(34, land);
        let ends = [-1.0, 0.0, 1.0].map(|sway| {
            let basins = swaying(&nodes, land, |_, _| sway);
            let wet = |x: &i32| basins.at((*x, 0)).is_some_and(|shore| shore.edge < 0.0);
            (0..130).take_while(wet).count() as i32
        });
        let shore = 80 / steep;
        let strays = 20 / steep;
        for (end, expected) in ends
            .into_iter()
            .zip([shore - strays, shore, shore + strays])
        {
            assert!(
                (end - expected).abs() <= 3,
                "{ends:?} for a shore at {shore}"
            );
        }
    }
}

/// Two tiles read one land: nothing jumps from one to the next.
#[test]
fn nothing_jumps_between_two_tiles() {
    let basins = basins(&flooded(40, bowl), bowl);
    for along in -250..250 {
        for border in [-128, -64, 0, 64, 128] {
            for (a, b) in [
                ((border - 1, along), (border, along)),
                ((along, border - 1), (along, border)),
            ] {
                let (a, b) = (basins.at(a), basins.at(b));
                let (Some(a), Some(b)) = (a, b) else { continue };
                if a.edge.abs() < BLEND {
                    assert!((a.edge - b.edge).abs() < 4.0, "{a:?} {b:?}");
                    assert!((a.depth - b.depth).abs() <= 1);
                }
            }
        }
    }
}

/// Nor from one place where the land is read to the next, on uneven land: what a shore makes of
/// the land around would break there, in straight lines.
#[test]
fn nothing_jumps_inside_a_tile() {
    // Bumps two or three places wide.
    let bumps = |x: i32, z: i32| {
        let wave = |v: i32| (v.rem_euclid(40) as f32 / 20.0 - 1.0).abs() * 2.0 - 1.0;
        0.5 * (wave(x + z / 3) + wave(z - x / 2))
    };
    let basins = swaying(&flooded(40, bowl), bowl, bumps);
    let pull = |x, z| {
        let away = basins.at((x, z)).map_or(1.0, |shore| shore.edge / BLEND);
        1.0 - away.clamp(0.0, 1.0)
    };
    let mut felt = 0;
    for (x, z) in (-250..250).flat_map(|x| (-250..250).map(move |z| (x, z))) {
        let own = pull(x, z);
        for next in [pull(x + 1, z), pull(x, z + 1)] {
            assert!((next - own).abs() < 0.35, "({x}, {z}): {own}, then {next}");
        }
        felt += usize::from(own > 0.0 && own < 1.0);
    }
    assert!(felt > 10_000, "{felt}");
}

/// A land full of pits has hollows all over: it is read a tile at a time, no finer than its nodes
/// ask for, and nothing is kept where nothing feels them.
#[test]
fn a_land_full_of_pits_costs_what_its_fluid_covers() {
    for grid in [32, 64, 512] {
        let far = grid as i32 * 40;
        let nodes = [node(1, (0, 0), 34), node(2, (far, 0), 34)];
        let read = std::cell::Cell::new(0);
        let heights = |places: &[(i32, i32)]| {
            assert!(places.len() <= WIDE * WIDE);
            read.set(read.get() + places.len());
            // The second one is dry: the land around stands well over its level.
            let land = |&(x, _): &(i32, i32)| if x > far / 2 { 90.0 } else { 30.0 };
            places.iter().map(land).collect()
        };
        let basins = Basins::new(
            &nodes,
            grid,
            BLEND,
            &CourseShore::default(),
            heights,
            |_, _| 0.0,
        );
        assert!(basins.tiles.keys().all(|&(x, _)| x * basins.side < far / 2));
        assert!(
            (9..=36).contains(&basins.tiles.len()),
            "{}",
            basins.tiles.len()
        );
        let tiles = read.get() / (WIDE * WIDE);
        assert!(tiles <= 2 * 36, "{tiles} of {grid}");
        assert!(basins.at((0, 0)).is_some_and(|shore| shore.edge < 0.0));
        assert_eq!(basins.at((far, 0)), None);
    }
}

/// What says at a glance that a tile is not there never forgets one, in the corners of the world or past them.
#[test]
fn every_tile_is_found_at_a_glance() {
    let edge = WORLD_HALF_EXTENT - 1;
    let places = [
        (0, 0),
        (edge, edge),
        (-edge, edge),
        (edge, -edge),
        (3 * edge, 0),
    ];
    for grid in [32, 64, 512] {
        let hollows: Vec<Hollow> = (0..).zip(places).map(|(i, at)| node(i, at, 34)).collect();
        let heights = |places: &[(i32, i32)]| vec![30.0; places.len()];
        let shape = CourseShore::default();
        let basins = Basins::new(&hollows, grid, BLEND, &shape, heights, |_, _| 0.0);
        for &(x, z) in &places {
            assert!(basins.at((x, z)).is_some(), "({x}, {z}) of {grid}");
        }
        for &(column, row) in basins.tiles.keys() {
            assert!(basins.there.may_have((column, row)));
        }
        let around = (-20..20).flat_map(|row| (-20..20).map(move |column| (column, row)));
        for tile in around {
            let is_there = basins.tiles.contains_key(&tile);
            assert_eq!(basins.there.may_have(tile), is_there, "{tile:?} of {grid}");
        }
    }
}

/// Two hollows at two heights side by side: every column has one level, one of the two.
#[test]
fn two_hollows_share_no_column() {
    let hollows = [node(1, (0, 0), 34), node(2, (100, 0), 38)];
    let basins = basins(&hollows, |_, _| 30.0);
    let mut met = [0, 0];
    for (x, z) in (-80..180).flat_map(|x| (-80..80).map(move |z| (x, z))) {
        assert!(basins.around((x, z), (x, z)).count() <= 1);
        if let Some(shore) = basins.at((x, z)).filter(|shore| shore.edge < 0.0) {
            met[usize::from(shore.level == 38)] += 1;
            assert!([34, 38].contains(&shore.level));
        }
    }
    assert!(met[0] > 5000 && met[1] > 5000, "{met:?}");
}

/// The settings say how far a shore strays and where a gap is closed.
#[test]
fn a_shore_strays_as_the_settings_say() {
    let ends = |shape: &CourseShore, sway: f32| {
        let heights = |places: &[(i32, i32)]| vec![30.0; places.len()];
        let hollow = [node(1, (0, 0), 34)];
        let basins = Basins::new(&hollow, GRID, BLEND, shape, heights, |_, _| sway);
        let wet = |x: &i32| basins.at((*x, 0)).is_some_and(|shore| shore.edge < 0.0);
        let end = (0..260).take_while(wet).count() as i32;
        (end, basins.at((0, 0)).map(|shore| shore.depth))
    };
    let still = CourseShore {
        uneven: 0.0,
        gap: 2.0,
        gap_uneven: 0.0,
        ..CourseShore::default()
    };
    // The same whatever the noise says, two nodes away.
    assert_eq!(ends(&still, -1.0), ends(&still, 1.0));
    assert!((ends(&still, 0.0).0 - 128).abs() <= 3);
    let rough = CourseShore {
        uneven: 3.0,
        gap_uneven: 0.5,
        ..still
    };
    assert_eq!(ends(&rough, 1.0).1, Some(7));
    assert_eq!(ends(&rough, -1.0).1, Some(1));
    assert!((ends(&rough, 1.0).0 - 160).abs() <= 3);
}
