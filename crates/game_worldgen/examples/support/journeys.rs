//! The rivers of a world followed from their spring to the sea, and the regions each crosses
//! (`docs/specs/geography.md`, delivery 2): whether a journey along one is worth the walk, and where
//! to begin it.

use std::collections::BTreeMap;

use game_worldgen::{Courses, Reach, Stop, WorldGenerator};

/// Shorter, in blocks, it is no journey.
const LEAST: f64 = 4000.0;
/// A spring colder than this is in the cold.
const COLD: f32 = -0.4;
/// A spring hotter than the first and drier than the second is in a desert.
const DESERT: (f32, f32) = (0.55, -0.3);
/// Journeys whose places are given.
const TOLD: usize = 3;

/// A course from where it begins to where it ends.
struct Journey {
    /// From the spring, the last one in the sea.
    stops: Vec<Stop>,
    /// In blocks.
    length: f64,
    /// The biomes in the order they are met.
    regions: Vec<u8>,
}

/// Every course down to an outlet, from its spring: at each fork the side with the larger area.
fn down_to_the_sea(reaches: &[Reach]) -> Vec<Vec<Stop>> {
    let mut above: BTreeMap<u32, &Reach> = BTreeMap::new();
    for reach in reaches {
        above
            .entry(reach.to.node)
            .and_modify(|known| {
                if reach.from.catchment > known.from.catchment {
                    *known = reach;
                }
            })
            .or_insert(reach);
    }
    let mouths = reaches.iter().filter(|reach| reach.to.outlet);
    mouths
        .map(|mouth| {
            let mut stops = vec![mouth.to, mouth.from];
            let mut at = mouth.from.node;
            while let Some(reach) = above.get(&at) {
                stops.push(reach.from);
                at = reach.from.node;
            }
            stops.reverse();
            stops
        })
        .collect()
}

fn length(stops: &[Stop]) -> f64 {
    let between =
        |pair: &[Stop]| f64::from(pair[1].x - pair[0].x).hypot(f64::from(pair[1].z - pair[0].z));
    stops.windows(2).map(between).sum()
}

/// The regions of `kinds` in order, those of a single stop left out.
fn crossed(kinds: &[u8]) -> Vec<u8> {
    let mut regions: Vec<u8> = kinds
        .chunk_by(|a, b| a == b)
        .filter(|same| same.len() > 1)
        .filter_map(|same| same.first().copied())
        .collect();
    regions.dedup();
    regions
}

/// How many different regions, whatever their order.
fn distinct(regions: &[u8]) -> usize {
    let mut regions = regions.to_vec();
    regions.sort_unstable();
    regions.dedup();
    regions.len()
}

fn journeys(reaches: &[Reach], kind: impl Fn(&Stop) -> u8) -> Vec<Journey> {
    down_to_the_sea(reaches)
        .into_iter()
        .map(|stops| {
            // The last one is in the sea.
            let dry = stops.split_last().map_or(&[][..], |(_, dry)| dry);
            let kinds: Vec<u8> = dry.iter().map(&kind).collect();
            Journey {
                length: length(&stops),
                regions: crossed(&kinds),
                stops,
            }
        })
        .filter(|journey| journey.length >= LEAST)
        .collect()
}

/// The report's lines on the journeys of `courses`.
pub fn lines(generator: &WorldGenerator, courses: &Courses) -> Vec<(String, String)> {
    let mut found = journeys(courses.reaches(), |stop| {
        generator.estimate(stop.x, stop.z).biome.0
    });
    let count = found.len();
    let share = |of: usize| format!("{:.0} %", 100.0 * of as f64 / count.max(1) as f64);
    let springs: Vec<(f32, f32)> = found
        .iter()
        .filter_map(|journey| journey.stops.first())
        .map(|spring| generator.estimate(spring.x, spring.z).climate)
        .map(|climate| (climate.temperature, climate.humidity))
        .collect();
    let long = found.iter().filter(|j| distinct(&j.regions) >= 3).count();
    let cold = springs.iter().filter(|(warmth, _)| *warmth < COLD).count();
    let desert = springs.iter().filter(|s| s.0 > DESERT.0 && s.1 < DESERT.1);
    let mut lines = vec![
        ("journeys of 4 km or more".to_owned(), count.to_string()),
        ("journeys through 3 regions or more".to_owned(), share(long)),
        ("journeys that begin in the cold".to_owned(), share(cold)),
        (
            "journeys that begin in a desert".to_owned(),
            desert.count().to_string(),
        ),
    ];
    // The most regions first, then the longest.
    found.sort_by(|a, b| {
        let by_regions = distinct(&b.regions).cmp(&distinct(&a.regions));
        by_regions.then(b.length.total_cmp(&a.length))
    });
    for (i, journey) in found.iter().take(TOLD).enumerate() {
        let names: Vec<&str> = journey
            .regions
            .iter()
            .map(|&region| {
                generator
                    .biome_name(game_worldgen::Biome(region))
                    .unwrap_or("?")
            })
            .collect();
        let place = |at: usize| {
            journey
                .stops
                .get(at)
                .map_or_else(String::new, |stop| format!("({}, {})", stop.x, stop.z))
        };
        let last = journey.stops.len().saturating_sub(1);
        lines.push((
            format!("a river to walk, {}", i + 1),
            format!(
                "{:.1} km from {} by {} to {}: {}",
                journey.length / 1000.0,
                place(0),
                place(last / 2),
                place(last),
                names.join(", ")
            ),
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(node: u32, x: i32, catchment: f32) -> Stop {
        Stop {
            node,
            x,
            z: 0,
            level: 0,
            ground: 0,
            catchment,
            width: 4.0,
            outlet: node == 0,
        }
    }

    /// 0 is the sea; 1 the fork; 2 and 3 the two sides, 4 above 3.
    fn forked() -> Vec<Reach> {
        let reach = |from, to| Reach { from, to };
        let (sea, fork) = (stop(0, 0, 9.0), stop(1, 3000, 9.0));
        let (small, large) = (stop(2, 9000, 2.0), stop(3, 4000, 7.0));
        vec![
            reach(fork, sea),
            reach(small, fork),
            reach(large, fork),
            reach(stop(4, 5000, 6.0), large),
        ]
    }

    #[test]
    fn a_journey_takes_the_largest_branch() {
        let found = journeys(&forked(), |_| 0);
        assert_eq!(found.len(), 1);
        let nodes: Vec<u32> = found[0].stops.iter().map(|stop| stop.node).collect();
        assert_eq!(nodes, [4, 3, 1, 0]);
        assert_eq!(found[0].length, 5000.0);
    }

    #[test]
    fn a_short_river_is_no_journey() {
        let mut reaches = forked();
        reaches.truncate(1);
        assert!(journeys(&reaches, |_| 0).is_empty());
    }

    #[test]
    fn a_region_met_twice_is_said_twice() {
        assert_eq!(crossed(&[1, 1, 2, 2, 2, 1, 1]), [1, 2, 1]);
        assert_eq!(distinct(&[1, 2, 1]), 2);
        // One stop is a corner of it, not a region crossed.
        assert_eq!(crossed(&[1, 1, 3, 1, 1, 4]), [1]);
        assert!(crossed(&[]).is_empty());
    }
}
