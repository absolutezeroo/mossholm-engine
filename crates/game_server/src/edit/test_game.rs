//! A world small enough to set by hand and settled as the server does it, tick after tick, for the
//! tests of what blocks do by themselves: those that come down (`falls`), those that push
//! (`pushes`).

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::{ChangedCell, WorldToClient};
use game_sim::VoxelWorld;
use game_voxel::{
    Aabb, BlockId, BlockPos, BlockRegistry, Cell, ChunkPos, ChunkRevision, ChunkStorage, LocalPos,
    SupportScan,
};

use super::{
    BlockUpdates, FallLimits, FallRules, FlowContext, FrameEdits, PushRules, SettleBudget,
    block_changed,
};
use crate::world::{ChunkMessages, ChunkResidency, ModifiedCaps, chunk_data};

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
    pub caps: ModifiedCaps,
    pub budget: SettleBudget,
    pub bodies: Vec<Aabb>,
    pub now: u32,
}

pub(in crate::edit) fn at(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

/// The box of a player standing in the middle of `pos`.
pub(in crate::edit) fn body(pos: BlockPos) -> Aabb {
    let mut feet = game_voxel::SubBlockPos::from_block(pos);
    feet.x += game_voxel::SUB_BLOCK_UNITS / 2;
    feet.z += game_voxel::SUB_BLOCK_UNITS / 2;
    game_sim::player_aabb(feet)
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
        }])
        .unwrap();
        let mut updates = BlockUpdates::default();
        updates.falls.rules = Arc::new(FallRules::new(&loaded.falls, &loaded.registry));
        updates.pushes.rules = Arc::new(PushRules::new(&loaded.pushes, &loaded.registry));
        Self {
            world: VoxelWorld::default(),
            registry: loaded.registry,
            updates,
            residency: ChunkResidency::default(),
            messages: ChunkMessages::default(),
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
            bodies: Vec::new(),
            now: 10,
        }
    }

    /// `chunk` enters the world owing what a chunk edited before owes.
    pub fn load(&mut self, chunk: ChunkPos, blocks: ChunkStorage) {
        let mut scan = SupportScan::default();
        self.updates
            .falls
            .rules
            .scan(&self.registry, &blocks, None, None, &mut scan);
        self.updates.pushes.rules.scan(&blocks, None, &mut scan);
        self.messages
            .0
            .insert(chunk, chunk_data(chunk, &blocks).unwrap());
        self.world.insert_chunk(chunk, blocks);
        let world = &self.world;
        self.updates.catch_up.integrated(
            chunk,
            &scan,
            |other| world.chunk(other).is_some(),
            |other| !other.is_in_world(),
        );
        self.updates.wake_parked_pushes(chunk);
    }

    /// The state `name` gives, `block` or `block[property=value,..]`: the default one but for the
    /// properties it names.
    pub fn id(&self, name: &str) -> BlockId {
        let (name, values) = name.split_once('[').unwrap_or((name, ""));
        let registry = &self.registry;
        let block = registry.type_of(&format!("mossholm:{name}")).unwrap();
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

    /// Writes behind the frame's back: nothing follows from it.
    pub fn set(&mut self, pos: BlockPos, name: &str) {
        let block = self.id(name);
        self.world.set_block(pos, block).unwrap();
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
        let mut ctx = FlowContext {
            world: &mut self.world,
            registry: &self.registry,
            residency: &mut self.residency,
            caps: self.caps,
            messages: &mut self.messages,
            now: self.now,
        };
        frame.settle(&mut ctx, &mut self.updates, self.budget, &self.bodies);
        self.now += 1;
        frame
    }

    /// Whether nothing is left to judge, now or later.
    pub fn is_calm(&self) -> bool {
        self.updates.is_empty()
            && self.updates.catch_up.candidates() == 0
            && self.updates.falls.turns.is_empty()
            && self.updates.pushes.turns.is_empty()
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
