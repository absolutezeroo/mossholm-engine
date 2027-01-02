//! The seeded workload of ticks, and the model of what the database must then hold.

use std::collections::{BTreeMap, BTreeSet};
use std::num::{NonZeroU8, NonZeroU16};

use game_persistence::{
    Checkpoint, ChunkBlob, ChunkKey, ColumnKey, CreatureKey, CreatureRecord, CreatureWrite,
    IdentityKey, ItemOp, ItemOwner, ItemSlot, JournalEdit, LandGiven, MAX_WAY_PLACES, MetaChange,
    MetaKey, ModEntry, ModSpace, ModWrite, ModeSave, NewPlayer, PermissionActor, PermissionChange,
    PlayerJoin, PlayerSave, PlayerSession, PlayerSnapshot, RealmId, SURFACE_COLUMNS, SkyRow,
    SkyWrite, Stack, StoredAside, StoredCapability, StoredGauge, StoredGrants, StoredMode,
    StoredPlayer, StoredStack, StoredStatus, StoredTimed, SurfaceEntry, SurfaceWrite, TickBatch,
    TimedRecord, TimedRelease, TimedWrite, WayPlace, WaySave,
};
use game_protocol::{ChunkPayload, EncodedChunk, ItemId, PlayerId};
use game_voxel::{
    BlockId, ChunkPos, ChunkRevision, ChunkStorage, LocalPos, SubBlockPos, Top, WORLD_MAX_Y,
    WORLD_MIN_Y, chunk::ColumnMask,
};

use super::{
    BURST, CELLS, CHECKPOINT_ROWS, CHUNK_CELLS, CHUNKS, GENERATED, MAX_PLAYERS, MIN_PLAYERS,
};

pub(super) fn key(x: i32) -> ChunkKey {
    ChunkKey::main(ChunkPos::new(x, 0, 0)).unwrap()
}

pub(super) fn local(index: u64) -> LocalPos {
    LocalPos::from_index(u16::try_from(index).unwrap()).unwrap()
}

/// splitmix64: a seeded sequence, the same in the child and the parent.
pub(super) struct Rng(pub(super) u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub(super) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// One chunk of the model.
#[derive(Clone)]
pub(super) struct ModelChunk {
    pub(super) storage: ChunkStorage,
    /// Its second layer: the second part of each cell, air for a single block.
    pub(super) parts: ChunkStorage,
    /// Its fluid layer, air for none.
    pub(super) fluids: ChunkStorage,
    pub(super) revision: ChunkRevision,
    /// A checkpoint of it is in the database.
    pub(super) saved: bool,
    /// Journal rows since its last checkpoint.
    rows: usize,
}

/// One player of the model: its identity and what the database holds of it (id, session,
/// snapshot), as a load answers it.
pub(super) struct ModelPlayer {
    pub(super) identity: IdentityKey,
    pub(super) stored: StoredPlayer,
    /// Its stored role and grants, as the permission tables hold them.
    pub(super) role: Option<String>,
    pub(super) grants: BTreeMap<String, Option<i64>>,
}

/// What the cells of a chunk of the model keep of their processes, and when it left the world.
#[derive(Clone, Default)]
pub(super) struct ModelTimed {
    cells: BTreeMap<LocalPos, TimedRecord>,
    released: Option<u64>,
}

impl ModelTimed {
    /// As a load answers it: nothing at all of a chunk without a cell.
    pub(super) fn stored(&self) -> StoredTimed {
        if self.cells.is_empty() {
            return StoredTimed::default();
        }
        StoredTimed {
            cells: self
                .cells
                .iter()
                .map(|(&at, &record)| (at, record))
                .collect(),
            released: self.released,
            unreadable: 0,
        }
    }
}

/// Roles and capabilities the workload's permission changes use.
const ROLES: [&str; 3] = ["moderator", "admin", "builder"];
const CAPABILITIES: [&str; 3] = ["mossholm.fly", "mossholm.teleport", "mymod.warp.use"];
/// Item types, slots a player fills and the most a new stack holds.
const ITEM_NAMES: [&str; 3] = ["ns:one", "ns:two", "ns:three"];
const ITEM_SLOTS: u64 = 8;
const NEW_STACK: u64 = 50;

/// One stack of the model.
#[derive(Clone, Copy)]
struct ModelStack {
    at: ItemSlot,
    name: &'static str,
    quantity: NonZeroU16,
    wear: u16,
    /// The one byte of its data, `None` for a plain stack.
    data: Option<u8>,
}

/// The workload: what the database holds after each tick, and each tick's batch.
pub(super) struct Workload {
    rng: Rng,
    pub(super) chunks: Vec<ModelChunk>,
    /// The players' own sequence: the chunk part draws only from `rng`, so it is the same as
    /// before players were added, whatever they do.
    player_rng: Rng,
    /// Created so far, in id order.
    pub(super) players: Vec<ModelPlayer>,
    /// How many it creates in all.
    planned_players: usize,
    /// The next id to give (`OpenInfo::next_player` of a new world).
    next_player: PlayerId,
    /// The permission changes' own sequence: the chunk and player parts draw
    /// the same numbers as before they were added.
    permission_rng: Rng,
    /// Rows of `permission_audit`: one per change.
    pub(super) audit_rows: i64,
    /// The second parts' own sequence: the other parts draw the same numbers as
    /// before it was added.
    parts_rng: Rng,
    /// The fluids' own sequence, for the same reason.
    fluids_rng: Rng,
    /// The stored sky rows' own sequence (ADR 0042), and each chunk's row.
    sky_rng: Rng,
    pub(super) sky: Vec<Option<SkyRow>>,
    /// The stored surfaces' own sequence (ADR 0046), and each chunk column's row (the
    /// workload's chunks are one a column).
    surface_rng: Rng,
    pub(super) surface: Vec<Option<Vec<SurfaceEntry>>>,
    /// The records' own sequence (ADR 0053), and what each chunk's cells keep.
    timed_rng: Rng,
    pub(super) timed: Vec<ModelTimed>,
    /// The world's clock (ADR 0052), and its own sequence.
    clock_rng: Rng,
    pub(super) clock: u64,
    /// The item operations' own sequence, the stacks, and the next id of the block
    /// the child reserved (a new world's first is 1).
    item_rng: Rng,
    items: BTreeMap<ItemId, ModelStack>,
    next_item: ItemId,
    /// The changes of mode (ADR 0099), on their own sequence.
    modes_rng: Rng,
    ways_rng: Rng,
    /// What mods keep (ADR 0050), and its own sequence.
    mods_rng: Rng,
    mods: BTreeMap<(&'static str, String), Vec<u8>>,
    /// The creatures (ADR 0096), each with the chunk its row is in, the highest number given, the
    /// land given its own, and their own sequence.
    creatures_rng: Rng,
    pub(super) creatures: BTreeMap<CreatureKey, (i32, CreatureRecord)>,
    pub(super) last_creature: i64,
    pub(super) land: BTreeSet<LandGiven>,
}

impl Workload {
    pub(super) fn new(seed: u64) -> Self {
        let chunk = ModelChunk {
            storage: ChunkStorage::Uniform(GENERATED),
            parts: ChunkStorage::Uniform(BlockId::AIR),
            fluids: ChunkStorage::Uniform(BlockId::AIR),
            revision: ChunkRevision(0),
            saved: false,
            rows: 0,
        };
        let mut player_rng = Rng(seed ^ 0x504C_4159_4552);
        let planned_players =
            (MIN_PLAYERS + player_rng.below(MAX_PLAYERS - MIN_PLAYERS + 1)) as usize;
        Self {
            rng: Rng(seed),
            chunks: vec![chunk; CHUNKS as usize],
            player_rng,
            players: Vec::new(),
            planned_players,
            next_player: PlayerId::FIRST,
            permission_rng: Rng(seed ^ 0x5045_524D_4953),
            audit_rows: 0,
            parts_rng: Rng(seed ^ 0x0050_4152_5453),
            fluids_rng: Rng(seed ^ 0x464C_5549_4453),
            sky_rng: Rng(seed ^ 0x0053_4B59),
            sky: vec![None; CHUNKS as usize],
            surface_rng: Rng(seed ^ 0x5355_5246),
            surface: vec![None; CHUNKS as usize],
            timed_rng: Rng(seed ^ 0x0054_494D_4544),
            timed: vec![ModelTimed::default(); CHUNKS as usize],
            clock_rng: Rng(seed ^ 0x0043_4C4F_434B),
            clock: 0,
            item_rng: Rng(seed ^ 0x0049_5445_4D53),
            items: BTreeMap::new(),
            next_item: ItemId::new(1).unwrap(),
            modes_rng: Rng(seed ^ 0x4D4F_4445_5321),
            ways_rng: Rng(seed ^ 0x0057_4159_5321),
            mods_rng: Rng(seed ^ 0x004D_4F44_5321),
            mods: BTreeMap::new(),
            creatures_rng: Rng(seed ^ 0x4352_4541_5453),
            creatures: BTreeMap::new(),
            last_creature: 0,
            land: BTreeSet::new(),
        }
    }

    /// The next tick's batch, applied to the model: its players, then (unless the tick
    /// carries players only) its blocks. Never empty, so every tick passes every kill point.
    pub(super) fn next_batch(&mut self) -> TickBatch {
        self.clock += self.clock_rng.below(4);
        let mut batch = TickBatch {
            clock: Some(self.clock),
            // What is counted from the clock (ADR 0080): here, the clock itself.
            meta: vec![MetaChange {
                key: MetaKey::DayAnchor,
                value: Some(self.clock.to_string()),
            }],
            ..TickBatch::default()
        };
        self.next_players(&mut batch);
        self.next_ways(&mut batch);
        self.next_permissions(&mut batch);
        let has_players = !batch.new_players.is_empty()
            || !batch.joins.is_empty()
            || !batch.player_saves.is_empty();
        // A tick in which no block changed, but players did.
        if has_players && self.player_rng.below(8) == 0 {
            return batch;
        }
        self.next_chunks(&mut batch);
        self.next_sky(&mut batch);
        self.next_surface(&mut batch);
        self.next_timed(&mut batch);
        self.next_items(&mut batch);
        self.next_modes(&mut batch);
        self.next_mods(&mut batch);
        self.next_creatures(&mut batch);
        batch
    }

    /// The creatures whose row is in chunk `x`, as its load reads them.
    pub(super) fn creatures_in(&self, x: i32) -> Vec<(CreatureKey, CreatureRecord)> {
        (self.creatures.iter())
            .filter(|(_, (chunk, _))| *chunk == x)
            .map(|(&key, (_, record))| (key, record.clone()))
            .collect()
    }

    /// Up to four creatures that come with a piece of land, go over into another chunk, are
    /// written where they are, or are no more: each once, in a tick with block edits only.
    fn next_creatures(&mut self, batch: &mut TickBatch) {
        let mut written = BTreeSet::new();
        for _ in 0..self.creatures_rng.below(5) {
            let what = self.creatures_rng.below(8);
            let chunk = self.creatures_rng.below(CHUNKS as u64) as i32;
            if what < 2 || self.creatures.is_empty() {
                self.last_creature += 1;
                let key = CreatureKey::new(self.last_creature).unwrap();
                let record = self.record(None);
                self.creatures.insert(key, (chunk, record.clone()));
                written.insert(key);
                batch.creatures.push(CreatureWrite {
                    key,
                    from: Vec::new(),
                    now: Some((self::key(chunk), record)),
                });
                // Said again, it is still given once.
                let given = LandGiven {
                    spawn: "ns:walkers".to_owned(),
                    piece: ColumnKey::of_chunk(self::key(chunk)),
                };
                if !batch.land_given.contains(&given) {
                    batch.land_given.push(given.clone());
                }
                self.land.insert(given);
                continue;
            }
            let which = self.creatures_rng.below(self.creatures.len() as u64) as usize;
            let (&key, &(was, ref before)) = self.creatures.iter().nth(which).unwrap();
            let before = before.clone();
            if !written.insert(key) {
                continue;
            }
            let now = if what == 2 {
                self.creatures.remove(&key);
                None
            } else {
                let to = if what < 7 { chunk } else { was };
                let record = self.record(Some(before));
                self.creatures.insert(key, (to, record.clone()));
                Some((self::key(to), record))
            };
            batch.creatures.push(CreatureWrite {
                key,
                from: vec![self::key(was)],
                now,
            });
        }
    }

    /// One as it is now, born now without a `before`.
    fn record(&mut self, before: Option<CreatureRecord>) -> CreatureRecord {
        let mut place = || self.creatures_rng.below(1 << 32) as u32 as i32;
        let at = SubBlockPos::new(place(), place(), place());
        let born = before.map_or(self.clock, |before| before.born);
        CreatureRecord {
            kind: "ns:walker".to_owned(),
            at,
            yaw: self.creatures_rng.below(1 << 16) as u16,
            born,
            saved: self.clock,
            mother: None,
            became: born,
            sooner: 0,
            home: Some(at),
            gauges: ["ns:fear", "ns:hunger"]
                .map(|gauge| StoredGauge {
                    gauge: gauge.to_owned(),
                    value: self.creatures_rng.below(100_000) as i32,
                })
                .into(),
            trusts: Vec::new(),
            // In the order of their names, as they are read back.
            statuses: ["ns:slow", "ns:wet"]
                .into_iter()
                .skip(self.creatures_rng.below(3) as usize)
                .map(|status| StoredStatus {
                    status: status.to_owned(),
                    times: 1 + self.creatures_rng.below(3) as u8,
                    left: (self.creatures_rng.below(2) == 0).then_some(90),
                })
                .collect(),
            coat: None,
            traits: Vec::new(),
            data: (self.creatures_rng.below(2) == 0)
                .then(|| vec![7; self.creatures_rng.below(64) as usize]),
        }
    }

    /// What mods keep, as a start-up reads it: by pack and key.
    pub(super) fn mod_data(&self) -> Vec<ModEntry> {
        self.mods
            .iter()
            .map(|((pack, key), value)| ModEntry {
                pack: (*pack).to_owned(),
                space: ModSpace::Storage,
                key: key.clone(),
                value: value.clone(),
            })
            .collect()
    }

    /// Up to three values set or forgotten, each key once, in a tick with block edits only.
    fn next_mods(&mut self, batch: &mut TickBatch) {
        let mut written = BTreeMap::new();
        for _ in 0..self.mods_rng.below(4) {
            let pack = ["one", "two"][self.mods_rng.below(2) as usize];
            let key = format!("key {}", self.mods_rng.below(6));
            let value =
                (self.mods_rng.below(4) > 0).then(|| vec![1; 1 + self.mods_rng.below(32) as usize]);
            written.insert((pack, key), value);
        }
        for ((pack, key), value) in written {
            match &value {
                Some(value) => self.mods.insert((pack, key.clone()), value.clone()),
                None => self.mods.remove(&(pack, key.clone())),
            };
            batch.mod_data.push(ModWrite {
                pack: pack.to_owned(),
                space: ModSpace::Storage,
                key,
                value,
            });
        }
    }

    /// The stacks of the model, all of them.
    pub(super) fn stacks(&self) -> usize {
        self.items.len()
    }

    /// Up to three item operations, each valid as the server's, on stacks as the model holds
    /// them; in a tick with block edits only, so that the tick count stays readable.
    fn next_items(&mut self, batch: &mut TickBatch) {
        if self.players.is_empty() {
            return;
        }
        for _ in 0..self.item_rng.below(4) {
            if let Some(op) = self.next_item_op() {
                batch.items.push(op);
            }
        }
        for model in &mut self.players {
            let owner = ItemOwner::Player(model.stored.player);
            model.stored.items = held_by(&self.items, owner);
        }
    }

    /// Now and then a player goes to another realm: where it was is the last place it goes back to, in the tick that
    /// says where it is.
    fn next_ways(&mut self, batch: &mut TickBatch) {
        for model in &mut self.players {
            if self.ways_rng.below(6) != 0 {
                continue;
            }
            let left = model.stored.snapshot;
            let way = &mut model.stored.way;
            if way.len() == MAX_WAY_PLACES {
                way.remove(0);
            }
            way.push(WayPlace {
                realm: left.realm,
                pos: left.pos,
                yaw: left.yaw,
            });
            let (player, session) = (model.stored.player, model.stored.session);
            batch.way_saves.push(WaySave {
                player,
                session,
                places: way.clone(),
            });
            model.stored.snapshot = snapshot(&mut self.ways_rng);
            batch.player_saves.retain(|save| save.player != player);
            batch.player_saves.push(PlayerSave {
                player,
                session,
                snapshot: model.stored.snapshot,
            });
        }
    }

    /// Now and then a player changes mode: all it holds goes aside, and what it had aside comes back, each in
    /// the slot it was in. A crash keeps all of it or nothing.
    fn next_modes(&mut self, batch: &mut TickBatch) {
        for model in &mut self.players {
            let player = model.stored.player;
            if self.modes_rng.below(6) == 0 {
                let before = model.stored.mode.take();
                let (held, number) = before.map_or((String::new(), 2), |mode| {
                    (mode.holds, mode.aside[0].number.get())
                });
                let aside = |number| ItemOwner::Aside(player, NonZeroU8::new(number).unwrap());
                let own = ItemOwner::Player(player);
                for (from, to) in [(own, aside(3 - number)), (aside(number), own)] {
                    for (&item, stack) in &mut self.items {
                        if stack.at.owner == from {
                            let at = stack.at;
                            stack.at.owner = to;
                            let quantity = stack.quantity;
                            batch.items.push(ItemOp::Move {
                                from: Stack { item, at, quantity },
                                to: stack.at,
                            });
                        }
                    }
                }
                let holds = if held.is_empty() { "ns:other" } else { "" }.to_owned();
                let number = NonZeroU8::new(3 - number).unwrap();
                let mode = (self.modes_rng.below(2) == 0).then(|| "ns:mode".to_owned());
                batch.mode_saves.push(ModeSave {
                    player,
                    session: model.stored.session,
                    mode: mode.clone(),
                    holds: holds.clone(),
                    aside: vec![(number, held.clone())],
                });
                model.stored.mode = Some(StoredMode {
                    mode,
                    holds,
                    aside: vec![StoredAside {
                        number,
                        name: held,
                        items: Vec::new(),
                    }],
                });
            }
            model.stored.items = held_by(&self.items, ItemOwner::Player(player));
            for set in (model.stored.mode.iter_mut()).flat_map(|mode| &mut mode.aside) {
                set.items = held_by(&self.items, ItemOwner::Aside(player, set.number));
            }
        }
    }

    /// One operation applied to the model, `None` when the draw has no valid one.
    fn next_item_op(&mut self) -> Option<ItemOp> {
        let kind = self.item_rng.below(9);
        if kind == 0 || self.items.is_empty() {
            let at = self.free_slot()?;
            let name = ITEM_NAMES[self.item_rng.below(ITEM_NAMES.len() as u64) as usize];
            let quantity = count(1 + self.item_rng.below(NEW_STACK));
            let wear = 0;
            let data = None;
            let item = self.new_item(ModelStack {
                at,
                name,
                quantity,
                wear,
                data,
            });
            let stack = Stack { item, at, quantity };
            let name = name.to_owned();
            return Some(ItemOp::Create { stack, name });
        }
        let from = self.any_stack();
        let held = from.quantity.get();
        match kind {
            1 => {
                if self.holds(from.item) {
                    return None;
                }
                let taken = count(1 + self.item_rng.below(u64::from(held)));
                self.take(from.item, taken);
                Some(ItemOp::Destroy { from, count: taken })
            }
            2 => {
                let to = self.free_slot()?;
                if !self.may_go(from.item, to) {
                    return None;
                }
                self.items.get_mut(&from.item)?.at = to;
                Some(ItemOp::Move { from, to })
            }
            3 => {
                if held < 2 {
                    return None;
                }
                let to = self.free_slot()?;
                let moved = count(1 + self.item_rng.below(u64::from(held - 1)));
                let &ModelStack {
                    name, wear, data, ..
                } = self.items.get(&from.item)?;
                self.take(from.item, moved);
                let into = self.new_item(ModelStack {
                    at: to,
                    name,
                    quantity: moved,
                    wear,
                    data,
                });
                Some(ItemOp::Split {
                    from,
                    count: moved,
                    into,
                    to,
                })
            }
            4 => {
                let into = self.any_stack();
                let (a, b) = (self.items.get(&from.item)?, self.items.get(&into.item)?);
                let same = a.name == b.name && a.data == b.data;
                let moved = count(1 + self.item_rng.below(u64::from(held)));
                if into.item == from.item || !same || self.holds(from.item) {
                    return None;
                }
                let grown = into.quantity.checked_add(moved.get())?;
                self.items.get_mut(&into.item)?.quantity = grown;
                self.take(from.item, moved);
                Some(ItemOp::Merge {
                    from,
                    into,
                    count: moved,
                })
            }
            5 => {
                let other = self.any_stack();
                if other.item == from.item
                    || !self.may_go(from.item, other.at)
                    || !self.may_go(other.item, from.at)
                {
                    return None;
                }
                self.items.get_mut(&from.item)?.at = other.at;
                self.items.get_mut(&other.item)?.at = from.at;
                Some(ItemOp::Swap { a: from, b: other })
            }
            // Only a stack of one wears.
            6 => {
                if held != 1 {
                    return None;
                }
                let stack = self.items.get_mut(&from.item)?;
                let wear = stack.wear;
                let by = count(1 + self.item_rng.below(3));
                stack.wear = wear.checked_add(by.get())?;
                Some(ItemOp::Wear { from, wear, by })
            }
            7 => {
                let data = (self.item_rng.below(3) > 0).then(|| self.item_rng.below(3) as u8);
                self.items.get_mut(&from.item)?.data = data;
                let data = data.map(|byte| Box::from([byte]));
                Some(ItemOp::SetData { from, data })
            }
            _ => {
                let added = count(1 + self.item_rng.below(NEW_STACK));
                let grown = from.quantity.checked_add(added.get())?;
                self.items.get_mut(&from.item)?.quantity = grown;
                Some(ItemOp::Add {
                    into: from,
                    count: added,
                })
            }
        }
    }

    /// A slot of some player, or of a stack one holds, with nothing in it; `None` when the draw
    /// lands on a full one.
    fn free_slot(&mut self) -> Option<ItemSlot> {
        let slot = self.item_rng.below(ITEM_SLOTS) as u16;
        let owner = if !self.items.is_empty() && self.item_rng.below(4) == 0 {
            let holder = self.any_stack();
            if matches!(holder.at.owner, ItemOwner::Item(_)) {
                return None;
            }
            ItemOwner::Item(holder.item)
        } else {
            let index = self.item_rng.below(self.players.len() as u64) as usize;
            ItemOwner::Player(self.players[index].stored.player)
        };
        let at = ItemSlot { owner, slot };
        (!self.items.values().any(|stack| stack.at == at)).then_some(at)
    }

    /// Whether `item` holds stacks.
    fn holds(&self, item: ItemId) -> bool {
        let owner = ItemOwner::Item(item);
        self.items.values().any(|stack| stack.at.owner == owner)
    }

    /// Whether `item` may be at `to`: inside another stack only empty, and never inside itself.
    fn may_go(&self, item: ItemId, to: ItemSlot) -> bool {
        match to.owner {
            ItemOwner::Item(holder) => holder != item && !self.holds(item),
            _ => true,
        }
    }

    /// Some stack, as the model holds it. There is at least one.
    fn any_stack(&mut self) -> Stack {
        let index = self.item_rng.below(self.items.len() as u64) as usize;
        let (&item, stack) = self.items.iter().nth(index).unwrap();
        Stack {
            item,
            at: stack.at,
            quantity: stack.quantity,
        }
    }

    fn new_item(&mut self, stack: ModelStack) -> ItemId {
        let item = self.next_item;
        self.next_item = item.next().unwrap();
        self.items.insert(item, stack);
        item
    }

    /// Takes `taken` from a stack, which goes with it when that is all.
    fn take(&mut self, item: ItemId, taken: NonZeroU16) {
        let stack = self.items.get_mut(&item).unwrap();
        match NonZeroU16::new(stack.quantity.get() - taken.get()) {
            Some(left) => stack.quantity = left,
            None => {
                self.items.remove(&item);
            }
        }
    }

    /// The tick's records (ADR 0053, on their own sequence): in a tick with edits, up to four cells
    /// of the first chunk it edited each get a record or lose theirs, and that chunk leaves the
    /// world or is back in it; as the server, at most one write per cell and one per chunk.
    fn next_timed(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.timed_rng;
        let Some(first) = batch.edits.first() else {
            return;
        };
        let chunk = first.chunk;
        let model = &mut self.timed[chunk.pos().x as usize];
        let cells: BTreeSet<u64> = (0..rng.below(5)).map(|_| rng.below(CELLS)).collect();
        for index in cells {
            let local = local(index);
            let record = (rng.below(3) != 0).then(|| TimedRecord {
                anchor: rng.below(self.clock + 1),
                progress: rng.below(1 << 40),
                speed: rng.next() as u16,
                seed: rng.next(),
            });
            match record {
                Some(record) => model.cells.insert(local, record),
                None => model.cells.remove(&local),
            };
            batch.timed.push(TimedWrite {
                chunk,
                local,
                record,
            });
        }
        if rng.below(2) == 0 {
            model.released = (rng.below(2) == 0).then_some(self.clock);
            batch.released.push(TimedRelease {
                chunk,
                at: model.released,
            });
        }
    }

    /// The tick's stored surface (ADR 0046, on its own sequence): in a tick with
    /// edits, the column of the first chunk it edited gets its row set (1 to 8 random block
    /// columns, sorted, any height of the world, any block) or, when it has one, now and then
    /// deleted; as the server, at most one write per column.
    fn next_surface(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.surface_rng;
        let Some(first) = batch.edits.first() else {
            return;
        };
        let x = first.chunk.pos().x;
        let model = &mut self.surface[x as usize];
        let entries = if model.is_some() && rng.below(3) == 0 {
            Vec::new()
        } else {
            let count = 1 + rng.below(8);
            let indices: BTreeSet<u16> = (0..count)
                .map(|_| rng.below(u64::from(SURFACE_COLUMNS)) as u16)
                .collect();
            let heights = (WORLD_MAX_Y - WORLD_MIN_Y) as u64;
            indices
                .into_iter()
                .map(|index| SurfaceEntry {
                    index,
                    top: Top {
                        height: (WORLD_MIN_Y + rng.below(heights) as i32) as i16,
                        block: BlockId(rng.below(16) as u16),
                    },
                })
                .collect()
        };
        *model = (!entries.is_empty()).then(|| entries.clone());
        batch
            .surface
            .push(SurfaceWrite::new(ColumnKey::of_chunk(first.chunk), entries).unwrap());
    }

    /// The tick's sky rows (ADR 0042, on their own sequence): in a tick with edits,
    /// the first chunk it edited gets its row set (random masks) or, when it has one, now and
    /// then deleted; as the server, at most one write per chunk.
    fn next_sky(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.sky_rng;
        let Some(first) = batch.edits.first() else {
            return;
        };
        let x = first.chunk.pos().x;
        let model = &mut self.sky[x as usize];
        let row = if model.is_some() && rng.below(3) == 0 {
            None
        } else {
            let mask =
                |rng: &mut Rng| ColumnMask::from_rows(std::array::from_fn(|_| rng.next() as u32));
            Some(SkyRow {
                columns: mask(rng),
                generated: mask(rng),
            })
        };
        *model = row;
        batch.sky.push(SkyWrite {
            chunk: first.chunk,
            row,
        });
    }

    /// The tick's player rows, valid as the server's: a join now and then (the session one
    /// further), a creation until the planned count (after the joins, so a player never joins
    /// in the tick that creates it), then at most one save per player, at the session it ends
    /// the tick in.
    fn next_players(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.player_rng;
        for model in &mut self.players {
            if rng.below(12) == 0 {
                let join = PlayerJoin::new(model.stored.player, model.stored.session).unwrap();
                model.stored.session = join.to();
                batch.joins.push(join);
            }
        }
        if self.players.len() < self.planned_players && rng.below(8) == 0 {
            let player = self.next_player;
            self.next_player = player.next().unwrap();
            // Unique per player: its id in the high half.
            let identity =
                IdentityKey::dev_client((u64::from(player.get()) << 32) | rng.below(1 << 32));
            let snapshot = snapshot(rng);
            batch.new_players.push(NewPlayer {
                player,
                identity: identity.clone(),
                snapshot,
            });
            self.players.push(ModelPlayer {
                identity,
                stored: StoredPlayer {
                    player,
                    session: PlayerSession::FIRST,
                    snapshot,
                    grants: StoredGrants::default(),
                    items: Vec::new(),
                    gauges: Vec::new(),
                    statuses: Vec::new(),
                    cooldowns: Vec::new(),
                    mode: None,
                    way: Vec::new(),
                    realms: Vec::new(),
                },
                role: None,
                grants: BTreeMap::new(),
            });
        }
        // Interval and leave saves: the newest snapshot of the tick.
        for model in &mut self.players {
            if rng.below(3) == 0 {
                model.stored.snapshot = snapshot(rng);
                batch.player_saves.push(PlayerSave {
                    player: model.stored.player,
                    session: model.stored.session,
                    snapshot: model.stored.snapshot,
                });
            }
        }
    }

    /// Now and then a change of one player's role or grants, valid as the server's: a role set
    /// or replaced, cleared only when stored, a grant (with an end or not) given or renewed,
    /// revoked only when held; by the console or by the first player. It may name a player
    /// created this tick (written after its row). Rides a tick that has other rows too, so the
    /// tick count stays readable from the chunks and players.
    fn next_permissions(&mut self, batch: &mut TickBatch) {
        let rng = &mut self.permission_rng;
        if self.players.is_empty() || rng.below(3) != 0 {
            return;
        }
        let index = rng.below(self.players.len() as u64) as usize;
        let actor = if rng.below(2) == 0 {
            PermissionActor::Console
        } else {
            PermissionActor::Player(self.players[0].stored.player)
        };
        let model = &mut self.players[index];
        let target = model.stored.player;
        let change = match rng.below(4) {
            1 if model.role.is_some() => {
                model.role = None;
                PermissionChange::ClearRole { actor, target }
            }
            3 if !model.grants.is_empty() => {
                let held = rng.below(model.grants.len() as u64) as usize;
                let capability = model.grants.keys().nth(held).unwrap().clone();
                model.grants.remove(&capability);
                PermissionChange::Revoke {
                    actor,
                    target,
                    capability,
                }
            }
            0 | 1 => {
                let role = ROLES[rng.below(ROLES.len() as u64) as usize].to_owned();
                model.role = Some(role.clone());
                PermissionChange::SetRole {
                    actor,
                    target,
                    role,
                }
            }
            _ => {
                let capability =
                    CAPABILITIES[rng.below(CAPABILITIES.len() as u64) as usize].to_owned();
                let expires_ms = (rng.below(2) == 0).then(|| rng.below(1 << 40) as i64);
                model.grants.insert(capability.clone(), expires_ms);
                PermissionChange::Grant {
                    actor,
                    target,
                    capability,
                    expires_ms,
                }
            }
        };
        // What a load answers: the role, the grants by name.
        model.stored.grants = StoredGrants {
            role: model.role.clone(),
            capabilities: model
                .grants
                .iter()
                .map(|(name, expires_ms)| StoredCapability {
                    name: name.clone(),
                    expires_ms: *expires_ms,
                })
                .collect(),
        };
        batch.permissions.push(change);
        self.audit_rows += 1;
    }

    /// The tick's chunk rows (draws only from `rng`).
    fn next_chunks(&mut self, batch: &mut TickBatch) {
        let mut due = BTreeSet::new();
        // Mostly a few edits in a corner; one tick in eight, a burst over a whole chunk.
        let burst = self.rng.below(8) == 0;
        let (count, cells) = if burst {
            (BURST, CHUNK_CELLS)
        } else {
            (1 + self.rng.below(3), CELLS)
        };
        let burst_chunk = self.rng.below(CHUNKS as u64) as usize;
        for _ in 0..count {
            let x = if burst {
                burst_chunk
            } else {
                self.rng.below(CHUNKS as u64) as usize
            };
            let local = local(self.rng.below(cells));
            let block = BlockId(2 + self.rng.below(5) as u16);
            // One edit in four leaves a second part (the journal stores ids, never the rule
            // of which pairs exist: that is the server's).
            let second = if self.parts_rng.below(4) == 0 {
                BlockId(8 + self.parts_rng.below(3) as u16)
            } else {
                BlockId::AIR
            };
            // One change in three leaves a fluid, the others none (a dried cell too).
            let fluid = if self.fluids_rng.below(3) == 0 {
                BlockId(16 + self.fluids_rng.below(4) as u16)
            } else {
                BlockId::AIR
            };
            let chunk = &mut self.chunks[x];
            chunk.storage.set(local, block);
            chunk.parts.set(local, second);
            chunk.fluids.set(local, fluid);
            chunk.revision = ChunkRevision(chunk.revision.0.wrapping_add(1));
            chunk.rows += 1;
            batch.edits.push(JournalEdit {
                chunk: key(x as i32),
                revision: chunk.revision,
                local,
                block,
                second,
                fluid,
            });
            // As the server: the first edit of a chunk never saved, or the edit that brings
            // its journal to the threshold, carries a checkpoint.
            if !chunk.saved || chunk.rows >= CHECKPOINT_ROWS {
                due.insert(x);
            }
        }
        // And sometimes one more (the server's checkpoint scheduler), of a saved chunk.
        if self.rng.below(4) == 0 {
            let x = self.rng.below(CHUNKS as u64) as usize;
            if self.chunks[x].saved {
                due.insert(x);
            }
        }
        for x in due {
            let chunk = &mut self.chunks[x];
            batch.checkpoints.push(checkpoint(
                key(x as i32),
                chunk.revision,
                &chunk.storage,
                [&chunk.parts, &chunk.fluids],
            ));
            chunk.saved = true;
            chunk.rows = 0;
        }
    }
}

/// A snapshot anywhere in the `i32` range, in the main realm or one of two others, any yaw, flying or not,
/// noclipping or not.
fn snapshot(rng: &mut Rng) -> PlayerSnapshot {
    PlayerSnapshot {
        realm: RealmId::new(u32::try_from(rng.below(3)).unwrap()).unwrap(),
        pos: SubBlockPos::new(rng.next() as i32, rng.next() as i32, rng.next() as i32),
        yaw: rng.next() as u16,
        flying: rng.below(2) == 1,
        noclip: rng.below(2) == 1,
    }
}

fn count(raw: u64) -> NonZeroU16 {
    NonZeroU16::new(u16::try_from(raw).unwrap()).unwrap()
}

fn checkpoint(
    chunk: ChunkKey,
    revision: ChunkRevision,
    storage: &ChunkStorage,
    layers: [&ChunkStorage; 2],
) -> Checkpoint {
    let blob = |storage: &ChunkStorage| {
        let payload = match storage {
            ChunkStorage::Uniform(block) => ChunkPayload::Uniform(*block),
            _ => ChunkPayload::Encoded(
                EncodedChunk::try_from(storage.encode_compressed().unwrap()).unwrap(),
            ),
        };
        ChunkBlob::from_payload(&payload).unwrap()
    };
    // As the server: a layer of air only is no layer.
    let [parts, fluids] = layers.map(|layer| {
        let mut compact = layer.clone();
        compact.compact();
        (compact != ChunkStorage::Uniform(BlockId::AIR)).then(|| blob(&compact))
    });
    Checkpoint {
        chunk,
        revision,
        blob: blob(storage),
        parts,
        fluids,
    }
}

/// The stacks of `owner` as a load answers them: by slot, each with those it holds.
fn held_by(items: &BTreeMap<ItemId, ModelStack>, owner: ItemOwner) -> Vec<StoredStack> {
    let mut held: Vec<StoredStack> = items
        .iter()
        .filter(|(_, stack)| stack.at.owner == owner)
        .map(|(&item, stack)| StoredStack {
            item,
            name: stack.name.to_owned(),
            quantity: stack.quantity,
            slot: stack.at.slot,
            wear: stack.wear,
            data: stack.data.map(|byte| Box::from([byte])),
            inside: held_by(items, ItemOwner::Item(item)),
        })
        .collect();
    held.sort_by_key(|stack| stack.slot);
    held
}
