//! How much light there is at a place, for what creatures ask of it: what blocks give and what falls from the sky,
//! each a level less with every block it goes. The clients work out the light they draw themselves; this one is
//! asked of a few places at a time, and looks no farther than light goes.

use std::collections::{BTreeMap, BTreeSet};

use bevy::prelude::Resource;
use game_content::skies::Daylight;
use game_sim::HOURS_PER_THOUSANDTH;
use game_voxel::light::MAX_LIGHT_LEVEL;
use game_voxel::{BlockFlags, BlockPos, Cell};

use super::Land;
use crate::world::ServerSky;

/// The light that falls from the open sky of the world, by the hour, as its sky says.
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct WorldDaylight(pub Daylight);

/// What falls from the open sky at `hour` (in the units of [`game_sim::HOUR`]) by `daylight`, from 0 to 15.
pub(super) fn of_the_sky(daylight: Daylight, hour: u32) -> u8 {
    let Daylight { night, dawn, dusk } = daylight;
    let more = MAX_LIGHT_LEVEL.saturating_sub(night);
    let part = |(from, to): (u16, u16)| {
        let [from, to] = [from, to].map(|hour| u32::from(hour) * HOURS_PER_THOUSANDTH);
        // The file was checked: it takes some time.
        let whole = to.saturating_sub(from).max(1);
        let into = hour.saturating_sub(from).min(whole);
        u8::try_from(u64::from(more) * u64::from(into) / u64::from(whole)).unwrap_or(0)
    };
    (night + part(dawn)).saturating_sub(part(dusk))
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
    use game_sim::HOUR;

    use super::super::tests::{field, shipped};
    use super::*;

    #[test]
    fn the_day_comes_and_goes() {
        let at = |hour: u32| of_the_sky(Daylight::DEFAULT, hour * HOUR);
        assert_eq!((at(0), at(5), at(23)), (4, 4, 4));
        assert_eq!((at(8), at(12), at(17)), (15, 15, 15));
        // Eleven more in two hours and a half.
        assert_eq!((at(6), at(7), at(18), at(19)), (8, 12, 11, 7));
    }

    #[test]
    fn the_light_follows_the_file_of_the_sky() {
        let daylight = Daylight {
            night: 9,
            dawn: (2_000, 4_000),
            dusk: (20_000, 23_000),
        };
        let at = |hour: u32| of_the_sky(daylight, hour * HOUR);
        assert_eq!([0, 2, 3, 4, 19].map(at), [9, 9, 12, 15, 15]);
        assert_eq!([20, 21, 22, 23].map(at), [15, 13, 11, 9]);
        // As dark, or as light, as may be.
        let night = |night| of_the_sky(Daylight { night, ..daylight }, 0);
        assert_eq!((night(0), night(15)), (0, 15));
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
