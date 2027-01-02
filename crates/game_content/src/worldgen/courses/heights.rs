//! How far what the courses do goes up and down, whatever the seed: what the bounds of the land and of
//! the fluid count on. A kind of fluid left out of them would leave the world, or be cut where a chunk
//! was taken for empty.

use super::CourseSettings;

/// In blocks, all kinds of fluid together.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::worldgen) struct CourseHeights {
    /// From the fluid down to the deepest bed.
    pub(in crate::worldgen) deepest: f32,
    /// From the fluid up to the highest land raised beside it.
    pub(in crate::worldgen) raised: f32,
    /// From the field `level` down to the bed of a hollow, which strays from it.
    pub(in crate::worldgen) strays: f32,
    /// From the field `level` down to the lowest fluid.
    pub(in crate::worldgen) cut: f32,
    /// Whether some fluid stands as the land does, wherever that is, and not by the field `level`.
    pub(in crate::worldgen) is_on_land: bool,
}

impl CourseSettings {
    /// Taken apart field by field: a new one does not compile until it is said here what it does to the
    /// heights.
    pub(in crate::worldgen) fn heights(&self) -> CourseHeights {
        let Self {
            // They dig.
            depth,
            max_cut,
            heads,
            pools,
            mouths,
            shore,
            // They raise.
            bank,
            // Where and how wide, never how high.
            salt: _,
            grid: _,
            scatter: _,
            fluid: _,
            order: _,
            level: _,
            supply: _,
            outlet_area: _,
            wander: _,
            catchment: _,
            min_length: _,
            width: _,
            meander: _,
            near: _,
            // Between the bed and the bank, both counted.
            bed: _,
            blend: _,
            banks: _,
            ramp: _,
            fall_from: _,
            shown_from: _,
        } = self;
        let depths = depth.iter().map(|point| point.y);
        let depths = depths.chain(heads.iter().map(|head| head.depth));
        let depths = depths.chain(pools.iter().map(|pool| pool.depth));
        let depths = depths.chain(mouths.iter().map(|mouth| mouth.depth));
        CourseHeights {
            deepest: depths.fold(1.0, f32::max),
            raised: mouths.iter().map(|mouth| mouth.rise).fold(*bank, f32::max),
            strays: shore.uneven,
            // A pool lies a block under the land.
            cut: max_cut.max(1.0),
            is_on_land: !pools.is_empty(),
        }
    }
}
