//! What appears in the air by itself around the camera ([`Air`]): points drawn by lot, each kept where
//! its effect says it may be, by biome, hour, weather, light, and what is under and over.

use std::collections::BTreeSet;
use std::sync::Arc;

use bevy::prelude::*;
use game_content::particles::{Appears, Effect, SkyOver};
use game_content::skies::SkyRules;
use game_sim::{Blocks, Skies, VoxelWorld};
use game_voxel::light::{Light, MAX_LIGHT_LEVEL, SKY};
use game_voxel::{BlockId, BlockPos, BlockRegistry, Face};

use super::Starts;
use super::dice::Dice;
use super::looks::Looks;
use super::pool::{Ground, Land, Place, Start, any_way};
use crate::coords::block_at;
use crate::shading::sky::DrawnSky;
use crate::skies::biomes::BiomeMaps;
use crate::skies::hour::SkyTime;
use crate::skies::weather::SkyWeather;
use crate::terrain::light::TerrainLight;

/// The most points an effect draws in a frame.
const MOST_DRAWN: usize = 64;

/// One way an effect appears, its names found in this world.
struct Somewhere {
    effect: Arc<Effect>,
    says: Appears,
    /// By their numbers in the world's sky; any when `None`.
    biomes: Option<Vec<u8>>,
    weathers: Option<Vec<u8>>,
    /// Any when `None`.
    over: Option<BTreeSet<BlockId>>,
    under: Option<BTreeSet<BlockId>>,
    in_fluid: Option<BTreeSet<BlockId>>,
}

/// All of them.
#[derive(Resource, Default)]
pub(super) struct Air {
    all: Vec<Somewhere>,
    dice: Dice,
}

/// The states of the blocks `names` in `blocks`; `None` without a name.
fn states<'a>(
    names: impl IntoIterator<Item = &'a String>,
    blocks: &BlockRegistry,
) -> Option<BTreeSet<BlockId>> {
    let mut names = names.into_iter().peekable();
    names.peek()?;
    let types: Vec<_> = names.filter_map(|name| blocks.type_of(name)).collect();
    let is_one = |id: &BlockId| {
        let of = blocks.block_type(*id);
        of.is_some_and(|of| types.contains(&of))
    };
    Some(blocks.ids().filter(is_one).collect())
}

fn found(looks: &Looks, blocks: &BlockRegistry, sky: Option<&SkyRules>) -> Vec<Somewhere> {
    // One that takes the place of another is there under both names.
    let mut effects: Vec<&Arc<Effect>> = Vec::new();
    for effect in looks.particles.effects.values() {
        if !effects.iter().any(|other| Arc::ptr_eq(other, effect)) {
            effects.push(effect);
        }
    }
    let all = effects
        .into_iter()
        .flat_map(|effect| effect.appears.iter().map(move |says| (effect, says)));
    all.map(|(effect, says)| {
        let biomes = says.biomes.iter().filter_map(|name| {
            let number = sky?.biome_number(name);
            (number != 0).then_some(number)
        });
        let weathers = says.weathers.iter().filter_map(|name| {
            let place = (sky?.weathers.iter()).position(|(weather, _)| weather == name);
            u8::try_from(place?).ok()
        });
        Somewhere {
            effect: effect.clone(),
            biomes: (!says.biomes.is_empty()).then(|| biomes.collect()),
            weathers: (!says.weathers.is_empty()).then(|| weathers.collect()),
            over: states(&says.over, blocks),
            under: states(&says.under, blocks),
            in_fluid: states(&says.in_fluid, blocks),
            says: says.clone(),
        }
    })
    .collect()
}

/// What is the same everywhere at a moment.
#[derive(Clone, Copy)]
struct Now {
    hour: Option<f32>,
    weather: Option<u8>,
    /// What the light of an open sky is worth, 0 to 1.
    day: f32,
}

impl Somewhere {
    fn now(&self, now: Now) -> bool {
        let hour =
            self.says.hours.is_none() || now.hour.is_some_and(|hour| self.says.at_hour(hour));
        hour && among(self.weathers.as_ref(), now.weather)
    }

    /// Whether it may be at `at`, and the block that is under it if it asks for one.
    fn may_be(
        &self,
        at: Vec3,
        now: Now,
        land: Land<'_>,
        light: impl Fn(BlockPos) -> Option<Light>,
        maps: &BiomeMaps,
    ) -> Option<Option<BlockId>> {
        let pos = block_at(at);
        land.world.cell(pos)?;
        if land.solid(at) {
            return None;
        }
        let fluid = (land.world.fluid(pos)).filter(|&fluid| fluid != BlockId::AIR);
        let fluid = fluid.filter(|_| land.fluid(at));
        match &self.in_fluid {
            None if fluid.is_some() => return None,
            Some(fluids) if !fluid.is_some_and(|fluid| fluids.contains(&fluid)) => return None,
            _ => {}
        }
        if self.biomes.is_some() && !among(self.biomes.as_ref(), maps.at(pos.x, pos.z)) {
            return None;
        }
        // What is not known yet is not guessed.
        let light = light(pos)?;
        let open = light[SKY] == MAX_LIGHT_LEVEL;
        let sky = match self.says.sky {
            SkyOver::Any => true,
            SkyOver::Open => open,
            SkyOver::Covered => !open,
        };
        let [red, green, blue, ..] = light.map(f32::from);
        let day = f32::from(light[SKY]) * now.day;
        let level = red.max(green).max(blue).max(day);
        let (least, most) = self.says.light;
        // Whole levels: 7 is all that is under 8.
        if !sky || level < f32::from(least) || level >= f32::from(most) + 1.0 {
            return None;
        }
        let beside = |face: Face, of: &Option<BTreeSet<BlockId>>| {
            let Some(of) = of else {
                return Some(None);
            };
            let next = face.neighbor(pos);
            let cell = land.world.cell(next)?;
            let mut parts = cell.parts().chain(land.world.fluid(next));
            parts.find(|part| of.contains(part)).map(Some)
        };
        beside(Face::PosY, &self.under)?;
        beside(Face::NegY, &self.over)
    }
}

/// Whether `one` is among `all`; everything is when it asks for none.
fn among(all: Option<&Vec<u8>>, one: Option<u8>) -> bool {
    all.is_none_or(|all| one.is_some_and(|one| all.contains(&one)))
}

pub(super) fn appear(
    (time, blocks, world, looks): (
        Res<'_, Time>,
        Res<'_, Blocks>,
        Res<'_, VoxelWorld>,
        Res<'_, Looks>,
    ),
    skies: Option<Res<'_, Skies>>,
    (hours, weather, maps, light, sky): (
        Option<Res<'_, SkyTime>>,
        Option<Res<'_, SkyWeather>>,
        Option<Res<'_, BiomeMaps>>,
        Option<Res<'_, TerrainLight>>,
        Option<Res<'_, DrawnSky>>,
    ),
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut air: ResMut<'_, Air>,
    mut starts: ResMut<'_, Starts>,
) {
    let of_world = skies.as_ref().is_some_and(DetectChanges::is_changed);
    if looks.is_changed() || blocks.is_changed() || of_world {
        let rules = skies.as_ref().and_then(|skies| skies.world());
        air.all = found(&looks, &blocks.0, rules.map(|(_, rules)| rules));
    }
    let (Some(eye), Some(maps)) = (cameras.iter().next(), maps) else {
        return;
    };
    if air.all.is_empty() {
        return;
    }
    let eye = eye.translation();
    let moment = hours.and_then(|hours| hours.moment());
    let passing = weather.zip(moment);
    let now = Now {
        hour: moment.map(|moment| moment.hour),
        weather: passing
            .and_then(|(weather, moment)| weather.at(&moment))
            .map(|passing| passing.present),
        day: sky.map_or(1.0, |sky| sky.0.level.clamp(0.0, 1.0)),
    };
    let land = Land {
        world: &world,
        blocks: &blocks.0,
        light: light.as_deref(),
    };
    let seconds = time.delta_secs().min(0.1);
    let Air { all, dice } = &mut *air;
    for one in all.iter().filter(|one| one.now(now)) {
        for _ in 0..dice.whole(one.says.per_s * seconds).min(MOST_DRAWN) {
            let at = eye + any_way(dice) * one.says.within * dice.share().cbrt();
            let light = |pos| land.light?.light(pos);
            if let Some(block) = one.may_be(at, now, land, light, &maps) {
                starts.push(Start::new(&one.effect, Place::point(at), block));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use game_voxel::ChunkStorage;

    use super::*;
    use crate::particles::tests::{BLOCK, FLUID, plain, registry};

    fn somewhere() -> Somewhere {
        Somewhere {
            effect: plain(),
            says: Appears {
                per_s: 1.0,
                within: 8.0,
                biomes: Vec::new(),
                weathers: Vec::new(),
                hours: None,
                sky: SkyOver::Any,
                light: (0, 15),
                over: Vec::new(),
                under: Vec::new(),
                in_fluid: None,
            },
            biomes: None,
            weathers: None,
            over: None,
            under: None,
            in_fluid: None,
        }
    }

    const NOON: Now = Now {
        hour: Some(12.0),
        weather: Some(1),
        day: 1.0,
    };

    #[test]
    fn only_at_its_hours_and_in_its_weathers() {
        let mut one = somewhere();
        assert!(one.now(Now {
            hour: None,
            weather: None,
            ..NOON
        }));
        one.says.hours = Some((20.0, 5.0));
        assert!(!one.now(NOON));
        let night = Now {
            hour: Some(23.0),
            ..NOON
        };
        assert!(one.now(night));
        one.weathers = Some(vec![2]);
        assert!(!one.now(night));
        // It names weathers this world has not: never.
        one.weathers = Some(Vec::new());
        assert!(!one.now(night));
    }

    /// Under an open sky everywhere.
    fn lit(_: BlockPos) -> Option<Light> {
        Some([0, 0, 0, MAX_LIGHT_LEVEL])
    }

    #[test]
    fn where_the_blocks_and_the_light_let_it() {
        let ground = BlockPos::new(4, 4, 4);
        let mut world = VoxelWorld::default();
        world.insert_chunk(ground.chunk(), ChunkStorage::Uniform(BlockId::AIR));
        world.set_block(ground, BLOCK);
        let blocks = registry();
        let land = Land {
            world: &world,
            blocks: &blocks,
            light: None,
        };
        let maps = BiomeMaps::default();
        let on_it = Vec3::new(4.5, 5.5, 4.5);
        let one = somewhere();
        assert_eq!(one.may_be(on_it, NOON, land, lit, &maps), Some(None));
        assert_eq!(
            one.may_be(on_it - Vec3::Y, NOON, land, lit, &maps),
            None,
            "in a block"
        );
        assert_eq!(
            one.may_be(on_it + Vec3::Y * 99.0, NOON, land, lit, &maps),
            None,
            "not known"
        );
        let over = Somewhere {
            over: Some(BTreeSet::from([BLOCK])),
            ..somewhere()
        };
        assert_eq!(
            over.may_be(on_it, NOON, land, lit, &maps),
            Some(Some(BLOCK))
        );
        assert_eq!(over.may_be(on_it + Vec3::Y, NOON, land, lit, &maps), None);

        let mut dark = somewhere();
        dark.says.light = (0, 7);
        assert_eq!(dark.may_be(on_it, NOON, land, lit, &maps), None);
        let night = Now { day: 0.2, ..NOON };
        assert!(dark.may_be(on_it, night, land, lit, &maps).is_some());
        dark.says.sky = SkyOver::Covered;
        assert_eq!(dark.may_be(on_it, night, land, lit, &maps), None);

        // A biome not told is none of those asked for.
        let biome = Somewhere {
            biomes: Some(vec![1]),
            ..somewhere()
        };
        assert_eq!(biome.may_be(on_it, NOON, land, lit, &maps), None);
    }

    #[test]
    fn in_a_fluid_when_it_says_so_alone() {
        let pos = BlockPos::new(4, 4, 4);
        let mut world = VoxelWorld::default();
        world.insert_chunk(pos.chunk(), ChunkStorage::Uniform(BlockId::AIR));
        world.set_fluid(pos, FLUID);
        let blocks = registry();
        let land = Land {
            world: &world,
            blocks: &blocks,
            light: None,
        };
        let maps = BiomeMaps::default();
        let (inside, over) = (Vec3::new(4.5, 4.3, 4.5), Vec3::new(4.5, 5.3, 4.5));
        let wet = Somewhere {
            in_fluid: Some(BTreeSet::from([FLUID])),
            ..somewhere()
        };
        assert!(wet.may_be(inside, NOON, land, lit, &maps).is_some());
        assert!(wet.may_be(over, NOON, land, lit, &maps).is_none());
        assert!(somewhere().may_be(inside, NOON, land, lit, &maps).is_none());
        assert!(somewhere().may_be(over, NOON, land, lit, &maps).is_some());
    }
}
