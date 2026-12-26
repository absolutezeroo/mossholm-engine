//! The sounds of the place one is in: the air around the ear is followed on a background thread
//! ([`Surroundings`]), and each ambience of the packs is there as much as all it asks for holds
//! ([`Ambiences`]): the biomes, the weather, the hour, how open, how large and how deep the place is, and
//! what blocks are around.

use std::collections::BTreeSet;
use std::f32::consts::TAU;
use std::sync::Arc;

use bevy::ecs::system::SystemParam;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use bevy::tasks::futures::check_ready;
use bevy::tasks::{AsyncComputeTaskPool, Task};
use game_content::particles::Kinds;
use game_content::skies::{Precipitation, SkyRules};
use game_content::sounds::{Ambience, Band, FallsAs, Sound, Sounds};
use game_sim::{Blocks, Skies, VoxelWorld};
use game_voxel::light::SKY;
use game_voxel::{BlockId, BlockPos, BlockRegistry};

use super::acoustics::Walls;
use super::acoustics::room::{Held, Room};
use super::looks::Looks;
use super::voices::{GoesOn, Play, Plays};
use crate::coords::block_at;
use crate::particles::Dice;
use crate::particles::pool::{Ground, Land};
use crate::skies::biomes::{BiomeMaps, BiomeShares};
use crate::skies::cover::{Covers, SkyAbove};
use crate::skies::falling::precipitation;
use crate::skies::hour::SkyTime;
use crate::skies::now::amounts;
use crate::skies::weather::WeatherShares;
use crate::terrain::light::TerrainLight;

/// How often the air around the ear is followed again, in seconds: at most, however fast it goes.
const AGAIN_S: f32 = 0.25;
/// Under it an ambience is not there.
const LEAST: f32 = 0.01;
/// The room that is said of a place before the first look.
const DEEP: f32 = 512.0;

/// What is around the ear.
#[derive(Resource, Default)]
pub(crate) struct Surroundings {
    /// What each block does to a sound.
    pub walls: Arc<Walls>,
    pub room: Room,
    /// The fluid the ear is in.
    pub fluid: Option<BlockId>,
    /// The air was followed once in this world.
    known: bool,
    filling: Option<Task<Room>>,
    since_s: f32,
}

pub(super) fn follow_room(
    time: Res<'_, Time>,
    (world, blocks, looks): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Looks>),
    light: Option<Res<'_, TerrainLight>>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    mut around: ResMut<'_, Surroundings>,
) {
    if blocks.is_changed() || looks.is_changed() || around.is_added() {
        around.walls = Arc::new(Walls::new(&blocks.0, &looks.0));
    }
    let Some(eye) = cameras.iter().next().map(GlobalTransform::translation) else {
        return;
    };
    let ear = block_at(eye);
    let land = Land {
        world: &world,
        blocks: &blocks.0,
        light: None,
    };
    around.fluid = land.fluid(eye).then(|| world.fluid(ear)).flatten();
    around.since_s += time.delta_secs();
    if let Some(room) = around.filling.as_mut().and_then(check_ready) {
        around.filling = None;
        around.room = room;
        around.known = true;
    }
    if around.filling.is_none() && (around.since_s >= AGAIN_S || !around.known) {
        around.since_s = 0.0;
        // The chunks are shared, not copied.
        let held = Held::around(ear, &world, light.as_deref());
        let walls = Arc::clone(&around.walls);
        around.filling =
            Some(AsyncComputeTaskPool::get().spawn(async move { Room::fill(ear, &held, &walls) }));
    }
}

/// An ambience, its names found in this world.
struct Known {
    name: String,
    says: Arc<Ambience>,
    sound: Arc<Sound>,
    /// By their numbers in the world's sky; any when `None`.
    biomes: Option<Vec<u8>>,
    not_biomes: Vec<u8>,
    weathers: Option<Vec<u8>>,
    near: Vec<Arc<BTreeSet<BlockId>>>,
    fluid: Option<Arc<BTreeSet<BlockId>>>,
    /// How much it is there, eased.
    there: f32,
    /// Until the next one, in seconds, of one that is now and then.
    next_s: Option<f32>,
}

/// The ambiences of the packs.
#[derive(Resource, Default)]
pub(super) struct Ambiences {
    all: Vec<Known>,
    covers: Covers,
    dice: Dice,
}

/// What the place is like now.
#[derive(Debug)]
struct Here<'a> {
    /// Each biome around and each weather that passes, and its share.
    biomes: Vec<(u8, f32)>,
    weathers: Vec<(u8, f32)>,
    /// How much falls here, warm and cold.
    falls: (f32, f32),
    hour: Option<f32>,
    open: f32,
    room: f32,
    height: f32,
    under: f32,
    sky_light: f32,
    around: &'a HashMap<BlockId, u32>,
    fluid: Option<BlockId>,
}

fn found(sounds: &Sounds, blocks: &BlockRegistry, sky: Option<&SkyRules>) -> Vec<Known> {
    let mut kinds = Kinds::new(blocks);
    let biome = |name: &String| {
        let number = sky?.biome_number(name);
        (number != 0).then_some(number)
    };
    let weather = |name: &String| {
        let place = (sky?.weathers.iter()).position(|(weather, _)| weather == name);
        u8::try_from(place?).ok()
    };
    (sounds.ambiences.iter())
        .filter_map(|(name, says)| {
            Some(Known {
                name: name.clone(),
                sound: Arc::clone(sounds.sounds.get(&says.sound)?),
                biomes: (!says.biomes.is_empty())
                    .then(|| says.biomes.iter().filter_map(biome).collect()),
                not_biomes: says.not_biomes.iter().filter_map(biome).collect(),
                weathers: (!says.weathers.is_empty())
                    .then(|| says.weathers.iter().filter_map(weather).collect()),
                near: (says.near.iter()).map(|near| kinds.of(&near.of)).collect(),
                fluid: (says.in_fluid.as_ref()).map(|fluid| kinds.of(std::slice::from_ref(fluid))),
                says: Arc::clone(says),
                there: 0.0,
                next_s: None,
            })
        })
        .collect()
}

/// The share of `held` that `of` names.
fn share_of(held: &[(u8, f32)], of: &[u8]) -> f32 {
    let named = held.iter().filter(|(number, _)| of.contains(number));
    named.map(|(_, share)| share).sum::<f32>().clamp(0.0, 1.0)
}

impl Known {
    /// How much it is there, 0 to 1: all it asks for, one after the other.
    fn share(&self, here: &Here<'_>) -> f32 {
        let says = &self.says;
        let in_fluid = match (&self.fluid, here.fluid) {
            (None, None) => true,
            (Some(fluids), Some(fluid)) => fluids.contains(&fluid),
            _ => false,
        };
        if !in_fluid {
            return 0.0;
        }
        let mut share = 1.0;
        if let Some(biomes) = &self.biomes {
            share *= share_of(&here.biomes, biomes);
        }
        share *= 1.0 - share_of(&here.biomes, &self.not_biomes);
        if let Some(weathers) = &self.weathers {
            share *= share_of(&here.weathers, weathers);
        }
        share *= match says.falls {
            None => 1.0,
            Some(FallsAs::Warm) => here.falls.0,
            Some(FallsAs::Cold) => here.falls.1,
        };
        if says.hours.is_some() {
            // A world without an hour has none of its hours.
            share *= here.hour.map_or(0.0, |hour| says.at_hour(hour));
        }
        let spans = [
            (says.open, here.open),
            (says.room, here.room),
            (says.height, here.height),
            (says.under, here.under),
            (says.sky_light, here.sky_light),
        ];
        for (span, value) in spans {
            share *= span.map_or(1.0, |span: Band| span.share(value));
        }
        for (near, of) in says.near.iter().zip(&self.near) {
            let count = here.around.iter().filter(|(block, _)| of.contains(*block));
            share *= near.share(count.map(|(_, &count)| count as f32).sum());
        }
        share.clamp(0.0, 1.0)
    }
}

impl Ambiences {
    /// Goes toward what is `here`, `seconds` later, and says what is heard. `somewhere`: a place the air
    /// goes to, so far away.
    fn follow(&mut self, here: &Here<'_>, seconds: f32, ear: Vec3, room: &Room, plays: &mut Plays) {
        for one in &mut self.all {
            let share = one.share(here);
            let most = seconds / one.says.fade_s.max(0.05);
            one.there = share.clamp(one.there - most, one.there + most);
        }
        let quiet = |but: usize| {
            let others = self.all.iter().enumerate().filter(|(at, _)| *at != but);
            others.fold(1.0, |left, (_, one)| {
                left * (1.0 - (one.says.quiets * one.there).clamp(0.0, 1.0))
            })
        };
        let left: Vec<f32> = (0..self.all.len()).map(quiet).collect();
        for (one, left) in self.all.iter_mut().zip(left) {
            if one.there < LEAST {
                one.next_s = None;
                continue;
            }
            let Some(when) = one.says.now_and_then else {
                let told = GoesOn {
                    sound: Arc::clone(&one.sound),
                    at: None,
                    loud: one.says.volume * one.there * left,
                    under: one.fluid.is_some(),
                };
                plays.goes_on(format!("ambience {}", one.name), told);
                continue;
            };
            let dice = &mut self.dice;
            // The first of a place does not wait for as long as the next ones.
            let next = one
                .next_s
                .get_or_insert_with(|| when.every_s.at(dice.share()) * dice.share());
            // Rarer where it is there less.
            *next -= seconds * one.there;
            if *next > 0.0 {
                continue;
            }
            *next = when.every_s.at(dice.share());
            let (low, high) = (when.around.least, when.around.most);
            let at = (room.any(low, high, dice)).or_else(|| {
                // Farther than the air is followed: over open land, any way will do.
                (here.open > 0.2).then(|| {
                    let turn = dice.share() * TAU;
                    let far = when.around.at(dice.share());
                    ear + Vec3::new(turn.cos(), dice.share() * 0.35, turn.sin()) * far
                })
            });
            if let Some(at) = at {
                plays.push(Play::at(&one.sound, at).loud(one.says.volume * one.there * left));
            }
        }
    }
}

/// What the sky says of the place.
#[derive(SystemParam)]
pub(super) struct Above<'w> {
    skies: Option<Res<'w, Skies>>,
    biomes: Option<Res<'w, BiomeShares>>,
    maps: Option<Res<'w, BiomeMaps>>,
    weathers: Option<Res<'w, WeatherShares>>,
    time: Option<Res<'w, SkyTime>>,
    above: Option<Res<'w, SkyAbove>>,
    light: Option<Res<'w, TerrainLight>>,
}

impl Above<'_> {
    fn rules(&self) -> Option<&SkyRules> {
        self.skies.as_deref()?.world().map(|(_, rules)| rules)
    }

    /// How much falls at `ear`, warm and cold.
    fn falls(&self, ear: BlockPos) -> (f32, f32) {
        let (Some(rules), Some(weathers), Some(maps)) = (self.rules(), &self.weathers, &self.maps)
        else {
            return (0.0, 0.0);
        };
        let amounts = amounts(weathers, rules);
        let all: f32 = amounts
            .iter()
            .map(|(_, amount)| amount)
            .sum::<f32>()
            .min(1.0);
        match precipitation(rules, maps, ear.x, ear.z, ear.y as f32) {
            Precipitation::Warm => (all, 0.0),
            Precipitation::Cold => (0.0, all),
            Precipitation::Nothing => (0.0, 0.0),
        }
    }
}

pub(super) fn sound(
    time: Res<'_, Time>,
    (world, blocks, looks): (Res<'_, VoxelWorld>, Res<'_, Blocks>, Res<'_, Looks>),
    sky: Above<'_>,
    around: Res<'_, Surroundings>,
    cameras: Query<'_, '_, &GlobalTransform, With<Camera3d>>,
    (mut ambiences, mut plays): (ResMut<'_, Ambiences>, ResMut<'_, Plays>),
) {
    let news = sky.skies.as_ref().is_some_and(DetectChanges::is_changed);
    if blocks.is_changed() || looks.is_changed() || news || ambiences.is_added() {
        let there: HashMap<String, f32> = (ambiences.all.drain(..))
            .map(|one| (one.name, one.there))
            .collect();
        ambiences.all = found(&looks.0, &blocks.0, sky.rules());
        // Files read again do not have what is heard begin again.
        for one in &mut ambiences.all {
            one.there = there.get(&one.name).copied().unwrap_or(0.0);
        }
    }
    let eye = cameras.iter().next().map(GlobalTransform::translation);
    // Nothing is guessed before the place is known.
    let Some(eye) = eye.filter(|_| around.known) else {
        return;
    };
    let ear = block_at(eye);
    if let Some(above) = &sky.above {
        (ambiences.covers).follow(ear, 0, &world, above, &blocks.0);
    }
    let cover = ambiences.covers.at(ear.x, ear.z);
    let here = Here {
        biomes: (sky.biomes.as_ref()).map_or_else(Vec::new, |shares| shares.iter().collect()),
        weathers: (sky.weathers.as_ref()).map_or_else(Vec::new, |shares| {
            let each = shares.iter();
            each.map(|(weather, parts)| (weather, parts.sky)).collect()
        }),
        falls: sky.falls(ear),
        hour: (sky.time.as_ref())
            .and_then(|time| time.moment())
            .map(|moment| moment.hour),
        open: around.room.open,
        room: around.room.size,
        height: eye.y,
        under: cover.map_or(0.0, |cover| (cover - eye.y).clamp(0.0, DEEP)),
        sky_light: (sky.light.as_ref())
            .and_then(|light| light.light(ear))
            .map_or(0.0, |light| f32::from(light[SKY])),
        around: &around.room.around,
        fluid: around.fluid,
    };
    ambiences.follow(&here, time.delta_secs(), eye, &around.room, &mut plays);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::particles::tests::{BLOCK, FLUID, registry};
    use crate::sounds::tests::{Said, load};

    fn ambiences(files: &[(&str, &str)]) -> Ambiences {
        let sounds = load(&Said {
            sounds: &[("hum", r#"(files: ["hum"])"#)],
            ambiences: files,
            ..Said::default()
        });
        Ambiences {
            all: found(&sounds, &registry(), None),
            ..default()
        }
    }

    fn here(around: &HashMap<BlockId, u32>) -> Here<'_> {
        Here {
            biomes: Vec::new(),
            weathers: Vec::new(),
            falls: (0.0, 0.0),
            hour: Some(12.0),
            open: 0.0,
            room: 0.4,
            height: 0.0,
            under: 0.0,
            sky_light: 0.0,
            around,
            fluid: None,
        }
    }

    /// How loud each that goes on is after `seconds`, by name.
    fn after(all: &mut Ambiences, here: &Here<'_>, seconds: f32) -> Vec<(String, f32)> {
        let mut last = Plays::default();
        for _ in 0..(seconds * 20.0) as usize {
            last = Plays::default();
            all.follow(here, 0.05, Vec3::ZERO, &Room::default(), &mut last);
        }
        (last.going_on().iter())
            .map(|(name, one)| (name.clone(), one.loud))
            .collect()
    }

    #[test]
    fn it_is_there_as_much_as_all_it_asks_for() {
        let text = r#"(sound: "hum", fade_s: 1, under: (least: 10, fade: 10),
            near: [(of: ["t:block"], whole: 100)])"#;
        let mut all = ambiences(&[("deep", text)]);
        let stones = HashMap::from_iter([(BLOCK, 50)]);
        let shallow = here(&stones);
        assert!(after(&mut all, &shallow, 3.0).is_empty());
        let deep = Here {
            under: 30.0,
            ..here(&stones)
        };
        // It comes little by little.
        assert!((after(&mut all, &deep, 0.25)[0].1 - 0.25).abs() < 0.03);
        assert!((after(&mut all, &deep, 3.0)[0].1 - 0.5).abs() < 0.01);
        // Under a fluid, only what is of it.
        let wet = Here {
            fluid: Some(FLUID),
            under: 30.0,
            ..here(&stones)
        };
        assert!(after(&mut all, &wet, 3.0).is_empty());
    }

    #[test]
    fn one_quiets_the_others() {
        let mut all = ambiences(&[
            ("a", r#"(sound: "hum", fade_s: 0.05, quiets: 0.75)"#),
            ("b", r#"(sound: "hum", fade_s: 0.05)"#),
        ]);
        let none = HashMap::default();
        let heard = after(&mut all, &here(&none), 1.0);
        assert_eq!(heard[0], ("ambience t:a".to_owned(), 1.0));
        assert_eq!(heard[1], ("ambience t:b".to_owned(), 0.25));
    }

    #[test]
    fn now_and_then_somewhere_around() {
        let text = r#"(sound: "hum", every_s: (2, 4), around: (20, 30), fade_s: 0.05)"#;
        let mut all = ambiences(&[("call", text)]);
        let none = HashMap::default();
        let count = |all: &mut Ambiences, here: &Here<'_>| {
            let mut plays = Plays::default();
            for _ in 0..3000 {
                all.follow(here, 0.1, Vec3::ZERO, &Room::default(), &mut plays);
            }
            assert!(plays.going_on().is_empty());
            plays.started().count()
        };
        let open = Here {
            open: 1.0,
            ..here(&none)
        };
        let heard = count(&mut all, &open);
        assert!((80..125).contains(&heard), "{heard} for 100");
        // Shut in, nothing calls from beyond the walls.
        assert_eq!(count(&mut all, &here(&none)), 0);
    }

    /// Each of the shipped ones asks for something a place can have, and its sound is there.
    #[test]
    fn the_shipped_ones_are_found() {
        let folder = crate::content::default_content_dir();
        let looks = crate::content::load_sound_looks(&folder, None).unwrap();
        let known = found(&looks.sounds, &registry(), None);
        assert_eq!(known.len(), looks.sounds.ambiences.len());
        assert!(known.len() >= 15, "{}", known.len());
    }
}
