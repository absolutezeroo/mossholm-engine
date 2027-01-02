//! The mouths of the caves: what `worldmap --entrances` lists and walks from, and what Atlas marks.
//! One count for both: by chunk, two mouths in one would be told as one, and one over a border twice.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

/// The open cells of the land that touch one another by a side.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mouth {
    /// Its cell nearest its middle, the first by x then z.
    pub at: (i32, i32),
    /// Those in what was looked at.
    pub cells: usize,
    /// It goes on past what was looked at.
    pub censored: bool,
}

/// The mouths of the `(2 radius + 1)²` chunk columns around block `center`, by x then z. `open`: whether
/// a cave opens the top of a block column (`WorldGenerator::breached`).
pub fn around(open: impl Fn(i32, i32) -> bool, center: (i32, i32), radius: i32) -> Vec<Mouth> {
    let span = |c: i32| {
        let chunk = c.div_euclid(32);
        (chunk - radius) * 32..=(chunk + radius) * 32 + 31
    };
    let (xs, zs) = (span(center.0), span(center.1));
    let wider = |of: &RangeInclusive<i32>| of.start() - 1..=of.end() + 1;
    let cells: BTreeSet<(i32, i32)> = wider(&zs)
        .flat_map(|z| wider(&xs).map(move |x| (x, z)))
        .filter(|&(x, z)| open(x, z))
        .collect();
    mouths(&cells, |(x, z)| xs.contains(&x) && zs.contains(&z))
}

/// The mouths among `open`, which holds what is `inside` the area looked at and one cell around it.
fn mouths(open: &BTreeSet<(i32, i32)>, inside: impl Fn((i32, i32)) -> bool) -> Vec<Mouth> {
    let mut left = open.clone();
    let mut found = Vec::new();
    while let Some(first) = left.pop_first() {
        let mut cells = vec![first];
        let mut next = 0;
        while let Some(&(x, z)) = cells.get(next) {
            next += 1;
            let beside = [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)];
            cells.extend(beside.into_iter().filter(|cell| left.remove(cell)));
        }
        let all = cells.len();
        cells.retain(|&cell| inside(cell));
        if cells.is_empty() {
            continue;
        }
        let count = cells.len() as i64;
        let sum =
            |of: fn(&(i32, i32)) -> i32| cells.iter().map(|cell| i64::from(of(cell))).sum::<i64>();
        let (x, z) = (sum(|cell| cell.0), sum(|cell| cell.1));
        // From the middle, `count` times: whole numbers.
        let away = |cell: &(i32, i32)| {
            let (dx, dz) = (i64::from(cell.0) * count - x, i64::from(cell.1) * count - z);
            (dx * dx + dz * dz, *cell)
        };
        let Some(&at) = cells.iter().min_by_key(|cell| away(cell)) else {
            continue;
        };
        found.push(Mouth {
            at,
            cells: cells.len(),
            censored: cells.len() < all,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cells written `#`, from `(x0, z0)`.
    fn open(rows: &[&str], (x0, z0): (i32, i32)) -> BTreeSet<(i32, i32)> {
        let rows = (z0..).zip(rows);
        rows.flat_map(|(z, row)| (x0..).zip(row.chars()).map(move |(x, c)| (x, z, c)))
            .filter(|&(.., c)| c == '#')
            .map(|(x, z, _)| (x, z))
            .collect()
    }

    fn everywhere(_: (i32, i32)) -> bool {
        true
    }

    /// Over the border of two chunks, and at negative places, as in the middle of one.
    #[test]
    fn a_mouth_split_by_a_chunk_is_one() {
        let rows = [".##.", "####"];
        for from in [(5, 5), (30, 5), (-2, -1), (-34, 31)] {
            let found = mouths(&open(&rows, from), everywhere);
            let [mouth] = found.as_slice() else {
                panic!("{from:?}: {found:?}");
            };
            assert_eq!((mouth.cells, mouth.censored), (6, false));
            assert_eq!(mouth.at, (from.0 + 1, from.1 + 1), "{from:?}");
        }
    }

    #[test]
    fn two_mouths_in_a_chunk_are_two() {
        assert_eq!(mouths(&open(&["##.##"], (0, 0)), everywhere).len(), 2);
    }

    #[test]
    fn corners_do_not_join() {
        assert_eq!(mouths(&open(&["#.", ".#"], (0, 0)), everywhere).len(), 2);
    }

    #[test]
    fn the_middle_of_a_ring_is_a_cell_of_it() {
        let cells = open(&["###", "#.#", "###"], (0, 0));
        let found = mouths(&cells, everywhere);
        assert_eq!(found.len(), 1);
        assert!(cells.contains(&found[0].at));
    }

    #[test]
    fn a_mouth_on_the_edge_is_told_apart() {
        let cells = open(&["##.#", "...."], (0, 0));
        // The column `x = 0` is the one around what is looked at.
        let found = mouths(&cells, |(x, _)| x >= 1);
        let told: Vec<(usize, bool)> = found.iter().map(|m| (m.cells, m.censored)).collect();
        assert_eq!(told, [(1, true), (1, false)]);
        assert!(mouths(&cells, |_| false).is_empty());
    }

    /// What is looked at is whole chunks, whatever the place in one it is asked from.
    #[test]
    fn mouths_are_looked_for_in_whole_chunks() {
        // Two in the chunk (-1, 0), one over its border with (0, 0), and one in (1, 0).
        let cells = [(-32, 0), (-20, 9), (-1, 5), (0, 5), (40, 5)];
        let open = |x, z| cells.contains(&(x, z));
        let told = |center, radius| -> Vec<((i32, i32), usize, bool)> {
            let found = around(open, center, radius);
            found.iter().map(|m| (m.at, m.cells, m.censored)).collect()
        };
        let alone = [
            ((-32, 0), 1, false),
            ((-20, 9), 1, false),
            ((-1, 5), 1, true),
        ];
        assert_eq!(told((-1, 31), 0), alone);
        assert_eq!(told((-32, 0), 0), alone);
        let all = [
            ((-32, 0), 1, false),
            ((-20, 9), 1, false),
            ((-1, 5), 2, false),
            ((40, 5), 1, false),
        ];
        assert_eq!(told((0, 0), 1), all);
    }
}
