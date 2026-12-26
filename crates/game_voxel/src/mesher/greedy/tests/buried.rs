//! What closed blocks hold inside is not drawn, and nothing that is seen goes missing.

use std::collections::BTreeSet;

use super::*;
use crate::mesher::buried::Buried;

/// The leaves' holes closed from afar, and everywhere.
fn closed(blocks: &[([i32; 3], BlockId)]) -> [PaddedChunk; 2] {
    let looks = filled_leaves(appearances());
    let padded = || sample_blocks(ORIGIN, blocks);
    [
        padded().from_afar(&looks),
        padded().filled_everywhere(&looks),
    ]
}

/// The faces drawn, both meshers agreeing on them.
fn faces(padded: &PaddedChunk) -> Vec<UnitFace> {
    let (registry, looks) = (registry(), filled_leaves(appearances()));
    let greedy = unit_faces(&mesh_greedy(padded, &registry, &looks), &looks);
    let naive = unit_faces(&mesh_naive(padded, &registry, &looks), &looks);
    assert_same_faces(&greedy, &naive);
    greedy
}

/// Whether anything of `block` is drawn.
fn draws(padded: &PaddedChunk, block: BlockId) -> bool {
    let mesh = mesh_greedy(padded, &registry(), &filled_leaves(appearances()));
    mesh.blocks.contains(&block)
}

/// A mass of leaves from `min` to under `max`, but for `inside`, which holds what it says.
fn mass(min: [i32; 3], max: [i32; 3], inside: &[([i32; 3], BlockId)]) -> Vec<([i32; 3], BlockId)> {
    let is_inside = |p: [i32; 3]| inside.iter().any(|&(at, _)| at == p);
    cuboid(min, max)
        .filter(|&p| !is_inside(p))
        .map(|p| (p, LEAVES))
        .chain(inside.iter().copied())
        .collect()
}

/// A branch inside a mass draws nothing, nor do the leaves around it: what is left is the mass.
#[test]
fn a_branch_inside_a_mass_is_not_drawn() {
    let whole = mass([10; 3], [15; 3], &[]);
    let branch = [
        ([12, 11, 12], coral(3)),
        ([12, 12, 12], coral(3)),
        ([12, 13, 12], coral(8)),
        ([11, 12, 12], coral(2)),
    ];
    let holding = mass([10; 3], [15; 3], &branch);
    for (holding, whole) in closed(&holding).iter().zip(&closed(&whole)) {
        assert_eq!(faces(whole).len(), 6 * 25);
        assert_same_faces(&faces(holding), &faces(whole));
    }
}

/// One leaf away, all that the hole leads to is drawn again.
#[test]
fn a_mass_with_an_opening_shows_its_inside() {
    let branch = [([12, 12, 12], coral(3)), ([12, 13, 12], coral(3))];
    let mut opened = mass([11; 3], [14; 3], &branch);
    // The branch goes through the top.
    for padded in closed(&opened) {
        assert!(draws(&padded, coral(3)));
        assert!(faces(&padded).len() > 6 * 9);
    }
    // Covered, it is buried.
    opened.push(([12, 14, 12], STONE));
    for padded in closed(&opened) {
        assert!(!draws(&padded, coral(3)));
    }
}

/// Near a player, a place to stand in keeps its walls; from afar no one is there, and a hole too
/// low for anyone is never seen.
#[test]
fn a_room_keeps_its_walls_where_a_player_may_be() {
    let whole = 6 * 25;
    let low = mass([10; 3], [15; 3], &[([12, 12, 12], BlockId::AIR)]);
    let [afar, near] = closed(&low);
    assert_eq!((faces(&afar).len(), faces(&near).len()), (whole, whole));
    let room = [([12, 12, 12], BlockId::AIR), ([12, 13, 12], BlockId::AIR)];
    let [afar, near] = closed(&mass([10; 3], [15; 3], &room));
    assert_eq!(
        (faces(&afar).len(), faces(&near).len()),
        (whole, whole + 10)
    );
}

/// Against the chunk's border, the next chunk's leaves close a mass only where they are closed
/// for sure; those that touch it show no face there then.
#[test]
fn a_mass_over_a_border_is_whole_only_where_all_are_closed() {
    let whole = mass([29, 10, 10], [35, 15, 15], &[]);
    let holding = mass([29, 10, 10], [35, 15, 15], &[([31, 12, 12], coral(3))]);
    let [afar, near] = closed(&holding);
    assert!(draws(&afar, coral(3)));
    let [_, near_whole] = closed(&whole);
    // Its west side, and the three cells' four sides.
    assert_eq!(faces(&near_whole).len(), 25 + 3 * 4 * 5);
    assert_same_faces(&faces(&near), &faces(&near_whole));
}

/// The cells `open` tells that a walk from the border over open cells does not reach.
fn walked(open: impl Fn([usize; 3]) -> bool, from: impl Fn([usize; 3]) -> bool) -> Vec<[usize; 3]> {
    let cells: Vec<[usize; 3]> = (0..COLUMNS * SIDE)
        .map(|i| [i % SIDE, i / COLUMNS, i / SIDE % SIDE])
        .filter(|&q| open(q))
        .collect();
    let on_border = |q: [usize; 3]| q.iter().any(|&c| c == 0 || c == SIDE - 1);
    let mut ways: Vec<[usize; 3]> = cells
        .iter()
        .copied()
        .filter(|&q| on_border(q) || from(q))
        .collect();
    let mut reached: BTreeSet<[usize; 3]> = ways.iter().copied().collect();
    while let Some(q) = ways.pop() {
        for (axis, &at) in q.iter().enumerate() {
            for beside in [at.checked_sub(1), Some(at + 1)].into_iter().flatten() {
                let mut next = q;
                next[axis] = beside;
                if beside < SIDE && open(next) && reached.insert(next) {
                    ways.push(next);
                }
            }
        }
    }
    cells.into_iter().filter(|q| !reached.contains(q)).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// The flood over bits is the walk cell by cell, whatever the maze, a player inside or not.
    #[test]
    fn the_flood_is_a_walk(
        holes in prop::collection::btree_set((0usize..12, 0usize..12, 0usize..12), 0..700),
        thin in prop::collection::btree_set((0usize..12, 0usize..12, 0usize..12), 0..200),
        inhabited in any::<bool>(),
    ) {
        let open = |[x, y, z]: [usize; 3]| holes.contains(&(x, y, z));
        let is_boxed = |[x, y, z]: [usize; 3]| open([x, y, z]) && thin.contains(&(x, y, z));
        let mut closed = vec![(1u64 << SIDE) - 1; COLUMNS];
        for &(x, y, z) in &holes {
            closed[column(0, [x, y, z])] &= !(1 << x);
        }
        let boxed: Vec<[i32; 3]> = thin
            .iter()
            .map(|&(x, y, z)| [x, y, z])
            .filter(|&q| is_boxed(q))
            .map(|q| q.map(|c| c as i32 - 1))
            .collect();
        let airy = |q: [usize; 3]| open(q) && !is_boxed(q);
        let stood_in = |[x, y, z]: [usize; 3]| {
            inhabited
                && airy([x, y, z])
                && (airy([x, y + 1, z]) || y > 0 && airy([x, y - 1, z]))
        };
        let expected = walked(open, stood_in);
        let found = Buried::find(&closed, &boxed, inhabited);
        let all = (0..COLUMNS * SIDE).map(|i| [i % SIDE, i / COLUMNS, i / SIDE % SIDE]);
        let buried: Vec<[usize; 3]> = all
            .filter(|q| {
                let p = q.map(|c| c as i32 - 1);
                found.as_ref().is_some_and(|found| found.holds(p))
            })
            .collect();
        prop_assert_eq!(&buried, &expected);
        prop_assert_eq!(found.is_some(), !expected.is_empty());
        if let Some(found) = &found {
            // The same cells along the two other axes.
            for &q in &expected {
                for (axis, &at) in q.iter().enumerate() {
                    prop_assert!(found.column(axis, column(axis, q)) >> at & 1 == 1);
                }
            }
        }
    }
}
