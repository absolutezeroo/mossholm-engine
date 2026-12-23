//! The pass on small lands drawn by hand and at random: every node reaches an outlet, levels
//! never rise on the way down, no two courses cross.

use proptest::prelude::*;

use super::*;

/// A land of digits, one per node, 0 being under the sea level; heights in blocks.
fn land(rows: &[&str]) -> (Vec<i32>, usize) {
    let heights = rows
        .concat()
        .chars()
        .map(|c| 16 * c.to_digit(10).unwrap() as i32)
        .collect();
    (heights, rows.len())
}

fn wet(heights: &[i32]) -> Vec<bool> {
    heights.iter().map(|&h| h == 0).collect()
}

/// The nodes fluid runs through from `node` to its outlet; `None` when it never gets there.
fn way(flood: &Flood, node: usize) -> Option<Vec<usize>> {
    let mut way = vec![node];
    for _ in 0..flood.receivers.len() {
        let last = *way.last()?;
        let next = flood.receivers[last] as usize;
        if next == last {
            return Some(way);
        }
        way.push(next);
    }
    None
}

#[test]
fn only_a_large_body_or_one_at_the_edge_is_sea() {
    let (heights, side) = land(&["00111", "11111", "11001", "11001", "11111"]);
    let sea = |least| Outlets::new(&wet(&heights), side, least).sea;
    let count = |least| sea(least).iter().filter(|&&s| s).count();
    assert_eq!(count(5), 2, "the edge's body alone");
    assert_eq!(count(4), 6, "the inner one is large enough");
    // Joined by a corner.
    let (heights, side) = land(&["11111", "10111", "11011", "11111", "11111"]);
    assert_eq!(
        Outlets::new(&wet(&heights), side, 2)
            .sea
            .iter()
            .filter(|&&s| s)
            .count(),
        2
    );
}

#[test]
fn a_shallow_hollow_is_cut_and_a_deep_one_fills() {
    // A hollow at height 2 behind a wall of height 5, the sea in the west.
    let (ground, side) = land(&["09999", "09999", "05259", "09999", "09999"]);
    let outlets = Outlets::new(&wet(&ground), side, 1);
    let flood = Flood::climb(&ground, &outlets, side);
    let (wall, hollow) = (2 * side + 1, 2 * side + 2);
    let way = way(&flood, hollow).unwrap();
    assert_eq!((way.len(), way[1]), (3, wall), "through the lowest wall");
    let levels = |max_cut| flood.levels(&ground, &outlets, 16 * max_cut, 0);
    assert_eq!(
        (levels(3)[wall], levels(3)[hollow]),
        (32, 32),
        "cut through"
    );
    let one = levels(1);
    assert_eq!(
        (one[wall], one[hollow]),
        (64, 64),
        "2 blocks deep in the hollow"
    );
}

#[test]
fn a_land_without_a_sea_drains_over_the_edge() {
    let (ground, side) = land(&["55555", "56765", "57875", "56765", "55555"]);
    let outlets = Outlets::new(&wet(&ground), side, 1);
    let flood = Flood::climb(&ground, &outlets, side);
    assert_eq!(flood.sequence().len(), 25);
    for node in 0..25 {
        let end = *way(&flood, node).unwrap().last().unwrap();
        assert!(is_edge(end, side));
    }
    let levels = flood.levels(&ground, &outlets, 16, 0);
    assert_eq!(levels[0], 80, "an edge stands at its own ground");
}

/// Short courses and short branches go; the largest branch of a kept course stays, and so does
/// what the others brought.
#[test]
fn short_courses_and_branches_are_left_out() {
    // One valley five long, a side valley of one step, the sea in the west.
    let (order, side) = land(&["099999", "092999", "012345", "099999", "099999", "099999"]);
    let outlets = Outlets::new(&wet(&order), side, 1);
    let flood = Flood::climb(&order, &outlets, side);
    let gathered = flood.gather(&vec![1; side * side]);
    let at = |x: usize, z: usize| x + z * side;
    let all = flood.courses(&gathered, 2, 0);
    let long = flood.courses(&gathered, 2, 3);
    assert!(all[at(1, 2)] && long[at(1, 2)]);
    assert!(all.iter().filter(|&&k| k).count() > long.iter().filter(|&&k| k).count());
    assert!(flood.courses(&gathered, 2, 100).iter().all(|&kept| !kept));
    assert_eq!(
        gathered[at(0, 0)..].iter().step_by(side).sum::<u32>() as usize,
        side * side,
        "everything reaches the sea"
    );
}

fn lands() -> impl Strategy<Value = (Vec<i32>, Vec<i32>, Vec<bool>, usize)> {
    (3_usize..14).prop_flat_map(|side| {
        let nodes = side * side;
        (
            // Few values: ties everywhere.
            prop::collection::vec(0..40_i32, nodes),
            prop::collection::vec(-80..400_i32, nodes),
            prop::collection::vec(prop::bool::weighted(0.2), nodes),
            Just(side),
        )
    })
}

proptest! {
    #[test]
    fn every_node_reaches_an_outlet_and_no_level_rises_on_the_way(
        (order, ground, wet, side) in lands(),
        max_cut in 0..200_i32,
        least in 1..12_usize,
    ) {
        let outlets = Outlets::new(&wet, side, least);
        let flood = Flood::climb(&order, &outlets, side);
        let levels = flood.levels(&ground, &outlets, max_cut, 0);
        let gathered = flood.gather(&vec![1; side * side]);
        let any_sea = outlets.sea.contains(&true);
        let mut ends = 0;
        for node in 0..side * side {
            let way = way(&flood, node);
            prop_assert!(way.is_some(), "{node} turns in a circle");
            let end = *way.unwrap().last().unwrap();
            prop_assert!(outlets.sea[end] || (!any_sea && is_edge(end, side)));
            if flood.receivers[node] as usize == node {
                ends += gathered[node];
            }
            let receiver = flood.receivers[node] as usize;
            prop_assert!(levels[node] >= levels[receiver], "uphill at {node}");
            prop_assert!(gathered[node] <= gathered[receiver]);
            if !outlets.sea[node] {
                prop_assert!(levels[node] >= 0.max(ground[node] - max_cut), "cut too deep");
            }
        }
        prop_assert_eq!(ends as usize, side * side);
        // Upstream always comes after downstream.
        let mut taken: Vec<bool> = outlets.sea.to_vec();
        for &node in flood.sequence() {
            let receiver = flood.receiver(node);
            prop_assert!(receiver == node || taken[receiver as usize]);
            taken[node as usize] = true;
        }
        prop_assert!(taken.iter().all(|&taken| taken));
    }

    /// Two diagonal steps never cross inside a square of nodes.
    #[test]
    fn no_two_courses_cross((order, _, wet, side) in lands()) {
        let flood = Flood::climb(&order, &Outlets::new(&wet, side, 3), side);
        let joined = |a: usize, b: usize| {
            flood.receivers[a] as usize == b || flood.receivers[b] as usize == a
        };
        for z in 0..side - 1 {
            for x in 0..side - 1 {
                let node = x + z * side;
                let falling = joined(node, node + side + 1);
                let rising = joined(node + 1, node + side);
                prop_assert!(!(falling && rising), "a crossing at ({x}, {z})");
            }
        }
    }
}
