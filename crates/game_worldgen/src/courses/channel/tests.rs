//! The shape of the courses: levels that only go down, one answer whoever asks, land that comes
//! to the banks.

use super::*;
use crate::courses::{Stop, tests as pass};

const PROFILE: Profile = Profile {
    sea_level: 0,
    bank: 1.0,
    blend: 16.0,
    fall_from: 4,
    bed: None,
    banks: None,
    shown_from: 6.0,
    winding: None,
};

fn stop(node: u32, (x, z): (i32, i32), level: i32, width: f32) -> Stop {
    Stop {
        node,
        x,
        z,
        level: level * LEVEL_PARTS,
        ground: level * LEVEL_PARTS,
        catchment: width,
        width,
        outlet: false,
    }
}

/// Two branches that join, then one course down to the sea.
fn fork() -> Courses {
    let a = stop(1, (-90, -70), 24, 5.0);
    let b = stop(2, (80, -60), 13, 4.0);
    let joint = stop(3, (4, 10), 12, 8.0);
    let outlet = Stop {
        outlet: true,
        ..stop(4, (-30, 130), 0, 10.0)
    };
    Courses::of(vec![
        Reach {
            from: joint,
            to: outlet,
        },
        Reach { from: a, to: joint },
        Reach { from: b, to: joint },
    ])
}

/// A land that falls off a cliff at x = -40 and slopes elsewhere.
fn ground(places: &[(i32, i32)]) -> Vec<f32> {
    places
        .iter()
        .map(|&(x, z)| {
            let height = if x < -40 {
                24
            } else {
                12 - (z - 10).max(0) / 8
            };
            height as f32
        })
        .collect()
}

fn channels() -> Channels {
    Channels::new(fork(), PROFILE, |_| 3.0, ground)
}

fn walk(channels: &Channels, reach: &Reach, run: &Run) -> Vec<i32> {
    let line = Line::new(reach);
    (0..=line.length)
        .map(|along| {
            let (x, z) = line.place(along);
            run.level_at(x, z, &channels.steps)
        })
        .collect()
}

#[test]
fn a_reach_only_goes_down_between_the_levels_of_its_ends() {
    let (courses, channels) = (fork(), channels());
    for (reach, run) in courses.reaches().iter().zip(&channels.runs) {
        let levels = walk(&channels, reach, run);
        assert_eq!(levels.first(), Some(&whole(reach.from.level)));
        assert_eq!(levels.last(), Some(&whole(reach.to.level)));
        assert!(levels.windows(2).all(|w| w[0] >= w[1]), "{levels:?}");
        // Flat at both ends: what joins there stands at one height.
        let flat = (0.5 * reach.to.width).ceil() as usize;
        assert!(
            levels
                .iter()
                .rev()
                .take(flat)
                .all(|l| l == levels.last().unwrap())
        );
    }
}

/// A cliff makes one fall, a slope steps of one block.
#[test]
fn the_land_decides_how_a_reach_goes_down() {
    let (courses, channels) = (fork(), channels());
    let drops = |i: usize| -> Vec<i32> {
        walk(&channels, &courses.reaches()[i], &channels.runs[i])
            .windows(2)
            .map(|w| w[0] - w[1])
            .filter(|&drop| drop != 0)
            .collect()
    };
    assert_eq!(drops(0), [1; 12], "a slope");
    assert_eq!(drops(1), [12], "a cliff");
    assert_eq!(drops(2), [1], "a single step");
}

/// Two chunks beside each other must see one course: what a column is does not depend on who
/// asks, nor on how much it asks for.
#[test]
fn a_column_is_the_same_whoever_asks() {
    let channels = channels();
    let all = channels.around((-160, -160), (160, 200), 0.0).unwrap();
    let mut wet = 0;
    for (cx, cz) in (-5..6).flat_map(|cx| (-5..6).map(move |cz| (cx * 32, cz * 32))) {
        let own = channels.around((cx, cz), (cx + 31, cz + 31), 0.0);
        for (x, z) in (cx..cx + 32).flat_map(|x| (cz..cz + 32).map(move |z| (x, z))) {
            let height = 9.5;
            let expected = all.land(x, z, height, 0.0);
            let found = own.as_ref().map(|own| own.land(x, z, height, 0.0));
            match found {
                Some(found) => assert_eq!(found, expected, "({x}, {z})"),
                None => assert_eq!((expected.height, expected.relief), (height, 1.0)),
            }
            assert_eq!(all.course(x, z).map(|(level, _)| level), expected.level);
            wet += usize::from(expected.level.is_some());
        }
    }
    // About 300 blocks of courses, 4 to 10 wide.
    assert!((1200..4000).contains(&wet), "{wet}");
}

#[test]
fn the_land_comes_to_the_banks() {
    let channels = channels();
    let all = channels.around((-160, -160), (160, 200), 0.0).unwrap();
    let (mut banks, mut mouth) = (0, 0);
    for (x, z) in (-150..150).flat_map(|x| (-150..180).map(move |z| (x, z))) {
        for height in [-20.0, 60.0] {
            let own = all.land(x, z, height, 0.0);
            let Some(level) = own.level else {
                assert!(own.height <= height.max(25.0), "({x}, {z}) {own:?}");
                // Beside a course at the sea level alone, nothing is raised: no pier at a mouth.
                let felt = |b: &Beside| b.edge < PROFILE.blend;
                if own.relief < 1.0 && all.beside(x, z).filter(felt).all(|b| b.level <= 0) {
                    mouth += 1;
                    assert!(
                        own.height <= height + 0.001,
                        "({x}, {z}) {own:?} over {height}"
                    );
                }
                continue;
            };
            assert!(own.height <= (level - 1) as f32, "({x}, {z}) {own:?}");
            assert_eq!(own.relief, 0.0);
            for (x, z) in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
                let bank = all.land(x, z, height, 0.0);
                if bank.level.is_none() && level > 0 {
                    banks += 1;
                    let near = (bank.height - (level + 1) as f32).abs();
                    // The next step may be the nearer one.
                    assert!(near < 13.5, "({x}, {z}) {bank:?} beside {level}");
                    assert!(bank.relief < 0.1);
                }
            }
        }
    }
    assert!(
        banks > 300 && mouth > 300,
        "{banks} banks, {mouth} at the mouth"
    );
}

/// The real courses: every column of theirs is found from its own chunk, and no index is missed.
#[test]
fn the_index_finds_every_reach() {
    let courses = pass::courses(42, &pass::with(|_| {}));
    let channels = Channels::new(
        courses.clone(),
        PROFILE,
        |_| 2.0,
        |places| vec![0.0; places.len()],
    );
    assert!(courses.reaches().len() > 100);
    for reach in courses.reaches() {
        let (x, z) = (
            (reach.from.x + reach.to.x) / 2,
            (reach.from.z + reach.to.z) / 2,
        );
        let own = channels.around((x, z), (x, z), 0.0).unwrap();
        assert!(own.course(x, z).is_some(), "{reach:?}");
        assert!(channels.near((x, z), (x, z)).next().is_some());
    }
    assert!(
        channels
            .around((-1_000_000, 0), (-999_900, 9), 0.0)
            .is_none()
    );
}

/// A bed and banks drawn by a pack: a trough as deep at its edges as in its middle, in a flat
/// valley between two cliffs.
#[test]
fn a_pack_draws_the_bed_and_the_banks() {
    let curve = |points: &[(f32, f32)]| Some(Spline::new(points.iter().copied()));
    let profile = Profile {
        bed: curve(&[(0.0, 1.0)]),
        banks: curve(&[(0.5, 1.0), (0.6, 0.0)]),
        ..PROFILE
    };
    let shape = |profile| {
        let channels = Channels::new(fork(), profile, |_| 5.0, ground);
        let local = channels.around((-200, -200), (200, 200), 0.0).unwrap();
        let (mut depths, mut valley, mut beyond) = (Vec::new(), 0, 0);
        for (x, z) in (-60..60).flat_map(|x| (-60..60).map(move |z| (x, z))) {
            if let Some((_, depth)) = local.course(x, z) {
                depths.push(depth);
                continue;
            }
            let carved = local.land(x, z, 90.0, 0.0);
            // Of the sixteen blocks of its blend.
            if carved.edge < 7.5 && carved.relief == 0.0 {
                valley += 1;
            }
            if carved.edge > 10.0 && carved.height == 90.0 {
                beyond += 1;
            }
        }
        (depths, valley, beyond)
    };
    let (depths, valley, beyond) = shape(profile);
    assert!(depths.iter().all(|&depth| depth == 5), "{depths:?}");
    assert!(valley > 500 && beyond > 500, "{valley} {beyond}");
    let (round, slope, _) = shape(PROFILE);
    assert_eq!(depths.len(), round.len());
    assert!(round.contains(&5) && round.contains(&1));
    // But right between two courses.
    assert!(slope * 20 < valley, "{slope} {valley}");
}

/// Left out, the bed is round and the banks a smooth slope; drawn or not, a course is felt no
/// farther than its blend.
#[test]
fn the_banks_end_at_the_blend() {
    assert_eq!(
        [0.0, 0.5, 1.0].map(|aside| PROFILE.bed(aside)),
        [1.0, 0.75, 0.0]
    );
    assert_eq!(
        [0.0, 0.5, 1.0].map(|away| PROFILE.near(away)),
        [1.0, 0.5, 0.0]
    );
    let cliff = Profile {
        banks: Some(Spline::new([(0.0, 1.0), (0.999, 1.0), (1.0, 0.0)])),
        ..PROFILE
    };
    assert_eq!(
        [0.0, 0.9, 1.0].map(|away| cliff.near(away)),
        [1.0, 1.0, 0.0]
    );
}

/// Slow courses one after the other, then one that goes down.
fn slow() -> Courses {
    // The last one, to the sea, is straight.
    let places = [
        (0, 370),
        (0, 300),
        (10, 232),
        (-6, 170),
        (4, 104),
        (0, 40),
        (12, -24),
    ];
    let stops: Vec<Stop> = places
        .into_iter()
        .zip([3, 3, 3, 3, 3, 6, 6])
        .zip(1..)
        .map(|((at, level), node)| stop(node, at, level, 8.0))
        .collect();
    let mut stops = stops;
    stops[0].outlet = true;
    Courses::of(
        stops
            .windows(2)
            .map(|pair| Reach {
                from: pair[1],
                to: pair[0],
            })
            .collect(),
    )
}

/// It strays to both sides, never farther than it may, at one level all along; where it goes down it is straight, and
/// what does not ask for it is as it was.
#[test]
fn a_meander_keeps_its_level_and_to_its_reach() {
    const REACH: f32 = 16.0;
    let of = |reach: Option<f32>| {
        let winding = reach.map(|reach| Winding {
            seed: 7,
            reach,
            width_from: 4.0,
        });
        let profile = Profile { winding, ..PROFILE };
        Channels::new(slow(), profile, |_| 3.0, ground)
    };
    let (winding, straight) = (of(Some(REACH)), of(None));
    let courses = slow();
    let line = |at: (i32, i32)| {
        let reaches = courses.reaches().iter();
        let lines = reaches.map(|reach| {
            let (from, to) = (&reach.from, &reach.to);
            crate::courses::segment::away(at, (from.x, from.z), (to.x, to.z))
        });
        lines.fold(f32::INFINITY, f32::min)
    };
    let wet = |channels: &Channels, x: i32, z: i32| {
        let local = channels.around((x, z), (x, z), 0.0);
        local.and_then(|local| local.course(x, z))
    };
    let mut strayed = 0;
    for z in -40..=310 {
        let mut row = 0;
        for x in -60..=60 {
            let (here, was) = (wet(&winding, x, z), wet(&straight, x, z));
            if let Some((level, _)) = here {
                row += 1;
                let far = line((x, z));
                assert!(far <= REACH + 5.5, "({x}, {z}) is {far} from its line");
                strayed += usize::from(far > 8.0);
                // Flat up to where it goes down, above `z` = 104.
                if z > 110 {
                    assert_eq!(level, 3, "({x}, {z})");
                }
            }
            // The reach that goes down, away from its ends.
            if (70..=74).contains(&z) {
                assert_eq!(here.is_some(), was.is_some(), "({x}, {z})");
            }
        }
        if (-20..=298).contains(&z) {
            assert!(row >= 5, "broken at z = {z}: {row}");
        }
    }
    assert!(
        strayed > 200,
        "{strayed} columns away from the straight line"
    );
}
