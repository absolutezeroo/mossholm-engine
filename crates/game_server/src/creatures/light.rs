//! How much light there is at a place, for what creatures ask of it: what blocks give and what falls from the sky,
//! each a level less with every block it goes. The clients work out the light they draw themselves; this one is
//! asked of a few places at a time, and looks no farther than light goes.

use std::collections::{BTreeMap, BTreeSet};

use game_sim::HOUR;
use game_voxel::light::MAX_LIGHT_LEVEL;
use game_voxel::{BlockFlags, BlockPos, Cell};

use super::Land;
use crate::world::ServerSky;

/// What falls from the sky at night, from 0 to 15.
const NIGHT: u8 = 4;
/// When the day begins to come, is whole, begins to go and is gone, in the units of [`HOUR`].
const DAWN: (u32, u32) = (5 * HOUR, 7 * HOUR + HOUR / 2);
const DUSK: (u32, u32) = (17 * HOUR, 19 * HOUR + HOUR / 2);

/// What falls from the open sky at `hour`, from 0 to 15.
pub(super) fn of_the_sky(hour: u32) -> u8 {
    let part = |(from, to): (u32, u32)| {
        let (into, whole) = (hour.saturating_sub(from).min(to - from), to - from);
        let more = u64::from(MAX_LIGHT_LEVEL - NIGHT);
        u8::try_from(more * u64::from(into) / u64::from(whole)).unwrap_or(0)
    };
    NIGHT + part(DAWN) - part(DUSK)
}

/// The light at `at`, from 0 to 15, `sky` being what falls from the open sky ([`of_the_sky`]).
pub(super) fn level(land: Land<'_>, over: &ServerSky, at: BlockPos, sky: u8) -> u8 {
    let mut open = BTreeMap::new();
    // The sky is open over a cell: worked out once for the cells above the lowest that is.
    let mut falls = |cell: BlockPos| {
        let lowest = open.entry((cell.x, cell.z)).or_insert(i32::MAX);
        if cell.y >= *lowest {
            return true;
        }
        let falls = over.falls_to(land.world, land.blocks, cell);
        if falls {
            *lowest = cell.y;
        }
        falls
    };
    let gives = |cell: Cell| {
        let of = |id| {
            let light = land.blocks.emission(id);
            light.red().max(light.green()).max(light.blue())
        };
        of(cell.first).max(of(cell.second))
    };
    let mut best = 0;
    let (mut ring, mut seen) = (vec![at], BTreeSet::from([at]));
    for left in (1..=MAX_LIGHT_LEVEL).rev() {
        // Nothing farther gives more.
        if best >= left || ring.is_empty() {
            break;
        }
        let gone = MAX_LIGHT_LEVEL - left;
        let mut next = Vec::new();
        for cell in ring {
            let Some(there) = land.world.cell(cell) else {
                continue;
            };
            best = best.max(gives(there).saturating_sub(gone));
            let stops = |id| land.blocks.is(id, BlockFlags::OPAQUE);
            // What gives it may be such a block itself: it is seen, and nothing through it.
            if cell != at && (stops(there.first) || stops(there.second)) {
                continue;
            }
            if sky.saturating_sub(gone) > best && falls(cell) {
                best = sky - gone;
            }
            next.extend(beside(cell).filter(|&cell| seen.insert(cell)));
        }
        ring = next;
    }
    best
}

fn beside(cell: BlockPos) -> impl Iterator<Item = BlockPos> {
    let ways = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    ways.into_iter().filter_map(move |(x, y, z)| {
        Some(BlockPos::new(
            cell.x.checked_add(x)?,
            cell.y.checked_add(y)?,
            cell.z.checked_add(z)?,
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{field, shipped};
    use super::*;

    #[test]
    fn the_day_comes_and_goes() {
        let at = |hour: u32| of_the_sky(hour * HOUR);
        assert_eq!((at(0), at(5), at(23)), (NIGHT, NIGHT, NIGHT));
        assert_eq!((at(8), at(12), at(17)), (15, 15, 15));
        assert!((NIGHT + 1..15).contains(&at(6)));
        assert!((NIGHT + 1..15).contains(&at(18)));
    }

    #[test]
    fn light_is_less_with_every_block_and_stops_at_a_wall() {
        let (shipped, mut world) = (shipped(), field());
        let lamp = (shipped.blocks.ids())
            .find(|&id| shipped.blocks.emission(id).red() == 15)
            .unwrap();
        let sky = ServerSky::default();
        let at = |world: &_, x| level(shipped.land(world), &sky, BlockPos::new(x, 0, 0), 0);
        assert_eq!(at(&world, 0), 0);
        world.set_block(BlockPos::new(0, 0, 0), lamp);
        assert_eq!((at(&world, 0), at(&world, 4), at(&world, 20)), (15, 11, 0));
        // Round a wall three blocks wide: two aside, and back.
        for (y, z) in (0..20).flat_map(|y| (-1..=1).map(move |z| (y, z))) {
            world.set_block(BlockPos::new(2, y, z), shipped.stone());
        }
        assert_eq!(at(&world, 4), 7);
    }

    #[test]
    fn the_sky_gives_what_the_hour_says_where_it_falls() {
        let (shipped, mut world) = (shipped(), field());
        let sky = ServerSky::default();
        let at = |world: &_, x, sky_level| {
            level(shipped.land(world), &sky, BlockPos::new(x, 0, 0), sky_level)
        };
        assert_eq!((at(&world, 0, 15), at(&world, 0, 4)), (15, 4));
        // A roof nine blocks wide.
        for (x, z) in (-4..=4).flat_map(|x| (-4..=4).map(move |z| (x, z))) {
            world.set_block(BlockPos::new(x, 3, z), shipped.stone());
        }
        assert_eq!((at(&world, 0, 15), at(&world, 4, 15)), (10, 14));
    }
}
