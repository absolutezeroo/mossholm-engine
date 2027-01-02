//! What is over and around the creatures at a tick: the hour, the weather and the sky, the light that reaches them, and what
//! lies on the ground.

use std::collections::BTreeMap;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use game_content::skies::Daylight;
use game_persistence::RealmId;
use game_sim::{Skies, TICK_HZ, VoxelWorld};
use game_voxel::light::MAX_LIGHT_LEVEL;
use game_voxel::{BlockFlags, BlockPos, BlockRegistry};

use super::light::{WorldDaylight, level, of_the_sky};
use super::{Land, hour};
use crate::lying::Lying;
use crate::realm::Realms;
use crate::skies::{RealmSky, Stretch, WorldDay, WorldWeather};
use crate::world::{ServerSky, WorldClock};

/// How long the light worked out at a place holds, in ticks.
const LIT_FOR: u64 = 2 * TICK_HZ as u64;
/// How many cells on each side of a place share its light, as a shift: 4.
const SHARED: u32 = 2;
/// How many times a tick it is worked out from the blocks around, all realms together.
pub(super) const LOOKED_FOR: u8 = 2;
/// Past so many places, those that hold no more are let go.
const MOST_PLACES: usize = 512;

#[derive(Clone, Copy, Debug)]
pub(crate) struct Over<'a> {
    /// In the units of [`game_sim::HOUR`], under a day.
    pub hour: u32,
    /// How much light falls from the open sky by the hour.
    pub daylight: Daylight,
    /// The name of the weather, where there is one.
    pub weather: Option<&'a str>,
    /// `None`: open everywhere.
    pub sky: Option<&'a ServerSky>,
    /// Whether what one leaves would be saved now: no deed that leaves something begins otherwise.
    pub keeps: bool,
    /// The stacks that lie in the world, for those that eat some; `None`: nothing does.
    pub lying: Option<&'a Lying>,
}

impl Over<'static> {
    /// An open sky at `hour`, without any weather.
    pub(crate) const fn at(hour: u32) -> Self {
        Self {
            hour,
            daylight: Daylight::DEFAULT,
            weather: None,
            sky: None,
            keeps: true,
            lying: None,
        }
    }

    /// The same under another light of the sky.
    pub(crate) const fn under(daylight: Daylight, hour: u32) -> Self {
        Self {
            daylight,
            ..Self::at(hour)
        }
    }
}

impl Over<'_> {
    /// Whether nothing is over the cell `at`.
    pub(super) fn falls_to(
        &self,
        (world, blocks): (&VoxelWorld, &BlockRegistry),
        at: BlockPos,
    ) -> bool {
        (self.sky).is_none_or(|sky| sky.falls_to(world, blocks, at))
    }

    /// The light at `at`, from 0 to 15, worked out from the blocks around.
    pub(super) fn light(&self, land: Land<'_>, at: BlockPos) -> u8 {
        let falls = of_the_sky(self.daylight, self.hour);
        (self.sky).map_or(falls, |sky| level(land, sky, at, falls))
    }
}

/// The light at the places where it was asked for lately: a crowd in the dark asks it of the same ones.
#[derive(Clone, PartialEq, Debug, Default)]
pub(super) struct Lights {
    /// By the place, its cells shared: the tick it was worked out, and how much.
    places: BTreeMap<(i32, i32, i32), (u64, u8)>,
    /// How many more may be worked out in the tick ([`TickShare`](super::TickShare)).
    pub left: u8,
}

impl Lights {
    /// The light at `at` at the tick `now`: as it is, or was a moment ago nearby.
    pub fn at(&mut self, land: Land<'_>, over: Over<'_>, at: BlockPos, now: u64) -> u8 {
        let sky = of_the_sky(over.daylight, over.hour);
        let open = over.falls_to((land.world, land.blocks), at);
        if open && sky >= MAX_LIGHT_LEVEL {
            return sky;
        }
        let place = (at.x >> SHARED, at.y >> SHARED, at.z >> SHARED);
        let known = self.places.get(&place).copied();
        if let Some((when, light)) = known
            && now < when + LIT_FOR
        {
            return light;
        }
        let Some(left) = self.left.checked_sub(1) else {
            // Its turn comes.
            let falls = if open { sky } else { 0 };
            return known.map_or(falls, |(_, light)| light);
        };
        self.left = left;
        if self.places.len() >= MOST_PLACES {
            self.places.retain(|_, (when, _)| now < *when + LIT_FOR);
        }
        let light = over.light(land, at);
        self.places.insert(place, (now, light));
        light
    }
}

/// What is over the land of a realm.
type Skyward = (
    Option<&'static WorldDay>,
    Option<Ref<'static, WorldWeather>>,
    Option<&'static ServerSky>,
    Option<&'static RealmSky>,
);

/// Reads what is over the creatures of each realm.
#[derive(SystemParam)]
pub(crate) struct Above<'w, 's> {
    realms: Realms<'w, 's, Skyward>,
    clock: Option<Res<'w, WorldClock>>,
    skies: Option<Res<'w, Skies>>,
    daylight: Option<Res<'w, WorldDaylight>>,
    /// The weather of each as it was last worked out: it is drawn from numbers, at some cost.
    stretches: Local<'s, BTreeMap<RealmId, Stretch>>,
}

impl Above<'_, '_> {
    /// What is over `realm`: an open sky at noon over one that is not open.
    pub(crate) fn over(&mut self, realm: RealmId) -> Over<'_> {
        self.look(realm);
        let (day, _, sky, own) = self.realms.get(realm).unwrap_or_default();
        let own = own.copied().unwrap_or_default();
        let rules = (self.skies.as_deref()).and_then(|skies| own.rules(skies));
        let stretch = self.stretches.get(&realm);
        let weather = rules.zip(stretch).and_then(|((_, rules), stretch)| {
            let (name, _) = rules.weathers.get(usize::from(stretch.weather))?;
            Some(name.as_str())
        });
        Over {
            hour: hour(day, self.clock.as_deref()),
            daylight: self.daylight.as_deref().copied().unwrap_or_default().0,
            weather,
            sky,
            // Lent to the ticks alone: what a player does there changes both.
            keeps: true,
            lying: None,
        }
    }

    /// The light that creatures go by for one that would stand on the block at `pos` of `realm`, whose `land` it is, and its cell: the one over
    /// `pos`, or `pos` itself where nothing solid is. `None`: not loaded, or a world that knows no sky.
    pub(crate) fn light_on(
        &mut self,
        realm: RealmId,
        land: Land<'_>,
        pos: BlockPos,
    ) -> Option<(BlockPos, u8)> {
        let over = self.over(realm);
        over.sky?;
        let here = land.world.cell(pos)?;
        let is_solid = |id| land.blocks.is(id, BlockFlags::SOLID);
        let y = if is_solid(here.first) || is_solid(here.second) {
            pos.y.checked_add(1)?
        } else {
            pos.y
        };
        let at = BlockPos::new(pos.x, y, pos.z);
        land.world.cell(at)?;
        Some((at, over.light(land, at)))
    }

    /// Works the weather of `realm` out again once it may be another.
    fn look(&mut self, realm: RealmId) {
        self.realms.forget_closed(&mut self.stretches);
        let (_, weather, _, own) = self.realms.get(realm).unwrap_or_default();
        let own = own.copied().unwrap_or_default();
        let (Some(clock), Some(weather), Some(skies)) = (&self.clock, weather, &self.skies) else {
            self.stretches.remove(&realm);
            return;
        };
        let now = clock.ticks();
        let holds = |stretch: &Stretch| {
            stretch.from <= now && stretch.until.is_none_or(|until| now < until)
        };
        if self.stretches.get(&realm).is_some_and(holds)
            && !weather.is_changed()
            && !skies.is_changed()
        {
            return;
        }
        match (own.rules(skies)).and_then(|(_, rules)| weather.at(rules, now)) {
            Some(stretch) => self.stretches.insert(realm, stretch),
            None => self.stretches.remove(&realm),
        };
    }
}

#[cfg(test)]
mod tests {
    use game_sim::HOUR;

    use super::super::tests::{field, shipped};
    use super::*;
    use game_persistence::RealmId;

    /// On a block, where one would stand; in the air, there. The sky's part follows the hour.
    #[test]
    fn the_light_on_a_block_is_the_one_over_it() {
        use bevy::ecs::system::RunSystemOnce;

        use crate::realm::{Main, MainState as _, RealmBlocks};

        let (shipped, mut world) = (shipped(), field());
        let lamp = (shipped.blocks.ids())
            .find(|&id| shipped.blocks.emission(id).red() == 15)
            .unwrap();
        // A roof wide enough for a dark place under it, and a lamp there.
        for (x, z) in (-20..=20).flat_map(|x| (-20..=20).map(move |z| (x, z))) {
            world.set_block(BlockPos::new(x, 3, z), shipped.stone());
        }
        world.set_block(BlockPos::new(0, 0, 0), shipped.stone());
        world.set_block(BlockPos::new(3, 1, 0), lamp);
        let mut app = App::new();
        app.insert_main(RealmBlocks(world));
        let ask = |app: &mut App, pos: BlockPos| {
            let shipped = super::super::tests::shipped();
            let said = app.world_mut().run_system_once(
                move |mut above: Above<'_, '_>, world: Main<'_, '_, RealmBlocks>| {
                    above.light_on(RealmId::MAIN, shipped.land(&world), pos)
                },
            );
            said.unwrap()
        };
        let (block, over) = (BlockPos::new(0, 0, 0), BlockPos::new(0, 1, 0));
        assert_eq!(ask(&mut app, block), None, "a world that knows no sky");
        app.init_main::<ServerSky>();
        assert_eq!(ask(&mut app, block), Some((over, 12)));
        assert_eq!(ask(&mut app, over), Some((over, 12)));
        assert_eq!(ask(&mut app, BlockPos::new(0, 9999, 0)), None);
    }

    #[test]
    fn light_is_worked_out_a_few_times_a_tick_and_kept_a_moment() {
        let (shipped, mut world) = (shipped(), field());
        // A roof wide enough for a dark place under it.
        for (x, z) in (-20..=20).flat_map(|x| (-20..=20).map(move |z| (x, z))) {
            world.set_block(BlockPos::new(x, 3, z), shipped.stone());
        }
        let sky = ServerSky::default();
        let over = Over {
            sky: Some(&sky),
            ..Over::at(12 * HOUR)
        };
        let mut lights = Lights::default();
        let mut last = 0;
        let mut at = |world: &_, x, now| {
            if std::mem::replace(&mut last, now) != now {
                lights.left = LOOKED_FOR;
            }
            lights.at(shipped.land(world), over, BlockPos::new(x, 0, 0), now)
        };
        assert_eq!((at(&world, 40, 1), at(&world, 0, 1)), (15, 0));
        let lamp = (shipped.blocks.ids())
            .find(|&id| shipped.blocks.emission(id).red() == 15)
            .unwrap();
        world.set_block(BlockPos::new(1, 0, 1), lamp);
        assert_eq!(at(&world, 0, 2), 0, "as it was");
        // The second of this tick, then no more: dark until its turn comes.
        assert!(at(&world, 8, 1 + LIT_FOR) > 0);
        assert!(at(&world, 0, 1 + LIT_FOR) > 0);
        assert_eq!(at(&world, -8, 1 + LIT_FOR), 0);
        assert!(at(&world, -8, 2 + LIT_FOR) > 0);
    }
}
