//! The watercourses of a world followed from where they begin to the sea.

use std::collections::BTreeMap;

use game_worldgen::{LEVEL_PARTS, Reach, Stop};

/// Every course down to an outlet, from its spring: at each fork the side with the larger area.
pub fn down_to_the_sea(reaches: &[Reach]) -> Vec<Vec<Stop>> {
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

/// In blocks, along its stops.
pub fn length(stops: &[Stop]) -> f64 {
    let between =
        |pair: &[Stop]| f64::from(pair[1].x - pair[0].x).hypot(f64::from(pair[1].z - pair[0].z));
    stops.windows(2).map(between).sum()
}

/// How many whole blocks lower the fluid stands at the end of a reach than at its start.
pub fn descent(reach: &Reach) -> i32 {
    reach.from.level.div_euclid(LEVEL_PARTS) - reach.to.level.div_euclid(LEVEL_PARTS)
}
