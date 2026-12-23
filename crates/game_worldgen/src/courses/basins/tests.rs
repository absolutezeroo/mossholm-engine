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
    Basins::new(hollows, GRID, BLEND, |places| {
        places.iter().map(|&(x, z)| land(x, z)).collect()
    })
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
        // `REACH` nodes away, give or take what lies between two places read.
        if !(84..=88).contains(&x) {
            assert_eq!(edge < 0.0, x < 86, "{x}: {shore:?}");
        }
        if x > 60 {
            assert!(edge >= last, "{x}: {edge} after {last}");
            last = edge;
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
