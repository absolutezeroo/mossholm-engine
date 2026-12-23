//! Blocks that come down, over whole ticks: what they pass and land on, what a player, a fluid,
//! an unloaded chunk or a full budget does to them, what a load finds, and that no block is ever
//! lost or doubled, on the server or on a client that applies what it is told.

use std::collections::BTreeSet;
use std::ops::Range;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_protocol::{ChangedCell, WorldToClient};
use game_sim::VoxelWorld;
use game_voxel::{Aabb, ChunkRevision};
use proptest::prelude::*;

use super::*;
use crate::edit::updates::Judges;
use crate::edit::{BlockUpdates, FlowContext, FrameEdits, SettleBudget};
use crate::world::{ChunkMessages, ChunkResidency, ModifiedCaps, chunk_data};

const FLOW: &str = "(color: (1, 1, 9), solid: false, opaque: false, breakable: false, placeable: false, components: [fluid(
    spread: (delay_ms: 250, drain_delay_ms: 100, drop_off: 1, slope_search: 4),
    motion: (half_life_ms: 155, sprint_half_life_ms: 329, swim: 2.0, sprint: 4.0, rise: 3.5, sink: 0.5, current: 1.4),
    contact: (breathable: false, damage: 0, ignites: false, extinguishes: true, resets_fall: true))])";

/// Each `falls` parameter on a block of its own, and what they meet.
const BLOCKS: [(&str, &str); 21] = [
    ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
    (
        "arch.ron",
        "(color: (1, 1, 1), components: [falls(span: 1)])",
    ),
    (
        "bound.ron",
        "(color: (1, 1, 1), components: [falls(max_distance: 3)])",
    ),
    (
        "clay.ron",
        "(color: (1, 1, 1), components: [falls(in_fluid: becomes(\"mossholm:rock\"), becomes: \"mossholm:crust\")])",
    ),
    (
        "creak.ron",
        "(color: (1, 1, 1), components: [falls(span: 2, delay_ms: 100)])",
    ),
    ("crust.ron", "(color: (1, 1, 1))"),
    (
        "drift.ron",
        "(color: (1, 1, 1), components: [falls(), replaceable])",
    ),
    (
        "flower.ron",
        "(solid: false, opaque: false, color: (9, 0, 0), components: [requires_support(side: below)])",
    ),
    ("flow.ron", FLOW),
    (
        "grit.ron",
        "(color: (1, 1, 1), components: [falls(delay_ms: 100, in_fluid: floats)])",
    ),
    ("heap.ron", "(color: (1, 1, 1), components: [falls()])"),
    (
        "narrow.ron",
        "(color: (1, 1, 1), components: [falls(area: area([(7, 7, 9, 9)]))])",
    ),
    // Offers the middle of its top alone.
    (
        "post.ron",
        "(color: (1, 1, 1), opaque: false, components: [shape(collision: boxes([(6, 0, 6, 10, 16, 10)]))])",
    ),
    (
        "prop.ron",
        "(color: (1, 1, 1), components: [requires_support(side: below), becomes(on_unsupported: \"mossholm:heap\")])",
    ),
    (
        "reed.ron",
        "(solid: false, opaque: false, color: (0, 9, 0), components: [replaceable])",
    ),
    (
        "risky.ron",
        "(color: (1, 1, 1), components: [falls(chance: 0.25)])",
    ),
    ("rock.ron", "(color: (1, 1, 1))"),
    (
        "roof.ron",
        "(color: (1, 1, 1), components: [falls(span: 2)])",
    ),
    (
        "soft.ron",
        "(color: (1, 1, 1), components: [falls(bad_landing: rests)])",
    ),
    (
        "turns.ron",
        "(color: (1, 1, 1), components: [falls(bad_landing: becomes(\"mossholm:crust\"))])",
    ),
    (
        "unsteady.ron",
        "(color: (1, 1, 1), components: [requires_support(side: below)])",
    ),
];

struct Game {
    world: VoxelWorld,
    registry: BlockRegistry,
    updates: BlockUpdates,
    residency: ChunkResidency,
    messages: ChunkMessages,
    caps: ModifiedCaps,
    budget: SettleBudget,
    bodies: Vec<Aabb>,
    now: u32,
}

fn at(x: i32, y: i32, z: i32) -> BlockPos {
    BlockPos::new(x, y, z)
}

/// A cell of the column the tests use, `y` up.
fn up(y: i32) -> BlockPos {
    at(5, y, 5)
}

/// The box of a player standing in the middle of `pos`.
fn body(pos: BlockPos) -> Aabb {
    let mut feet = game_voxel::SubBlockPos::from_block(pos);
    feet.x += game_voxel::SUB_BLOCK_UNITS / 2;
    feet.z += game_voxel::SUB_BLOCK_UNITS / 2;
    game_sim::player_aabb(feet)
}

impl Game {
    /// Two chunks of air, one over the other, with rock at y = 2 under the column.
    fn new() -> Self {
        let mut game = Self::empty();
        for y in 0..2 {
            game.load(ChunkPos::new(0, y, 0), ChunkStorage::default());
        }
        game.set(up(2), "rock");
        game
    }

    fn empty() -> Self {
        let mut files = BLOCKS;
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
            },
            bodies: Vec::new(),
            now: 10,
        }
    }

    /// `chunk` enters the world owing what a chunk edited before owes.
    fn load(&mut self, chunk: ChunkPos, blocks: ChunkStorage) {
        let mut scan = SupportScan::default();
        self.updates
            .falls
            .rules
            .scan(&self.registry, &blocks, None, None, &mut scan);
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
    }

    fn id(&self, name: &str) -> BlockId {
        let block = self.registry.type_of(&format!("mossholm:{name}")).unwrap();
        self.registry.default_state(block).unwrap()
    }

    /// The block's name, without its pack nor its state.
    fn name(&self, pos: BlockPos) -> String {
        let block = self.registry.block_type(self.world.block(pos).unwrap());
        let name = self.registry.type_name(block.unwrap()).unwrap();
        name.trim_start_matches("mossholm:").to_owned()
    }

    /// Writes behind the frame's back: nothing follows from it.
    fn set(&mut self, pos: BlockPos, name: &str) {
        let block = self.id(name);
        self.world.set_block(pos, block).unwrap();
    }

    /// The same block all over a box.
    fn fill(&mut self, x: Range<i32>, y: Range<i32>, z: Range<i32>, name: &str) {
        for y in y {
            for z in z.clone() {
                for x in x.clone() {
                    self.set(at(x, y, z), name);
                }
            }
        }
    }

    /// `names` from `y` up.
    fn stack(&mut self, y: i32, names: &[&str]) {
        for (y, name) in (y..).zip(names) {
            self.set(up(y), name);
        }
    }

    /// Asserts what the column holds from `y` up.
    fn holds(&self, y: i32, names: &[&str]) {
        let found: Vec<String> = (y..).take(names.len()).map(|y| self.name(up(y))).collect();
        assert_eq!(found, names, "from y = {y}");
    }

    /// One tick: `writes`, as edits make them, then what follows.
    fn tick(&mut self, writes: &[(BlockPos, &str)]) -> FrameEdits {
        let mut frame = FrameEdits::default();
        for &(pos, name) in writes {
            let cell = Cell::single(self.id(name));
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
    fn is_calm(&self) -> bool {
        self.updates.is_empty()
            && self.updates.catch_up.candidates() == 0
            && self.updates.falls.turns.is_empty()
    }

    /// Ticks until nothing is left to judge.
    fn settle(&mut self) {
        for _ in 0..10_000 {
            if self.is_calm() {
                assert!(!self.tick(&[]).has_changes(), "calm: nothing changes");
                return;
            }
            self.tick(&[]);
        }
        panic!("never calm");
    }

    fn made(&self) -> (u64, u64, u64) {
        let falls = &self.updates.falls;
        (falls.made, falls.cells, falls.broken)
    }
}

/// The block under a column goes: the column comes down whole in that tick, as one fall, and
/// what stood on it breaks. Then nothing more is judged.
#[test]
fn a_column_left_alone_comes_down_whole() {
    let mut game = Game::new();
    game.stack(9, &["rock", "heap", "heap", "heap", "flower"]);
    let frame = game.tick(&[(up(9), "air")]);
    game.holds(2, &["rock", "heap", "heap", "heap", "air", "air", "air"]);
    game.holds(9, &["air", "air", "air", "air", "air"]);
    assert_eq!(game.made(), (1, 3, 0));
    assert_eq!(game.updates.broken, 1, "the flower");
    // The edit, three cells left, three landed in, the flower.
    assert_eq!(frame.records().count(), 8);
    assert!(game.residency.is_modified(up(9).chunk()), "to be saved");
    game.settle();
}

/// What a block leaves when its support goes comes down in its turn when it is one that falls
/// (ADR 0033, amendment of 2026-12-23), whoever judges the loss.
#[test]
fn what_a_lost_support_leaves_comes_down() {
    let mut game = Game::new();
    game.stack(9, &["rock", "prop", "prop"]);
    game.tick(&[(up(9), "air")]);
    game.settle();
    game.holds(2, &["rock", "heap", "heap", "air"]);
    game.holds(9, &["air", "air", "air"]);
    assert_eq!(game.updates.broken, 2);
}

/// A block set in the air comes down in its own tick; one that hangs first does once its time
/// has passed, and not if it was held again meanwhile.
#[test]
fn a_block_set_in_the_air_comes_down_after_its_delay() {
    let mut game = Game::new();
    game.tick(&[(up(6), "heap")]);
    game.holds(2, &["rock", "heap", "air", "air", "air"]);

    // 100 ms are three ticks.
    game.tick(&[(up(8), "grit")]);
    for _ in 0..2 {
        game.tick(&[]);
        game.holds(8, &["grit"]);
    }
    game.tick(&[]);
    game.holds(2, &["rock", "heap", "grit", "air", "air", "air", "air"]);
    game.settle();

    game.tick(&[(up(8), "grit")]);
    game.tick(&[(up(7), "rock")]);
    game.settle();
    game.holds(7, &["rock", "grit"]);
    assert_eq!(game.made(), (2, 2, 0));
}

/// A block stays on whatever it was set on, however little of it is held; only a landing asks
/// for its area.
#[test]
fn only_a_landing_is_judged() {
    let mut game = Game::new();
    game.set(up(3), "post");
    game.tick(&[(up(4), "heap")]);
    game.settle();
    game.holds(3, &["post", "heap"]);
    assert_eq!(game.made(), (0, 0, 0));

    for (name, landed, broken) in [
        ("heap", ["air", "air"], 2),
        ("narrow", ["narrow", "narrow"], 0),
        ("soft", ["soft", "soft"], 0),
        // The second lands on what the first became.
        ("turns", ["crust", "turns"], 0),
    ] {
        let mut game = Game::new();
        game.set(up(3), "post");
        game.stack(9, &["rock", name, name]);
        game.tick(&[(up(9), "air")]);
        game.holds(3, &["post", landed[0], landed[1], "air"]);
        game.holds(9, &["air", "air", "air"]);
        assert_eq!(game.made(), (1, 2, broken), "{name}");
        game.settle();
    }
}

/// A block goes through what is `replaceable` and takes the place of the one it lands in; one
/// that is not stops it, solid or not.
#[test]
fn it_goes_through_what_is_replaceable() {
    let mut game = Game::new();
    game.stack(3, &["reed", "air", "reed"]);
    game.tick(&[(up(8), "heap")]);
    game.holds(2, &["rock", "heap", "air", "reed", "air", "air", "air"]);

    let mut game = Game::new();
    game.set(up(3), "flower");
    game.tick(&[(up(8), "soft")]);
    game.holds(2, &["rock", "flower", "soft", "air"]);
    game.settle();
}

/// A pile of blocks that are `replaceable` and fall stays one: none goes through the next.
#[test]
fn a_replaceable_pile_never_crushes_itself() {
    let mut game = Game::new();
    game.stack(3, &["drift", "drift", "drift"]);
    // The one set on top, and what is under it, are judged; then one comes down on the pile.
    game.tick(&[(up(6), "drift")]);
    game.holds(2, &["rock", "drift", "drift", "drift", "drift", "air"]);
    game.tick(&[(up(9), "heap")]);
    game.holds(6, &["drift", "heap", "air", "air"]);
    game.settle();

    // Nor when their chunk loads, saved whole.
    let pile = game.world.chunk(ChunkPos::new(0, 0, 0)).unwrap().clone();
    let mut again = Game::empty();
    again.load(ChunkPos::new(0, 0, 0), pile);
    again.settle();
    again.holds(2, &["rock", "drift", "drift", "drift", "drift", "heap"]);
}

/// What a fluid does: sunk through and pushed out of the cell landed in, rested on, or turned
/// into something else where a block lands in it.
#[test]
fn a_fluid_is_sunk_through_rested_on_or_turns_it() {
    let filled = |cells: std::ops::Range<i32>| {
        let mut game = Game::new();
        let flow = game.id("flow");
        for y in cells {
            game.world.set_fluid(up(y), flow).unwrap();
        }
        game.stack(9, &["rock"]);
        (game, flow)
    };
    let fluids = |game: &Game| [3, 4, 5].map(|y| game.world.fluid(up(y)).unwrap());

    let (mut game, flow) = filled(3..6);
    game.stack(10, &["heap", "heap"]);
    game.tick(&[(up(9), "air")]);
    game.holds(2, &["rock", "heap", "heap", "air"]);
    assert_eq!(fluids(&game), [BlockId::AIR, BlockId::AIR, flow]);

    let (mut game, flow) = filled(3..6);
    game.stack(10, &["grit", "grit"]);
    game.tick(&[(up(9), "air")]);
    game.settle();
    game.holds(3, &["air", "air", "air", "grit", "grit", "air"]);
    assert_eq!(fluids(&game), [flow; 3]);
    // The fluid leaves: down it comes.
    for y in 3..6 {
        game.world.set_fluid(up(y), BlockId::AIR).unwrap();
    }
    game.tick(&[(up(5), "air")]);
    game.settle();
    game.holds(2, &["rock", "grit", "grit", "air"]);

    // One cell deep: the second lands dry.
    let (mut game, _) = filled(3..4);
    game.stack(10, &["clay", "clay"]);
    game.tick(&[(up(9), "air")]);
    game.holds(2, &["rock", "rock", "crust", "air"]);
    assert_eq!(fluids(&game), [BlockId::AIR; 3]);
}

/// A type's own bound breaks it in the air past it, whatever the server's; the server's only
/// makes a fall go on at the next tick.
#[test]
fn a_long_fall_goes_on_and_a_bounded_one_ends() {
    for limit in [1, 64] {
        for (from, landed) in [(6, "bound"), (7, "air")] {
            let mut game = Game::new();
            game.budget.falls.distance = limit;
            game.tick(&[(up(from), "bound")]);
            game.holds(3, &[landed, "air", "air", "air", "air"]);
            game.settle();
        }
    }
    let mut game = Game::new();
    game.budget.falls.distance = 5;
    game.stack(20, &["rock", "heap", "heap"]);
    game.tick(&[(up(20), "air")]);
    game.holds(16, &["heap", "heap", "air", "air", "air", "air", "air"]);
    game.tick(&[]);
    game.holds(11, &["heap", "heap", "air"]);
    game.settle();
    game.holds(2, &["rock", "heap", "heap", "air"]);
}

/// More blocks than one fall takes: the others follow, all of them and in their order.
#[test]
fn a_tall_column_follows_in_parts() {
    let mut game = Game::new();
    game.budget.falls.column = 4;
    let names = [
        "heap", "heap", "heap", "soft", "heap", "heap", "heap", "heap", "heap", "heap",
    ];
    game.stack(9, &["rock"]);
    game.stack(10, &names);
    game.tick(&[(up(9), "air")]);
    game.settle();
    game.holds(3, &names);
    game.holds(13, &["air"; 7]);
    // Three, the one of another type, then four and two.
    assert_eq!(game.made(), (4, 10, 0));
}

/// No block comes down on a player: it stops over their head, or stays, and comes down once
/// they left. It costs a try now and then, no more.
#[test]
fn a_player_under_it_stops_it() {
    let mut game = Game::new();
    game.budget.falls.retry_ticks = 5;
    game.bodies = vec![body(up(3))];
    game.stack(9, &["rock", "heap", "heap"]);
    game.tick(&[(up(9), "air")]);
    // A player is less than two blocks high.
    game.holds(3, &["air", "air", "heap", "heap", "air"]);
    for _ in 0..100 {
        game.tick(&[]);
        game.holds(3, &["air", "air", "heap", "heap", "air"]);
    }
    assert_eq!(game.updates.falls.put_off, 21);
    game.bodies.clear();
    for _ in 0..5 {
        game.tick(&[]);
    }
    game.holds(2, &["rock", "heap", "heap", "air"]);
    game.settle();
}

/// The cells under a column across a chunk border, not loaded: it waits at the border, and goes
/// on once they are. Whichever chunk comes back first after a stop, the end is the same.
#[test]
fn an_unloaded_chunk_holds_it_until_it_loads() {
    let mut below = ChunkStorage::default();
    let mut over = ChunkStorage::default();
    let mut game = Game::empty();
    let (rock, heap) = (game.id("rock"), game.id("heap"));
    below.set(up(2).split().1, rock);
    for y in [33, 34] {
        over.set(up(y).split().1, heap);
    }
    let (low, high) = (up(2).chunk(), up(33).chunk());

    game.load(high, over.clone());
    for _ in 0..20 {
        game.tick(&[]);
    }
    game.holds(32, &["heap", "heap", "air"]);
    assert_eq!(game.updates.catch_up.waiting(), 1);
    game.load(low, below.clone());
    game.settle();
    game.holds(2, &["rock", "heap", "heap", "air"]);
    game.holds(32, &["air", "air", "air"]);

    // Stopped with the column over the border: only the scans of the two chunks remain.
    over.set(up(32).split().1, heap);
    for order in [[true, false], [false, true]] {
        let mut game = Game::empty();
        for first in order {
            if first {
                game.load(low, below.clone());
            } else {
                game.load(high, over.clone());
            }
            game.tick(&[]);
        }
        game.settle();
        game.holds(2, &["rock", "heap", "heap", "heap", "air"]);
        game.holds(32, &["air", "air", "air"]);
    }
}

/// A stop between the cause and the fall: the blocks are where they were, all of them, and the
/// chunk's next load brings them down. A chunk that left is owed nothing meanwhile.
#[test]
fn a_load_finds_what_a_stop_left_in_the_air() {
    let mut game = Game::new();
    game.stack(8, &["air", "grit", "grit"]);
    game.tick(&[(up(8), "air")]);
    assert_eq!(game.updates.falls.turns.len(), 1, "it hangs");
    game.updates.falls.unloaded(up(8).chunk());
    assert!(game.is_calm());

    let saved = game.world.chunk(up(8).chunk()).unwrap().clone();
    let mut again = Game::empty();
    again.load(up(8).chunk(), saved);
    again.settle();
    again.holds(2, &["rock", "grit", "grit", "air"]);
    again.holds(8, &["air", "air", "air"]);

    // What stands, or floats, is not asked; the lowest layer always is.
    let mut blocks = ChunkStorage::default();
    let mut fluids = ChunkStorage::default();
    let mut set = |y, block| blocks.set(up(y).split().1, block);
    set(0, game.id("heap"));
    set(1, game.id("heap"));
    set(9, game.id("grit"));
    set(20, game.id("heap"));
    fluids.set(up(8).split().1, game.id("flow"));
    let mut scan = SupportScan::default();
    let rules = Arc::clone(&game.updates.falls.rules);
    rules.scan(&game.registry, &blocks, None, Some(&fluids), &mut scan);
    assert_eq!(scan.unsupported, [up(20).split().1]);
    assert_eq!(scan.border(Face::NegY), [up(0).split().1]);
}

/// A fall takes its room among the modified chunks whole or not at all: refused, not a block
/// moves; it is made once a chunk left.
#[test]
fn a_fall_without_room_moves_nothing() {
    for (global, per_client) in [(1, 1), (100, 1)] {
        let mut game = Game::new();
        game.caps = ModifiedCaps { global, per_client };
        game.stack(33, &["heap", "heap"]);
        // From one chunk to the other: two places.
        game.updates.push(up(33));
        for _ in 0..50 {
            assert!(!game.tick(&[]).has_changes());
        }
        game.holds(33, &["heap", "heap"]);
        assert_eq!(game.residency.modified_len(), 0);
        assert_eq!(game.updates.falls.refused, 1, "asked once, not each tick");
        assert_eq!(game.updates.catch_up.held(), 1);
        game.caps = ModifiedCaps {
            global: 2,
            per_client: 2,
        };
        game.updates.catch_up.release_held(1);
        game.settle();
        game.holds(2, &["rock", "heap", "heap", "air"]);
    }
}

/// A wide sheet left alone at once: no tick brings down more than its budget (and one column),
/// none is lost, and the world is still afterwards.
#[test]
fn a_wide_fall_is_spread_over_ticks() {
    let mut game = Game::new();
    game.budget.updates = 50;
    game.budget.falls.column = 3;
    let mut writes = Vec::new();
    for (x, z) in (0..20).flat_map(|x| (0..20).map(move |z| (x, z))) {
        game.set(at(x, 2, z), "rock");
        writes.push((at(x, 6, z), "air"));
        for y in 7..9 {
            game.set(at(x, y, z), "heap");
        }
    }
    let mut most = 0;
    let mut before = 0;
    game.tick(&writes);
    while !game.is_calm() {
        most = most.max(game.updates.falls.cells - before);
        before = game.updates.falls.cells;
        game.tick(&[]);
    }
    assert!((40..=52).contains(&most), "{most} blocks in one tick");
    assert_eq!(game.made(), (400, 800, 0));
    for (x, z) in (0..20).flat_map(|x| (0..20).map(move |z| (x, z))) {
        let column = [3, 4, 5, 7].map(|y| game.name(at(x, y, z)));
        assert_eq!(column, ["heap", "heap", "air", "air"]);
    }
    game.settle();
}

/// Over nothing, a block stays at most its span away from what stands, through blocks that span
/// too: built out from a wall, one step too far comes down; so does all a prop alone held.
#[test]
fn a_roof_holds_within_its_span() {
    let mut game = Game::new();
    game.fill(0..9, 2..3, 5..6, "rock");
    game.set(at(0, 9, 5), "rock");
    for x in [1, 2] {
        game.tick(&[(at(x, 9, 5), "roof")]);
    }
    game.settle();
    assert_eq!(game.made(), (0, 0, 0));
    game.tick(&[(at(3, 9, 5), "roof")]);
    assert_eq!(game.name(at(3, 9, 5)), "air");
    assert_eq!(game.name(at(3, 3, 5)), "roof", "three steps from the wall");

    // One that stands on a prop holds as the wall does.
    game.set(at(4, 8, 5), "rock");
    game.tick(&[(at(4, 9, 5), "roof")]);
    game.tick(&[(at(3, 9, 5), "roof")]);
    game.settle();
    assert_eq!(game.made(), (1, 1, 0));
    game.tick(&[(at(4, 8, 5), "air")]);
    game.settle();
    let left: Vec<String> = (0..5).map(|x| game.name(at(x, 9, 5))).collect();
    assert_eq!(left, ["rock", "roof", "roof", "air", "air"]);
    assert_eq!(game.made(), (3, 3, 0));
}

/// Only a full side of a block that never falls holds a roof: neither a loose block, nor one that
/// leaves part of that side open, nor one a fall goes through.
#[test]
fn a_roof_is_held_by_full_sides_alone() {
    for (beside, holds) in [
        ("rock", true),
        ("post", false),
        ("heap", false),
        ("reed", false),
        ("air", false),
    ] {
        let mut game = Game::new();
        game.set(at(4, 9, 5), beside);
        game.tick(&[(up(9), "roof")]);
        let left = if holds { "roof" } else { "air" };
        assert_eq!(game.name(up(9)), left, "beside {beside}");
        assert_eq!(game.name(at(4, 9, 5)), beside, "not asked to fall");
    }
}

/// A roof wider than its blocks span caves in from what was cut of it, each layer less than the one
/// under, until a dome holds.
#[test]
fn a_wide_roof_caves_in_to_a_dome() {
    let mut game = Game::new();
    game.fill(0..9, 2..12, 0..9, "roof");
    game.fill(1..8, 3..9, 1..8, "air");
    game.fill(0..9, 2..3, 0..9, "rock");
    game.settle();
    assert_eq!(game.made(), (0, 0, 0), "nothing changed near it");
    game.tick(&[(at(4, 9, 4), "air")]);
    game.settle();
    for x in 0..9 {
        for z in 0..9 {
            // Three steps or more from every wall.
            let caved = (3..=5).contains(&x) && (3..=5).contains(&z);
            let found = [9, 10, 11].map(|y| game.name(at(x, y, z)));
            let lowest = if caved { "air" } else { "roof" };
            assert_eq!(found, [lowest, "roof", "roof"], "at {x}, {z}");
        }
    }
    assert_eq!(game.made(), (8, 8, 0));
    assert_eq!(game.name(at(3, 3, 3)), "roof", "on the floor");
}

/// A run leaves behind what something beside it still holds.
#[test]
fn a_run_comes_down_up_to_what_its_side_holds() {
    let mut game = Game::new();
    game.stack(9, &["rock", "roof", "roof", "roof"]);
    game.set(at(6, 12, 5), "rock");
    game.tick(&[(up(9), "air")]);
    game.settle();
    game.holds(2, &["rock", "roof", "roof", "air"]);
    game.holds(9, &["air", "air", "air", "roof", "air"]);
    assert_eq!(game.made(), (1, 2, 0));
}

/// A block that hangs first is held by a prop put in time.
#[test]
fn a_prop_put_in_time_holds_a_roof() {
    let mut game = Game::new();
    game.set(at(0, 9, 5), "rock");
    for x in [1, 2] {
        game.set(at(x, 9, 5), "creak");
    }
    game.tick(&[(at(0, 9, 5), "air")]);
    assert_eq!(game.updates.falls.turns.len(), 2, "both hang");
    game.tick(&[(at(3, 9, 5), "rock")]);
    game.settle();
    assert_eq!(game.made(), (0, 0, 0));
    game.tick(&[(at(3, 9, 5), "air")]);
    game.settle();
    assert_eq!(game.made(), (2, 2, 0));
}

/// What a chunk not loaded may hold stays until it loads. A chunk that leaves takes what waits
/// for its neighbours with it, past a corner too.
#[test]
fn a_roof_waits_for_the_chunk_that_may_hold_it() {
    let edge = |y| at(31, y, 5);
    let mut game = Game::new();
    game.set(edge(2), "rock");
    game.tick(&[(edge(9), "roof")]);
    game.settle();
    assert_eq!(game.name(edge(9)), "roof");
    assert_eq!(game.updates.catch_up.waiting(), 1);
    game.load(ChunkPos::new(1, 0, 0), ChunkStorage::default());
    game.settle();
    assert_eq!(game.name(edge(9)), "air");
    assert_eq!(game.name(edge(3)), "roof");

    let home = ChunkPos::new(0, 0, 0);
    let catch_up = &mut game.updates.catch_up;
    catch_up.park(at(31, 9, 31), home.offset(1, 0, 1));
    catch_up.unloaded(home);
    assert_eq!(catch_up.waiting(), 0);
}

/// A run stopped on its way down goes on past what would have held it: in a shaft, neither a
/// long fall, nor a player, nor a chunk not loaded leaves it on the walls.
#[test]
fn a_fall_cut_short_never_holds_by_the_walls() {
    let shaft = || {
        let mut game = Game::new();
        game.fill(4..7, 0..60, 4..7, "rock");
        game.fill(5..6, 3..60, 5..6, "air");
        game.set(at(5, 50, 5), "roof");
        // The wall opens where it starts.
        game.fill(4..7, 50..51, 4..5, "air");
        game.fill(4..7, 50..51, 6..7, "air");
        game.set(at(4, 50, 5), "air");
        game.set(at(6, 50, 5), "air");
        game.updates.push(up(50));
        game
    };
    let mut game = shaft();
    game.budget.falls.distance = 7;
    game.settle();
    game.holds(2, &["rock", "roof", "air"]);

    let mut game = shaft();
    game.bodies = vec![body(up(20))];
    game.tick(&[]);
    assert_eq!(game.name(up(22)), "roof", "over the player");
    game.bodies.clear();
    game.settle();
    game.holds(2, &["rock", "roof", "air"]);
    assert!(game.updates.falls.stopped.is_empty());
}

/// Stopped over a chunk not loaded, a run lands there when what it holds stops it: it turns, or
/// breaks, as if it had come down on it at once.
#[test]
fn a_fall_cut_short_lands_where_it_stopped() {
    for (falling, under, landed) in [
        ("clay", "rock", "crust"),
        ("heap", "rock", "heap"),
        ("heap", "post", "air"),
        ("turns", "post", "crust"),
    ] {
        let mut game = Game::empty();
        let (low, high) = (up(31).chunk(), up(32).chunk());
        game.load(high, ChunkStorage::default());
        game.tick(&[(up(40), falling)]);
        assert_eq!(game.name(up(32)), falling);
        let mut below = ChunkStorage::default();
        below.set(up(31).split().1, game.id(under));
        game.load(low, below);
        game.settle();
        assert_eq!(game.name(up(32)), landed, "{falling} over {under}");
        assert!(game.updates.falls.stopped.is_empty());
    }
}

/// A load judges no roof: every natural one of a chunk edited once would come down, far from the
/// edit.
#[test]
fn a_load_leaves_roofs_alone() {
    let mut game = Game::empty();
    let mut blocks = ChunkStorage::default();
    blocks.set(up(9).split().1, game.id("roof"));
    blocks.set(up(0).split().1, game.id("roof"));
    game.load(up(9).chunk(), blocks);
    assert_eq!(game.updates.catch_up.candidates(), 0);
    assert_eq!(game.updates.catch_up.waiting(), 0);
    game.settle();
    assert_eq!(game.made(), (0, 0, 0));
}

/// A `chance` is drawn each time a block is judged: about as many come down as it says, the
/// others stay until something near them changes.
#[test]
fn a_chance_leaves_the_others_hanging() {
    let mut game = Game::new();
    game.budget.updates = 1_000;
    let all: Vec<BlockPos> = (0..20)
        .flat_map(|x| (0..20).map(move |z| at(x, 9, z)))
        .collect();
    for &pos in &all {
        game.set(pos, "risky");
        game.updates.push(pos);
    }
    game.tick(&[]);
    let (_, first, _) = game.made();
    assert!((50..=150).contains(&first), "{first} of 400 at one in four");
    assert!(game.is_calm());
    for &pos in &all {
        game.updates.owe_falling(&game.world, pos, Judges::Queue);
    }
    game.tick(&[]);
    let (_, both, _) = game.made();
    assert!(both > first, "drawn again");

    // On their way down, none is drawn again: every one that came to the unloaded chunk goes on.
    let mut below = ChunkStorage::default();
    let floor = game.id("rock");
    for (x, z) in (0..20).flat_map(|x| (0..20).map(move |z| (x, z))) {
        below.set(at(x, -9, z).split().1, floor);
    }
    game.load(ChunkPos::new(0, -1, 0), below);
    game.settle();
    let landed = all
        .iter()
        .filter(|pos| game.name(at(pos.x, -8, pos.z)) == "risky");
    // The rock under one column stops its own.
    let on_rock = u64::from(game.name(up(9)) == "air");
    assert_eq!(landed.count() as u64, both - on_rock);
}

/// The wider the span, the more a judgement counts for among the tick's checks.
#[test]
fn a_wide_span_costs_more_checks() {
    let content = |span| FallRule {
        area: FaceSupport::Full,
        delay_ms: 0,
        max_distance: None,
        bad_landing: BadLanding::Breaks,
        in_fluid: InFluid::Sinks,
        becomes: None,
        span,
        chance: 1000,
    };
    let game = Game::empty();
    let heap = Cell::single(game.id("heap"));
    let weights = [0, 2, 4, game_content::MAX_FALL_SPAN].map(|span| {
        let rules = BTreeMap::from([("mossholm:heap".to_owned(), content(span))]);
        FallRules::new(&rules, &game.registry).weight(heap)
    });
    assert_eq!(weights, [1, 1, 2, 5]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Whatever a heap of blocks, and whatever is cut from it: once calm, every block of it would
    /// stay if it were judged again, so no change forgot one it held; and none is lost.
    #[test]
    fn a_change_has_every_block_it_held_judged(
        names in proptest::collection::vec(
            prop_oneof![
                4 => Just("air"),
                3 => Just("roof"),
                2 => Just("arch"),
                1 => Just("rock"),
                1 => Just("heap"),
            ],
            6 * 6 * 5,
        ),
        cuts in proptest::collection::vec((10_i32..16, 3_i32..8, 10_i32..16), 1..8),
    ) {
        let mut game = Game::new();
        game.fill(10..16, 2..3, 10..16, "rock");
        let mut inside = Vec::new();
        for y in 3..8 {
            for z in 10..16 {
                inside.extend((10..16).map(|x| at(x, y, z)));
            }
        }
        for (&pos, name) in inside.iter().zip(&names) {
            game.set(pos, name);
            game.updates.push(pos);
        }
        game.settle();
        let falling = |game: &Game, pos: BlockPos| {
            usize::from(["roof", "arch", "heap"].contains(&game.name(pos).as_str()))
        };
        let count = |game: &Game| -> usize { inside.iter().map(|&pos| falling(game, pos)).sum() };
        for (x, y, z) in cuts {
            let cut = at(x, y, z);
            let left = count(&game) - falling(&game, cut);
            game.tick(&[(cut, "air")]);
            game.settle();
            prop_assert_eq!(count(&game), left);
            for &pos in &inside {
                let judged = game.updates.falls.rules.judge(
                    &game.registry,
                    pos,
                    FallLimits::default(),
                    Stage::Stood,
                    |at| game.world.cell(at).zip(game.world.fluid(at)),
                    |_| false,
                );
                prop_assert_eq!(judged, Judged::Stays, "{} at {:?}", game.name(pos), pos);
            }
        }
    }
}

/// Turns take at most half of the checks: a queue of other blocks goes on beside them.
#[test]
fn turns_leave_half_of_the_checks_to_the_queue() {
    let mut game = Game::new();
    game.budget.updates = 4;
    let hanging: Vec<(BlockPos, &str)> = (0..20).map(|x| (at(x, 9, 0), "grit")).collect();
    for &(pos, name) in &hanging {
        game.set(pos, name);
        game.updates.falls.turns.add(pos, 0);
    }
    for x in 0..20 {
        game.set(at(x, 9, 9), "unsteady");
        game.updates.push(at(x, 9, 9));
    }
    for tick in 1..=5 {
        game.tick(&[]);
        assert_eq!(game.updates.falls.cells, 2 * tick);
        assert_eq!(game.updates.broken, 2 * tick);
    }
}

/// What a client applies of `messages`, as `net::world_sync` does: each change in order, each
/// revision the next of its chunk.
fn apply(
    world: &mut VoxelWorld,
    registry: &BlockRegistry,
    revisions: &mut BTreeMap<ChunkPos, u32>,
    messages: &[WorldToClient],
) {
    let mut write = |pos: BlockPos, block, revision| {
        let held = revisions.entry(pos.chunk()).or_default();
        *held += 1;
        assert_eq!(*held, revision, "{pos:?}");
        let cell = Cell::single(block);
        world.write_cell(registry, pos, cell).unwrap();
    };
    for message in messages {
        match message {
            WorldToClient::ColumnsFell { .. } => {}
            WorldToClient::BlockChanged {
                pos,
                block,
                revision: ChunkRevision(revision),
            } => write(*pos, *block, *revision),
            WorldToClient::BlocksChanged {
                chunk,
                revision: ChunkRevision(last),
                cells,
            } => {
                let cells: &[ChangedCell] = cells.as_slice();
                let first = last + 1 - u32::try_from(cells.len()).unwrap();
                for (revision, cell) in (first..).zip(cells) {
                    let local = LocalPos::from_index(cell.index).unwrap();
                    write(chunk.block(local), cell.block, revision);
                }
            }
            other => panic!("unexpected {other:?}"),
        }
    }
}

/// What a client is told: the edit, the column, then the cells it left and landed in, and the
/// block that stood on it on its own; nothing of it without a chunk the column crosses.
#[test]
fn clients_are_told_the_column_then_its_cells() {
    let mut game = Game::new();
    game.stack(34, &["rock", "heap", "heap", "flower"]);
    let mut seen = game.world.clone();
    let frame = game.tick(&[(up(34), "air")]);
    let (low, high) = (up(2).chunk(), up(34).chunk());
    let told = |held: &[ChunkPos]| {
        let mut out = Vec::new();
        frame.fallen.told(|chunk| held.contains(&chunk), &mut out);
        out
    };
    let column = FallenColumn {
        bottom: up(35),
        height: 2,
        distance: 32,
    };
    let all = told(&[low, high]);
    let WorldToClient::ColumnsFell { columns } = &all[0] else {
        panic!("{all:?}");
    };
    assert_eq!(columns.as_slice(), [column]);
    assert_eq!(all.len(), 4, "{all:?}");
    assert!(matches!(
        all[3],
        WorldToClient::BlockChanged { pos, block: BlockId::AIR, .. } if pos == up(37)
    ));
    // The edit went before.
    seen.set_block(up(34), BlockId::AIR);
    let mut revisions = BTreeMap::from([(high, 1)]);
    apply(&mut seen, &game.registry, &mut revisions, &all);
    for y in 0..40 {
        assert_eq!(seen.cell(up(y)), game.world.cell(up(y)), "y = {y}");
    }
    let half = told(&[low]);
    assert_eq!(half.len(), 2, "the column, and the cells there: {half:?}");
    assert_eq!(half[0], all[0]);
    assert!(told(&[ChunkPos::new(1, 0, 0)]).is_empty());
}

/// Blocks that end differently are told apart: what broke, then what landed.
#[test]
fn a_column_that_breaks_in_part_is_told_in_parts() {
    let mut game = Game::new();
    game.set(up(3), "post");
    game.stack(9, &["rock", "turns", "turns", "heap", "heap"]);
    let frame = game.tick(&[(up(9), "air")]);
    game.holds(3, &["post", "crust", "turns", "heap", "heap", "air"]);
    let mut out = Vec::new();
    frame.fallen.told(|_| true, &mut out);
    let WorldToClient::ColumnsFell { columns } = &out[0] else {
        panic!("{out:?}");
    };
    // One of each type: two falls.
    let columns: Vec<_> = columns
        .as_slice()
        .iter()
        .map(|column| (column.bottom.y, column.height, column.distance))
        .collect();
    assert_eq!(columns, [(10, 2, 6), (12, 2, 6)]);
}

proptest! {
    /// Whatever a column holds and whatever the limits: what falls is never lost nor doubled, it
    /// ends on something, in its order, and a client that applies what it is told holds the same
    /// world.
    #[test]
    fn no_block_is_lost_or_doubled(
        names in proptest::collection::vec(
            prop_oneof![
                4 => Just("air"),
                4 => Just("heap"),
                2 => Just("soft"),
                2 => Just("roof"),
                1 => Just("grit"),
                1 => Just("rock"),
                1 => Just("post"),
                1 => Just("reed"),
                1 => Just("flower"),
            ],
            40,
        ),
        column in 1_usize..5,
        distance in 1_u16..9,
        updates in 1_usize..9,
        wet in proptest::collection::btree_set(3_i32..43, 0..6),
    ) {
        let mut game = Game::new();
        game.budget = SettleBudget {
            updates,
            catch_up: updates,
            falls: FallLimits { column, distance, retry_ticks: 1 },
        };
        game.stack(3, &names);
        let flow = game.id("flow");
        for &y in &wet {
            if game.registry.fits_fluid(game.world.cell(up(y)).unwrap(), flow) {
                game.world.set_fluid(up(y), flow).unwrap();
            }
        }
        // Nothing is beside the column: a roof there holds by nothing.
        let falling = ["heap", "soft", "roof", "grit"];
        let column_of = |game: &Game| -> Vec<String> {
            (3..43)
                .map(|y| game.name(up(y)))
                .filter(|name| falling.contains(&name.as_str()))
                .collect()
        };
        let before = column_of(&game);
        for y in 3..43 {
            game.updates.push(up(y));
        }
        let mut seen = game.world.clone();
        let mut revisions = BTreeMap::new();
        for _ in 0..5_000 {
            if game.is_calm() {
                break;
            }
            let frame = game.tick(&[]);
            let mut out = Vec::new();
            if frame.fallen.settled().is_empty() {
                // Without a fall, each change goes on its own.
                for record in frame.records() {
                    out.push(WorldToClient::BlockChanged {
                        pos: record.pos,
                        block: record.block,
                        revision: record.revision,
                    });
                }
            } else {
                frame.fallen.told(|_| true, &mut out);
            }
            apply(&mut seen, &game.registry, &mut revisions, &out);
        }
        prop_assert!(game.is_calm());
        let after = column_of(&game);
        let broken = usize::try_from(game.updates.falls.broken).unwrap();
        prop_assert_eq!(before.len(), after.len() + broken);
        // What is left is in its order.
        let mut rest = before.iter();
        prop_assert!(after.iter().all(|name| rest.any(|other| other == name)));
        for y in 3..43 {
            prop_assert_eq!(seen.cell(up(y)), game.world.cell(up(y)));
            prop_assert_eq!(seen.fluid(up(y)), game.world.fluid(up(y)));
            let name = game.name(up(y));
            if falling.contains(&name.as_str()) {
                let under = game.name(up(y - 1));
                let open = ["air", "reed"].contains(&under.as_str());
                let floats = name == "grit"
                    && game.world.fluid(up(y - 1)) != Some(BlockId::AIR);
                prop_assert!(!open || floats, "{} over {} at {}", name, under, y);
            }
        }
    }
}

/// A block a pack no longer defines, or a registry without the block it would turn into: no rule
/// is left half made.
#[test]
fn a_missing_block_leaves_no_half_rule() {
    let game = Game::empty();
    let rule = |becomes: &str| FallRule {
        area: FaceSupport::Full,
        delay_ms: 0,
        max_distance: None,
        bad_landing: BadLanding::Becomes(becomes.to_owned()),
        in_fluid: InFluid::Becomes(becomes.to_owned()),
        becomes: Some(becomes.to_owned()),
        span: 0,
        chance: 1000,
    };
    let gone = BTreeMap::from([("mossholm:gone".to_owned(), rule("mossholm:rock"))]);
    assert!(FallRules::new(&gone, &game.registry).is_empty());
    let half = BTreeMap::from([("mossholm:heap".to_owned(), rule("mossholm:gone"))]);
    let rules = FallRules::new(&half, &game.registry);
    let heap = game.id("heap");
    let falling: BTreeSet<BlockId> = game
        .registry
        .ids()
        .filter(|&id| rules.falls(Cell::single(id)))
        .collect();
    assert_eq!(falling, BTreeSet::from([heap]));
    assert_eq!(rules.rules[0].bad_landing, Landing::Rests);
    assert_eq!((rules.rules[0].wet, rules.rules[0].becomes), (None, None));
}
