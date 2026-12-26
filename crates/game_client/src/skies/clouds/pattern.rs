//! Where the clouds of a sky are ([`Pattern`]): a square of cells that repeats, the same for every
//! client from the same seed. Each cell has a rank, the order in which clouds fill it as the sky
//! covers: a cover is exactly that share of the cells, and more cover never takes a cloud away.

/// The cells a side of the square.
pub const SIDE: usize = 128;
/// All of them.
const CELLS: usize = SIDE * SIDE;
/// How finely a cover is followed: the clouds are built again when it changes by one of these.
const STEPS: f32 = 128.0;
/// The sizes of the clumps, in cells, each a divisor of [`SIDE`], and what each weighs.
const CLUMPS: [(usize, f32); 3] = [(16, 0.3), (8, 0.4), (4, 0.3)];

pub struct Pattern {
    /// The rank of each cell, row by row (Z), 0 the first filled.
    ranks: Vec<u16>,
}

/// A number from another, all its bits changed (PCG, by M. E. O'Neill), as `triangle.wesl`'s.
pub(in crate::skies) fn scrambled(value: u32) -> u32 {
    let state = value.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
    let word = ((state >> ((state >> 28) + 4)) ^ state).wrapping_mul(277_803_737);
    (word >> 22) ^ word
}

/// How cloudy a cell is, compared with the others. Sums and products alone: every machine finds the
/// same.
fn cloudiness(seed: u32, x: usize, z: usize) -> f32 {
    let mut sum = 0.0;
    for (index, (clump, weight)) in CLUMPS.into_iter().enumerate() {
        let across = SIDE / clump;
        let corner = |x: usize, z: usize| {
            let at = (x % across) + (z % across) * across + index * CELLS;
            // 24 bits, whole in a float.
            (scrambled(scrambled(seed) ^ at as u32) >> 8) as f32 / 16_777_216.0
        };
        let ease = |along: usize| {
            let share = (along % clump) as f32 / clump as f32;
            share * share * (3.0 - 2.0 * share)
        };
        let (left, near) = (x / clump, z / clump);
        let mixed = |near: usize| {
            let (from, to) = (corner(left, near), corner(left + 1, near));
            from + (to - from) * ease(x)
        };
        let (from, to) = (mixed(near), mixed(near + 1));
        sum += (from + (to - from) * ease(z)) * weight;
    }
    sum
}

impl Pattern {
    pub fn new(seed: u32) -> Self {
        let found: Vec<f32> = (0..CELLS)
            .map(|at| cloudiness(seed, at % SIDE, at / SIDE))
            .collect();
        let mut order: Vec<usize> = (0..CELLS).collect();
        // Equal ones keep their order.
        order.sort_by(|&a, &b| found[b].total_cmp(&found[a]));
        let mut ranks = vec![0; CELLS];
        for (rank, at) in order.into_iter().enumerate() {
            ranks[at] = rank as u16;
        }
        Self { ranks }
    }

    /// How many cells a cover of 0 to 1 fills.
    pub fn filled(cover: f32) -> usize {
        // A NaN is 0.
        let steps = (cover.clamp(0.0, 1.0) * STEPS).round() as usize;
        steps * (CELLS / STEPS as usize)
    }

    /// Whether the cell is among the first `filled`. Past a side, the one across it.
    pub fn holds(&self, x: usize, z: usize, filled: usize) -> bool {
        usize::from(self.ranks[(z % SIDE) * SIDE + x % SIDE]) < filled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(pattern: &Pattern, filled: usize) -> Vec<bool> {
        (0..CELLS)
            .map(|at| pattern.holds(at % SIDE, at / SIDE, filled))
            .collect()
    }

    #[test]
    fn a_cover_is_that_share_of_the_cells_and_only_grows() {
        let pattern = Pattern::new(7);
        let mut before = vec![false; CELLS];
        for step in 0..=10_u8 {
            let filled = Pattern::filled(f32::from(step) / 10.0);
            let now = cells(&pattern, filled);
            assert_eq!(now.iter().filter(|&&held| held).count(), filled);
            assert!(before.iter().zip(&now).all(|(before, now)| *now || !before));
            before = now;
        }
        assert!(before.iter().all(|&held| held), "a whole cover has no hole");
        assert_eq!(Pattern::filled(f32::NAN), 0);
        assert_eq!(Pattern::filled(7.0), CELLS);
    }

    /// Two clients see the same clouds; another seed gives others.
    #[test]
    fn a_seed_says_the_whole_pattern() {
        let filled = Pattern::filled(0.3);
        let first = cells(&Pattern::new(7), filled);
        assert_eq!(first, cells(&Pattern::new(7), filled));
        assert_ne!(first, cells(&Pattern::new(8), filled));
    }

    /// Clouds are clumps, across the sides of the square too: a cell beside a cloud is far more often
    /// one than the cover says.
    #[test]
    fn clouds_are_clumps_even_where_the_square_repeats() {
        let pattern = Pattern::new(7);
        let filled = Pattern::filled(0.3);
        let share = |columns: std::ops::Range<usize>| {
            let mut found = (0_u32, 0_u32);
            for (x, z) in columns.flat_map(|x| (0..SIDE).map(move |z| (x, z))) {
                if pattern.holds(x, z, filled) {
                    found.0 += 1;
                    found.1 += u32::from(pattern.holds(x + 1, z, filled));
                }
            }
            f64::from(found.1) / f64::from(found.0.max(1))
        };
        assert!(share(0..SIDE) > 0.7, "{}", share(0..SIDE));
        // The last column's neighbour is the first.
        let edge = share(SIDE - 1..SIDE);
        assert!(edge > 0.5, "{edge}");
    }
}
