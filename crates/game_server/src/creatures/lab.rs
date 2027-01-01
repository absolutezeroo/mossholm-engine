//! Creatures lived in without the game (ADR 0097): so many of a kind on a flat field, for so many of the
//! world's days, and what they did of them. One that starves beside its food, or a deed that is never begun,
//! is found here and not in play. Behind `cargo xtask creature-lab`, and played by a test with the packs of
//! this repository. Those that live in a fluid have half of the field under one. What many of them cost is measured by [`load`].

pub(crate) mod load;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use game_content::creatures::FluidWays;
use game_content::skies::Daylight;
use game_protocol::CreatureId;
use game_sim::{Bodies, DayAnchor, TICK_HZ, VoxelWorld};
use game_voxel::registry::BlockType;
use game_voxel::{
    BlockFlags, BlockId, BlockPos, BlockRegistry, CHUNK_SIZE, ChunkPos, ChunkStorage, LocalPos,
    SUB_BLOCK_UNITS, SubBlockPos,
};

use super::harmed::DiesOf;
use super::rules::{Rules, Step, Test};
use super::senses::HowLoud;
use super::{
    Creature, Creatures, DEFAULT_CREATURE_WAY_PLACES, Kind, KindId, Kinds, Land, Over, floor_near,
    what_hurts,
};
use crate::mechanisms::{FlowRules, TouchRules};
use crate::skies::WorldDay;
use crate::world::PackWorldgen;

/// The field's half side, in chunks.
const HALF_FIELD: i32 = 4;
/// How deep the fluid is of those that live in one, in blocks.
const POOL_DEEP: i32 = 8;
/// The most creatures of a lab.
const MOST: u32 = 1000;
/// The most days: about a minute of work for one creature.
const MOST_DAYS: f32 = 1000.0;
/// Every how many ticks the gauges are read.
const READ_EVERY: u64 = TICK_HZ as u64;
/// The ticks of a day where it is always noon.
const NO_DAY: u32 = 20 * 60 * TICK_HZ;

/// What is lived in.
#[derive(Clone, PartialEq, Debug)]
pub struct CreatureLab {
    /// The kinds, by name, and how many of each.
    pub kinds: Vec<(String, u32)>,
    /// The block the field is made of; without it, the first that one of the kinds says it does something on,
    /// or else the first opaque cube a player may place.
    pub floor: Option<String>,
    pub days: f32,
}

#[derive(Clone, PartialEq, Debug, thiserror::Error)]
pub enum CreatureLabError {
    #[error("no creature is named `{0}`, or several packs have one")]
    NoKind(String),
    #[error("no block is named `{0}`")]
    NoBlock(String),
    #[error("{0}")]
    Bodies(String),
    #[error("`{0}` has no room on the field")]
    NoRoom(String),
    /// How many, and the most.
    #[error("{0} creatures, expected 1 to {1}")]
    Many(u32, u32),
    #[error("{0} days, expected more than 0, at most {most}", most = MOST_DAYS)]
    Days(f32),
    #[error("{0} seconds, expected more than 0, at most an hour")]
    Seconds(f32),
}

/// What the creatures of a kind did.
#[derive(Clone, PartialEq, Debug)]
pub struct KindReport {
    pub name: String,
    pub count: u32,
    /// Of each deed, in the order of the file.
    pub deeds: Vec<DeedReport>,
    /// The share of the time without a deed, from 0 to 1.
    pub idle: f32,
    pub gauges: Vec<GaugeReport>,
    /// How far one went in a day, in blocks.
    pub travelled: f32,
    /// How many calls one made in a day.
    pub calls: f32,
    /// How many of them the others killed: a kill leaves the field.
    pub killed: u32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct DeedReport {
    pub name: String,
    /// The share of the time it was at it, from 0 to 1.
    pub share: f32,
    /// How many times a day one began it.
    pub a_day: f32,
    /// How long it lasted, in seconds.
    pub lasted: f32,
}

#[derive(Clone, PartialEq, Debug)]
pub struct GaugeReport {
    pub name: String,
    pub lowest: f32,
    pub mean: f32,
    pub highest: f32,
    /// Whether one of its deeds adds to it, apart from those that ask for a prey or for what lies: there may be none.
    pub added_to: bool,
}

/// What a lab came to.
#[derive(Clone, PartialEq, Debug)]
pub struct CreatureLabReport {
    pub days: f32,
    pub floor: String,
    /// What half of it was under, for those that live in it.
    pub fluid: Option<String>,
    pub kinds: Vec<KindReport>,
}

/// Lives `lab` with the content of a world to be made of `blocks` and `content`.
pub fn run_creature_lab(
    blocks: &BlockRegistry,
    content: &PackWorldgen,
    lab: &CreatureLab,
) -> Result<CreatureLabReport, CreatureLabError> {
    let (kinds, bodies, day, harms) = read(blocks, content)?;
    let days = (day.anchor(), content.rules.daylight);
    live(&kinds, (blocks, &bodies, &harms), days, lab)
}

/// The creatures, the bodies, the days and the harms of a world to be made of `blocks` and `content`.
fn read(
    blocks: &BlockRegistry,
    content: &PackWorldgen,
) -> Result<(Kinds, Bodies, WorldDay, TouchRules), CreatureLabError> {
    let bodies = Bodies::of_packs(&content.content.bodies)
        .map_err(|error| CreatureLabError::Bodies(error.to_string()))?;
    let rules = &content.rules;
    let touch = TouchRules::new(&rules.touch, &rules.harms, blocks);
    let flow = FlowRules::new(&rules.fluids, &rules.floodable, blocks);
    let perils = what_hurts(blocks, (&flow, &touch));
    let kinds = Kinds::new(
        &content.content.creatures,
        (Some(&bodies), &HowLoud::new(&rules.noises, &bodies)),
        (Some(blocks), Some(&content.content.items)),
        &perils,
    );
    let day = WorldDay::first(content.content.skies.world().map(|(_, rules)| rules), 0);
    Ok((kinds, bodies, day, touch))
}

/// So many of a kind.
type Several<'a> = (KindId, &'a Kind, u32);

/// The creatures `names` ask for, `most` in all, and the block they live on: `floor`, or the first that one of
/// them says it does something on, or else the first whole one a player may place.
fn asked_for<'a>(
    kinds: &'a Kinds,
    blocks: &BlockRegistry,
    (names, floor): (&[(String, u32)], Option<&str>),
    most: u32,
) -> Result<(Vec<Several<'a>>, BlockId), CreatureLabError> {
    let count = (names.iter()).fold(0_u32, |all, (_, count)| all.saturating_add(*count));
    if !(1..=most).contains(&count) {
        return Err(CreatureLabError::Many(count, most));
    }
    let mut asked = Vec::new();
    for (name, count) in names {
        let found = kinds.named(name).and_then(|id| Some((id, kinds.get(id)?)));
        let (id, kind) = found.ok_or_else(|| CreatureLabError::NoKind(name.clone()))?;
        asked.push((id, kind, *count));
    }
    let floor = match floor {
        Some(name) => {
            (blocks.id_of(name)).ok_or_else(|| CreatureLabError::NoBlock(name.to_owned()))?
        }
        None => (asked.iter())
            .find_map(|(_, kind, _)| does_something_on(&kind.rules, blocks))
            .or_else(|| {
                let plain = BlockFlags::OPAQUE.union(BlockFlags::PLACEABLE);
                (blocks.ids()).find(|&id| blocks.is(id, plain) && is_whole(blocks, id))
            })
            .unwrap_or(BlockId::AIR),
    };
    Ok((asked, floor))
}

/// Each of `asked`, one after the other.
fn everyone<'a>(asked: &[Several<'a>]) -> impl Iterator<Item = (KindId, &'a Kind)> {
    (asked.iter()).flat_map(|&(id, kind, count)| (0..count).map(move |_| (id, kind)))
}

/// What one creature did so far.
#[derive(Clone, Debug)]
struct Lived {
    kind: KindId,
    /// Of each deed: the ticks at it, and the times it was begun.
    deeds: Vec<(u64, u64)>,
    idle: u64,
    /// The deed it was at, and the tick it began it.
    last: Option<(usize, u64)>,
    /// Of each gauge: the lowest, the sum and the highest read, in thousandths.
    gauges: Vec<(i32, i64, i32)>,
    read: i64,
    travelled: f64,
    calls: u32,
    killed: bool,
}

/// [`run_creature_lab`] with what is read of the content.
fn live(
    kinds: &Kinds,
    (blocks, bodies, harms): (&BlockRegistry, &Bodies, &TouchRules),
    (day, daylight): (&DayAnchor, Daylight),
    lab: &CreatureLab,
) -> Result<CreatureLabReport, CreatureLabError> {
    if !(lab.days > 0.0 && lab.days <= MOST_DAYS) {
        return Err(CreatureLabError::Days(lab.days));
    }
    let (asked, floor) = asked_for(kinds, blocks, (&lab.kinds[..], lab.floor.as_deref()), MOST)?;
    let fluid = (asked.iter()).find_map(|(_, kind, _)| lives_in(&kind.rules, blocks));
    let mut world = field(floor);
    if let Some(fluid) = fluid {
        dig_pool(&mut world, floor, fluid);
    }
    let land = Land {
        world: &world,
        blocks,
        bodies,
    };

    let mut creatures = Creatures::default();
    let mut lived: BTreeMap<CreatureId, Lived> = BTreeMap::new();
    for (place, (id, kind)) in (0..).zip(everyone(&asked)) {
        let no_room = || CreatureLabError::NoRoom(kind.name.as_str().to_owned());
        // Three blocks apart, row after row from the middle: a thousand fit in the field.
        let (x, z) = (3 * (place % 32), 3 * (place / 32) - 48);
        let feet = if lives_in(&kind.rules, blocks).is_some() {
            // In the middle of its fluid, not far from the bank.
            let half = SUB_BLOCK_UNITS / 2;
            let at = SubBlockPos::from_block(BlockPos::new(x + 4, -POOL_DEEP / 2, z));
            SubBlockPos::new(at.x + half, at.y, at.z + half)
        } else {
            floor_near(land, kind, BlockPos::new(x - 48, 0, z)).ok_or_else(no_room)?
        };
        let number = creatures
            .make((id, kind), feet, land, MOST as usize)
            .map_err(|_| no_room())?;
        let new = Lived {
            kind: id,
            deeds: vec![(0, 0); kind.rules.does.len()],
            idle: 0,
            last: None,
            gauges: vec![(i32::MAX, 0, i32::MIN); kind.rules.measures.len()],
            read: 0,
            travelled: 0.0,
            calls: 0,
            killed: false,
        };
        lived.insert(number, new);
    }

    let day_ticks = match day.parts.ticks() {
        0 => NO_DAY,
        ticks => ticks,
    };
    let ticks = ((f64::from(lab.days) * f64::from(day_ticks)).ceil() as u64).max(1);
    for tick in 0..ticks {
        let over = Over::under(daylight, day.hour(tick));
        creatures.tick(kinds, land, over, usize::MAX);
        // No script hears of it.
        creatures.news.clear();
        creatures.look_now(kinds, land, DEFAULT_CREATURE_WAY_PLACES as usize);
        // There is no player to be struck.
        creatures.land_blows(kinds, land, harms, |_| false);
        // Their statuses are not played.
        creatures.renews.clear();
        // What they do to blocks is done, and the field stays as it is.
        let mut works = Vec::new();
        creatures.take_works(&mut works);
        for work in works {
            creatures.has_worked(&work, true);
        }
        // One that others kill leaves. None does by itself: how one lives is what is looked at.
        creatures
            .dying
            .retain(|_, of| matches!(of, DiesOf::Hunted(_)));
        for id in creatures.dying.keys() {
            if let Some(lived) = lived.get_mut(id) {
                lived.killed = true;
            }
        }
        creatures.bury(kinds);
        // Nobody is told.
        creatures.hurt.clear();
        creatures.gone.clear();
        creatures.died.clear();
        creatures.changed.clear();
        creatures.acted.clear();
        for (id, _) in creatures.called.drain(..) {
            if let Some(lived) = lived.get_mut(&id) {
                lived.calls += 1;
            }
        }
        for (&id, lived) in &mut lived {
            if let Some(creature) = creatures.all.get(&id) {
                lived.goes_on(creature, kinds, creatures.now);
            }
        }
    }

    let kinds = asked.iter().map(|&(id, kind, count)| {
        let these: Vec<&Lived> = lived.values().filter(|lived| lived.kind == id).collect();
        report(
            kind.name.as_str(),
            &kind.rules,
            count,
            &these,
            ticks,
            lab.days,
        )
    });
    Ok(CreatureLabReport {
        days: lab.days,
        floor: blocks.name(floor).unwrap_or_default().to_owned(),
        fluid: fluid.map(|fluid| blocks.name(fluid).unwrap_or_default().to_owned()),
        kinds: kinds.collect(),
    })
}

impl Lived {
    /// The tick `tick` went by, of which it came out as `creature`.
    fn goes_on(&mut self, creature: &Creature, kinds: &Kinds, tick: u64) {
        let at = creature.mind.at_it();
        match at.and_then(|(deed, _)| self.deeds.get_mut(deed)) {
            Some((at_it, begun)) => {
                *at_it += 1;
                if self.last != at {
                    *begun += 1;
                }
            }
            None => self.idle += 1,
        }
        self.last = at;
        let vel = creature.state.vel;
        self.travelled += f64::from(vel.x).hypot(f64::from(vel.z));
        if !tick.is_multiple_of(READ_EVERY) {
            return;
        }
        let Some(kind) = kinds.get(creature.kind) else {
            return;
        };
        self.read += 1;
        for (number, (lowest, sum, highest)) in self.gauges.iter_mut().enumerate() {
            let value = creature.mind.gauge(&kind.rules, number, tick);
            *lowest = value.min(*lowest);
            *sum += i64::from(value);
            *highest = value.max(*highest);
        }
    }
}

fn report(
    name: &str,
    rules: &Rules,
    count: u32,
    these: &[&Lived],
    ticks: u64,
    days: f32,
) -> KindReport {
    let whole = (ticks * these.len().max(1) as u64) as f32;
    let whole_days = these.len().max(1) as f32 * days;
    // Nobody is there to ask for the others.
    let does = rules.does.iter().enumerate();
    let deeds = does.filter(|(_, deed)| !deed.asked).map(|(index, deed)| {
        let of = these.iter().filter_map(|lived| lived.deeds.get(index));
        let (at_it, begun) = of.fold((0, 0), |all, one| (all.0 + one.0, all.1 + one.1));
        DeedReport {
            name: deed.name.to_string(),
            share: at_it as f32 / whole,
            a_day: begun as f32 / whole_days,
            lasted: at_it as f32 / begun.max(1) as f32 / TICK_HZ as f32,
        }
    });
    let reads: i64 = these.iter().map(|lived| lived.read).sum();
    let gauges = rules.measures.iter().enumerate().map(|(index, (name, _))| {
        let of = these.iter().filter_map(|lived| lived.gauges.get(index));
        let (lowest, sum, highest) = of.fold((i32::MAX, 0, i32::MIN), |all, one| {
            (all.0.min(one.0), all.1 + one.1, all.2.max(one.2))
        });
        let adds = |step: &Step| matches!(step, Step::Adds { gauge, amount } if *gauge == index && *amount > 0);
        GaugeReport {
            name: name.to_string(),
            lowest: lowest as f32 / 1000.0,
            mean: (sum as f64 / reads.max(1) as f64 / 1000.0) as f32,
            highest: highest as f32 / 1000.0,
            added_to: (rules.does.iter()).any(|deed| {
                // Neither a prey nor anything that lies is there to be had.
                let asks = |step: &Step| matches!(step, Step::Attack { .. } | Step::EatItem { .. });
                deed.steps.iter().any(adds) && !deed.steps.iter().any(asks)
            }),
        }
    });
    let travelled: f64 = these.iter().map(|lived| lived.travelled).sum();
    KindReport {
        name: name.to_owned(),
        count,
        deeds: deeds.collect(),
        idle: these.iter().map(|lived| lived.idle).sum::<u64>() as f32 / whole,
        gauges: gauges.collect(),
        travelled: (travelled / f64::from(SUB_BLOCK_UNITS)) as f32 / whole_days,
        calls: these.iter().map(|lived| lived.calls as f32).sum::<f32>() / whole_days,
        killed: these.iter().map(|lived| u32::from(lived.killed)).sum(),
    }
}

impl CreatureLabReport {
    /// What each kind did, in words.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = format!("{} days on `{}`", self.days, self.floor);
        // Writing to a `String` never fails.
        if let Some(fluid) = &self.fluid {
            let _ = write!(text, ", half of it under `{fluid}`");
        }
        text.push('\n');
        for kind in &self.kinds {
            let _ = writeln!(text, "\n{} ({})", kind.name, kind.count);
            let _ = writeln!(
                text,
                "  {:<16}{:>7}{:>13}{:>11}",
                "deed", "time", "times a day", "each"
            );
            for deed in &kind.deeds {
                let _ = writeln!(
                    text,
                    "  {:<16}{:>5.1} %{:>13.1}{:>9.1} s",
                    deed.name,
                    100.0 * deed.share,
                    deed.a_day,
                    deed.lasted
                );
            }
            let _ = writeln!(text, "  {:<16}{:>5.1} %", "nothing", 100.0 * kind.idle);
            for gauge in &kind.gauges {
                let _ = writeln!(
                    text,
                    "  {}: {:.0} to {:.0}, {:.0} on average",
                    gauge.name, gauge.lowest, gauge.highest, gauge.mean
                );
            }
            let _ = writeln!(
                text,
                "  goes {:.0} blocks and calls {:.0} times a day",
                kind.travelled, kind.calls
            );
            if kind.killed > 0 {
                let _ = writeln!(text, "  {} killed by the others", kind.killed);
            }
            let never: Vec<&str> = (kind.deeds.iter())
                .filter(|deed| deed.a_day == 0.0)
                .map(|deed| deed.name.as_str())
                .collect();
            if !never.is_empty() {
                let _ = writeln!(text, "  never did: {}", never.join(", "));
            }
        }
        text
    }
}

/// The first block a kind says it goes to, or does something on.
fn does_something_on(rules: &Rules, blocks: &BlockRegistry) -> Option<BlockId> {
    fn on(test: &Test) -> Option<&BTreeSet<BlockType>> {
        match test {
            Test::On(kinds) => Some(kinds),
            Test::All(tests) | Test::Any(tests) => tests.iter().find_map(on),
            _ => None,
        }
    }
    let mut found = rules.does.iter().flat_map(|deed| {
        let goes = deed.steps.iter().filter_map(|step| match step {
            Step::GoTo {
                blocks,
                beside: false,
                clings: None,
                ..
            } => Some(blocks),
            _ => None,
        });
        goes.chain(deed.when.as_ref().and_then(on))
    });
    found.find_map(|kinds| {
        let mut whole = (kinds.iter())
            .filter_map(|&kind| blocks.default_state(kind))
            .filter(|&id| is_whole(blocks, id));
        whole.next()
    })
}

/// The still fluid of a kind that lives in one: the first that does not hurt it.
fn lives_in(rules: &Rules, blocks: &BlockRegistry) -> Option<BlockId> {
    let ground = &rules.ground;
    let is_still =
        |id: BlockId| (blocks.fluid(id)).is_some_and(|fluid| fluid.is_source() && !fluid.falling);
    (ground.fluids == FluidWays::Lives)
        .then(|| (blocks.ids()).find(|id| is_still(*id) && !ground.hurts.contains(id)))
        .flatten()
}

/// Whether a field of `id` has its top at height 0: a thinner block leaves nothing to stand on there.
fn is_whole(blocks: &BlockRegistry, id: BlockId) -> bool {
    blocks.is(id, BlockFlags::SOLID) && blocks.collision(id).is_full()
}

/// A field of `floor`, whose top is at height 0.
fn field(floor: BlockId) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    let columns =
        (-HALF_FIELD..HALF_FIELD).flat_map(|x| (-HALF_FIELD..HALF_FIELD).map(move |z| (x, z)));
    for (x, z) in columns {
        world.insert_chunk(ChunkPos::new(x, -1, z), ChunkStorage::from_fn(|_| floor));
        world.insert_chunk(ChunkPos::new(x, 0, z), ChunkStorage::default());
    }
    world
}

/// The half of a field of `floor` to the east goes under `fluid`, its surface at the height of the ground.
fn dig_pool(world: &mut VoxelWorld, floor: BlockId, fluid: BlockId) {
    let is_dug = |at: LocalPos| i32::from(at.y()) >= CHUNK_SIZE - POOL_DEEP;
    let columns = (0..HALF_FIELD).flat_map(|x| (-HALF_FIELD..HALF_FIELD).map(move |z| (x, z)));
    for (x, z) in columns {
        let at = ChunkPos::new(x, -1, z);
        let either = |dug: BlockId, whole: BlockId| {
            ChunkStorage::from_fn(|at| if is_dug(at) { dug } else { whole })
        };
        world.insert_chunk(at, either(BlockId::AIR, floor));
        world.insert_fluid_layer(at, either(fluid, BlockId::AIR));
    }
}

#[cfg(test)]
mod tests;
