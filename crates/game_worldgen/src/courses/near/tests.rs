//! The grid against the fluids measured one by one.

use super::*;
use crate::courses::tests::{courses, with};

const NEAR: u32 = 512;

/// The frozen land's courses, on the grid a world has.
fn found() -> Courses {
    courses(
        42,
        &with(|courses| {
            courses.grid = 64;
            courses.catchment = 1.0;
        }),
    )
}

/// The edge of the nearest of `bodies`, every one measured.
fn measured(bodies: &[Body], x: i32, z: i32) -> f32 {
    bodies
        .iter()
        .map(|body| body.beside(x as f32, z as f32).0)
        .fold(NEAR as f32, f32::min)
}

/// At a corner the distance is the nearest's, a few blocks more at most where two fluids are as far;
/// between corners it is right within half a square.
#[test]
fn the_nearest_is_the_nearest() {
    let found = found();
    let near = Near::new(&found, NEAR, 0);
    let bodies = bodies(&found, 0);
    let mut close = 0;
    for i in 0..300 {
        let (column, row) = (i * 37 % 800 - 400, i * 53 % 800 - 400);
        let (x, z) = (column * SQUARE, row * SQUARE);
        let (kept, exact) = (near.at(x, z)[0], measured(&bodies, x, z));
        assert!(
            (-0.2..=4.0).contains(&(kept - exact)),
            "({x}, {z}): {kept}, not {exact}"
        );
        let (x, z) = (x + i % SQUARE, z + i * 7 % SQUARE);
        let (kept, exact) = (near.at(x, z)[0], measured(&bodies, x, z));
        assert!(
            (kept - exact).abs() <= 50.0,
            "({x}, {z}): {kept}, not {exact}"
        );
        close += usize::from(exact < 200.0);
    }
    assert!(close > 10, "{close}: most places are far from all fluid");
}

/// From one course to the next the distance goes up and comes down: no step, where all the rest jumps.
#[test]
fn distance_has_no_step() {
    let near = Near::new(&found(), NEAR, 0);
    let mut jumped = false;
    for line in 0..100 {
        let z = line * 311 - 15_000;
        let mut before = near.at(-15_000, z);
        for x in -14_999..-5_000 {
            let now = near.at(x, z);
            assert!((now[0] - before[0]).abs() <= 1.1, "({x}, {z})");
            jumped |= (now[3] - before[3]).abs() > 20.0;
            before = now;
        }
    }
    assert!(jumped, "no watershed was crossed: nothing is proved");
}

/// The way to the end grows little by little beside a course near its own: a place drawn by it ends somewhere
/// within a square, not all along its side.
#[test]
fn the_way_to_the_end_does_not_leap() {
    let found = found();
    let near = Near::new(&found, NEAR, 0);
    let last = found.reaches().iter().filter(|reach| reach.to.outlet);
    let mut seen = 0;
    for reach in last {
        let corner = |v: i32| v.div_euclid(SQUARE) * SQUARE;
        let (x, z) = (corner(reach.from.x), corner(reach.from.z));
        let own = near.at(x, z)[MOUTH];
        for (beside_x, beside_z) in [(SQUARE, 0), (-SQUARE, 0), (0, SQUARE), (0, -SQUARE)] {
            let other = near.at(x + beside_x, z + beside_z)[MOUTH];
            if own < 300.0 {
                assert!(
                    other <= own + f32::from(LEAP),
                    "({x}, {z}): {own}, then {other}"
                );
                seen += 1;
            }
        }
    }
    assert!(seen > 20, "{seen}");
}

/// Over a course: its own level, its width, and less and less to the sea on the way down.
#[test]
fn a_course_says_what_it_is_like() {
    let found = found();
    let near = Near::new(&found, NEAR, 0);
    let wide = found.reaches().iter().filter(|r| r.from.width > 3.5);
    let (mut all, mut seen) = (0, 0);
    for reach in wide.take(200) {
        all += 1;
        let [distance, level, width, _] = near.at(reach.from.x, reach.from.z);
        let own = reach.from.level as f32 / LEVEL_PARTS as f32;
        assert!(distance <= 50.0, "{reach:?}: {distance}");
        // Another may be as near to one of the corners around.
        seen += usize::from((level - own).abs() < 6.0 && (width - reach.from.width).abs() < 4.0);
    }
    assert!(all > 50 && seen * 2 > all, "{seen} of {all}");
}

#[test]
fn far_from_all_fluid_there_is_none() {
    let near = Near::new(&Courses::of(Vec::new()), 200, 7);
    for place in [(0, 0), (-32_768, 32_767), (i32::MIN, i32::MAX)] {
        assert_eq!(near.at(place.0, place.1), far_from_all(200, 7));
    }
}
