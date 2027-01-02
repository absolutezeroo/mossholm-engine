//! A world small enough to set by hand and settled as the server does it, tick after tick, for the
//! tests of what blocks do by themselves: those that come down (`falls`), those that push
//! (`pushes`), those that answer what happens to them (`responses`), those that change as time passes
//! (`timed`).

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use game_content::items::ItemRegistry;
use game_content::pack_rules::{StructureSource, load_structures};
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_persistence::{RealmId, StoredTimed};
use game_protocol::{ChangedCell, PlayerId, WorldToClient};
use game_sim::{Tick, VoxelWorld, change_whole};
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, ChunkStorage, Face,
    LocalPos,
};

use super::outcome::block_changed;
use super::{Counts, FlowContext, FrameEdits, Held};
use crate::lying::Lying;
use crate::mechanisms::trace::{MechanismTrace, Notes};
use crate::mechanisms::{
    ArrivesIn, BlockUpdates, ContentRules, FallLimits, FlowBudget, MatchLimits, ReservoirLimits,
    ResponseLimits, ScheduleLimits, SettleBudget, SignalLimits, SpreadLimits, TimedLimits,
    TimedRows, TimedRules, TimedWorld,
};
use crate::protected::Areas;
use crate::world::{
    BlockFluids, ChunkCells, ChunkMessages, ChunkOrigin, ChunkResidency, ChunkSaves, ModifiedCaps,
    SavedBlocks, ServerSky, chunk_data_at,
};

/// A fluid.
pub(crate) const FLOW: &str = "(color: (1, 1, 9), solid: false, opaque: false, breakable: false, placeable: false, components: [fluid(
    spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4),
    motion: (half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5, current: 1.4),
    contact: (breathable: false, damage: 0, resets_fall: true))])";

pub(crate) struct Game {
    pub world: VoxelWorld,
    pub registry: BlockRegistry,
    /// What the chunks that come are judged with.
    pub saved: SavedBlocks,
    pub updates: BlockUpdates,
    pub residency: ChunkResidency,
    pub messages: ChunkMessages,
    /// Open above every chunk, unless the test says otherwise.
    pub sky: ServerSky,
    pub caps: ModifiedCaps,
    pub budget: SettleBudget,
    /// The turns of the fluids in a tick; `None`, for most tests: they stay as they are.
    pub flow: Option<FlowBudget>,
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
    pub aging: game_content::blocks::Timed,
    pub timed: TimedLimits,
    pub spreads: SpreadLimits,
    pub signals: SignalLimits,
    pub matches: MatchLimits,
    /// What the blocks hold of fluids, what they may do of it, and where nothing is touched from outside.
    pub fluids: BlockFluids,
    pub reservoirs: ReservoirLimits,
    pub areas: Areas,
    pub saves: ChunkSaves,
    /// What lies in the world, and what each item is.
    pub lying: Lying,
    pub items: ItemRegistry,
    /// What is kept for who watches: nobody, unless the test says so.
    pub trace: MechanismTrace,
    /// The world's clock.
    pub clock: u64,
    /// What the world database would have of the cells time changes.
    pub stored: BTreeMap<ChunkPos, StoredTimed>,
}

pub(crate) fn at(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

/// Where the tests set the block they are about, the others in a line to its east.
/// The screen `mossholm:box` of a block that holds stacks.
const BOX: &str =
    "(slots: [(name: \"in\", count: 2, from: Block), (name: \"out\", count: 2, from: Block)])";
pub(crate) const START: BlockPos = BlockPos::new(5, 5, 5);

/// The box of a player standing in the middle of `pos`.
pub(crate) fn body(pos: BlockPos) -> Aabb {
    let mut feet = game_voxel::SubBlockPos::from_block(pos);
    feet.x += game_voxel::SUB_BLOCK_UNITS / 2;
    feet.z += game_voxel::SUB_BLOCK_UNITS / 2;
    game_sim::BodyMotion::DEFAULT.aabb(feet)
}

/// What a client that holds every chunk is told of `frame`, one that writes no block but as it
/// settles.
pub(crate) fn told(frame: &FrameEdits) -> Vec<WorldToClient> {
    let mut out = Vec::new();
    if frame.fallen.settled().is_empty() {
        // Nothing moved: each change goes on its own.
        let first = frame.records.len() - frame.signalled.records.len();
        out.extend(frame.records().take(first).map(block_changed));
    } else {
        frame.fallen.told(|_| true, &mut out);
    }
    let signalled = frame.signalled.messages.iter();
    out.extend(signalled.map(|(_, message)| message.clone()));
    out
}

/// What a client applies of `messages`, as `net::world_sync` does: each change in order, each
/// revision the next of its chunk.
pub(crate) fn apply(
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
        Self::built(files, &[])
    }

    /// [`Self::of`], with these structures.
    pub fn built(files: &[(&str, &str)], structures: &[(&str, &str)]) -> Self {
        let mut files = files.to_vec();
        files.sort_unstable();
        let mut loaded = game_content::blocks::load_packs(&[game_content::blocks::PackSource {
            dir: ENGINE_DIR,
            manifest: ENGINE_MANIFEST,
            block_files: &files,
            tag_files: &[],
            item_files: &[],
            item_change_files: &[],
            projectile_files: &[],
            body_files: &[],
            body_change_files: &[],
            screen_files: &[("box.ron", BOX)],
            sky_files: &[],
            gauge_files: &[],
            gauge_change_files: &[],
            mode_files: &[],
            mode_change_files: &[],
            hand_files: &[],
        }])
        .unwrap();
        let source = StructureSource {
            dir: ENGINE_DIR,
            manifest: loaded.manifest("mossholm").unwrap(),
            files: structures,
        };
        loaded.rules.structures = load_structures(&[source], &loaded).unwrap();
        Self::with(loaded)
    }

    /// No chunk loaded, and the blocks of these packs. Time does nothing before [`Self::time`].
    pub fn with(mut loaded: game_content::blocks::LoadedPacks) -> Self {
        loaded.rules.reservoirs = game_content::blocks::load_reservoirs(&loaded).unwrap();
        let rules = ContentRules {
            timed: Arc::default(),
            ..ContentRules::new(&loaded.rules, &loaded.registry, TimedWorld::default())
        };
        let mut game = Self {
            world: VoxelWorld::default(),
            saved: SavedBlocks::of(Arc::new(loaded.registry.clone())),
            registry: loaded.registry,
            updates: BlockUpdates::default(),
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
            flow: None,
            responses: ResponseLimits::default(),
            observed: true,
            bodies: Vec::new(),
            visitors: Vec::new(),
            presses: Vec::new(),
            now: 10,
            aging: loaded.rules.timed,
            timed: TimedLimits::default(),
            spreads: SpreadLimits::default(),
            signals: SignalLimits::default(),
            matches: MatchLimits::default(),
            fluids: BlockFluids::default(),
            reservoirs: ReservoirLimits::default(),
            areas: Areas::default(),
            saves: ChunkSaves::default(),
            lying: Lying::default(),
            items: loaded.items,
            trace: MechanismTrace::default(),
            clock: 1_000,
            stored: BTreeMap::new(),
        };
        game.follow(rules);
        game
    }

    /// The blocks do what `rules` say, as [`crate::insert_content_rules`] has it.
    fn follow(&mut self, rules: ContentRules) {
        self.updates.follow(&rules, false);
        self.saved = self.saved.clone().with_rules(Arc::new(rules));
    }

    /// Time changes the blocks from now on, in `world`. No chunk is loaded.
    pub fn time(&mut self, world: TimedWorld) {
        let SavedBlocks::Of { rules, .. } = &self.saved else {
            unreachable!("made with its registry");
        };
        let rules = ContentRules {
            timed: Arc::new(TimedRules::new(&self.aging, &self.registry, world)),
            ..ContentRules::clone(rules)
        };
        self.updates.timed = crate::mechanisms::TimedUpdates::default();
        self.follow(rules);
    }

    fn store(&mut self, rows: TimedRows) {
        for ((chunk, local), record) in rows {
            let cells = &mut self.stored.entry(chunk).or_default().cells;
            cells.retain(|&(at, _)| at != local);
            cells.extend(record.map(|record| (local, record)));
        }
    }

    /// `chunk` enters the world owing what a chunk edited before owes, where the time it was away
    /// took it: by the functions the server acquires and integrates one with.
    pub fn load(&mut self, chunk: ChunkPos, cells: impl Into<ChunkCells>) {
        let mut cells: ChunkCells = cells.into();
        let mut message = chunk_data_at(chunk, &cells, ChunkRevision(0)).unwrap();
        let stored = self.stored.get(&chunk).cloned().unwrap_or_default();
        let saved = self.saved.clone().at(self.clock);
        let (timed, _) = saved.age(chunk, &mut cells, &mut message, &stored).unwrap();
        for (revision, edit) in (1..).zip(&timed.edits) {
            assert_eq!(edit.revision, ChunkRevision(revision));
        }
        let origin = ChunkOrigin::Saved { edited: true };
        let owes = saved.owes(chunk, &cells, origin, timed);
        self.messages.0.insert(chunk, message);
        cells.insert_into(&mut self.world, chunk);
        self.updates.chunk_arrived(
            chunk,
            &owes,
            ArrivesIn {
                world: &self.world,
                revision: &|at| self.messages.revision(at),
                waiting_borders: FlowBudget::default().waiting,
                now: Tick(self.now),
            },
            |other| !other.is_in_world(),
        );
        if let Some(stored) = self.stored.get_mut(&chunk) {
            stored.released = None;
        }
        self.store(owes.timed.rows);
    }

    /// `chunk` leaves the world, with all it owes: its blocks.
    pub fn unload(&mut self, chunk: ChunkPos) -> ChunkStorage {
        let blocks = self.world.chunk(chunk).unwrap().clone();
        self.world.remove_chunk(chunk);
        self.fluids.unloaded(chunk);
        if self.updates.chunk_unloaded(chunk) {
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
        frame.follow_trace(&self.trace);
        for &(pos, block) in writes {
            let cell = Cell::single(block);
            let (_, [_, fluid]) = self.world.write_cell(&self.registry, pos, cell).unwrap();
            frame.record(&mut self.messages, pos, [cell, cell], fluid);
        }
        for pos in std::mem::take(&mut self.presses) {
            let old = self.world.block(pos).unwrap();
            let new = self.registry.pressed(old, Face::PosY).unwrap();
            for (at, cell) in change_whole(&self.world, &self.registry, pos, old, new).unwrap() {
                let (_, [_, fluid]) = self.world.write_cell(&self.registry, at, cell).unwrap();
                frame.record(&mut self.messages, at, [cell, cell], fluid);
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
        frame.note_rest(&self.registry);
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
            &mut ScheduleLimits::default(),
            observed,
            &bodies,
        );
        frame.age(
            &mut ctx,
            &mut self.updates,
            &mut { self.timed },
            self.clock,
            observed,
            &bodies,
        );
        frame.spread(
            &mut ctx,
            &mut self.updates,
            &mut { self.spreads },
            &self.sky,
            observed,
            &bodies,
        );
        frame.respond(
            &mut ctx,
            &mut self.updates,
            &mut { self.responses },
            &self.sky,
            observed,
            &players,
            &bodies,
        );
        frame.sense(
            &mut ctx,
            &mut self.updates.senses,
            &mut { self.responses },
            Counts {
                players: &players,
                lying: Some(&mut self.lying),
                items: Some(&self.items),
            },
            &bodies,
        );
        frame.match_structures(
            &mut ctx,
            &mut self.updates.matches,
            &mut { self.matches },
            &bodies,
        );
        let mut held = Held {
            fluids: &mut self.fluids,
            saves: self.saves.of_mut(RealmId::MAIN),
        };
        frame.pour(
            &mut ctx,
            &mut self.updates.reservoirs,
            &mut held,
            Some(&self.areas),
            &mut { self.reservoirs },
            self.clock,
        );
        if let Some(mut budget) = self.flow {
            frame.flow(
                &mut ctx,
                &mut self.updates.flow,
                &mut budget,
                observed,
                &bodies,
            );
        }
        frame.show_fluids(
            &mut ctx,
            &mut self.updates.reservoirs,
            &mut held,
            &mut { self.reservoirs },
            self.clock,
            &bodies,
        );
        frame.note_rest(&self.registry);
        frame.settle(&mut ctx, &mut self.updates, &mut { self.budget }, &bodies);
        frame.signal(
            &mut ctx,
            &mut self.updates,
            &mut { self.signals },
            self.responses.max_chain,
            observed,
        );
        frame.tell_trace(&ctx, &mut self.updates.responses, &mut self.trace);
        frame.follow_senses(&self.world, &mut self.updates.senses);
        frame.follow_matches(&self.world, &mut self.updates.matches);
        frame.follow_movers(&self.world, &mut self.updates.movers);
        frame.follow_reservoirs(&self.world, &mut self.updates.reservoirs);
        if self.flow.is_some() {
            frame.wake(
                &self.world,
                &self.registry,
                &mut self.updates.flow,
                self.now,
            );
        }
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
            &mut { self.timed },
            self.clock,
            self.now,
        );
        frame.judge_spreads(
            &self.world,
            &self.registry,
            &self.sky,
            &mut self.updates.spreads,
            &mut { self.spreads },
            self.now,
        );
        frame.follow_block_fluids(
            &mut self.fluids,
            &self.registry,
            &mut self.saves.of_mut(RealmId::MAIN),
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
            && self.updates.signals.is_empty()
            && self.updates.senses.is_empty()
            && self.updates.matches.is_empty()
            && self.updates.reservoirs.is_empty()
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

/// Ten seconds of ticks, over which a wave that is spread out goes.
pub(crate) const SPREAD: usize = 300;

/// What of `all` a wave over `ticks` ticks switches at its tick `tick`: as many at each, in order.
pub(crate) fn share<T>(all: &[T], ticks: usize, tick: usize) -> &[T] {
    let upto = |tick: usize| all.len() * tick.min(ticks) / ticks;
    &all[upto(tick)..upto(tick + 1)]
}

/// What a wave of changes costs, tick after tick: printed, never judged, a time being a measure of one
/// machine.
#[derive(Default)]
pub(crate) struct Wave {
    times: Vec<Duration>,
    /// The most that waited after a tick, and the most ticks one waited past its turn.
    waiting: usize,
    overdue: u32,
}

impl Wave {
    /// A tick took so long, and left so many waiting, the oldest so many ticks past its turn.
    pub fn tick(&mut self, took: Duration, waiting: usize, overdue: u32) {
        self.times.push(took);
        self.waiting = self.waiting.max(waiting);
        self.overdue = self.overdue.max(overdue);
        assert!(self.times.len() < 20_000, "it never comes to rest");
    }

    /// Ticks so far.
    pub fn ticks(&self) -> usize {
        self.times.len()
    }

    /// Says it of the wave `name`, switched over `ticks` ticks, which made `changes`.
    pub fn print(mut self, name: &str, ticks: usize, changes: usize) {
        self.times.sort_unstable();
        let at = |per_mille: usize| self.times[(self.times.len() - 1) * per_mille / 1000];
        eprintln!(
            "{name}: {changes} changes, at rest after {} ticks, {} past the last switch; at most {} \
             waiting, {} ticks late; a tick {:?} median, {:?} p99, {:?} worst",
            self.times.len(),
            self.times.len().saturating_sub(ticks),
            self.waiting,
            self.overdue,
            at(500),
            at(990),
            at(1000),
        );
    }
}

/// What `frame` noted for who watches.
pub(crate) fn notes(frame: &FrameEdits) -> &Notes {
    &frame.notes
}

/// The change `index` of `frame` is of the fluid of its cell alone.
pub(crate) fn fluid_alone(frame: &mut FrameEdits, index: usize) {
    frame.answered.fluid_alone(index);
}

/// What a client holding the chunks for which `holds` is true is told of the falls and the pushes of
/// `frame`.
pub(crate) fn told_of_falls(
    frame: &FrameEdits,
    holds: impl Fn(ChunkPos) -> bool,
) -> Vec<WorldToClient> {
    let mut out = Vec::new();
    frame.fallen.told(holds, &mut out);
    out
}
