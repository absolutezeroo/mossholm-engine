//! Which land drains where: the flood of the pass followed down to its end, for a map to draw. Nothing that
//! generates reads it.

use super::CoursePlan;

/// Where each node of the courses' grid drains to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Watersheds {
    grid: u32,
    outlets: Box<[Option<u32>]>,
}

impl Watersheds {
    /// Blocks between two nodes.
    #[must_use]
    pub fn grid(&self) -> u32 {
        self.grid
    }

    /// Of each node, row by row from the north-west, the one its fluid ends at: in the sea, or at the edge of a
    /// world that has none. `None` in the sea. Those with the same one are a watershed.
    #[must_use]
    pub fn outlets(&self) -> &[Option<u32>] {
        &self.outlets
    }
}

impl CoursePlan {
    /// Runs the pass as far as where each node drains to.
    pub(crate) fn watersheds(&self) -> Watersheds {
        let (_, sea, flood) = self.flood(super::side_of(self.grid));
        let ends = flood.ends();
        let outlets = ends.iter().enumerate();
        Watersheds {
            grid: self.grid,
            outlets: outlets
                .map(|(node, &end)| (!sea.is_sea(node)).then_some(end))
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests;
