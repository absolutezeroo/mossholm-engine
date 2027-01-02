//! Where creatures come from (`world/spawns/` of the packs, ADR 0096).
//!
//! **With the land**: a piece of 64 blocks by 64 is given its creatures once and for all, when it is first
//! loaded around a player, in a world made before the pack too. Which ones is drawn from the world's seed, the realm, the
//! file and the piece: the same world has the same. That a piece was given them is saved with them, so that what
//! was hunted there does not come back with the chunk. The files draw apart, so that a new one changes nothing of
//! what the others give; where those of a biome ask for more in all than the server lets a piece have, some
//! of what they drew does not come, as much of each. Those that come in a fluid (`in`) are beside these: they come as they were
//! drawn, and none of the others makes room for them.
//!
//! **Over time**: every second, each player draws for each file whether some come, around them and out of the
//! sight of all. The cost follows the players, never the world (INV-30). Of a file with a `population`, as many as the region
//! has for them ([`super::stocks`]).

use std::collections::{BTreeMap, BTreeSet};

use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use game_content::creatures::{PackCreatures, SpawnFile, SpawnOverTime, SpawnWithLand};
use game_content::dangers::DangerRules;
use game_content::realms::MAIN_REALM;
use game_content::skies::Daylight;
use game_content::worldgen::WorldBiomes;
use game_persistence::{ColumnKey, LandGiven, RealmId};
use game_protocol::{CreatureId, PlayerId};
use game_sim::{Blocks, Bodies, BodyState, PlayerInput, SimPos, TICK_HZ};
use game_voxel::registry::BlockType;
use game_voxel::{BlockPos, BlockRegistry, CHUNK_SIZE, SUB_BLOCK_UNITS, SubBlockPos};
use game_worldgen::splitmix64;

use super::light::{WorldDaylight, level, of_the_sky};
use super::mind::{Draws, is_between};
use super::rules::hours;
use super::senses::{apart, may_see, turned_from};
use super::stocks::Population;
use super::way::{Around, Wet, ahead};
use super::{
    Came, Comes, CreatureLimits, Creatures, Kind, KindId, Kinds, Land, NotMade, Passing, corners,
    floor_near,
};
use crate::danger::WorldDanger;
use crate::loot::Places;
use crate::realm::{InRealm, RealmBlocks, RealmFile, Realms, Turns};
use crate::session::SessionPlayer;
use crate::skies::WorldDay;
use crate::world::{BlockBiomes, ChunkGenerator, ServerSky, WorldClock};

/// How many chunks a side a piece of land has.
const PIECE: i32 = 2;
/// The pieces of land looked at in a tick at most, all realms together.
const PIECES_PER_TICK: usize = 4;
/// How many places are tried before none is found.
const TRIES: u32 = 4;
/// How far from the first the others of its group come, in blocks.
const GROUP_WITHIN: i32 = 4;
/// How far under the top of a column a floor of the blocks asked for is looked for: what grows over it is
/// passed.
const UNDER_TOP: i32 = 32;
/// The same of a fluid around a place under something.
const FLUID_ASIDE: i32 = 8;
/// How far above and below a player the places under something are drawn.
const DEEP_WITHIN: u32 = 24;
/// How far aside of where a player looks one may be and be seen, in degrees: more than any screen shows.
const SEEN_ASIDE: f32 = 75.0;

/// What the `world/spawns/` files say, for the blocks and the lands of the world: those of each realm.
#[derive(Resource, Clone, Debug, Default)]
pub(crate) struct WorldSpawns {
    /// By the name files give to a realm, [`MAIN_REALM`] included: those in which some come.
    realms: BTreeMap<String, Spawns>,
    /// Of the others.
    none: Spawns,
}

impl WorldSpawns {
    /// Those of `creatures` whose kind is among `kinds`: the content was checked, so all of them.
    pub(crate) fn new(
        creatures: &PackCreatures,
        kinds: &Kinds,
        blocks: &BlockRegistry,
        biomes: &WorldBiomes,
        seed: u64,
    ) -> Self {
        let named = creatures.spawns().flat_map(|(_, says)| &says.realms);
        let names: BTreeSet<&str> = (named.map(String::as_str)).chain([MAIN_REALM]).collect();
        let realms = names.into_iter().map(|realm| {
            let known = (blocks, biomes);
            let spawns = Spawns::new((creatures, realm), kinds, known, seed);
            (realm.to_owned(), spawns)
        });
        Self {
            realms: realms.collect(),
            none: Spawns::default(),
        }
    }

    /// Those of the realm that `file` describes.
    pub(crate) fn of(&self, file: Option<&RealmFile>) -> &Spawns {
        let name = file.and_then(|file| file.0.as_deref());
        (self.realms.get(name.unwrap_or(MAIN_REALM))).unwrap_or(&self.none)
    }
}

/// What comes in a realm.
#[derive(Clone, PartialEq, Debug, Default)]
pub(crate) struct Spawns {
    pub(super) rules: Vec<Spawn>,
    /// How many groups the files that name each biome of the land ask for in all, for one piece.
    asked: BTreeMap<u16, f32>,
    seed: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) struct Spawn {
    /// `pack:name` of the file.
    pub name: String,
    pub kind: KindId,
    with_land: Option<SpawnWithLand>,
    over_time: Option<SpawnOverTime>,
    pub place: Place,
    hours: Option<(u32, u32)>,
    /// Who else comes with each group, and how many.
    pub with: Vec<(KindId, (u8, u8))>,
    passing: Option<Passing>,
    dangerous: bool,
    pub population: Option<Population>,
}

/// Where: all that is there must hold.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Place {
    pub biomes: Option<Places>,
    on: Option<BTreeSet<BlockType>>,
    /// The fluids it is in, on no floor.
    fluids: Option<BTreeSet<BlockType>>,
    under_sky: Option<bool>,
    height: Option<(i32, i32)>,
    lit: Option<(u8, u8)>,
}

impl Spawns {
    /// Those of `creatures` that come in `realm`.
    fn new(
        (creatures, realm): (&PackCreatures, &str),
        kinds: &Kinds,
        (blocks, biomes): (&BlockRegistry, &WorldBiomes),
        seed: u64,
    ) -> Self {
        let ready = |(name, says): (&str, &SpawnFile)| {
            let place = &says.place;
            let types = |names: &[String]| {
                let named = names.iter().filter_map(|name| blocks.type_of(name));
                (!names.is_empty()).then(|| named.collect())
            };
            Some(Spawn {
                name: name.to_owned(),
                kind: kinds.named(&says.creature)?,
                with_land: says.with_land,
                over_time: says.over_time,
                place: Place {
                    biomes: (!place.biomes.is_empty()).then(|| Places::of(&place.biomes, biomes)),
                    on: types(&place.on),
                    fluids: types(&place.fluids),
                    under_sky: place.under_sky,
                    height: place.height,
                    lit: place.lit,
                },
                hours: says.hours.map(|(from, to)| (hours(from), hours(to))),
                with: (says.with.iter())
                    .filter_map(|beside| Some((kinds.named(&beside.creature)?, beside.count)))
                    .collect(),
                passing: (says.leaves).map(|leaves| {
                    let after = (leaves.after_s * TICK_HZ as f32).round() as u64;
                    Passing {
                        dangerous: says.dangerous,
                        ..Passing::new(leaves.beyond, after)
                    }
                }),
                dangerous: says.dangerous,
                population: (says.population)
                    .map(|population| Population::new(population, says.leaves.is_none())),
            })
        };
        let here = creatures.spawns().filter(|(_, says)| says.comes_in(realm));
        let rules: Vec<Spawn> = here.filter_map(ready).collect();
        let mut asked = BTreeMap::new();
        for rule in &rules {
            if rule.place.fluids.is_none()
                && let (Some(says), Some(biomes)) = (rule.with_land, &rule.place.biomes)
            {
                for biome in biomes.of_the_land() {
                    *asked.entry(biome).or_insert(0.0) += 1.0 / says.one_in.max(1) as f32;
                }
            }
        }
        Self { rules, asked, seed }
    }

    /// The share of what the files of `biome` drew that comes, where a hundred pieces have `groups` at most.
    fn share_of(&self, biome: Option<u16>, groups: u32) -> f32 {
        let asked = biome.and_then(|biome| self.asked.get(&biome));
        asked.map_or(1.0, |asked| (groups as f32 / 100.0 / asked).min(1.0))
    }
}

/// What a place is asked in.
#[derive(Clone, Copy)]
struct Site<'a> {
    land: Land<'a>,
    sky: &'a ServerSky,
    generator: Option<&'a ChunkGenerator>,
    hour: u32,
    /// How much light falls from the open sky by the hour.
    daylight: Daylight,
    /// How often what is dangerous comes, in percent.
    danger: u16,
}

/// Where the ground of a column is.
enum Ground {
    At(SubBlockPos),
    /// None that is asked for.
    No,
    /// Its top is not loaded.
    Unknown,
}

impl Site<'_> {
    /// The biomes of the block `at`.
    fn biomes(&self, at: BlockPos) -> BlockBiomes {
        self.generator
            .map_or_else(BlockBiomes::default, |generator| generator.biomes_at(at))
    }

    /// The ground a creature of `kind` finds in the column `(x, z)`, from its top; in a fluid, a depth of it that `draws` says.
    fn ground(&self, kind: &Kind, place: &Place, (x, z): (i32, i32), draws: &mut Draws) -> Ground {
        let land = self.land;
        let Some(top) = self.sky.top_of(land.world, land.blocks, (x, z)) else {
            return Ground::Unknown;
        };
        let feet = BlockPos::new(x, top.saturating_add(1), z);
        if let Some(fluids) = &place.fluids {
            // Its bottom stops the sky, or what floats on it.
            let found = self.in_fluid(kind, fluids, (feet, UNDER_TOP), draws);
            return found.map_or(Ground::No, Ground::At);
        }
        let found = match &place.on {
            // Under what grows over it, unless the sky must be open.
            Some(on) if place.under_sky != Some(true) => {
                self.around(kind, |around| around.floor_of(feet, Some(on), UNDER_TOP))
            }
            _ => floor_near(land, kind, feet),
        };
        found.map_or(Ground::No, Ground::At)
    }

    /// A place for a creature of `kind` in the nearest of `fluids` to `near` in its column, `aside` blocks up and down at most.
    fn in_fluid(
        &self,
        kind: &Kind,
        fluids: &BTreeSet<BlockType>,
        (near, aside): (BlockPos, i32),
        draws: &mut Draws,
    ) -> Option<SubBlockPos> {
        let share = draws.share();
        let y = self.around(kind, |around| {
            around.as_deep(around.fluid_near(near, Some(fluids), aside)?, share)
        })?;
        let corner = SubBlockPos::from_block(near);
        let half = SUB_BLOCK_UNITS / 2;
        Some(SubBlockPos::new(corner.x + half, y, corner.z + half))
    }

    /// The place beside for another of a group of `kind`, at `near`.
    fn beside(
        &self,
        kind: &Kind,
        place: &Place,
        near: BlockPos,
        draws: &mut Draws,
    ) -> Option<SubBlockPos> {
        match &place.fluids {
            Some(fluids) => self.in_fluid(kind, fluids, (near, FLUID_ASIDE), draws),
            None => floor_near(self.land, kind, near),
        }
    }

    fn around<T>(&self, kind: &Kind, ask: impl FnOnce(&Around<'_>) -> T) -> T {
        let land = self.land;
        ask(&Around {
            world: land.world,
            blocks: land.blocks,
            body: &land.bodies.of(Some(&kind.body_in(Default::default()))),
            ground: &kind.rules.ground,
        })
    }

    /// Whether a creature of `kind` may come to stand at `feet`.
    fn fits(&self, kind: &Kind, place: &Place, feet: SubBlockPos) -> bool {
        let at = feet.block();
        let in_height = |(lowest, highest): (i32, i32)| (lowest..=highest).contains(&at.y);
        if !place.height.is_none_or(in_height) {
            return false;
        }
        let stands = self.around(kind, |around| {
            if let Some(fluids) = &place.fluids {
                return around.has_room(feet)
                    && !around.hurts(feet)
                    && around.stands_on(feet, fluids);
            }
            around.has_room(feet)
                && around.may_come_to(feet)
                && around.wet(feet) == Some(Wet::Dry)
                && (place.on.as_ref()).is_none_or(|on| around.stands_on(feet, on))
        });
        // The dearest last.
        stands
            && (place.under_sky)
                .is_none_or(|open| self.sky.falls_to(self.land.world, self.land.blocks, at) == open)
            && (place.biomes.as_ref()).is_none_or(|biomes| biomes.has(self.biomes(at)))
            && place.lit.is_none_or(|(least, most)| {
                let falls = of_the_sky(self.daylight, self.hour);
                (least..=most).contains(&level(self.land, self.sky, at, falls))
            })
    }

    /// Those of a group of `count` whose first stands at `first`: it, and as many beside as find a place.
    fn group(
        &self,
        kind: &Kind,
        place: &Place,
        (first, count): (SubBlockPos, u32),
        draws: &mut Draws,
    ) -> Vec<SubBlockPos> {
        let mut group = vec![first];
        let at = first.block();
        // Some of the cells beside are no place.
        for _ in 0..2 * count {
            if group.len() >= count as usize {
                break;
            }
            let mut aside = || draws.within(-GROUP_WITHIN, GROUP_WITHIN);
            let (x, z) = (at.x.saturating_add(aside()), at.z.saturating_add(aside()));
            let feet = self.beside(kind, place, BlockPos::new(x, at.y, z), draws);
            group.extend(feet.filter(|&feet| {
                // Not one in another.
                group.iter().all(|other| apart(*other, feet) >= 1.0) && self.fits(kind, place, feet)
            }));
        }
        group
    }
}

/// A player, for what comes around them.
struct Near {
    player: PlayerId,
    feet: SubBlockPos,
    /// Over the feet, in units.
    eyes: i32,
    yaw: u16,
}

impl Near {
    /// Whether they may see a body `tall` that stands at `feet`.
    fn sees(&self, land: Land<'_>, feet: SubBlockPos, tall: i32) -> bool {
        turned_from((self.feet, self.yaw), feet) <= SEEN_ASIDE
            && may_see(land, (self.feet, self.eyes), (feet, tall))
    }
}

/// What became of a piece of land.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Gave {
    /// All that it is to be given.
    All,
    /// Some of its ground is not loaded: asked again with the next chunk of it.
    Waits,
    /// There are as many creatures as there may be.
    Full,
}

impl Creatures {
    /// The land that came since is given its creatures: as many `pieces` of it as are left to the tick. `limits`: and how
    /// many there may be in all here.
    fn give_land(
        &mut self,
        spawns: &Spawns,
        kinds: &Kinds,
        site: Site<'_>,
        limits: (&CreatureLimits, usize),
        pieces: &mut usize,
    ) {
        while *pieces > 0 {
            *pieces -= 1;
            let Some(&(x, z)) = self.land_came.first() else {
                return;
            };
            let piece = (x.div_euclid(PIECE), z.div_euclid(PIECE));
            if self.give_piece(piece, spawns, kinds, site, limits) == Gave::Full {
                return;
            }
            // All of its columns at once.
            let (x, z) = (piece.0 * PIECE, piece.1 * PIECE);
            for (aside, along) in (0..PIECE).flat_map(|x| (0..PIECE).map(move |z| (x, z))) {
                self.land_came.remove(&(x + aside, z + along));
            }
        }
    }

    fn give_piece(
        &mut self,
        (x, z): (i32, i32),
        spawns: &Spawns,
        kinds: &Kinds,
        site: Site<'_>,
        (limits, most): (&CreatureLimits, usize),
    ) -> Gave {
        let mut gave = Gave::All;
        let Some(key) = ColumnKey::of(self.kept.realm, x * PIECE, z * PIECE) else {
            return gave;
        };
        let realm = self.kept.realm;
        let seed = if realm.is_main() {
            spawns.seed
        } else {
            splitmix64(spawns.seed ^ u64::from(realm.get()))
        };
        for rule in &spawns.rules {
            let (Some(says), Some(kind)) = (rule.with_land, kinds.get(rule.kind)) else {
                continue;
            };
            let place = (u64::from(x.cast_unsigned()) << 32) | u64::from(z.cast_unsigned());
            let name =
                (rule.name.bytes()).fold(seed, |hash, byte| splitmix64(hash ^ u64::from(byte)));
            let own = name ^ splitmix64(place);
            let mut draws = Draws::new(own);
            if draws.below(says.one_in) != 0 {
                continue;
            }
            let given = LandGiven {
                spawn: rule.name.clone(),
                piece: key,
            };
            if self.was_given(&given) {
                continue;
            }
            if self.all.len() >= most {
                return Gave::Full;
            }
            match first_place((x, z), kind, &rule.place, site, &mut draws) {
                Ground::At(first) => {
                    let biome = (rule.place.biomes.as_ref())
                        .and_then(|_| site.biomes(first.block()).surface);
                    let share = spawns.share_of(biome, limits.land_groups);
                    // Drawn apart: those that come are the same ones, whatever the share.
                    if rule.place.fluids.is_none() && Draws::new(!own).share() >= share {
                        self.gives(given);
                        continue;
                    }
                    let count = draws.between(says.group);
                    let group = site.group(kind, &rule.place, (first, count), &mut draws);
                    self.come(
                        (rule, kind, kinds),
                        (group, &|_| true),
                        site,
                        most,
                        &mut draws,
                    );
                }
                // No place of it is fit: not asked again.
                Ground::No => {}
                Ground::Unknown => {
                    gave = Gave::Waits;
                    continue;
                }
            }
            self.gives(given);
        }
        gave
    }

    /// A creature of `kind` comes to each of `group`, and beside them those that come with it, where they `may`. One of these that is
    /// to grow has one of the group for a parent.
    fn come(
        &mut self,
        (rule, kind, kinds): (&Spawn, &Kind, &Kinds),
        (group, may): (Vec<SubBlockPos>, &dyn Fn(SubBlockPos) -> bool),
        site: Site<'_>,
        most: usize,
        draws: &mut Draws,
    ) {
        let Some(&first) = group.first() else {
            return;
        };
        let mut keys = Vec::new();
        for feet in group {
            let made = self.comes_to(feet, (rule, rule.kind, kind), site.land, most, draws);
            match made {
                Ok(id) => keys.extend(self.all.get(&id).and_then(|it| it.row).map(|row| row.key)),
                Err(NotMade::TooMany) => return,
                Err(NotMade::NoRoom) => {}
            }
        }
        for &(id, count) in &rule.with {
            let count = draws.between(count);
            let Some(kind) = kinds.get(id).filter(|_| count > 0) else {
                continue;
            };
            // The place of the first is taken: those beside it alone.
            let places = site.group(kind, &rule.place, (first, count + 1), draws);
            for feet in places.into_iter().skip(1).filter(|&feet| may(feet)) {
                let made = self.comes_to(feet, (rule, id, kind), site.land, most, draws);
                if made == Err(NotMade::TooMany) {
                    return;
                }
                let of = draws.below(u32::try_from(keys.len()).unwrap_or(0)) as usize;
                if kind.rules.grows.is_some()
                    && let Ok(id) = made
                    && let Some(row) = self.all.get_mut(&id).and_then(|it| it.row.as_mut())
                {
                    row.mother = keys.get(of).copied();
                }
            }
        }
    }

    /// One comes to each of `group` in the place of one that died: of the kind of `rule` or of those `with` it, as often as its
    /// file has of each with the land. No young: they come with the land, or are born.
    fn come_instead(
        &mut self,
        (rule, kinds): (&Spawn, &Kinds),
        group: Vec<SubBlockPos>,
        land: Land<'_>,
        most: usize,
        draws: &mut Draws,
    ) {
        let often = |(least, most): (u8, u8)| f32::from(least) + f32::from(most);
        let own = rule.with_land.map_or((1, 1), |says| says.group);
        let grown = |id: KindId| kinds.get(id).filter(|kind| kind.rules.grows.is_none());
        let mut who = vec![(rule.kind, often(own))];
        who.extend(
            (rule.with.iter())
                .filter(|(id, _)| grown(*id).is_some())
                .map(|&(id, count)| (id, often(count))),
        );
        let all: f32 = who.iter().map(|(_, often)| often).sum();
        for feet in group {
            let mut drawn = draws.share() * all;
            let found = who.iter().find(|(_, often)| {
                drawn -= often;
                drawn < 0.0
            });
            let id = found.map_or(rule.kind, |(id, _)| *id);
            let Some(kind) = kinds.get(id) else {
                continue;
            };
            let made = self.comes_to(feet, (rule, id, kind), land, most, draws);
            if made == Err(NotMade::TooMany) {
                return;
            }
        }
    }

    fn comes_to(
        &mut self,
        feet: SubBlockPos,
        (rule, id, kind): (&Spawn, KindId, &Kind),
        land: Land<'_>,
        most: usize,
        draws: &mut Draws,
    ) -> Result<CreatureId, NotMade> {
        let comes = Comes {
            feet,
            yaw: draws.yaw(),
            passing: rule.passing,
        };
        let number = self.make_as((id, kind), comes, land, most)?;
        self.came(number, kind, Came::Wild);
        Ok(number)
    }

    /// Those that come around `players` in the second that begins for some of them.
    fn give_time(
        &mut self,
        players: &[Near],
        (spawns, kinds): (&Spawns, &Kinds),
        site: Site<'_>,
        most: usize,
    ) {
        let second = u64::from(TICK_HZ);
        for near in players {
            let own = splitmix64(u64::from(near.player.get()) ^ spawns.seed);
            // Each at a tick of its own.
            if !(self.now.wrapping_add(own % second)).is_multiple_of(second) {
                continue;
            }
            let mut draws = Draws::new(own ^ self.now);
            for rule in &spawns.rules {
                let (Some(says), Some(kind)) = (rule.over_time, kinds.get(rule.kind)) else {
                    continue;
                };
                let often = if rule.dangerous {
                    f32::from(site.danger) / 100.0
                } else {
                    1.0
                };
                if draws.share() * says.every_s >= often {
                    continue;
                }
                if self.all.len() >= most {
                    return;
                }
                if !rule.hours.is_none_or(|hours| is_between(site.hour, hours)) {
                    continue;
                }
                self.give_around(
                    near,
                    players,
                    (rule, kind, kinds, says),
                    site,
                    most,
                    &mut draws,
                );
            }
        }
    }

    fn give_around(
        &mut self,
        near: &Near,
        players: &[Near],
        (rule, kind, kinds, says): (&Spawn, &Kind, &Kinds, SpawnOverTime),
        site: Site<'_>,
        most: usize,
        draws: &mut Draws,
    ) {
        let body = (site.land.bodies).of(Some(&kind.body_in(Default::default())));
        let is_out_of_sight = |feet: SubBlockPos| {
            players.iter().all(|player| {
                apart(player.feet, feet) >= says.away.least - 1.0
                    && !player.sees(site.land, feet, body.eyes)
            })
        };
        for _ in 0..TRIES {
            let far = says.away.at(draws.share());
            let (x, z) = ahead(draws.yaw(), (far * SUB_BLOCK_UNITS as f32) as i32);
            let at = SubBlockPos {
                x: near.feet.x.saturating_add(x),
                z: near.feet.z.saturating_add(z),
                ..near.feet
            }
            .block();
            // One that may come under something as well as not comes to one or the other.
            let on_top = (rule.place.under_sky).unwrap_or_else(|| draws.below(2) == 0);
            let feet = if on_top {
                match site.ground(kind, &rule.place, (at.x, at.z), draws) {
                    Ground::At(feet) => Some(feet),
                    Ground::No | Ground::Unknown => None,
                }
            } else {
                let deep = i32::try_from(DEEP_WITHIN).unwrap_or(0);
                let y = at.y.saturating_add(draws.within(-deep, deep));
                site.beside(kind, &rule.place, BlockPos::new(at.x, y, at.z), draws)
            };
            let Some(first) =
                feet.filter(|&feet| is_out_of_sight(feet) && site.fits(kind, &rule.place, feet))
            else {
                continue;
            };
            let there = self.count_near(rule.kind, first, says.near);
            let room = usize::from(says.most_near).saturating_sub(there);
            if room == 0 {
                return;
            }
            let region = self.region_of(rule, first.block());
            let may = region.map_or(usize::MAX, |region| self.may_come(rule, region, draws));
            if may == 0 {
                return;
            }
            let count = draws.between(says.group);
            let mut group = site.group(kind, &rule.place, (first, count), draws);
            group.retain(|&feet| is_out_of_sight(feet));
            group.truncate(room.min(may));
            if let Some(region) = region.filter(|_| rule.passing.is_none()) {
                let before = self.all.len();
                self.come_instead((rule, kinds), group, site.land, most, draws);
                let came = self.all.len().saturating_sub(before);
                self.took_places(rule, region, came);
                return;
            }
            self.come(
                (rule, kind, kinds),
                (group, &is_out_of_sight),
                site,
                most,
                draws,
            );
            return;
        }
    }

    /// How many of `kind` are within `far` blocks of `at`.
    pub(super) fn count_near(&self, kind: KindId, at: SubBlockPos, far: f32) -> usize {
        self.chunks_from(corners(at.block(), far.ceil() as i32))
            .filter_map(|(_, there)| there.get(&kind))
            .flatten()
            .filter(|&id| (self.all.get(id)).is_some_and(|other| apart(other.state.pos, at) <= far))
            .count()
    }
}

/// The first place that fits among those drawn in the piece `(x, z)`, unless one before it is not loaded.
fn first_place(
    (x, z): (i32, i32),
    kind: &Kind,
    place: &Place,
    site: Site<'_>,
    draws: &mut Draws,
) -> Ground {
    let side = CHUNK_SIZE;
    for _ in 0..TRIES {
        // Its group is in the same column of chunks: loaded with it.
        let mut along = |chunk: i32| {
            let chunk = (chunk * PIECE + draws.within(0, PIECE - 1)) * side;
            chunk + draws.within(GROUP_WITHIN, side - 1 - GROUP_WITHIN)
        };
        let at = (along(x), along(z));
        match site.ground(kind, place, at, draws) {
            Ground::At(feet) if site.fits(kind, place, feet) => return Ground::At(feet),
            Ground::At(_) | Ground::No => {}
            Ground::Unknown => return Ground::Unknown,
        }
    }
    Ground::No
}

/// The players around whom creatures come.
type Playing = (
    &'static SimPos,
    &'static PlayerInput,
    Option<&'static BodyState>,
    &'static SessionPlayer,
    &'static InRealm,
);

/// Where creatures come.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct SpawnLand {
    file: Option<&'static RealmFile>,
    world: &'static RealmBlocks,
    sky: Option<&'static ServerSky>,
    generator: Option<&'static ChunkGenerator>,
    day: Option<&'static WorldDay>,
    danger: Option<&'static WorldDanger>,
    creatures: &'static mut Creatures,
}

/// The land that came is given its creatures and others come around the players, in each realm.
pub(super) fn make_spawns(
    mut realms: Realms<'_, '_, SpawnLand>,
    (blocks, bodies): (Res<'_, Blocks>, Res<'_, Bodies>),
    (kinds, limits, spawns): (
        Res<'_, Kinds>,
        Res<'_, CreatureLimits>,
        Res<'_, WorldSpawns>,
    ),
    (clock, daylight): (Option<Res<'_, WorldClock>>, Res<'_, WorldDaylight>),
    players: Query<'_, '_, Playing>,
    mut turns: Local<'_, Turns>,
) {
    let mut near: BTreeMap<RealmId, Vec<Near>> = BTreeMap::new();
    for (at, input, body, session, &InRealm(realm)) in &players {
        near.entry(realm).or_default().push(Near {
            player: session.player,
            feet: at.0,
            eyes: bodies.of(body).eyes,
            yaw: input.0.yaw,
        });
    }
    let mut pieces = PIECES_PER_TICK;
    for realm in turns.of(&realms) {
        // Those of the realms before it came since.
        let all = realms.sum(|land| land.creatures.all.len());
        let Some(mut land) = realms.get_mut(realm) else {
            continue;
        };
        let creatures = land.creatures.bypass_change_detection();
        let spawns = spawns.of(land.file);
        let Some(sky) = land.sky.filter(|_| !spawns.rules.is_empty()) else {
            creatures.land_came.clear();
            continue;
        };
        let players = near.get(&realm).map_or(&[][..], Vec::as_slice);
        if players.is_empty() && creatures.land_came.is_empty() {
            continue;
        }
        let site = Site {
            land: Land {
                world: land.world,
                blocks: &blocks,
                bodies: &bodies,
            },
            sky,
            generator: land.generator,
            hour: super::hour(land.day, clock.as_deref()),
            daylight: daylight.0,
            danger: (land.danger)
                .map_or(DangerRules::PLAIN, WorldDanger::rules)
                .comes,
        };
        let most = creatures.most_here(all, limits.most);
        creatures.give_land(spawns, &kinds, site, (&limits, most), &mut pieces);
        creatures.give_time(players, (spawns, &kinds), site, most);
    }
}

#[cfg(test)]
pub(super) mod tests;
