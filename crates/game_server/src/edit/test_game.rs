//! A world small enough to set by hand and settled as the server does it, tick after tick, for the
//! tests of what blocks do by themselves: those that come down (`falls`), those that push
//! (`pushes`), those that answer what happens to them (`responses`), those that change as time passes
//! (`timed`).

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_persistence::StoredTimed;
use game_protocol::{ChangedCell, PlayerId, WorldToClient};
use game_sim::{VoxelWorld, change_whole};
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, ChunkStorage, Face,
    LocalPos, SupportScan,
};

use super::outcome::block_changed;
use super::{
    BlockUpdates, FallLimits, FallRules, FlowContext, FrameEdits, Layers, PushRules,
    ResponseLimits, ResponseRules, RevertRules, ScheduleLimits, SettleBudget, SpreadLimits,
    SpreadRules, TimedLimits, TimedRows, TimedRules, TimedWorld,
};
use crate::world::{ChunkMessages, ChunkResidency, ModifiedCaps, ServerSky, chunk_data};

/// A fluid.
pub(in crate::edit) const FLOW: &str = "(color: (1, 1, 9), solid: false, opaque: false, breakable: false, placeable: false, components: [fluid(
    spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4),
    motion: (half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5, current: 1.4),
    contact: (breathable: false, damage: 0, ignites: false, extinguishes: true, resets_fall: true))])";

pub(in crate::edit) struct Game {
    pub world: VoxelWorld,
    pub registry: BlockRegistry,
    pub updates: BlockUpdates,
    pub residency: ChunkResidency,
    pub messages: ChunkMessages,
    /// Open above every chunk, unless the test says otherwise.
    pub sky: ServerSky,
    pub caps: ModifiedCaps,
    pub budget: SettleBudget,
    pub responses: ResponseLimits,
    /// Whether some client holds the chunks.
    pub observed: bool,
    /// The players' boxes, each player known by its place here.
    pub bodies: Vec<Aabb>,
    /// Those of players who may not interact.
    pub visitors: Vec<Aabb>,
    /// The blocks pressed in the next tick, on their top.
    pub presses: Vec<BlockPos>,
    pub now: u32,
    /// What the packs say of the blocks that change as time passes ([`Self::time`]).
    pub aging: game_content::Timed,
    pub timed: TimedLimits,
    pub spreads: SpreadLimits,
    /// The world's clock.
    pub clock: u64,
    /// What the world database would have of the cells time changes.
    pub stored: BTreeMap<ChunkPos, StoredTimed>,
}

pub(in crate::edit) fn at(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

/// Where the tests set the block they are about, the others in a line to its east.
pub(in crate::edit) const START: BlockPos = BlockPos::new(5, 5, 5);

/// The box of a player standing in the middle of `pos`.
pub(in crate::edit) fn body(pos: BlockPos) -> Aabb {
    let mut feet = game_voxel::SubBlockPos::from_block(pos);
    feet.x += game_voxel::SUB_BLOCK_UNITS / 2;
    feet.z += game_voxel::SUB_BLOCK_UNITS / 2;
    game_sim::BodyMotion::DEFAULT.aabb(feet)
}

/// What a client that holds every chunk is told of `frame`, one that writes no block but as it
/// settles.
pub(in crate::edit) fn told(frame: &FrameEdits) -> Vec<WorldToClient> {
    let mut out = Vec::new();
    if frame.fallen.settled().is_empty() {
        // Nothing moved: each change goes on its own.
        out.extend(frame.records().map(block_changed));
    } else {
        frame.fallen.told(|_| true, &mut out);
    }
    out
}

/// What a client applies of `messages`, as `net::world_sync` does: each change in order, each
/// revision the next of its chunk.
pub(in crate::edit) fn apply(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    revisions: &mut BTreeMap<ChunkPos, u32>,
    messages: &[WorldToClient],
) {
    let mut write = |pos: BlockPos, cell: Cell, revision| {
        let held = revisions.entry(pos.chunk()).or_default();
        *held += 1;
        assert_eq!(*held, revision, "{pos:?}");
        world.write_cell(registry, pos, cell).unwrap();
    };
    for message in messages {
        match message {
            WorldToClient::ColumnsFell { .. } | WorldToClient::BlocksPushed { .. } => {}
            WorldToClient::BlockChanged {
                pos,
                block,
                revision: ChunkRevision(revision),
            } => write(*pos, Cell::single(*block), *revision),
            WorldToClient::CellChanged {
                pos,
                first,
                second,
                revision: ChunkRevision(revision),
            } => {
                let cell = Cell {
                    first: *first,
                    second: *second,
                };
                write(*pos, cell, *revision);
            }
            WorldToClient::BlocksChanged {
                chunk,
                revision: ChunkRevision(last),
                cells,
            } => {
                let cells: &[ChangedCell] = cells.as_slice();
                let first = last + 1 - u32::try_from(cells.len()).unwrap();
                for (revision, cell) in (first..).zip(cells) {
                    let local = LocalPos::from_index(cell.index).unwrap();
                    write(chunk.block(local), Cell::single(cell.block), revision);
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

impl Game {
    /// No chunk loaded, and the blocks of `files`: names and contents.
    pub fn of(files: &[(&str, &str)]) -> Self {
        let mut files = files.to_vec();
        files.sort_unstable();
        let loaded = game_content::load_packs(&[game_content::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &files,
            tag_files: &[],
            item_files: &[],
            body_files: &[],
        }])
        .unwrap();
        Self::with(loaded)
    }

    /// No chunk loaded, and the blocks of these packs.
    pub fn with(loaded: game_content::LoadedPacks) -> Self {
        let mut updates = BlockUpdates::default();
        updates.falls.rules = Arc::new(FallRules::new(&loaded.falls, &loaded.registry));
        updates.pushes.rules = Arc::new(PushRules::new(&loaded.pushes, &loaded.registry));
        let responds = ResponseRules::new(&loaded.responds, &loaded.registry);
        let reverts = RevertRules::new(&loaded.reverts, &loaded.registry);
        let reverts = reverts.and_waits(&responds, &loaded.registry);
        let timed = TimedRules::new(&loaded.timed, &loaded.registry, TimedWorld::default());
        let spreads = SpreadRules::new(&loaded.spreads, &loaded.registry, &timed, &reverts);
        updates.spreads.rules = Arc::new(spreads);
        updates.scheduled.reverts = Arc::new(reverts);
        updates.responses.rules = Arc::new(responds);
        Self {
            world: VoxelWorld::default(),
            registry: loaded.registry,
            updates,
            residency: ChunkResidency::default(),
            messages: ChunkMessages::default(),
            sky: ServerSky::default(),
            caps: ModifiedCaps {
                global: 100,
                per_client: 100,
            },
            budget: SettleBudget {
                updates: 256,
                catch_up: 256,
                falls: FallLimits::default(),
                push_retry_ticks: 1,
            },
            responses: ResponseLimits::default(),
            observed: true,
            bodies: Vec::new(),
            visitors: Vec::new(),
            presses: Vec::new(),
            now: 10,
            aging: loaded.timed,
            timed: TimedLimits::default(),
            spreads: SpreadLimits::default(),
            clock: 1_000,
            stored: BTreeMap::new(),
        }
    }

    /// Time changes the blocks from now on, in `world`. No chunk is loaded.
    pub fn time(&mut self, world: TimedWorld) {
        let rules = TimedRules::new(&self.aging, &self.registry, world);
        self.updates.timed = super::TimedUpdates::default();
        self.updates.timed.rules = Arc::new(rules);
    }

    fn store(&mut self, rows: TimedRows) {
        for ((chunk, local), record) in rows {
            let cells = &mut self.stored.entry(chunk).or_default().cells;
            cells.retain(|&(at, _)| at != local);
            cells.extend(record.map(|record| (local, record)));
        }
    }

    /// `chunk` enters the world owing what a chunk edited before owes, where the time it was away
    /// took it.
    pub fn load(&mut self, chunk: ChunkPos, blocks: ChunkStorage) {
        let mut blocks = blocks;
        let stored = self.stored.get(&chunk).cloned().unwrap_or_default();
        let layers = Layers {
            blocks: &blocks,
            parts: None,
            fluids: None,
        };
        let rules = Arc::clone(&self.updates.timed.rules);
        let revision = ChunkRevision(0);
        let arrival = rules.arrive(&self.registry, chunk, layers, revision, &stored, self.clock);
        for edit in &arrival.edits {
            blocks.set(edit.pos.split().1, edit.block);
        }
        let mut scan = SupportScan::default();
        self.updates
            .falls
            .rules
            .scan(&self.registry, &blocks, None, None, &mut scan);
        self.updates.pushes.rules.scan(&blocks, None, &mut scan);
        let owed = self.updates.scheduled.reverts.scan(&blocks, None);
        let answers = self.updates.responses.rules.scan(&blocks, None);
        let bare = self.updates.spreads.rules.scan(&blocks);
        self.messages
            .0
            .insert(chunk, chunk_data(chunk, &blocks).unwrap());
        for edit in &arrival.edits {
            assert_eq!(self.messages.bump_revision(chunk), Some(edit.revision));
        }
        self.world.insert_chunk(chunk, blocks);
        self.updates.timed.integrated(chunk, &arrival);
        if let Some(stored) = self.stored.get_mut(&chunk) {
            stored.released = None;
        }
        self.store(arrival.rows);
        let world = &self.world;
        self.updates.catch_up.integrated(
            chunk,
            &scan,
            |other| world.chunk(other).is_some(),
            |other| !other.is_in_world(),
        );
        self.updates.wake_parked_pushes(chunk);
        let block = |pos| world.block(pos);
        let scheduled = &mut self.updates.scheduled;
        scheduled.integrated(chunk, &owed, block, self.now);
        self.updates.responses.integrated(chunk, &answers, self.now);
        self.updates.spreads.integrated(chunk, &bare);
    }

    /// `chunk` leaves the world, with all it owes: its blocks.
    pub fn unload(&mut self, chunk: ChunkPos) -> ChunkStorage {
        let blocks = self.world.chunk(chunk).unwrap().clone();
        self.world.remove_chunk(chunk);
        self.updates.catch_up.unloaded(chunk);
        self.updates.scheduled.unloaded(chunk);
        self.updates.falls.unloaded(chunk);
        self.updates.pushes.unloaded(chunk);
        self.updates.responses.unloaded(chunk);
        self.updates.spreads.unloaded(chunk);
        if self.updates.timed.unloaded(chunk) {
            self.stored.entry(chunk).or_default().released = Some(self.clock);
        }
        blocks
    }

    /// The state `name` gives, `block` or `block[property=value,..]`: the default one but for the
    /// properties it names. The engine's pack is meant when it names none.
    pub fn id(&self, name: &str) -> BlockId {
        let (name, values) = name.split_once('[').unwrap_or((name, ""));
        let registry = &self.registry;
        let full = format!("mossholm:{name}");
        let name = if name.contains(':') { name } else { &full };
        let block = registry.type_of(name).unwrap();
        let mut id = registry.default_state(block).unwrap();
        for value in values.trim_end_matches(']').split_terminator(',') {
            let (property, value) = value.split_once('=').unwrap();
            let property = registry.property_id(block, property).unwrap();
            let values = &registry.properties(block)[usize::from(property.0)].values;
            let value = values.iter().position(|known| known == value).unwrap();
            id = registry
                .with_property(id, property, u16::try_from(value).unwrap())
                .unwrap();
        }
        id
    }

    /// The block's name, without its pack nor its state.
    pub fn name(&self, pos: BlockPos) -> String {
        let block = self.registry.block_type(self.world.block(pos).unwrap());
        let name = self.registry.type_name(block.unwrap()).unwrap();
        name.trim_start_matches("mossholm:").to_owned()
    }

    /// Which value of `property` the block at `pos` has, by its place among them.
    pub fn value(&self, pos: BlockPos, property: &str) -> u16 {
        let id = self.world.block(pos).unwrap();
        let block = self.registry.block_type(id).unwrap();
        let property = self.registry.property_id(block, property).unwrap();
        self.registry.value(id, property).unwrap()
    }

    /// Writes behind the frame's back: nothing follows from it.
    pub fn set(&mut self, pos: BlockPos, name: &str) {
        let block = self.id(name);
        self.world.set_block(pos, block).unwrap();
    }

    /// `names` from [`START`] on, to the east.
    pub fn row(&mut self, names: &[&str]) {
        for (x, name) in (START.x..).zip(names) {
            self.set(at(x, START.y, START.z), name);
        }
    }

    /// The same block all over a box.
    pub fn fill(&mut self, x: Range<i32>, y: Range<i32>, z: Range<i32>, name: &str) {
        for y in y {
            for z in z.clone() {
                for x in x.clone() {
                    self.set(at(x, y, z), name);
                }
            }
        }
    }

    /// One tick: `writes`, as edits make them, then what follows.
    pub fn tick(&mut self, writes: &[(BlockPos, &str)]) -> FrameEdits {
        let writes: Vec<(BlockPos, BlockId)> = writes
            .iter()
            .map(|&(pos, name)| (pos, self.id(name)))
            .collect();
        self.tick_with(&writes)
    }

    /// [`Self::tick`], given the states.
    pub fn tick_with(&mut self, writes: &[(BlockPos, BlockId)]) -> FrameEdits {
        let mut frame = FrameEdits::default();
        for &(pos, block) in writes {
            let cell = Cell::single(block);
            let (_, [_, fluid]) = self.world.write_cell(&self.registry, pos, cell).unwrap();
            frame.record(&mut self.messages, pos, cell, fluid);
        }
        for pos in std::mem::take(&mut self.presses) {
            let old = self.world.block(pos).unwrap();
            let new = self.registry.pressed(old, Face::PosY).unwrap();
            for (at, cell) in change_whole(&self.world, &self.registry, pos, old, new).unwrap() {
                let (_, [_, fluid]) = self.world.write_cell(&self.registry, at, cell).unwrap();
                frame.record(&mut self.messages, at, cell, fluid);
            }
            frame.answered.pressed(pos);
        }
        let players: Vec<(PlayerId, Aabb)> = (1..)
            .zip(&self.bodies)
            .map(|(id, &body)| (PlayerId::new(id).unwrap(), body))
            .collect();
        let bodies = [&self.bodies[..], &self.visitors].concat();
        let seen = self.observed;
        let observed = |_: ChunkPos| seen;
        frame.arrive(&self.world, &self.registry, &mut self.updates);
        let mut ctx = FlowContext {
            world: &mut self.world,
            registry: &self.registry,
            residency: &mut self.residency,
            caps: self.caps,
            messages: &mut self.messages,
            now: self.now,
        };
        frame.fire(
            &mut ctx,
            &mut self.updates.scheduled,
            ScheduleLimits::default(),
            observed,
            &bodies,
        );
        frame.age(
            &mut ctx,
            &mut self.updates,
            self.timed,
            self.clock,
            observed,
            &bodies,
        );
        frame.spread(
            &mut ctx,
            &mut self.updates,
            self.spreads,
            &self.sky,
            observed,
            &bodies,
        );
        frame.respond(
            &mut ctx,
            &mut self.updates,
            self.responses,
            &self.sky,
            observed,
            &players,
            &bodies,
        );
        frame.settle(&mut ctx, &mut self.updates, self.budget, &bodies);
        frame.schedule(&mut self.updates.scheduled, self.now);
        frame.notice(
            &self.world,
            &self.registry,
            &mut self.updates.responses,
            self.responses,
            self.now,
        );
        frame.update_sky(
            &mut self.sky,
            &self.world,
            &self.registry,
            &mut self.messages,
        );
        frame.judge_time(
            &self.world,
            &self.registry,
            &self.sky,
            &mut self.updates.timed,
            self.timed,
            self.clock,
            self.now,
        );
        frame.judge_spreads(
            &self.world,
            &self.registry,
            &self.sky,
            &mut self.updates.spreads,
            self.spreads,
            self.now,
        );
        let rows = self.updates.timed.take_writes();
        self.store(rows);
        self.now += 1;
        self.clock += 1;
        frame
    }

    /// So many ticks, in which nothing is written.
    pub fn ticks(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.tick(&[]);
        }
    }

    /// Whether nothing is left to judge, now or later.
    pub fn is_calm(&self) -> bool {
        self.updates.is_empty()
            && self.updates.catch_up.candidates() == 0
            && self.updates.falls.turns.is_empty()
            && self.updates.pushes.turns.is_empty()
            && self.updates.responses.is_empty()
            && self.updates.spreads.is_empty()
    }

    /// Ticks until nothing is left to judge.
    pub fn settle(&mut self) {
        for _ in 0..10_000 {
            if self.is_calm() {
                assert!(!self.tick(&[]).has_changes(), "calm: nothing changes");
                return;
            }
            self.tick(&[]);
        }
        panic!("never calm");
    }
}
