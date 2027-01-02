//! The blocks that make recipes by themselves (ADR 0092). What such a block does goes in a straight line from
//! one event to the next: what it makes is done, what burns in it is burnt out, somebody changed what it
//! holds. Only events are worked out, each at its date on the world's clock, so a block at work costs
//! nothing between two, and one whose chunk was away goes through those it missed when it is back, in order
//! and a few a tick, as if it had never left.
//!
//! What a block is at when its course last changed is a [`WorkRecord`] of the world ([`BlockWork`]), written
//! in the tick of what its container gains and loses; its [`Course`] from there is worked out again from
//! that and the container, never stored. What is made is taken and given by the rules of the grids
//! ([`Bench`]), all or nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Range, RangeInclusive};

use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use game_content::blocks::{WorkGauge, WorkingBlock};
use game_content::items::ItemRegistry;
use game_content::recipes::{Fit, Grid, Recipe, RecipeTable};
use game_net::UiChannel;
use game_persistence::{ItemOp, MAX_WORK_NAME_LEN, RealmId, WorkRecord};
use game_protocol::{ItemId, UiToClient};
use game_sim::{Blocks, Items, Recipes, VoxelWorld};
use game_voxel::registry::{BlockType, PropertyId};
use game_voxel::{BlockId, BlockPos, BlockRegistry, ItemTypeId};
use lightyear::prelude::{ControlledBy, MessageSender};

use super::Inventory;
use super::actions::{Bench, Rejected};
use super::chances::Drawn;
use super::containers::Containers;
use super::system::ItemSystem;
use crate::edit::EditHolds;
use crate::mechanisms::{BlockWorks, PackWorks};
use crate::realm::{InRealm, RealmBlocks, Realms, Turns};
use crate::screens::ScreenSession;
use crate::streaming::ChunkStream;
use crate::ticks::ticks_of_ms;
use crate::world::{BlockWork, ChunkSaves, WorldClock};

/// Default and range of `works_changes_per_tick`.
pub(crate) const DEFAULT_WORKS_CHANGES_PER_TICK: u32 = 64;
pub(crate) const WORKS_CHANGES_PER_TICK_RANGE: RangeInclusive<u32> = 1..=4096;

/// How much a block that works at 100 % does in a tick: its speed in percent is what it does.
const PER_TICK: u64 = 100;
/// The ticks before what could not be done, for want of ids, is tried again.
const TRIED_AGAIN: u64 = 30;

/// The bound of what the blocks that work do in one tick (`server.ron`).
#[derive(Resource, Clone, Copy, PartialEq, Eq, Debug)]
pub struct WorksLimits {
    /// The events gone through, all blocks together: the others wait for the next tick and lose nothing.
    pub changes_per_tick: usize,
}

impl Default for WorksLimits {
    fn default() -> Self {
        Self {
            changes_per_tick: DEFAULT_WORKS_CHANGES_PER_TICK as usize,
        }
    }
}

/// A block type that works, on the world's ids.
#[derive(Debug)]
struct Working {
    input: Range<u16>,
    output: Range<u16>,
    /// `None`: it needs nothing to burn.
    fuel: Option<Range<u16>>,
    columns: usize,
    /// What it does in a tick, [`PER_TICK`] at 100 %.
    speed: u64,
    /// The ticks of a recipe that says no time.
    takes: u32,
    /// The recipes it makes, by each item one takes: few of them are looked at for what lies in it.
    taking: BTreeMap<ItemTypeId, Vec<u16>>,
    /// The properties that say whether it works: the value of each then, and otherwise.
    shown: Vec<(PropertyId, u16, u16)>,
    done: Option<WorkGauge>,
    burning: Option<WorkGauge>,
}

/// The ticks one item burns, and what it leaves.
type Burns = (u32, Option<ItemTypeId>);

/// The block types that work and what burns in them.
#[derive(Resource, Default, Debug)]
pub(super) struct WorkingBlocks {
    types: BTreeMap<BlockType, Working>,
    fuels: BTreeMap<ItemTypeId, Burns>,
}

impl WorkingBlocks {
    fn new(
        rules: &PackWorks,
        blocks: &BlockRegistry,
        items: &ItemRegistry,
        recipes: &RecipeTable,
    ) -> Self {
        let mut types = BTreeMap::new();
        for block in blocks.ids().filter_map(|id| blocks.block_type(id)) {
            if types.contains_key(&block) {
                continue;
            }
            let rules = (blocks.type_name(block)).and_then(|name| rules.blocks.get(name));
            if let Some(rules) = rules {
                types.insert(block, Working::new(rules, block, blocks, recipes));
            }
        }
        let fuels = rules.fuels.iter().filter_map(|(name, fuel)| {
            let leaves = fuel.leaves.as_deref().and_then(|name| items.id_of(name));
            Some((items.id_of(name)?, (ticks_of_ms(fuel.burns_ms), leaves)))
        });
        Self {
            fuels: fuels.collect(),
            types,
        }
    }

    /// The type of `block`, if it works.
    fn of(&self, block: BlockId, blocks: &BlockRegistry) -> Option<(BlockType, &Working)> {
        let kind = blocks.block_type(block)?;
        Some((kind, self.types.get(&kind)?))
    }
}

impl Working {
    fn new(
        rules: &WorkingBlock,
        block: BlockType,
        blocks: &BlockRegistry,
        recipes: &RecipeTable,
    ) -> Self {
        let kinds: Vec<u16> = (rules.makes.iter())
            .filter_map(|name| recipes.kind(name))
            .collect();
        let mut taking: BTreeMap<ItemTypeId, Vec<u16>> = BTreeMap::new();
        for (number, recipe) in (0..=u16::MAX).zip(recipes.recipes()) {
            if !recipe.at.iter().any(|kind| kinds.contains(kind)) {
                continue;
            }
            for &item in recipe.ingredients.iter().flat_map(|taken| &taken.items) {
                let numbers = taking.entry(item).or_default();
                if numbers.last() != Some(&number) {
                    numbers.push(number);
                }
            }
        }
        let idle = blocks.default_state(block);
        let shown = rules.state.iter().filter_map(|(name, value)| {
            let property = blocks.property_id(block, name)?;
            let values = &blocks
                .properties(block)
                .get(usize::from(property.0))?
                .values;
            let working = values.iter().position(|named| named == value)?;
            let idle = blocks.value(idle?, property)?;
            Some((property, u16::try_from(working).ok()?, idle))
        });
        Self {
            shown: shown.collect(),
            input: rules.input.clone(),
            output: rules.output.clone(),
            fuel: rules.fuel.clone(),
            columns: usize::from(rules.columns),
            speed: u64::from(rules.speed),
            takes: ticks_of_ms(rules.takes_ms),
            taking,
            done: rules.done,
            burning: rules.burning,
        }
    }

    /// The state of `block`, one of its type, that shows whether it works.
    fn showing(&self, block: BlockId, works: bool, blocks: &BlockRegistry) -> Option<BlockId> {
        let mut shown = self.shown.iter();
        shown.try_fold(block, |block, &(property, working, idle)| {
            blocks.with_property(block, property, if works { working } else { idle })
        })
    }
}

/// Finds the blocks that work and the recipes they make, when the world's content arrives.
pub(super) fn follow_content(
    rules: Option<Res<'_, BlockWorks>>,
    (blocks, items, recipes): (
        Option<Res<'_, Blocks>>,
        Option<Res<'_, Items>>,
        Option<Res<'_, Recipes>>,
    ),
    mut kept: ResMut<'_, WorkingBlocks>,
) {
    let (Some(rules), Some(blocks), Some(items), Some(recipes)) = (rules, blocks, items, recipes)
    else {
        return;
    };
    if rules.is_changed() || blocks.is_changed() || items.is_changed() || recipes.is_changed() {
        *kept = WorkingBlocks::new(&rules.0, &blocks, &items, &recipes.0);
    }
}

/// How the work of a block goes on from its record until the next event.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Course {
    /// How much of the recipe is done in a tick, below 0 when it comes undone.
    rate: i64,
    /// How much of it there is in all.
    need: u64,
    /// The date of the next event.
    next: Option<u64>,
    /// Whether events wait for a tick with room for them: the record is where it stands, not a start.
    behind: bool,
    /// Whether the block shows that it works.
    works: bool,
    /// The container as it was seen.
    revision: u32,
}

/// What the blocks that work are doing: worked out again after a start, never stored.
#[derive(Component, Default, Debug)]
pub(super) struct Works {
    courses: BTreeMap<BlockPos, Course>,
    /// The `next` of the courses, the first first.
    dates: BTreeSet<(u64, BlockPos)>,
    /// Those that came with their chunk, whose container is still to be read.
    waiting: BTreeSet<BlockPos>,
    /// Those whose block does not show what they do yet, with whether they work.
    turning: BTreeMap<BlockPos, bool>,
}

impl Works {
    fn forget(&mut self, cell: BlockPos) {
        self.follow(cell, None);
        self.waiting.remove(&cell);
        self.turning.remove(&cell);
    }

    /// The course of `cell` from now on.
    fn follow(&mut self, cell: BlockPos, course: Option<Course>) {
        let before = match course {
            Some(course) => self.courses.insert(cell, course),
            None => self.courses.remove(&cell),
        };
        if let Some(date) = before.and_then(|before| before.next) {
            self.dates.remove(&(date, cell));
        }
        if let Some(date) = course.and_then(|course| course.next) {
            self.dates.insert((date, cell));
        }
    }

    /// The first cell whose event is due at `now`.
    fn due(&self, now: u64) -> Option<(u64, BlockPos)> {
        self.dates.first().copied().filter(|&(date, _)| date <= now)
    }
}

/// From when the work of a cell goes on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Since {
    /// Its record: nobody touched its container since.
    Record,
    /// The date of the event it was to have.
    Event(u64),
    /// Now: what it holds changed, and what would have happened before with what it holds now did not.
    Now,
}

/// What a block does next with what it holds.
enum Next {
    /// These operations at once, which leave it holding this.
    Does(Vec<ItemOp>, Inventory),
    /// Nothing at once: so much of the recipe in each tick, of so much.
    Goes { rate: i64, need: u64 },
    /// Nothing before ids are there.
    Waits,
}

/// One block that works, with all it is judged by.
struct Workshop<'a> {
    bench: Bench<'a>,
    working: &'a Working,
    fuels: &'a BTreeMap<ItemTypeId, Burns>,
    recipes: &'a RecipeTable,
}

impl Workshop<'_> {
    /// What the block, which holds `held` and is at `work`, does next. `work` is of the recipe it makes now.
    fn next(
        &self,
        held: &Inventory,
        work: &mut WorkRecord,
        drawn: Drawn,
        new_id: &mut dyn FnMut() -> Option<ItemId>,
    ) -> Next {
        let made = self.made(held);
        let name = made.as_ref().map_or("", |(recipe, _)| stored_name(recipe));
        if made.is_none() || work.recipe != name {
            name.clone_into(&mut work.recipe);
            work.done = 0;
        }
        let Some((recipe, fit)) = made else {
            return Next::Goes { rate: 0, need: 0 };
        };
        let need = u64::from(recipe.takes_ms.map_or(self.working.takes, ticks_of_ms)) * PER_TICK;
        let mut room = self.bench.has_room(held, (recipe, &fit));
        if room && work.done >= need {
            match self.bench.make(held, (recipe, &fit), drawn, &mut *new_id) {
                Ok((ops, after)) => {
                    work.done = 0;
                    return Next::Does(ops, after);
                }
                Err(Rejected::NoIds) => return Next::Waits,
                Err(_) => room = false,
            }
        }
        if room && work.burning == 0 {
            match self.light(held, (recipe, &fit), new_id) {
                Ok(Some((ticks, ops, after))) => {
                    (work.burning, work.burns) = (ticks, ticks);
                    return Next::Does(ops, after);
                }
                Ok(None) => {}
                Err(_) => return Next::Waits,
            }
        }
        let speed = i64::try_from(self.working.speed).unwrap_or(i64::MAX);
        let rate = if !room || (work.done == 0 && self.is_out(work)) {
            // What has no room for its result keeps its work, whatever burns.
            0
        } else if self.is_out(work) {
            // Comes undone twice as fast as it is done.
            -2 * speed
        } else {
            speed
        };
        Next::Goes { rate, need }
    }

    /// Whether it needs a fire and has none.
    fn is_out(&self, work: &WorkRecord) -> bool {
        self.working.fuel.is_some() && work.burning == 0
    }

    /// The recipe that what lies in the input makes: of several, one that what is there lets be made.
    fn made(&self, held: &Inventory) -> Option<(&Recipe, Fit)> {
        let laid = self.bench.laid(held)?;
        let first = laid.iter().flatten().next()?;
        let numbers = self.working.taking.get(&first.item)?;
        let grid = Grid {
            columns: self.working.columns,
            places: &laid,
        };
        let may = |recipe: &Recipe, fit: &Fit| self.bench.may_hand_on(held, (recipe, fit));
        let (number, fit) = self.recipes.made_among(numbers, grid, may)?;
        Some((self.recipes.get(number)?, fit))
    }

    /// The first thing there that burns, lit for `made`: how long it does, the operations, and what is held
    /// after. `None` when nothing may be; an error for want of ids.
    fn light(
        &self,
        held: &Inventory,
        made: (&Recipe, &Fit),
        new_id: &mut dyn FnMut() -> Option<ItemId>,
    ) -> Result<Option<(u32, Vec<ItemOp>, Inventory)>, Rejected> {
        for slot in self.working.fuel.clone().into_iter().flatten() {
            let Some(stack) = held.get(slot).filter(|stack| !stack.holds_stacks()) else {
                continue;
            };
            let item = self.bench.items.id_of(&stack.name);
            let Some(&(ticks, leaves)) = item.and_then(|item| self.fuels.get(&item)) else {
                continue;
            };
            match self.bench.burn(held, (slot, leaves), &mut *new_id) {
                // What it leaves may take the place of what is to be made: another may leave nothing.
                Ok((ops, after)) if self.bench.has_room(&after, made) => {
                    return Ok(Some((ticks, ops, after)));
                }
                Err(Rejected::NoIds) => return Err(Rejected::NoIds),
                Ok(_) | Err(_) => {}
            }
        }
        Ok(None)
    }
}

/// Whether `work` says nothing: nothing done, nothing that burns.
fn is_nothing(work: &WorkRecord) -> bool {
    work.done == 0 && work.burning == 0
}

/// The name of `recipe` as a record keeps it: none for one too long to be stored.
fn stored_name(recipe: &Recipe) -> &str {
    if recipe.name.len() > MAX_WORK_NAME_LEN {
        ""
    } else {
        &recipe.name
    }
}

/// `work` at the date `to`, having gone on as `rate` says.
fn advance(work: &mut WorkRecord, (rate, need): (i64, u64), to: u64) {
    let ticks = to.saturating_sub(work.at);
    let moved = rate.unsigned_abs().saturating_mul(ticks);
    work.done = if rate > 0 {
        work.done.saturating_add(moved).min(need)
    } else {
        work.done.saturating_sub(moved)
    };
    let burnt = u32::try_from(ticks).unwrap_or(u32::MAX);
    work.burning = work.burning.saturating_sub(burnt);
    if work.burning == 0 {
        work.burns = 0;
    }
    work.at = work.at.max(to);
}

/// The date the recipe is done, or undone, at that `rate`.
fn ends(work: &WorkRecord, (rate, need): (i64, u64)) -> Option<u64> {
    let left = if rate > 0 {
        need.saturating_sub(work.done)
    } else {
        work.done
    };
    let ticks = left.checked_div(rate.unsigned_abs())?;
    let ticks = ticks + u64::from(!left.is_multiple_of(rate.unsigned_abs()));
    Some(work.at.saturating_add(ticks))
}

/// What a tick of the blocks that work in a realm goes by.
struct Turn<'a> {
    now: u64,
    realm: RealmId,
    /// How many events may still be gone through in the tick, all realms together.
    room: &'a mut usize,
    world: &'a VoxelWorld,
    blocks: &'a BlockRegistry,
    kinds: &'a WorkingBlocks,
    containers: &'a mut Containers,
    stored: &'a mut BlockWork,
    works: &'a mut Works,
}

/// What blocks work in.
#[derive(QueryData)]
#[query_data(mutable)]
pub(crate) struct WorkedLand {
    world: Option<&'static RealmBlocks>,
    stored: Option<&'static mut BlockWork>,
    containers: &'static mut Containers,
    works: &'static mut Works,
    holds: &'static mut EditHolds,
}

/// One tick of the blocks that work, in each realm: those whose container somebody changed, those that came with their
/// chunk, and those with an event due, then the blocks that show what they do.
pub(super) fn run_works(
    (clock, limits, kinds): (
        Res<'_, WorldClock>,
        Res<'_, WorksLimits>,
        Res<'_, WorkingBlocks>,
    ),
    blocks: Option<Res<'_, Blocks>>,
    mut realms: Realms<'_, '_, WorkedLand>,
    mut system: ItemSystem<'_, '_>,
    mut turns: Local<'_, Turns>,
) {
    let Some(blocks) = blocks else {
        return;
    };
    // Nothing is made that could not be journaled: what is due then is done once it can be.
    if !system.saves.accepts_edits() {
        return;
    }
    let mut room = limits.changes_per_tick;
    for realm in turns.of(&realms) {
        if let Some(land) = realms.get_mut(realm) {
            let by = (clock.ticks(), &**blocks, &*kinds);
            work_in((land, realm), by, &mut system, &mut room);
        }
    }
}

/// [`run_works`] in one realm, `room` being how many events the tick may still go through.
fn work_in(
    (land, realm): (WorkedLandItem<'_, '_>, RealmId),
    (now, blocks, kinds): (u64, &BlockRegistry, &WorkingBlocks),
    system: &mut ItemSystem<'_, '_>,
    room: &mut usize,
) {
    let WorkedLandItem {
        world: Some(world),
        stored: Some(mut stored),
        mut containers,
        mut works,
        mut holds,
    } = land
    else {
        return;
    };
    let mut turn = Turn {
        now,
        realm,
        room,
        world,
        blocks,
        kinds,
        containers: &mut containers,
        stored: &mut stored,
        works: &mut works,
    };
    for cell in turn.stored.take_left() {
        turn.works.forget(cell);
    }
    for cell in turn.stored.take_arrived() {
        turn.works.waiting.insert(cell);
    }
    for (cell, changed) in turn.containers.take_touched() {
        // One that waits goes on from its record, below, and one at work as it was going.
        let known = turn.works.waiting.contains(&cell) || turn.works.courses.contains_key(&cell);
        if changed || !known {
            turn.works.waiting.remove(&cell);
            system.work_at(&mut turn, cell, Since::Now);
        }
    }
    for cell in std::mem::take(&mut turn.works.waiting) {
        let loaded = world.chunk(cell.chunk()).is_some();
        if !loaded || turn.stored.get(cell).is_none() || turn.containers.is_unreadable(cell) {
            continue;
        }
        if *turn.room > 0 && turn.containers.get(cell).is_some() {
            system.work_at(&mut turn, cell, Since::Record);
        } else {
            turn.containers.want(cell);
            turn.works.waiting.insert(cell);
        }
    }
    while *turn.room > 0
        && let Some((date, cell)) = turn.works.due(turn.now)
    {
        system.work_at(&mut turn, cell, Since::Event(date));
    }
    turn.show(&mut holds, &mut system.saves);
}

impl Turn<'_> {
    /// Asks for the blocks to be turned into the state that shows what they do, until each is. The record of one
    /// at nothing goes only then: whatever stops the server before, its block is looked at again.
    fn show(&mut self, holds: &mut EditHolds, saves: &mut ChunkSaves) {
        for (cell, works) in std::mem::take(&mut self.works.turning) {
            let there = self.world.cell(cell).map(|held| held.first);
            let working = there.and_then(|block| Some((block, self.kinds.of(block, self.blocks)?)));
            let Some((block, (_, working))) = working else {
                continue;
            };
            let shows = working.showing(block, works, self.blocks);
            let shows = shows.filter(|_| !working.shown.is_empty());
            if let Some(shows) = shows.filter(|&shows| shows != self.blocks.canonical(block)) {
                holds.turned.push((cell, block, shows));
                self.works.turning.insert(cell, works);
            } else if !self.works.courses.contains_key(&cell)
                && self.stored.get(cell).is_some_and(is_nothing)
            {
                self.stored.clear(cell, &mut saves.of_mut(self.realm));
            }
        }
    }
}

impl ItemSystem<'_, '_> {
    /// The work of the block of `cell` gone on with up to now, from when `since` says: its events one after
    /// the other, as many as there is room for, the first in any case.
    fn work_at(&mut self, turn: &mut Turn<'_>, cell: BlockPos, since: Since) {
        let there = turn.world.cell(cell).map(|held| held.first);
        let working = there.and_then(|block| turn.kinds.of(block, turn.blocks));
        let (Some((kind, working)), Some(held)) = (working, turn.containers.get(cell)) else {
            turn.works.forget(cell);
            return;
        };
        let before = turn.works.courses.get(&cell).copied();
        // An action that was refused, or a look at it.
        let seen = |before: Course| before.revision == held.revision() && !before.behind;
        if since == Since::Now && before.is_some_and(seen) {
            return;
        }
        let (Some(items), Some(recipes), Some(ids)) = (&self.items, &self.recipes, &mut self.ids)
        else {
            turn.works.forget(cell);
            return;
        };
        let shop = Workshop {
            bench: Bench {
                realm: turn.realm,
                cell,
                items,
                input: working.input.clone(),
                output: working.output.clone(),
            },
            working,
            fuels: &turn.kinds.fuels,
            recipes,
        };
        let (mut held, mut revision) = (held.clone(), held.revision());
        let saved = turn.stored.get(cell);
        let mut work = saved.cloned().unwrap_or_else(|| WorkRecord {
            at: turn.now,
            ..WorkRecord::default()
        });
        let going = before.map_or((0, 0), |before| (before.rate, before.need));
        match since {
            Since::Record => {}
            // Its events are those of its record, which it has still to go through.
            Since::Event(_) if before.is_some_and(|before| before.behind) => {}
            Since::Event(date) => advance(&mut work, going, date),
            Since::Now => advance(&mut work, going, turn.now),
        }
        let mut changed = false;
        let mut course = loop {
            let next = shop.next(&held, &mut work, self.chances.next(), &mut || {
                ids.allocate()
            });
            *turn.room = turn.room.saturating_sub(1);
            match next {
                Next::Does(ops, after) => {
                    // Never refused here: the saves accept edits, and only a reply halts them.
                    if !ops.into_iter().all(|op| self.saves.record_item_op(op)) {
                        turn.works.forget(cell);
                        return;
                    }
                    held = after;
                    changed = true;
                }
                Next::Goes { rate, need } => {
                    let burnt =
                        (work.burning > 0).then(|| work.at.saturating_add(u64::from(work.burning)));
                    let next = ends(&work, (rate, need)).into_iter().chain(burnt).min();
                    match next {
                        Some(date) if date <= turn.now => {
                            advance(&mut work, (rate, need), date);
                            changed = true;
                        }
                        next => {
                            break Course {
                                rate,
                                need,
                                next,
                                works: if working.fuel.is_some() {
                                    work.burning > 0
                                } else {
                                    rate > 0
                                },
                                ..Course::default()
                            };
                        }
                    }
                }
                Next::Waits => {
                    break Course {
                        next: Some(turn.now.saturating_add(TRIED_AGAIN)),
                        works: work.burning > 0,
                        ..Course::default()
                    };
                }
            }
            if *turn.room == 0 {
                break Course {
                    next: Some(turn.now.saturating_add(1)),
                    behind: true,
                    works: working.fuel.is_none() || work.burning > 0,
                    ..Course::default()
                };
            }
        };
        if let Some(inventory) = turn.containers.worked(cell) {
            inventory.take_on(held);
            revision = inventory.revision();
        }
        course.revision = revision;
        // At nothing, and nothing to wait for.
        let idle = is_nothing(&work) && course.next.is_none();
        let same = before.is_some_and(|before| {
            let as_before = Course { revision, ..before };
            as_before == course && !changed && !course.behind
        });
        let same = same && saved.is_some_and(|saved| saved.recipe == work.recipe);
        // The record of one at nothing goes once its block shows it (`Turn::show`): at once if it does.
        let written = if idle { saved.is_some() } else { !same };
        if written {
            let mut saves = self.saves.of_mut(turn.realm);
            turn.stored.set(cell, kind, work, &mut saves);
        }
        turn.works.turning.insert(cell, course.works);
        turn.works.follow(cell, (!idle).then_some(course));
    }
}

/// How a value of a screen moves: from one number to another, between two dates.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Line {
    from: i32,
    to: i32,
    since: u64,
    until: u64,
}

impl Line {
    fn flat(at: i32) -> Self {
        Self {
            from: at,
            to: at,
            since: 0,
            until: 0,
        }
    }

    /// How far it is at `now`, and the ticks it goes on for.
    fn at(self, now: u64) -> (i32, u32) {
        let left = u32::try_from(self.until.saturating_sub(now)).unwrap_or(u32::MAX);
        let length = self.until.saturating_sub(self.since);
        if left == 0 || length == 0 {
            return (self.to, 0);
        }
        let gone = now.saturating_sub(self.since);
        (between((self.from, self.to), gone, length), left)
    }
}

/// The number as far between two as `part` is of `whole`.
fn between((from, to): (i32, i32), part: u64, whole: u64) -> i32 {
    let span = i128::from(to) - i128::from(from);
    let moved = (span * i128::from(part.min(whole))).checked_div(i128::from(whole));
    i32::try_from(i128::from(from) + moved.unwrap_or(0)).unwrap_or(to)
}

/// How the values that show the work of a block move: how much is done, and how much is left to burn.
fn lines(working: &Working, at: Option<(&WorkRecord, Course)>) -> [Option<(u8, Line)>; 2] {
    let done = working.done.map(|gauge| {
        let bounds = (gauge.min, gauge.max);
        let line = at.map(|(work, course)| {
            let from = between(bounds, work.done, course.need);
            match ends(work, (course.rate, course.need)) {
                Some(until) => Line {
                    from,
                    to: if course.rate > 0 {
                        gauge.max
                    } else {
                        gauge.min
                    },
                    since: work.at,
                    until,
                },
                None => Line::flat(from),
            }
        });
        (gauge.value, line.unwrap_or(Line::flat(gauge.min)))
    });
    let burning = working.burning.map(|gauge| {
        let line = at.map(|(work, _)| Line {
            from: between(
                (gauge.min, gauge.max),
                work.burning.into(),
                work.burns.into(),
            ),
            to: gauge.min,
            since: work.at,
            until: work.at.saturating_add(work.burning.into()),
        });
        (gauge.value, line.unwrap_or(Line::flat(gauge.min)))
    });
    [done, burning]
}

/// What a player's link was last told of the work of the block it has open.
#[derive(Component, Debug)]
pub(super) struct CourseTold {
    session: u16,
    lines: [Option<(u8, Line)>; 2],
}

/// Tells each player how the values that show the work of the block it has open move, when that changes:
/// their screen moves them meanwhile.
pub(super) fn tell_courses(
    mut players: Query<
        '_,
        '_,
        (
            Entity,
            &ScreenSession,
            &ControlledBy,
            &InRealm,
            Option<&mut CourseTold>,
        ),
    >,
    mut links: Query<'_, '_, (&mut MessageSender<UiToClient>, Option<&ChunkStream>)>,
    (clock, kinds, blocks): (
        Res<'_, WorldClock>,
        Res<'_, WorkingBlocks>,
        Option<Res<'_, Blocks>>,
    ),
    realms: Realms<
        '_,
        '_,
        (
            Option<&'static RealmBlocks>,
            Option<&'static BlockWork>,
            &'static Works,
        ),
    >,
    mut commands: Commands<'_, '_>,
) {
    let Some(blocks) = blocks else {
        return;
    };
    for (player, session, controlled, &InRealm(realm), told) in &mut players {
        let Some((number, cell)) = session.container() else {
            continue;
        };
        let Some((Some(world), Some(stored), works)) = realms.get(realm) else {
            continue;
        };
        let there = world.cell(cell).map(|held| held.first);
        let Some((_, working)) = there.and_then(|block| kinds.of(block, &blocks)) else {
            continue;
        };
        let course = works.courses.get(&cell).copied();
        let now = lines(working, stored.get(cell).zip(course));
        let before = (told.as_deref())
            .filter(|told| told.session == number)
            .map(|told| told.lines);
        if before == Some(now) {
            continue;
        }
        let Ok((mut sender, stream)) = links.get_mut(controlled.owner) else {
            continue;
        };
        if stream.is_some_and(ChunkStream::cut_off) {
            continue;
        }
        for (at, line) in now.into_iter().enumerate() {
            let known = before.and_then(|before| before.get(at).copied().flatten());
            let Some((value, line)) = line.filter(|_| known != line) else {
                continue;
            };
            let (from, ticks) = line.at(clock.ticks());
            sender.send::<UiChannel>(UiToClient::ScreenCourse {
                session: number,
                value,
                from,
                to: line.to,
                ticks,
            });
        }
        let now = CourseTold {
            session: number,
            lines: now,
        };
        match told {
            Some(mut told) => *told = now,
            None => {
                commands.entity(player).insert(now);
            }
        }
    }
}

#[cfg(test)]
mod tests;
