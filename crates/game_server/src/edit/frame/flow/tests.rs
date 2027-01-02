//! The flow over whole ticks, with the shipped fluids: where a source ends, how it drains, what
//! it washes and makes, that a client following the messages holds the same cells, that an
//! interrupted flood ends like another, and that nothing runs when nothing moves.

mod budget;
mod loads;
mod reactions;
mod washes;

use std::collections::BTreeMap;

use game_content::blocks::{FluidReaction, LoadedPacks};
use game_voxel::{ChunkRevision, ChunkStorage, LocalPos};

use super::*;
use crate::mechanisms::{FlowRules, Layers};
use crate::world::chunk_data;

const CAPS: ModifiedCaps = ModifiedCaps {
    global: 1000,
    per_client: 1000,
};

struct Game {
    world: VoxelWorld,
    registry: BlockRegistry,
    flow: FlowUpdates,
    residency: ChunkResidency,
    messages: ChunkMessages,
    caps: ModifiedCaps,
    budget: FlowBudget,
    now: u32,
    /// The world as a client that applies every message holds it.
    client: VoxelWorld,
    revisions: BTreeMap<ChunkPos, ChunkRevision>,
}

fn at(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

/// `loaded` with these reactions as lava's.
fn with_reactions(mut loaded: LoadedPacks, reactions: &[FluidReaction]) -> LoadedPacks {
    let lava = loaded
        .rules
        .fluids
        .get_mut("mossholm_survival:lava")
        .unwrap();
    lava.reactions = reactions.to_vec();
    loaded
}

/// The shipped packs, with blocks that leave another when a fluid washes them away (ADR 0033,
/// amendment of 2026-12-23): the tuft a stem that holds a fluid, the crumb a full block, the drape
/// one that hangs from the cell above.
fn leaving() -> LoadedPacks {
    let washed = |by: &str, becomes: &str| {
        format!(
            "(solid: false, opaque: false, color: (9, 0, 0), components: [floodable({by}), becomes(on_wash: \"mossholm_survival:{becomes}\")])"
        )
    };
    let water = "by: Some([\"mossholm_survival:water\"])";
    let (crumb, drape, tuft) = (
        washed(water, "test_lump"),
        washed("", "test_tassel"),
        washed("", "test_stem"),
    );
    let mut files = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.extend([
        ("test_crumb.ron", crumb.as_str()),
        ("test_drape.ron", drape.as_str()),
        ("test_lump.ron", "(color: (1, 1, 1))"),
        (
            "test_stem.ron",
            "(solid: false, opaque: false, color: (9, 0, 0), components: [holds_fluid])",
        ),
        (
            "test_tassel.ron",
            "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: above)])",
        ),
        ("test_tuft.ron", tuft.as_str()),
    ]);
    files.sort_unstable();
    game_content::test_support::shipped_with(&files).unwrap()
}

impl Game {
    /// The loaded chunks `(x, z)`, a stone floor at y = 0 and air over it.
    fn new(chunks: &[(i32, i32)]) -> Self {
        Self::of(game_content::test_support::shipped(), chunks)
    }

    fn of(loaded: LoadedPacks, chunks: &[(i32, i32)]) -> Self {
        let rules = FlowRules::new(
            &loaded.rules.fluids,
            &loaded.rules.floodable,
            &loaded.registry,
        );
        let mut game = Self {
            world: VoxelWorld::default(),
            registry: loaded.registry,
            flow: FlowUpdates::new(Arc::new(rules)),
            residency: ChunkResidency::default(),
            messages: ChunkMessages(BTreeMap::new()),
            caps: CAPS,
            budget: FlowBudget::default(),
            now: 0,
            client: VoxelWorld::default(),
            revisions: BTreeMap::new(),
        };
        for &(x, z) in chunks {
            game.load(ChunkPos::new(x, 0, z));
        }
        game
    }

    /// The same, lava's reactions being these.
    fn reacting(reactions: &[FluidReaction]) -> Self {
        Self::of(
            with_reactions(game_content::test_support::shipped(), reactions),
            &[(0, 0)],
        )
    }

    fn block(&self, pos: BlockPos) -> BlockId {
        self.world.block(pos).unwrap()
    }

    /// A block a player sets, its fluid gone.
    fn set(&mut self, pos: BlockPos, name: &str) {
        self.put(pos, name);
        self.touch(pos);
    }

    fn load_air(&mut self, chunk: ChunkPos) {
        self.load_blocks(chunk, ChunkStorage::default());
    }

    fn load(&mut self, chunk: ChunkPos) {
        let stone = self.id("stone");
        let floor = ChunkStorage::from_fn(|at| if at.y() == 0 { stone } else { BlockId::AIR });
        self.load_blocks(chunk, floor);
    }

    fn load_blocks(&mut self, chunk: ChunkPos, floor: ChunkStorage) {
        self.messages
            .0
            .insert(chunk, chunk_data(chunk, &floor).unwrap());
        self.world.insert_chunk(chunk, floor.clone());
        self.client.insert_chunk(chunk, floor);
        self.revisions.insert(chunk, ChunkRevision(0));
        self.arrives(chunk, &[]);
    }

    fn arrives(&mut self, chunk: ChunkPos, owed: &[LocalPos]) {
        let revision = |at| self.messages.revision(at);
        let most = self.budget.waiting;
        self.flow
            .integrated(&self.world, chunk, owed, revision, most, self.now);
    }

    /// `chunk` unloads, as the server's sweep has it.
    fn unload(&mut self, chunk: ChunkPos) {
        for world in [&mut self.world, &mut self.client] {
            assert!(world.remove_chunk(chunk).is_some());
        }
        self.messages.0.remove(&chunk);
        self.flow.schedule.unloaded(chunk);
    }

    fn id(&self, name: &str) -> BlockId {
        if name == "air" {
            return BlockId::AIR;
        }
        let key = self
            .registry
            .resolve_name(&format!("mossholm_survival:{name}"))
            .unwrap();
        self.registry.id_of(&key).unwrap()
    }

    /// A block written outside the flow, on both sides.
    fn put(&mut self, pos: BlockPos, name: &str) {
        let block = Cell::single(self.id(name));
        for world in [&mut self.world, &mut self.client] {
            world.write_cell(&self.registry, pos, block).unwrap();
        }
    }

    /// The turns a block changed at `pos` gives, as an edit's record does.
    fn touch(&mut self, pos: BlockPos) {
        let mut frame = FrameEdits::new(false);
        let cell = self.world.cell(pos).unwrap();
        frame.records.push(EditRecord {
            pos,
            revision: ChunkRevision(0),
            block: cell.first,
            second: cell.second,
            fluid: self.world.fluid(pos).unwrap(),
        });
        frame.wake(&self.world, &self.registry, &mut self.flow, self.now);
    }

    fn pour(&mut self, pos: BlockPos, name: &str) {
        let fluid = if name == "none" {
            BlockId::AIR
        } else {
            self.id(name)
        };
        self.flow.write(pos, fluid);
    }

    fn tick(&mut self) {
        self.tick_seen(|_| true, &[]);
    }

    /// The blocks that went.
    fn tick_seen(
        &mut self,
        seen: impl Fn(ChunkPos) -> bool,
        bodies: &[Aabb],
    ) -> Vec<crate::edit::Gone> {
        let mut frame = FrameEdits::new(false);
        let mut ctx = FlowContext {
            world: &mut self.world,
            registry: &self.registry,
            residency: &mut self.residency,
            caps: self.caps,
            messages: &mut self.messages,
            now: self.now,
        };
        frame.flow(&mut ctx, &mut self.flow, &mut { self.budget }, seen, bodies);
        frame.wake(&self.world, &self.registry, &mut self.flow, self.now);
        for (_, message) in &frame.flowed {
            self.follow(message);
        }
        self.now += 1;
        frame.take_gone()
    }

    /// Applies a message as a client does, its revisions without a gap.
    fn follow(&mut self, message: &WorldToClient) {
        let (chunk, revision, cells) = match message {
            WorldToClient::FluidsChanged {
                chunk,
                revision,
                cells,
            } => (*chunk, *revision, cells.as_slice()),
            WorldToClient::BlockChanged { pos, revision, .. } => (pos.chunk(), *revision, &[][..]),
            other => panic!("{other:?}"),
        };
        let held = self.revisions.get_mut(&chunk).unwrap();
        held.0 += u32::try_from(cells.len().max(1)).unwrap();
        assert_eq!(*held, revision, "a gap in {chunk:?}");
        if let WorldToClient::BlockChanged { pos, block, .. } = message {
            self.client
                .write_cell(&self.registry, *pos, Cell::single(*block))
                .unwrap();
        }
        for cell in cells {
            let pos = chunk.block(LocalPos::from_index(cell.index).unwrap());
            self.client.set_fluid(pos, cell.block).unwrap();
        }
    }

    /// Ticks until nothing waits; the client then holds the server's cells.
    fn settle(&mut self) {
        for _ in 0..4000 {
            self.tick();
            if self.flow.is_quiet() {
                self.same_as_client();
                return;
            }
        }
        panic!("never settles: {} wait", self.flow.schedule.len());
    }

    fn same_as_client(&self) {
        for chunk in self.world.chunk_positions() {
            for pos in LocalPos::all().map(|at| chunk.block(at)) {
                assert_eq!(self.world.cell(pos), self.client.cell(pos), "{pos:?}");
                assert_eq!(self.world.fluid(pos), self.client.fluid(pos), "{pos:?}");
            }
        }
    }

    /// Level (0 to 7), or 8 when falling; `None` without fluid.
    fn level(&self, pos: BlockPos) -> Option<u8> {
        let state = self.registry.fluid(self.world.fluid(pos)?)?;
        Some(if state.falling { 8 } else { state.level })
    }

    /// Every fluid cell of the world.
    fn fluids(&self) -> BTreeMap<BlockPos, BlockId> {
        self.world
            .chunk_positions()
            .flat_map(|chunk| LocalPos::all().map(move |at| chunk.block(at)))
            .filter_map(|pos| Some((pos, self.world.fluid(pos)?)))
            .filter(|&(_, fluid)| fluid != BlockId::AIR)
            .collect()
    }

    /// The server stops, then its chunks load back in `order`, `ticks` apart.
    fn restart_in(&mut self, order: &[ChunkPos], ticks: u32) {
        let rules = Arc::clone(&self.flow.rules);
        self.flow = FlowUpdates::new(Arc::clone(&rules));
        self.same_as_client();
        let mut saved = std::mem::take(&mut self.world);
        for &chunk in order {
            let fluids = saved
                .fluid_layer(chunk)
                .map(|layer| ChunkStorage::clone(layer));
            let parts = saved.second_layer(chunk).cloned();
            let blocks = saved.remove_chunk(chunk).unwrap();
            let owed = rules.scan(
                &self.registry,
                chunk,
                Layers {
                    blocks: &blocks,
                    parts: parts.as_deref(),
                    fluids: fluids.as_ref(),
                },
            );
            match parts {
                Some(parts) => self.world.insert_chunk_with_parts(
                    chunk,
                    ChunkStorage::clone(&blocks),
                    ChunkStorage::clone(&parts),
                ),
                None => self.world.insert_chunk(chunk, ChunkStorage::clone(&blocks)),
            };
            if let Some(fluids) = fluids {
                self.world.insert_fluid_layer(chunk, fluids);
            }
            self.arrives(chunk, &owed);
            for _ in 0..ticks {
                self.tick();
            }
        }
    }

    /// The same, all at once.
    fn restart(&mut self) {
        let chunks: Vec<_> = self.world.chunk_positions().collect();
        self.restart_in(&chunks, 0);
    }
}

/// On flat ground a source ends as Minecraft's: a diamond seven cells out, a level lost per
/// cell. Then nothing runs; without its source it all goes.
#[test]
fn a_source_spreads_seven_cells_and_drains_with_its_source() {
    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(16, 1, 16), "water");
    game.settle();
    for x in 0..32 {
        for z in 0..32 {
            let away = (x - 16_i32).abs() + (z - 16_i32).abs();
            let expected = u8::try_from(away).ok().filter(|&away| away <= 7);
            assert_eq!(game.level(at(x, 1, z)), expected, "({x}, {z})");
        }
    }
    let steps = game.flow.steps;
    for _ in 0..100 {
        game.tick();
    }
    assert_eq!(game.flow.steps, steps, "a still fluid costs nothing");
    game.pour(at(16, 1, 16), "none");
    game.settle();
    assert_eq!(game.fluids(), BTreeMap::new());
}

/// A change beside a fluid that lies as it should gives a turn to none of its cells: a flood is not
/// late for turns that do nothing. Failed before: each cell around the change had one.
#[test]
fn a_fluid_with_nowhere_to_go_has_no_turn() {
    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(16, 1, 16), "water");
    game.settle();
    let steps = game.flow.steps;
    for &pos in game.fluids().keys() {
        game.touch(pos);
        assert!(game.flow.is_quiet(), "{pos:?}");
    }
    // Where there is somewhere to go, it has one.
    game.put(at(16, 0, 18), "air");
    game.touch(at(16, 0, 18));
    game.settle();
    assert!(game.flow.steps > steps);
    assert_eq!(game.level(at(16, 0, 18)), Some(8));
}

/// Lava loses two levels a cell: three cells out.
#[test]
fn a_thicker_fluid_reaches_less_far() {
    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(16, 1, 16), "lava");
    game.settle();
    assert_eq!(game.level(at(19, 1, 16)), Some(6));
    assert_eq!(game.level(at(20, 1, 16)), None);
}

/// A flow goes to the nearest way down only, and falls to the ground as a full column.
#[test]
fn a_flow_seeks_the_way_down() {
    let mut game = Game::new(&[(0, 0)]);
    for x in 10..=20 {
        for z in 10..=20 {
            if (x, z) != (18, 15) {
                game.put(at(x, 8, z), "stone");
            }
        }
    }
    game.pour(at(15, 9, 15), "water");
    game.settle();
    assert_eq!(game.level(at(16, 9, 15)), Some(1));
    assert_eq!(game.level(at(17, 9, 15)), Some(2));
    assert_eq!(game.level(at(14, 9, 15)), None, "away from the hole");
    for y in 1..=8 {
        assert_eq!(game.level(at(18, y, 15)), Some(8), "y {y}");
    }
    assert_eq!(game.level(at(19, 1, 15)), Some(1), "spreads at its foot");
}

/// Between two sources over ground a third forms; lava's never does.
#[test]
fn a_source_forms_between_two() {
    for (fluid, middle) in [("water", 0), ("lava", 2)] {
        let mut game = Game::new(&[(0, 0)]);
        game.pour(at(15, 1, 16), fluid);
        game.pour(at(17, 1, 16), fluid);
        game.settle();
        assert_eq!(game.level(at(16, 1, 16)), Some(middle), "{fluid}");
    }
}

/// Changes far from any fluid cost nothing more than being counted, however many.
#[test]
fn a_dry_land_tells_no_fluid() {
    let mut game = Game::new(&[(0, 0)]);
    let mut frame = FrameEdits::new(false);
    for pos in LocalPos::all().map(|local| ChunkPos::new(0, 0, 0).block(local)) {
        frame.records.push(EditRecord {
            pos,
            revision: ChunkRevision(1),
            block: BlockId::AIR,
            second: BlockId::AIR,
            fluid: BlockId::AIR,
        });
    }
    frame.wake(&game.world, &game.registry, &mut game.flow, 0);
    assert!(game.flow.is_quiet());
    // With fluid near, the far ones are told a few at a time.
    game.pour(at(16, 1, 16), "water");
    game.tick();
    frame.wake(&game.world, &game.registry, &mut game.flow, 0);
    assert!(game.flow.far.len() > 30_000);
    let waiting = game.flow.far.len();
    game.tick();
    assert!(game.flow.far.len() >= waiting - FAR_WAKES_PER_TICK);
    game.settle();
}

mod settled {
    //! ADR 0047: once nothing waits, a load would find nothing to do either.

    use proptest::prelude::*;

    use super::*;

    /// What a tick does before it runs, at a cell of the pit.
    #[derive(Clone, Debug)]
    enum Act {
        Pour(&'static str),
        Drain,
        Build(&'static str),
        Dig,
    }

    fn act() -> impl Strategy<Value = Act> {
        prop_oneof![
            3 => Just(Act::Pour("water")),
            2 => Just(Act::Drain),
            3 => prop_oneof![
                Just("stone"),
                Just("oak_planks_fence"),
                Just("cobweb"),
                Just("stone_slab"),
            ]
            .prop_map(Act::Build),
            2 => Just(Act::Dig),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        /// Any pours, drains and builds of one fluid across a border, mid-flow included.
        #[test]
        fn whatever_happens_a_settled_world_owes_nothing(
            acts in prop::collection::vec(
                ((26..38_i32, 1..5_i32, 12..20_i32), act(), 0..30_u32),
                1..14,
            ),
            first in 0..2_i32,
            apart in 0..60_u32,
        ) {
            let mut game = Game::new(&[(0, 0), (1, 0)]);
            for ((x, y, z), act, ticks) in acts {
                let pos = at(x, y, z);
                match act {
                    Act::Pour(fluid) => game.pour(pos, fluid),
                    Act::Drain => game.pour(pos, "none"),
                    Act::Build(block) => {
                        game.put(pos, block);
                        game.touch(pos);
                    }
                    Act::Dig => {
                        for world in [&mut game.world, &mut game.client] {
                            let air = Cell::single(BlockId::AIR);
                            world.write_cell(&game.registry, pos, air).unwrap();
                        }
                        game.touch(pos);
                    }
                }
                for _ in 0..ticks {
                    game.tick();
                }
                // Mid-flow too, a cell given no turn would have done nothing in it.
                let view = View::new(&game.world, &game.registry, &game.flow.rules);
                for &pos in game.fluids().keys() {
                    if view.wake(pos).is_none() {
                        let writes =
                            game.flow.rules.step(&game.world, &game.registry, pos, |_| Some(0));
                        prop_assert!(writes.is_empty(), "{:?}: {:?}", pos, writes);
                    }
                }
            }
            game.settle();
            let settled = game.fluids();
            let order = [first, 1 - first].map(|x| ChunkPos::new(x, 0, 0));
            game.restart_in(&order, apart);
            game.settle();
            prop_assert_eq!(game.flow.changed, 0);
            prop_assert_eq!(game.fluids(), settled);
        }
    }
}

/// A way down opened or closed some cells off turns a settled flow, as it would have gone.
#[test]
fn a_hole_dug_near_a_settled_flow_draws_it() {
    let mut game = Game::new(&[(0, 0)]);
    let hole = at(13, 1, 10);
    for x in 5..=15 {
        for z in 5..=15 {
            if at(x, 1, z) != hole {
                game.put(at(x, 1, z), "stone");
            }
        }
    }
    game.pour(at(10, 2, 10), "water");
    game.settle();
    assert_eq!(game.level(at(9, 2, 10)), None, "towards the hole only");
    game.put(at(13, 2, 10), "stone");
    game.touch(at(13, 2, 10));
    game.settle();
    assert_eq!(game.level(at(9, 2, 10)), Some(1), "no way down is left");
}
