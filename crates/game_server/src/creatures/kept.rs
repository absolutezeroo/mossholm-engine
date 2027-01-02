//! What of the creatures the world's database holds (ADR 0096): one row each, in the chunk it stands in. The
//! server knows from the opening which chunks have some; it reads those of a chunk once that is loaded, and
//! brings each back where it stood, with its gauges and what lasts on it as time left them.
//!
//! A row is written when its creature comes to be, goes into another chunk, is left behind by the players or
//! leaves the memory, and every `creature_save_interval_ticks` while it lives: one that waits costs nothing. A
//! row that cannot be brought back, for its kind is no pack's any more or its place is taken, stays as it is.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use bevy::prelude::*;
use game_persistence::{
    ChunkKey, CreatureIndex, CreatureKey, CreatureRecord, CreatureWrite, DbError, LandGiven,
    PendingCreatureLoad, RealmId, StoredCreatures, StoredGauge,
};
use game_protocol::{CreatureId, MoveInput};
use game_sim::{
    Blocks, Bodies, CLING_REACH, Collide, Doing, Modes, MoveState, TICK_HZ, VoxelWorld, faced_side,
    move_aabb, overlaps_solid,
};
use game_voxel::{BlockPos, ChunkPos, SubBlockPos};

use super::statuses::Lasts;
use super::stocks::Lacks;
use super::{
    Came, Comes, CreatureLimits, Creatures, DEFAULT_CREATURE_SAVE_INTERVAL, DEFAULT_CREATURES_MOST,
    Kind, Kinds, Land, floor_near, traits,
};
use crate::gauges::{BodyRules, StatusKinds};
use crate::inventory::StackData;
use crate::realm::{MainState as _, RealmBlocks, RealmChunk, Realms, begins_beside_main};
use crate::world::{ChunkSaves, WorldClock, WorldLoads};

/// The longest a creature is taken to have been away, in ticks: a day of twenty minutes. One found again after
/// weeks is hungry, not starved.
const AWAY_AT_MOST: u64 = 20 * 60 * TICK_HZ as u64;
/// The ticks before a read that failed is asked again.
const READ_AGAIN: u64 = TICK_HZ as u64;

/// What the database has of a creature.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Row {
    pub key: CreatureKey,
    /// The chunk its row is in; `None`: it has none yet.
    chunk: Option<ChunkPos>,
    /// The world's clock when it came to be.
    born: u64,
    /// The one it came with or was born of.
    pub mother: Option<CreatureKey>,
    /// The world's clock when it became the kind it is.
    pub became: u64,
    /// How much sooner than its kind says it grows, for what was done to it, in ticks of that clock.
    pub sooner: u64,
    /// What its colours and its size are drawn from, when it has that from a parent.
    pub coat: Option<u8>,
    /// The tick by which its row is to be written; `None`: it says how it is.
    due: Option<u64>,
}

/// The highest number ever given to a row: the database has the rows of every realm by these numbers, so they are
/// counted for the server.
#[derive(Default, Debug)]
pub(super) struct RowNumbers(Arc<AtomicI64>);

impl RowNumbers {
    fn from(last: i64) -> Self {
        Self(Arc::new(AtomicI64::new(last)))
    }

    /// The same count, for another realm.
    fn shared(&self) -> Self {
        Self(Arc::clone(&self.0))
    }

    /// `None` once every number was given.
    fn next(&self) -> Option<CreatureKey> {
        let last = self.0.load(Ordering::Relaxed);
        let key = last.checked_add(1).and_then(CreatureKey::new)?;
        // Alone to count: what changes creatures has those of every realm.
        self.0.store(key.get(), Ordering::Relaxed);
        Some(key)
    }
}

/// A count of its own from there on: a copy of creatures is another world's.
impl Clone for RowNumbers {
    fn clone(&self) -> Self {
        Self::from(self.0.load(Ordering::Relaxed))
    }
}

impl PartialEq for RowNumbers {
    fn eq(&self, other: &Self) -> bool {
        self.0.load(Ordering::Relaxed) == other.0.load(Ordering::Relaxed)
    }
}

/// The rows of those of a realm.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Kept {
    /// The realm they are in.
    pub realm: RealmId,
    /// The chunks that have rows which are not here.
    stored: BTreeSet<ChunkPos>,
    /// Those of them that are loaded: their rows are to be read.
    wanted: BTreeSet<ChunkPos>,
    numbers: RowNumbers,
    /// Those that are here, by their numbers: a row that is read is never one more of them.
    here: BTreeMap<CreatureKey, CreatureId>,
    /// Those whose row is to be written, the first first.
    due: BTreeSet<(u64, CreatureId)>,
    /// How long one lives before its row is written again, in ticks.
    pub every: u64,
    /// How many there are in the realm at most, for those that are born: what the others leave it.
    pub most: usize,
    /// The land that was given its creatures.
    given: BTreeSet<LandGiven>,
    /// Of that, what is not recorded yet.
    gives: Vec<LandGiven>,
    /// The rows of those that are no more, not recorded yet.
    dropped: Vec<CreatureWrite>,
    /// What is missing in the regions of land.
    pub lacks: Lacks,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            realm: RealmId::MAIN,
            stored: BTreeSet::new(),
            wanted: BTreeSet::new(),
            numbers: RowNumbers::default(),
            here: BTreeMap::new(),
            due: BTreeSet::new(),
            every: DEFAULT_CREATURE_SAVE_INTERVAL.into(),
            most: DEFAULT_CREATURES_MOST as usize,
            given: BTreeSet::new(),
            gives: Vec::new(),
            dropped: Vec::new(),
            lacks: Lacks::default(),
        }
    }
}

impl Kept {
    /// Which one that is here has the number `key`.
    pub fn id_of(&self, key: CreatureKey) -> Option<CreatureId> {
        self.here.get(&key).copied()
    }
}

/// What was read of a realm's creatures, as they have it: made off the tick, as it grows with the land people went to.
#[derive(Default, Debug)]
pub(crate) struct StoredIndex {
    chunks: BTreeSet<ChunkPos>,
    given: BTreeSet<LandGiven>,
    lacks: Lacks,
}

impl From<CreatureIndex> for StoredIndex {
    fn from(index: CreatureIndex) -> Self {
        let CreatureIndex {
            chunks,
            last: _,
            given,
            lacks,
        } = index;
        Self {
            chunks: chunks.into_iter().map(ChunkKey::pos).collect(),
            given: given.into_iter().collect(),
            lacks: Lacks::stored(lacks),
        }
    }
}

impl Creatures {
    /// None yet, in `realm`: they and their rows are counted with these.
    fn beside(&self, realm: RealmId) -> Self {
        Self {
            numbers: self.numbers.shared(),
            kept: Kept {
                realm,
                numbers: self.kept.numbers.shared(),
                ..Kept::default()
            },
            ..Self::default()
        }
    }

    /// `creatures` are those of the main realm, and a realm that opens later begins without any: their numbers, and
    /// those of their rows, are one count.
    pub(crate) fn begin(world: &mut World, creatures: Self) {
        world.insert_main(creatures);
        begins_beside_main::<Self>(world, |realm, main| main.beside(realm));
    }

    /// Of a realm that `index` was read of, none of them read yet, at the world's clock's time.
    pub fn stored_as(index: CreatureIndex, clock: WorldClock) -> Self {
        let mut creatures = Self::default();
        creatures.kept.numbers = RowNumbers::from(index.last);
        creatures.stored(index.into(), clock);
        creatures
    }

    /// These, none yet, are of a realm that `index` was read of: as [`Self::stored_as`], but for the numbers of the rows, which
    /// are counted for all the realms and went on since.
    pub(crate) fn stored(&mut self, index: StoredIndex, clock: WorldClock) {
        self.now = clock.ticks();
        self.clock = clock.ticks();
        self.kept.stored = index.chunks;
        self.kept.given = index.given;
        self.kept.lacks = index.lacks;
    }

    /// `chunk` is in the world from now on: its creatures, if it has some, are to be read, and its land may be
    /// given some.
    pub(crate) fn arrived(&mut self, chunk: ChunkPos) {
        self.land_came.insert((chunk.x, chunk.z));
        if self.kept.stored.contains(&chunk) {
            self.kept.wanted.insert(chunk);
        }
    }

    /// The row of one more; `None` once every number was given.
    pub(super) fn new_row(&mut self, id: CreatureId) -> Option<Row> {
        let key = self.kept.numbers.next()?;
        self.kept.here.insert(key, id);
        Some(Row {
            key,
            chunk: None,
            born: self.clock,
            mother: None,
            became: self.clock,
            sooner: 0,
            coat: None,
            due: None,
        })
    }

    /// The row of `from`, if it has one, is that of `to` from now on, which became the kind it is at the time `became`.
    pub(super) fn hand_row(&mut self, from: CreatureId, to: CreatureId, became: u64) {
        let row = self.all.get_mut(&from).and_then(|it| it.row.take());
        let Some(mut row) = row else {
            return;
        };
        if let Some(due) = row.due.take() {
            self.kept.due.remove(&(due, from));
        }
        (row.became, row.sooner) = (became, 0);
        self.kept.here.insert(row.key, to);
        if let Some(creature) = self.all.get_mut(&to) {
            creature.row = Some(row);
        }
        self.write_by(to, self.now);
    }

    /// The row of `id`, if it has one, is written at the tick `at` or before.
    pub(super) fn write_by(&mut self, id: CreatureId, at: u64) {
        let row = self.all.get_mut(&id).and_then(|it| it.row.as_mut());
        let Some(row) = row.filter(|row| row.due.is_none_or(|due| due > at)) else {
            return;
        };
        if let Some(due) = row.due.replace(at) {
            self.kept.due.remove(&(due, id));
        }
        self.kept.due.insert((at, id));
    }

    /// `id` lives from now on: its row is written now and then.
    pub(super) fn writes_as_it_lives(&mut self, id: CreatureId) {
        // Not all at once: those of a place woke together.
        let at = self.now + self.kept.every + u64::from(id.0 % 64);
        self.write_by(id, at);
    }

    /// `id` is about to leave the memory with `chunk`: what is to be written of it, if its row says otherwise.
    pub(super) fn leaves(
        &mut self,
        id: CreatureId,
        chunk: ChunkPos,
        kinds: &Kinds,
    ) -> Option<CreatureWrite> {
        let row = self.all.get(&id)?.row?;
        self.kept.here.remove(&row.key);
        self.kept.stored.insert(chunk);
        let due = row.due?;
        self.kept.due.remove(&(due, id));
        self.write(id, chunk, kinds)
    }

    /// The row of `id`, which is no more, goes.
    pub(super) fn drop_row(&mut self, id: CreatureId, row: Option<Row>) {
        let Some(row) = row else {
            return;
        };
        self.kept.here.remove(&row.key);
        if let Some(due) = row.due {
            self.kept.due.remove(&(due, id));
        }
        self.kept.dropped.push(CreatureWrite {
            key: row.key,
            from: (row
                .chunk
                .and_then(|chunk| ChunkKey::of(self.kept.realm, chunk)))
            .into_iter()
            .collect(),
            now: None,
        });
    }

    /// The rows of `chunk`, which leaves the memory, are not to be read any more.
    pub(super) fn row_unwanted(&mut self, chunk: ChunkPos) {
        self.kept.wanted.remove(&chunk);
    }

    /// What is written of `id` as it is now, in `chunk`. Its row says so from then on. `None` for one that is
    /// not kept.
    pub(super) fn write(
        &mut self,
        id: CreatureId,
        chunk: ChunkPos,
        kinds: &Kinds,
    ) -> Option<CreatureWrite> {
        let (now, clock, realm) = (self.now, self.clock, self.kept.realm);
        let creature = self.all.get_mut(&id)?;
        let kind = kinds.get(creature.kind)?;
        let gauges = (0..).zip(&kind.rules.measures);
        let gauges = gauges
            .map(|(number, (name, _))| StoredGauge {
                gauge: name.to_string(),
                value: creature.mind.gauge(&kind.rules, number, now),
            })
            .collect();
        let (at, yaw) = (creature.state.pos, creature.input.yaw);
        let row = creature.row.as_mut()?;
        if let Some(due) = row.due.take() {
            self.kept.due.remove(&(due, id));
        }
        let record = CreatureRecord {
            kind: kind.name.as_str().to_owned(),
            at,
            yaw,
            born: row.born,
            saved: clock,
            mother: row.mother,
            became: row.became,
            sooner: row.sooner,
            home: creature.mind.home(),
            gauges,
            trusts: creature.mind.trusts().to_vec(),
            statuses: creature.lasts.rows(now),
            coat: row.coat,
            traits: creature.born.clone(),
            data: creature.data.as_ref().map(|data| data.bytes().to_vec()),
        };
        let from = row.chunk.replace(chunk);
        Some(CreatureWrite {
            key: row.key,
            from: (from.and_then(|chunk| ChunkKey::of(realm, chunk)))
                .into_iter()
                .collect(),
            now: Some((ChunkKey::of(realm, chunk)?, record)),
        })
    }

    /// The rows to be written by the tick `until`.
    fn due(&mut self, until: u64, kinds: &Kinds) -> Vec<CreatureWrite> {
        let due = self.kept.due.range(..=(until, CreatureId(u32::MAX)));
        let due: Vec<CreatureId> = due.map(|(_, id)| *id).collect();
        let mut writes = std::mem::take(&mut self.kept.dropped);
        for id in due {
            let Some(creature) = self.all.get(&id) else {
                continue;
            };
            let (chunk, lives) = (creature.chunk, creature.thinks.is_some());
            writes.extend(self.write(id, chunk, kinds));
            // The final save's is the last.
            if lives && until < u64::MAX {
                self.writes_as_it_lives(id);
            }
        }
        writes
    }

    /// Records all that is to be written by the tick `until`.
    fn record(&mut self, until: u64, kinds: &Kinds, world: &VoxelWorld, saves: &mut ChunkSaves) {
        let realm = self.kept.realm;
        let loaded = |chunk: RealmChunk| chunk.realm == realm && world.chunk(chunk.pos).is_some();
        for write in self.due(until, kinds) {
            saves.record_creature(write, loaded);
        }
        saves.record_land_given(self.kept.gives.drain(..));
        saves.record_land_lacks(self.kept.lacks.take_changed());
    }

    /// Whether the land `given` was given its creatures.
    pub(super) fn was_given(&self, given: &LandGiven) -> bool {
        self.kept.given.contains(given)
    }

    /// It was, from now on.
    pub(super) fn gives(&mut self, given: LandGiven) {
        if self.kept.given.insert(given.clone()) {
            self.kept.gives.push(given);
        }
    }

    /// The creatures the database has in `chunk` come back, but for those that cannot.
    fn come_back(
        &mut self,
        chunk: ChunkPos,
        found: StoredCreatures,
        (kinds, statuses): (&Kinds, &StatusKinds),
        land: Land<'_>,
    ) {
        let StoredCreatures {
            creatures,
            mut left,
        } = found;
        for (key, record) in creatures {
            // Its row is older than it: it went elsewhere since.
            if self.kept.here.contains_key(&key) {
                continue;
            }
            let came = self.comes_back(chunk, key, &record, (kinds, statuses), land);
            if came.is_none() {
                left += 1;
            }
        }
        self.kept.wanted.remove(&chunk);
        if left == 0 {
            self.kept.stored.remove(&chunk);
        } else {
            debug!(
                ?chunk,
                left,
                "creatures stay asleep in the database: no pack has their kind, or they have no room"
            );
        }
    }

    fn comes_back(
        &mut self,
        chunk: ChunkPos,
        key: CreatureKey,
        record: &CreatureRecord,
        (kinds, statuses): (&Kinds, &StatusKinds),
        land: Land<'_>,
    ) -> Option<()> {
        let id = kinds.named(&record.kind)?;
        let kind = kinds.get(id)?;
        let feet = place_again(land, kind, record.at)?;
        let away = self.clock.saturating_sub(record.saved).min(AWAY_AT_MOST);
        let left = self.now.saturating_sub(away);
        let mut held = kind.rules.gauges.held(left, |number| {
            let (name, _) = kind.rules.measures.get(number)?;
            let gauge = (record.gauges.iter()).find(|stored| *stored.gauge == **name)?;
            Some(gauge.value)
        });
        let lasts = Lasts::stored(&record.statuses, self.now, away);
        let seed = key.get().unsigned_abs();
        let traits = traits::worked(&kind.rules, &record.traits, seed);
        // What raises a highest value counts from the first, or what is over the plain one is lost; and it went at its pace.
        let mut raises = lasts.raises(&kind.rules, statuses);
        raises.paces = traits::paces(&kind.rules, &traits);
        if !lasts.is_empty() || !raises.paces.is_empty() {
            kind.rules.gauges.set_sway(&mut held, raises, left);
        }
        // They went on since, as for one that stands still.
        kind.rules.gauges.step(&mut held, Doing::STILL, left);
        let comes = Comes {
            feet,
            yaw: record.yaw,
            passing: None,
        };
        let number = self.put((id, held), comes)?;
        self.kept.here.insert(key, number);
        if let Some(creature) = self.all.get_mut(&number) {
            let holds = holds_again(land, kind, (feet, record.yaw));
            creature.state.movement.prev_modes = holds;
            creature.input.modes = holds & MoveInput::CLING;
            creature.mind.remembers(record.trusts.clone(), record.home);
            creature.data = record.data.clone().map(StackData::new);
            creature.row = Some(Row {
                key,
                chunk: Some(chunk),
                born: record.born,
                mother: record.mother,
                became: record.became,
                sooner: record.sooner,
                coat: record.coat,
                due: None,
            });
            creature.born.clone_from(&record.traits);
            creature.mind.takes_traits(traits);
        }
        self.takes_up(number, lasts);
        // Until a player is near, its row says how it is: time does the rest at the next load too.
        if feet != record.at {
            self.write_by(number, self.now);
        }
        self.came(number, kind, Came::Back);
        Some(())
    }
}

/// Where one that stood `at` stands now: there, or as near as there is room. One beside what is not loaded is
/// where it was.
fn place_again(land: Land<'_>, kind: &Kind, at: SubBlockPos) -> Option<SubBlockPos> {
    let body = land.bodies.of(Some(&kind.body_in(Default::default())));
    let aabb = body.aabb(at);
    let (low, high) = (aabb.min.block().chunk(), aabb.max.block().chunk());
    let known = (low.x..=high.x).all(|x| {
        (low.y..=high.y)
            .all(|y| (low.z..=high.z).all(|z| land.world.chunk(ChunkPos::new(x, y, z)).is_some()))
    });
    if !known || !overlaps_solid(land.world, land.blocks, aabb) {
        return Some(at);
    }
    let cell = at.block();
    let mut beside: Vec<(i32, i32)> = (-2..=2)
        .flat_map(|x| (-2..=2).map(move |z| (x, z)))
        .collect();
    beside.sort_by_key(|(x, z)| x * x + z * z);
    beside.into_iter().find_map(|(x, z)| {
        let near = BlockPos::new(cell.x.checked_add(x)?, cell.y, cell.z.checked_add(z)?);
        floor_near(land, kind, near)
    })
}

/// What one whose feet are at `feet` and that looks by `yaw` holds on to as it comes back, as its `prev_modes` say it: nothing
/// on the ground, else the side before it, else what is over it. Its row does not say that it held on.
fn holds_again(land: Land<'_>, kind: &Kind, (feet, yaw): (SubBlockPos, u16)) -> u8 {
    let body = land.bodies.of(Some(&kind.body_in(Default::default())));
    if !body.can.has(Modes::CLING) {
        return 0;
    }
    let is_there = |x: i32, y: i32, z: i32| {
        let by = SubBlockPos::new(x * CLING_REACH, y * CLING_REACH, z * CLING_REACH);
        let went = move_aabb(
            land.world,
            land.blocks,
            body.aabb(feet),
            by,
            Collide::Blocks,
        );
        went.hit_x || went.hit_y || went.hit_z
    };
    let (x, z) = faced_side(yaw);
    if is_there(0, -1, 0) {
        0
    } else if is_there(x, 0, z) {
        MoveInput::CLING
    } else if is_there(0, 1, 0) {
        MoveInput::CLING | MoveState::UNDER
    } else {
        0
    }
}

/// How a read of a chunk's rows goes.
#[derive(Debug)]
pub(super) enum Reading {
    Waits(PendingCreatureLoad),
    /// Asked again at this tick.
    Again(u64),
}

/// Brings back the creatures of the chunks that came, and records what is to be written, in each realm.
pub(super) fn keep_creatures(
    mut realms: Realms<'_, '_, (&'static RealmBlocks, &'static mut Creatures)>,
    (blocks, bodies): (Res<'_, Blocks>, Res<'_, Bodies>),
    (kinds, limits, rules): (Res<'_, Kinds>, Res<'_, CreatureLimits>, Res<'_, BodyRules>),
    loads: Option<Res<'_, WorldLoads>>,
    mut saves: ResMut<'_, ChunkSaves>,
    mut reads: Local<'_, BTreeMap<RealmId, Reads>>,
) {
    realms.forget_closed(&mut reads);
    let all = realms.sum(|(_, creatures)| creatures.all.len());
    for &realm in &*realms.numbers() {
        let Some((world, mut creatures)) = realms.get_mut(realm) else {
            continue;
        };
        let creatures = creatures.bypass_change_detection();
        creatures.kept.every = limits.save_interval;
        creatures.kept.most = creatures.most_here(all, limits.most);
        let land = Land {
            world,
            blocks: &blocks,
            bodies: &bodies,
        };
        let reads = reads.entry(realm).or_default();
        creatures.read_those_that_came(reads, loads.as_deref(), (&kinds, &rules.statuses), land);
        let now = creatures.now;
        creatures.record(now, &kinds, world, &mut saves);
    }
}

/// The reads of a realm on their way, by chunk.
type Reads = BTreeMap<ChunkPos, Reading>;

impl Creatures {
    /// Moves the read of each chunk whose creatures are to come back one step on.
    fn read_those_that_came(
        &mut self,
        reads: &mut Reads,
        loads: Option<&WorldLoads>,
        known: (&Kinds, &StatusKinds),
        land: Land<'_>,
    ) {
        reads.retain(|chunk, _| self.kept.wanted.contains(chunk));
        let wanted: Vec<ChunkPos> = self.kept.wanted.iter().copied().collect();
        for chunk in wanted {
            let now = self.now;
            let again = Reading::Again(now.saturating_add(READ_AGAIN));
            let reading = match reads.remove(&chunk) {
                Some(Reading::Again(at)) if at > now => Some(Reading::Again(at)),
                Some(Reading::Waits(pending)) => match pending.try_answer() {
                    Err(pending) => Some(Reading::Waits(pending)),
                    Ok(Ok(found)) => {
                        self.come_back(chunk, found, known, land);
                        None
                    }
                    Ok(Err(error @ DbError::Corrupt { .. })) => {
                        warn!(?chunk, %error, "the creatures of a chunk cannot be read: they stay there");
                        self.kept.wanted.remove(&chunk);
                        None
                    }
                    Ok(Err(_)) => Some(again),
                },
                None | Some(Reading::Again(_)) => {
                    match (loads, ChunkKey::of(self.kept.realm, chunk)) {
                        (Some(loads), Some(key)) => {
                            let pending = loads.0.try_load_creatures(key);
                            Some(pending.map_or(again, Reading::Waits))
                        }
                        // No world database: nothing was ever kept.
                        _ => {
                            self.come_back(chunk, StoredCreatures::default(), known, land);
                            None
                        }
                    }
                }
            };
            reads.extend(reading.map(|reading| (chunk, reading)));
        }
    }
}

/// The final save's: every creature as it is.
pub(super) fn keep_creatures_on_stop(
    mut realms: Realms<'_, '_, (&'static RealmBlocks, &'static mut Creatures)>,
    kinds: Res<'_, Kinds>,
    mut saves: ResMut<'_, ChunkSaves>,
) {
    for &realm in &*realms.numbers() {
        if let Some((world, mut creatures)) = realms.get_mut(realm) {
            creatures.record(u64::MAX, &kinds, world, &mut saves);
        }
    }
}

#[cfg(test)]
mod tests;
