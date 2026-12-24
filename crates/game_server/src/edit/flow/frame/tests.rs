//! The flow over whole ticks, with the shipped fluids: where a source ends, how it drains, what
//! it washes and makes, that a client following the messages holds the same cells, that an
//! interrupted flood ends like another, and that nothing runs when nothing moves.

use std::collections::BTreeMap;

use game_content::{
    FluidOutcome, FluidOutcomes, FluidReaction, FluidSide, FluidSourceState, FluidTurns,
    LoadedPacks,
};
use game_protocol::PlayerId;
use game_voxel::{ChunkRevision, ChunkStorage};

use super::super::Layers;
use super::*;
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
    let lava = loaded.fluids.get_mut("mossholm_survival:lava").unwrap();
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
        let rules = FlowRules::new(&loaded.fluids, &loaded.floodable, &loaded.registry);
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
        self.flow
            .integrated(&self.world, chunk, owed, revision, self.now);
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

    fn tick_seen(&mut self, seen: impl Fn(ChunkPos) -> bool, bodies: &[Aabb]) {
        let mut frame = FrameEdits::new(false);
        let mut ctx = FlowContext {
            world: &mut self.world,
            registry: &self.registry,
            residency: &mut self.residency,
            caps: self.caps,
            messages: &mut self.messages,
            now: self.now,
        };
        frame.flow(&mut ctx, &mut self.flow, self.budget, seen, bodies);
        frame.wake(&self.world, &self.registry, &mut self.flow, self.now);
        for (_, message) in &frame.flowed {
            self.follow(message);
        }
        self.now += 1;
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

/// The pack's reactions: a source of lava touched by water is obsidian, its flow is
/// cobblestone, and lava falling onto water makes stone.
#[test]
fn lava_and_water_make_blocks() {
    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    game.pour(at(10, 2, 10), "water");
    game.settle();
    assert_eq!(game.world.block(at(10, 1, 10)), Some(game.id("obsidian")));

    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    game.pour(at(16, 1, 10), "water");
    game.settle();
    let made = game.id("cobblestone");
    assert!(
        (11..16).any(|x| game.world.block(at(x, 1, 10)) == Some(made)),
        "where the flows met"
    );

    let mut game = Game::new(&[(0, 0)]);
    game.pour(at(10, 1, 10), "water");
    game.settle();
    game.pour(at(10, 5, 10), "lava");
    game.settle();
    assert_eq!(game.world.block(at(10, 1, 10)), Some(game.id("stone")));
}

/// A reaction of lava's with `with`, on any side, giving `gives` at once in lava's own cell.
fn reaction(with: &str, gives: &[(&str, u32)]) -> FluidReaction {
    let full = |name: &str| format!("mossholm_survival:{name}");
    FluidReaction {
        with: full(with),
        with_state: FluidSourceState::Any,
        side: FluidSide::Any,
        state: FluidSourceState::Any,
        turns: FluidTurns::Own,
        gives: FluidOutcomes(
            gives
                .iter()
                .map(|&(name, weight)| FluidOutcome {
                    name: full(name),
                    weight,
                })
                .collect(),
        ),
        delay_ms: 0,
    }
}

/// Step W11: a fluid reacts with a block it lies against, whole or not, and with no other.
#[test]
fn a_fluid_reacts_with_a_block() {
    for (with, reacts) in [
        ("snow_block", true),
        ("cobblestone_slab", true),
        ("dirt", false),
    ] {
        let mut game = Game::reacting(&[
            reaction("snow_block", &[("obsidian", 1)]),
            reaction("cobblestone_slab", &[("obsidian", 1)]),
        ]);
        game.pour(at(10, 1, 10), "lava");
        game.settle();
        game.set(at(11, 1, 10), with);
        game.settle();
        let made = game.id(if reacts { "obsidian" } else { "air" });
        assert_eq!(game.block(at(10, 1, 10)), made, "{with}");
        assert_ne!(game.block(at(11, 1, 10)), BlockId::AIR, "{with} stays");
    }
}

/// A reaction may turn the block it touches instead, into a block or a fluid's source; a
/// fluid's source into another's.
#[test]
fn a_reaction_turns_the_other() {
    let other = |with, gives: &str, state| FluidReaction {
        turns: FluidTurns::Other,
        with_state: state,
        ..reaction(with, &[(gives, 1)])
    };
    let any = FluidSourceState::Any;
    let mut game = Game::reacting(&[
        other("snow_block", "water", any),
        other("dirt", "cobblestone", any),
    ]);
    game.put(at(11, 1, 10), "snow_block");
    game.put(at(9, 1, 10), "dirt");
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    assert_eq!(game.block(at(9, 1, 10)), game.id("cobblestone"));
    assert_eq!(game.block(at(11, 1, 10)), BlockId::AIR);
    assert_eq!(game.world.fluid(at(11, 1, 10)), Some(game.id("water")));
    assert_eq!(game.world.fluid(at(10, 1, 10)), Some(game.id("lava")));

    // A pool turns whole, source after source, and it ends.
    let mut game = Game::reacting(&[other("water", "lava", FluidSourceState::Source)]);
    for x in 4..9 {
        game.pour(at(x, 1, 10), "water");
    }
    game.settle();
    game.pour(at(9, 1, 10), "lava");
    game.settle();
    let lava = Some(game.id("lava"));
    assert!((4..=9).all(|x| game.world.fluid(at(x, 1, 10)) == lava));
}

/// Several things a reaction may give come as often as their weights say, on one spot too.
#[test]
fn a_reaction_draws_what_it_gives() {
    let mut game = Game::reacting(&[reaction(
        "snow_block",
        &[("cobblestone", 3), ("coal_ore", 1)],
    )]);
    let (common, rare) = (game.id("cobblestone"), game.id("coal_ore"));
    game.put(at(11, 1, 10), "snow_block");
    let mut drawn = [0, 0];
    for _ in 0..400 {
        game.pour(at(10, 1, 10), "lava");
        while game.block(at(10, 1, 10)) == BlockId::AIR {
            game.tick();
        }
        let made = game.block(at(10, 1, 10));
        assert!(made == common || made == rare);
        drawn[usize::from(made == rare)] += 1;
        game.set(at(10, 1, 10), "air");
    }
    assert!((60..=140).contains(&drawn[1]), "a quarter: {drawn:?}");
}

/// A contact lasts `delay_ms` before it acts; broken, it starts over; a restart meanwhile ends
/// the same.
#[test]
fn a_reaction_waits_for_its_contact_to_last() {
    let slow = FluidReaction {
        delay_ms: 2000,
        ..reaction("snow_block", &[("obsidian", 1)])
    };
    let mut game = Game::reacting(&[slow]);
    let (pool, beside) = (at(10, 1, 10), at(11, 1, 10));
    game.pour(pool, "lava");
    game.settle();
    game.set(beside, "snow_block");
    let run = |game: &mut Game, ticks: u32| (0..ticks).for_each(|_| game.tick());
    run(&mut game, 50);
    game.set(beside, "stone");
    run(&mut game, 50);
    assert_eq!(game.block(pool), BlockId::AIR, "broken off");
    game.set(beside, "snow_block");
    run(&mut game, 58);
    assert_eq!(game.block(pool), BlockId::AIR, "not yet");
    run(&mut game, 5);
    let obsidian = game.id("obsidian");
    assert_eq!(game.block(pool), obsidian);

    game.set(pool, "air");
    game.pour(pool, "lava");
    run(&mut game, 30);
    game.restart();
    run(&mut game, 30);
    assert_eq!(game.block(pool), BlockId::AIR, "counted anew");
    game.settle();
    assert_eq!(game.block(pool), obsidian);
}

/// With a delay and its own product as the other, a flow hardens cell after cell.
#[test]
fn a_flow_hardens_little_by_little() {
    let harden = |with| FluidReaction {
        delay_ms: 500,
        side: FluidSide::Beside,
        ..reaction(with, &[("cobblestone", 1)])
    };
    let mut game = Game::reacting(&[harden("snow_block"), harden("cobblestone")]);
    // A gutter, so that the flow is one line.
    for x in 9..14 {
        game.put(at(x, 1, 9), "stone");
        game.put(at(x, 1, 11), "stone");
    }
    game.put(at(9, 1, 10), "stone");
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    assert_eq!(game.level(at(12, 1, 10)), Some(4));
    game.set(at(13, 1, 10), "snow_block");
    let made = game.id("cobblestone");
    let mut hardened = [0; 3];
    while hardened[0] == 0 {
        game.tick();
        for (x, when) in (10..).zip(&mut hardened) {
            if *when == 0 && game.block(at(x, 1, 10)) == made {
                *when = game.now;
            }
        }
        assert!(game.now < 4000, "{hardened:?}");
    }
    let [last, middle, first] = hardened;
    assert!(first + 14 <= middle && middle + 14 <= last, "{hardened:?}");
    game.settle();
}

/// No block forms where a body is: the turn comes again, and it forms once the body left.
#[test]
fn no_block_forms_in_a_body() {
    let mut game = Game::new(&[(0, 0)]);
    let cell = at(10, 1, 10);
    game.pour(cell, "lava");
    game.settle();
    game.pour(at(10, 2, 10), "water");
    for _ in 0..90 {
        game.tick_seen(|_| true, &[Aabb::block(cell)]);
    }
    assert_eq!(game.world.block(cell), Some(BlockId::AIR));
    assert!(game.flow.refused > 0);
    game.settle();
    assert_eq!(game.world.block(cell), Some(game.id("obsidian")));
}

/// A floodable block goes, one that shares its cell stays wet, and a full block or one that is
/// neither stops the flow.
#[test]
fn a_flow_washes_shares_or_goes_round() {
    let mut game = Game::new(&[(0, 0)]);
    game.put(at(11, 1, 10), "cobweb");
    game.put(at(9, 1, 10), "oak_planks_fence");
    game.put(at(10, 1, 11), "stone");
    game.pour(at(10, 1, 10), "water");
    game.settle();
    assert_eq!(game.world.block(at(11, 1, 10)), Some(BlockId::AIR));
    assert_eq!(game.level(at(11, 1, 10)), Some(1));
    let fence = game.id("oak_planks_fence");
    assert_eq!(game.world.block(at(9, 1, 10)), Some(fence));
    let shares = game.registry.holds_fluid(Cell::single(fence));
    assert_eq!(game.level(at(9, 1, 10)).is_some(), shares);
    assert_eq!(game.level(at(10, 1, 11)), None);
}

/// What a washed block leaves takes its cell: the fluid comes in when it may lie there, and goes
/// round it as round any other block when not.
#[test]
fn a_washed_block_leaves_another() {
    let mut game = Game::of(leaving(), &[(0, 0)]);
    let (wet, dry) = (at(11, 1, 10), at(9, 1, 10));
    game.put(wet, "test_tuft");
    game.put(dry, "test_crumb");
    game.pour(at(10, 1, 10), "water");
    game.settle();
    assert_eq!(game.block(wet), game.id("test_stem"));
    assert_eq!(game.level(wet), Some(1));
    assert_eq!(game.block(dry), game.id("test_lump"));
    assert_eq!(game.level(dry), None);
    assert_eq!(game.level(at(8, 1, 10)), Some(4), "round it");
    assert!(game.residency.is_modified(ChunkPos::new(0, 0, 0)));
}

/// Nothing is left around a player: the fluid comes in as if nothing was to be.
#[test]
fn a_washed_block_never_closes_on_a_player() {
    let mut game = Game::of(leaving(), &[(0, 0)]);
    let crumb = at(9, 1, 10);
    game.put(crumb, "test_crumb");
    game.pour(at(10, 1, 10), "water");
    let half = game_voxel::SUB_BLOCK_UNITS / 2;
    let mut feet = game_voxel::SubBlockPos::from_block(crumb);
    feet.x += half;
    feet.z += half;
    let inside = game_sim::player_aabb(feet);
    for _ in 0..200 {
        game.tick_seen(|_| true, &[inside]);
    }
    assert_eq!(game.block(crumb), BlockId::AIR);
    assert_eq!(game.level(crumb), Some(1));
    game.same_as_client();
}

/// Whether what is left would stand hangs on a chunk that is not loaded: the flow waits, and goes
/// on once it is there.
#[test]
fn a_wash_waits_for_the_chunk_that_holds_what_is_left() {
    for (held, left) in [(true, "test_tassel"), (false, "air")] {
        let mut game = Game::of(leaving(), &[(0, 0)]);
        // A basin of one cell under the top of the chunk, open to the drape alone.
        let (source, drape) = (at(10, 31, 10), at(11, 31, 10));
        for pos in [
            at(10, 30, 10),
            at(11, 30, 10),
            at(9, 31, 10),
            at(10, 31, 9),
            at(10, 31, 11),
        ] {
            game.put(pos, "stone");
        }
        game.put(drape, "test_drape");
        game.pour(source, "water");
        for _ in 0..200 {
            game.tick();
        }
        assert_eq!(game.block(drape), game.id("test_drape"));
        assert_eq!(game.level(drape), None);

        game.load_air(ChunkPos::new(0, 1, 0));
        if held {
            game.put(Face::PosY.neighbor(drape), "stone");
        }
        game.settle();
        assert_eq!(game.block(drape), game.id(left));
        assert_eq!(game.level(drape).is_some(), !held);
    }
}

/// A block a reaction turns into a fluid is not washed away: it leaves nothing.
#[test]
fn a_block_turned_into_a_fluid_leaves_nothing() {
    let turns = FluidReaction {
        turns: FluidTurns::Other,
        ..reaction("test_crumb", &[("water", 1)])
    };
    let mut game = Game::of(with_reactions(leaving(), &[turns]), &[(0, 0)]);
    let crumb = at(11, 1, 10);
    game.put(crumb, "test_crumb");
    game.pour(at(10, 1, 10), "lava");
    game.settle();
    assert_eq!(game.block(crumb), BlockId::AIR);
    assert_eq!(game.world.fluid(crumb), Some(game.id("water")));
}

/// Where no client looks nothing moves; it goes on when one comes.
#[test]
fn an_unobserved_chunk_waits() {
    let mut game = Game::new(&[(0, 0), (1, 0)]);
    game.pour(at(31, 1, 16), "water");
    for _ in 0..200 {
        game.tick_seen(|chunk| chunk.x == 0, &[]);
    }
    assert_eq!(
        game.level(at(32, 1, 16)),
        Some(1),
        "one cell over the border"
    );
    assert_eq!(game.level(at(33, 1, 16)), None);
    assert!(!game.flow.schedule.is_empty());
    game.settle();
    assert_eq!(game.level(at(38, 1, 16)), Some(7));
}

/// Nothing flows into a chunk that is not loaded, and it goes on once the chunk is there: the
/// end is the same as if it always was.
#[test]
fn a_flow_waits_at_an_unloaded_chunk() {
    let mut whole = Game::new(&[(0, 0), (1, 0)]);
    let mut parted = Game::new(&[(0, 0)]);
    for game in [&mut whole, &mut parted] {
        game.pour(at(30, 1, 16), "water");
        game.settle();
    }
    assert_ne!(parted.fluids(), whole.fluids());
    parted.load(ChunkPos::new(1, 0, 0));
    assert_eq!(parted.flow.schedule.borders(), 1);
    parted.settle();
    assert_eq!(parted.fluids(), whole.fluids());
    // Fed across the border, a cell never thins while the feeding chunk is away.
    let away = parted.world.remove_chunk(ChunkPos::new(0, 0, 0));
    assert!(away.is_some());
    parted.client.remove_chunk(ChunkPos::new(0, 0, 0));
    let before = parted.fluids();
    parted.flow.schedule = Schedule::default();
    parted.arrives(ChunkPos::new(1, 0, 0), &[]);
    parted.settle();
    assert_eq!(parted.fluids(), before);
}

/// A stop in the middle of a flood or of a drain loses nothing: the scan at load finds what was
/// left to do, whenever the stop comes.
#[test]
fn an_interrupted_flood_ends_as_another() {
    let play = |stop: Option<u32>| {
        let mut game = Game::new(&[(0, 0), (1, 0)]);
        game.put(at(33, 1, 16), "stone");
        game.pour(at(29, 4, 16), "water");
        game.pour(at(27, 1, 12), "water");
        for tick in 0..400 {
            if Some(tick) == stop {
                game.restart();
            }
            if tick == 200 {
                game.pour(at(27, 1, 12), "none");
            }
            game.tick();
        }
        game.settle();
        game.fluids()
    };
    let expected = play(None);
    assert!(expected.len() > 50);
    for stop in [1, 5, 16, 40, 90, 202, 210, 230] {
        assert_eq!(play(Some(stop)), expected, "stopped at tick {stop}");
    }
}

/// A settled fall crossing chunks' borders, and a stream drawn by a hole in the next chunk, are
/// the same once loaded back, whichever chunk comes first and however long the others take:
/// an unloaded chunk is unknown, never a wall.
#[test]
fn a_settled_fall_loads_back_in_any_order() {
    let chunks: Vec<_> = [0, 1]
        .into_iter()
        .flat_map(|x| [-1, 0, 1].map(|y| ChunkPos::new(x, y, 0)))
        .collect();
    let mut game = Game::new(&[]);
    for &chunk in &chunks {
        game.load_air(chunk);
    }
    for x in 20..44 {
        for z in 8..24 {
            game.put(at(x, -20, z), "stone");
            // The way down is three cells beyond the border.
            if (x, z) != (34, 16) {
                game.put(at(x, 36, z), "stone");
            }
        }
    }
    game.pour(at(30, 37, 16), "water");
    game.settle();
    let settled = game.fluids();
    assert_eq!(game.level(at(34, 0, 16)), Some(8), "through three chunks");
    assert_eq!(game.level(at(29, 37, 16)), None, "towards the hole only");
    let mut order = chunks.clone();
    for turn in 0..chunks.len() {
        order.rotate_left(1);
        for order in [order.clone(), order.iter().rev().copied().collect()] {
            game.restart_in(&order, 40);
            game.settle();
            assert!(game.fluids() == settled, "turn {turn}, {order:?}");
        }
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

/// A command's write past the modified chunks' cap waits for its place.
#[test]
fn a_write_past_the_cap_is_asked_for_again() {
    let mut game = Game::new(&[(0, 0)]);
    game.caps.global = 0;
    game.pour(at(16, 1, 16), "water");
    game.tick();
    assert_eq!(game.level(at(16, 1, 16)), None);
    assert_eq!(game.flow.writes(), 1);
    game.caps = CAPS;
    game.tick();
    assert_eq!(game.level(at(16, 1, 16)), Some(0));
    // Into a block, or a chunk that left, it is dropped.
    game.put(at(5, 5, 5), "stone");
    game.pour(at(5, 5, 5), "water");
    game.pour(at(500, 5, 5), "water");
    game.tick();
    assert_eq!((game.flow.writes(), game.flow.refused), (0, 3));
}

/// A sea, still, owes nothing at load, inside or at its borders.
#[test]
fn a_still_sea_owes_nothing() {
    let mut game = Game::new(&[(0, 0), (1, 0)]);
    let water = game.id("water");
    for x in 0..2 {
        let sea = ChunkStorage::from_fn(|at| match at.y() {
            1..=9 => water,
            _ => BlockId::AIR,
        });
        game.world
            .insert_fluid_layer(ChunkPos::new(x, 0, 0), sea.clone());
        game.client.insert_fluid_layer(ChunkPos::new(x, 0, 0), sea);
    }
    game.restart();
    // As generated, nothing is even looked at.
    assert!(game.flow.is_quiet());
    // The content changed since: every chunk is.
    game.flow.distrusts_generated = true;
    game.arrives(ChunkPos::new(0, 0, 0), &[]);
    assert_eq!(game.flow.schedule.borders(), 1);
    game.settle();
    assert_eq!(game.flow.steps, 0);
}

/// A border is read a budget's worth of cells at a time, over as many ticks as it takes, and the
/// flow that waited there is found all the same. Failed before: the budget counted borders, so
/// one tick read sixteen of them whole, up to 8,192 cells each with the shipped fluids.
#[test]
fn a_border_full_of_fluid_is_read_over_several_ticks() {
    let game = |chunks: &[(i32, i32)]| {
        let mut game = Game::new(chunks);
        game.pour(at(30, 1, 16), "water");
        game.settle();
        game
    };
    let whole = game(&[(0, 0), (1, 0)]);
    let mut parted = game(&[(0, 0)]);
    parted.budget.borders = 1;
    parted.load(ChunkPos::new(1, 0, 0));
    let mut ticks = 0;
    while parted.flow.schedule.borders() > 0 {
        let before = parted.flow.border_cells;
        parted.tick();
        ticks += 1;
        let read = parted.flow.border_cells - before;
        assert!((1..=BORDER_CELLS as u64).contains(&read), "{read}");
    }
    // One of the two chunks holds fluid: four cells thick along the border, by 32 by 32.
    assert!(ticks >= 4 * 32 * 32 / BORDER_CELLS, "{ticks}");
    parted.settle();
    assert_eq!(parted.fluids(), whole.fluids());
}

/// Between two chunks of nothing but one sea, there is nothing to read.
#[test]
fn the_depths_of_a_sea_meet_unread() {
    let mut game = Game::new(&[]);
    let water = game.id("water");
    let chunks = [0, 1].map(|x| ChunkPos::new(x, 0, 0));
    for chunk in chunks {
        game.load_air(chunk);
        for world in [&mut game.world, &mut game.client] {
            assert!(world.insert_fluid_layer(chunk, ChunkStorage::Uniform(water)));
        }
    }
    game.flow.distrusts_generated = true;
    game.arrives(ChunkPos::new(0, 0, 0), &[]);
    assert_eq!(game.flow.schedule.borders(), 1);
    game.tick();
    assert!(game.flow.is_quiet());
    assert_eq!(game.flow.border_cells, 0);
    // A block in one of them, and they are read.
    game.put(at(40, 5, 5), "stone");
    game.arrives(ChunkPos::new(0, 0, 0), &[]);
    game.tick();
    assert!(game.flow.border_cells > 0);
}

/// The budgets hold whatever a flood asks for, and it ends the same, later.
#[test]
fn a_flood_keeps_to_its_budget() {
    let run = |budget: FlowBudget| {
        let mut game = Game::new(&[(0, 0), (1, 0)]);
        game.budget = budget;
        for x in [6, 14, 22, 38, 46, 54] {
            game.pour(at(x, 6, 16), "water");
        }
        for _ in 0..60 {
            let before = game.flow.steps;
            game.tick();
            assert!(game.flow.steps - before <= budget.updates as u64);
        }
        game.settle();
        game.fluids()
    };
    let small = FlowBudget {
        updates: 5,
        per_chunk: 3,
        borders: 1,
    };
    assert_eq!(run(small), run(FlowBudget::default()));
}

/// Past the modified chunks' cap a flow does not enter a new chunk, and tries again later.
#[test]
fn the_modified_chunks_cap_holds_a_flow_back() {
    let mut game = Game::new(&[(0, 0), (1, 0)]);
    game.caps.global = 1;
    game.pour(at(31, 1, 16), "water");
    for _ in 0..200 {
        game.tick();
    }
    assert_eq!(game.level(at(32, 1, 16)), None);
    assert!(game.flow.refused > 0);
    assert_eq!(game.residency.modified_by(PlayerId::new(1).unwrap()), 0);
    game.caps = CAPS;
    game.settle();
    assert_eq!(game.level(at(32, 1, 16)), Some(1));
}

/// All the flows together hold one client's quota of new chunks, whatever room is left: they
/// never use up the others'. A chunk already modified is always open to them.
#[test]
fn flows_have_one_quota_of_new_chunks() {
    let mut game = Game::new(&[(0, 0), (1, 0)]);
    game.caps.per_client = 1;
    game.pour(at(31, 1, 16), "water");
    for _ in 0..200 {
        game.tick();
    }
    assert_eq!(game.level(at(32, 1, 16)), None);
    assert_eq!(game.residency.modified_len(), 1);
    // A player's edit there is still accepted, and lets the flow in.
    game.residency
        .mark_modified_by(ChunkPos::new(1, 0, 0), PlayerId::new(1));
    game.settle();
    assert_eq!(game.level(at(32, 1, 16)), Some(1));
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

/// What a flood costs a tick, printed: a lake whose dam goes, and springs over a cave's floor.
/// By hand (`--run-ignored only --no-capture`): a time is a measure of one machine, no test.
#[test]
#[ignore = "measurement: run it by hand"]
fn measure_floods() {
    let report = |name: &str, mut game: Game| {
        let mut times = Vec::new();
        while !game.flow.is_quiet() {
            // The server's half of a tick only, never the client's.
            let mut frame = FrameEdits::new(false);
            let mut ctx = FlowContext {
                world: &mut game.world,
                registry: &game.registry,
                residency: &mut game.residency,
                caps: game.caps,
                messages: &mut game.messages,
                now: game.now,
            };
            let started = std::time::Instant::now();
            frame.flow(&mut ctx, &mut game.flow, game.budget, |_| true, &[]);
            frame.wake(&game.world, &game.registry, &mut game.flow, game.now);
            times.push(started.elapsed());
            game.now += 1;
            if times.len() > 20_000 {
                break;
            }
        }
        times.sort();
        let at = |per_mille: usize| times[(times.len() - 1) * per_mille / 1000];
        eprintln!(
            "{name}: {} ticks, {} turns, {} changes; a tick {:?} median, {:?} p99, {:?} max",
            times.len(),
            game.flow.steps,
            game.flow.changed,
            at(500),
            at(990),
            at(1000),
        );
    };
    let chunks: Vec<_> = (0..3).flat_map(|x| (0..3).map(move |z| (x, z))).collect();
    let mut dam = Game::new(&chunks);
    let water = dam.id("water");
    for z in 0..3 {
        let lake = ChunkStorage::from_fn(|at| match at.y() {
            1..=12 => water,
            _ => BlockId::AIR,
        });
        dam.world.insert_fluid_layer(ChunkPos::new(0, 0, z), lake);
    }
    // The dam: the lake meets the dry chunks beside it.
    dam.flow.distrusts_generated = true;
    for &(x, z) in &chunks {
        dam.arrives(ChunkPos::new(x, 0, z), &[]);
    }
    report("broken dam", dam);
    let mut springs = Game::new(&chunks);
    for x in 0..12 {
        for z in 0..12 {
            springs.pour(at(x * 8 + 4, 20, z * 8 + 4), "water");
        }
    }
    report("springs", springs);
}
