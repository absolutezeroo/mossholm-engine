//! Support catch-up (ADR 0038) and the owner's acceptance F03-B: two dependent columns, one
//! inside a chunk and one crossing the border y = 31/32, whose supports went while the queue
//! that would have broken them was lost (a stop, a crash): the chunks loaded again in either
//! order, with budgets 1, 8 and 64, end in the same blocks with one revision per real break;
//! nothing breaks while a needed neighbour is unknown; a block written into a waiting cell is
//! judged as itself; an idle world visits nothing.

use std::collections::BTreeMap;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_sim::VoxelWorld;
use game_voxel::{
    BlockId, BlockPos, BlockRegistry, ChunkPos, ChunkRevision, ChunkStorage,
    chunk::{SupportNeeds, scan_supports},
};

use super::*;
use crate::ChunkMessages;
use crate::edit::{FlowContext, FrameEdits};
use crate::mechanisms::{FallLimits, MAX_QUEUED_BLOCK_UPDATES, SettleBudget};
use crate::world::{ChunkResidency, ModifiedCaps};

const CAPS: ModifiedCaps = ModifiedCaps {
    global: 100,
    per_client: 100,
};
const BELOW: ChunkPos = ChunkPos::new(0, 0, 0);
const ABOVE: ChunkPos = ChunkPos::new(0, 1, 0);

/// Air, stone, and a pillar: a solid cube that needs the face below it and offers a full top,
/// so a stack of pillars is a column of dependents.
fn registry() -> BlockRegistry {
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "pillar.ron",
                "(color: (3, 3, 3), components: [requires_support(side: below)])",
            ),
            ("stone.ron", "(color: (1, 1, 1))"),
        ],
    )
    .unwrap()
}

/// A loaded world being caught up: blocks, cached messages, the frame state.
struct Catch {
    registry: BlockRegistry,
    needs: SupportNeeds,
    world: VoxelWorld,
    messages: ChunkMessages,
    residency: ChunkResidency,
    updates: BlockUpdates,
    caps: ModifiedCaps,
}

impl Catch {
    fn new() -> Self {
        Self::of(registry())
    }

    fn of(registry: BlockRegistry) -> Self {
        let needs = SupportNeeds::of(&registry);
        Self {
            registry,
            needs,
            world: VoxelWorld::default(),
            messages: ChunkMessages::default(),
            residency: ChunkResidency::default(),
            updates: BlockUpdates::default(),
            caps: CAPS,
        }
    }

    /// `chunk` loads with `storage`: into the world, its message cached at revision 0, the
    /// checks it owes handed to the catch-up (as `collect_generated` does).
    fn load(&mut self, chunk: ChunkPos, storage: &ChunkStorage) {
        self.world.insert_chunk(chunk, storage.clone());
        self.messages
            .0
            .insert(chunk, crate::chunk_data(chunk, storage).unwrap());
        let scan = scan_supports(storage, None, &self.needs, &self.registry, true);
        let world = &self.world;
        self.updates.catch_up.integrated(
            chunk,
            &scan,
            |other| world.chunk(other).is_some(),
            |other| !other.is_in_world(),
        );
    }

    /// One frame without edits: the queue then the catch-up, each with `budget`.
    fn frame(&mut self, budget: usize) {
        let mut frame = FrameEdits::new(false);
        frame.settle(
            &mut FlowContext {
                world: &mut self.world,
                registry: &self.registry,
                residency: &mut self.residency,
                caps: self.caps,
                messages: &mut self.messages,
                now: 100,
            },
            &mut self.updates,
            &mut SettleBudget {
                updates: budget,
                catch_up: budget,
                falls: FallLimits::default(),
                push_retry_ticks: 1,
            },
            &[],
        );
        frame.encode(&mut self.messages, &self.world);
    }

    /// Frames until nothing is left to judge.
    fn drain(&mut self, budget: usize) {
        for _ in 0..10_000 {
            if self.updates.is_empty() && self.updates.catch_up.candidates() == 0 {
                return;
            }
            self.frame(budget);
        }
        panic!("the catch-up never drained");
    }

    fn revision(&self, chunk: ChunkPos) -> u32 {
        self.messages
            .revision(chunk)
            .map_or(u32::MAX, |ChunkRevision(r)| r)
    }

    /// Every non-air block of the loaded chunks, by position.
    fn blocks(&self) -> BTreeMap<BlockPos, BlockId> {
        let mut found = BTreeMap::new();
        for chunk in [BELOW, ABOVE] {
            let Some(storage) = self.world.chunk(chunk) else {
                continue;
            };
            for local in game_voxel::LocalPos::all() {
                let block = storage.get(local);
                if block != BlockId::AIR {
                    found.insert(chunk.block(local), block);
                }
            }
        }
        found
    }
}

/// The world as the cause left it, its consequences lost: an interior column of pillars at
/// x = z = 5, y 10 to 14, and a column crossing the border at x = z = 8, y 30 to 35, both with
/// their support dug out; a pillar standing on stone and a lone stone, which stay.
fn after_the_cause(registry: &BlockRegistry) -> (ChunkStorage, ChunkStorage) {
    let pillar = registry.id_of("mossholm:pillar").unwrap();
    let stone = registry.id_of("mossholm:stone").unwrap();
    let mut below = ChunkStorage::default();
    let mut above = ChunkStorage::default();
    let mut set = |pos: BlockPos, block: BlockId| {
        let (chunk, local) = pos.split();
        if chunk == BELOW {
            below.set(local, block);
        } else {
            above.set(local, block);
        }
    };
    for y in 10..=14 {
        set(BlockPos::new(5, y, 5), pillar);
    }
    for y in 30..=35 {
        set(BlockPos::new(8, y, 8), pillar);
    }
    set(BlockPos::new(20, 3, 20), stone);
    set(BlockPos::new(20, 4, 20), pillar);
    set(BlockPos::new(25, 40, 25), stone);
    (below, above)
}

/// F03-B: both load orders, budgets 1, 8 and 64, frames run between the two loads: the same
/// final blocks, one revision per real break in each chunk, nothing broken while the
/// neighbour a cell needs is unknown, and nothing visited once stable.
#[test]
fn lost_consequences_are_caught_up_the_same_whatever_the_order_and_the_budget() {
    let registry = registry();
    let (below, above) = after_the_cause(&registry);
    let mut outcomes = Vec::new();
    for budget in [1, 8, 64] {
        for below_first in [true, false] {
            let mut catch = Catch::new();
            let (first, second) = if below_first {
                ((BELOW, &below), (ABOVE, &above))
            } else {
                ((ABOVE, &above), (BELOW, &below))
            };
            catch.load(first.0, first.1);
            catch.drain(budget);
            if !below_first {
                // Only the upper chunk: its column waits for the chunk below, unbroken.
                assert_eq!(
                    catch.revision(ABOVE),
                    0,
                    "budget {budget}: broke on a guess"
                );
                assert_eq!(catch.updates.catch_up.waiting(), 1);
            }
            catch.load(second.0, second.1);
            catch.drain(budget);
            let checks = catch.updates.catch_up.checks;
            for _ in 0..20 {
                catch.frame(budget);
            }
            assert_eq!(
                catch.updates.catch_up.checks, checks,
                "budget {budget}: an idle world was visited"
            );
            assert_eq!(catch.updates.catch_up.waiting(), 0);
            outcomes.push((
                (budget, below_first),
                catch.blocks(),
                catch.revision(BELOW),
                catch.revision(ABOVE),
            ));
        }
    }
    let pillar = registry.id_of("mossholm:pillar").unwrap();
    let stone = registry.id_of("mossholm:stone").unwrap();
    let expected: BTreeMap<BlockPos, BlockId> = [
        (BlockPos::new(20, 3, 20), stone),
        (BlockPos::new(20, 4, 20), pillar),
        (BlockPos::new(25, 40, 25), stone),
    ]
    .into_iter()
    .collect();
    for (run, blocks, below_revision, above_revision) in outcomes {
        assert_eq!(blocks, expected, "{run:?}");
        // Five interior pillars and the two of the crossing column below the border; four
        // above it.
        assert_eq!((below_revision, above_revision), (7, 4), "{run:?}");
    }
}

/// A block written into a cell waiting for its check is judged as itself: a stone needs no
/// support, and the pillars on it stand.
#[test]
fn a_block_replaced_while_it_waits_is_judged_as_itself() {
    let registry = registry();
    let (below, above) = after_the_cause(&registry);
    let stone = registry.id_of("mossholm:stone").unwrap();
    let mut catch = Catch::new();
    catch.load(ABOVE, &above);
    catch.load(BELOW, &below);
    // Before any check: the crossing column's first pillar above the border becomes stone.
    catch.world.set_block(BlockPos::new(8, 32, 8), stone);
    catch.drain(1);
    let blocks = catch.blocks();
    assert_eq!(blocks.get(&BlockPos::new(8, 32, 8)), Some(&stone));
    for y in 33..=35 {
        assert!(blocks.contains_key(&BlockPos::new(8, y, 8)), "y = {y}");
    }
    assert!(!blocks.contains_key(&BlockPos::new(8, 31, 8)));
}

/// A cascade from the queue meeting an unloaded neighbour waits for it instead of dropping the
/// check (route 2 of the research): the upper chunk loads after its support broke, and its
/// column falls then.
#[test]
fn a_cascade_waits_for_the_chunk_it_reaches_and_resumes_when_it_loads() {
    let registry = registry();
    let (below, above) = after_the_cause(&registry);
    let mut catch = Catch::new();
    catch.load(BELOW, &below);
    catch.drain(8);
    // The crossing column's lower part fell; its upper part is not loaded.
    assert!(!catch.blocks().contains_key(&BlockPos::new(8, 31, 8)));
    catch.load(ABOVE, &above);
    catch.drain(8);
    for y in 30..=35 {
        assert!(
            !catch.blocks().contains_key(&BlockPos::new(8, y, 8)),
            "y = {y}"
        );
    }
}

/// A chunk unloading forgets what it owes (its next load rebuilds it), and its cells waiting
/// for a neighbour go with it; the neighbours' cells waiting for it keep waiting.
#[test]
fn an_unloaded_chunk_forgets_what_it_owes() {
    let registry = registry();
    let (below, above) = after_the_cause(&registry);
    let mut catch = Catch::new();
    catch.load(ABOVE, &above);
    assert_eq!(catch.updates.catch_up.waiting(), 1);
    // The upper chunk leaves before the lower one ever loads.
    catch.world.remove_chunk(ABOVE);
    catch.updates.catch_up.unloaded(ABOVE);
    assert_eq!(catch.updates.catch_up.waiting(), 0);
    assert_eq!(catch.updates.catch_up.candidates(), 0);
    // Loading both again catches everything up.
    catch.load(BELOW, &below);
    catch.load(ABOVE, &above);
    catch.drain(64);
    assert_eq!(catch.blocks().len(), 3);
}

/// A queued cell whose support's chunk unloaded before its check waits for that chunk instead
/// of being dropped, and is judged when it loads again (route 2 of the research).
#[test]
fn a_queued_check_whose_support_unloaded_waits_for_it() {
    let registry = registry();
    let pillar = registry.id_of("mossholm:pillar").unwrap();
    let stone = registry.id_of("mossholm:stone").unwrap();
    // A column standing on stone across the border: everything holds.
    let mut below = ChunkStorage::default();
    let mut above = ChunkStorage::default();
    below.set(BlockPos::new(8, 30, 8).split().1, stone);
    below.set(BlockPos::new(8, 31, 8).split().1, pillar);
    above.set(BlockPos::new(8, 32, 8).split().1, pillar);
    let mut catch = Catch::new();
    catch.load(BELOW, &below);
    catch.load(ABOVE, &above);
    catch.drain(8);
    assert_eq!(catch.blocks().len(), 3);
    // The support of y = 32 goes, its check is queued, then the lower chunk unloads first.
    catch.world.set_block(BlockPos::new(8, 31, 8), BlockId::AIR);
    let mut dug = below.clone();
    dug.set(BlockPos::new(8, 31, 8).split().1, BlockId::AIR);
    catch.updates.push(BlockPos::new(8, 32, 8));
    catch.world.remove_chunk(BELOW);
    catch.updates.catch_up.unloaded(BELOW);
    catch.drain(8);
    assert_eq!(catch.updates.catch_up.waiting(), 1, "waits, never dropped");
    assert!(
        catch.blocks().contains_key(&BlockPos::new(8, 32, 8)),
        "no break on a guess"
    );
    // The lower chunk back (as saved: dug): the waiting pillar falls.
    catch.load(BELOW, &dug);
    catch.drain(8);
    assert!(!catch.blocks().contains_key(&BlockPos::new(8, 32, 8)));
}

/// Past the queue's bound a cell goes to the catch-up instead of being dropped (route 4).
#[test]
fn a_full_queue_hands_its_overflow_to_the_catch_up() {
    let mut updates = BlockUpdates::default();
    for x in 0..=i32::try_from(MAX_QUEUED_BLOCK_UPDATES).unwrap() {
        updates.push(BlockPos::new(x, 0, 0));
    }
    assert_eq!(updates.len(), MAX_QUEUED_BLOCK_UPDATES);
    assert_eq!(updates.dropped, 1);
    assert_eq!(updates.catch_up.candidates(), 1);
}

/// A break the modified-chunk cap refuses is held, not retried every tick, and judged again
/// once a modified chunk unloads and frees a place (route 5).
#[test]
fn a_capped_break_waits_for_a_free_place_without_being_retried() {
    let registry = registry();
    let (below, above) = after_the_cause(&registry);
    let mut catch = Catch::new();
    // The cap is full with another chunk.
    catch.caps = ModifiedCaps {
        global: 1,
        per_client: 1,
    };
    catch
        .residency
        .mark_modified_by(ChunkPos::new(9, 0, 0), None);
    catch.load(BELOW, &below);
    catch.load(ABOVE, &above);
    catch.drain(64);
    let held = catch.updates.catch_up.held();
    assert!(held > 0, "the breaks were refused");
    assert_eq!(catch.revision(BELOW), 0);
    let checks = catch.updates.catch_up.checks;
    for _ in 0..20 {
        catch.frame(64);
    }
    assert_eq!(catch.updates.catch_up.checks, checks, "no retry on a timer");
    // The modified chunks unload and free their places: the held cells are judged and fall.
    catch.residency = ChunkResidency::default();
    catch.caps = CAPS;
    catch.updates.catch_up.release_held(2);
    catch.drain(64);
    assert_eq!(catch.updates.catch_up.held(), 0);
    assert_eq!(catch.blocks().len(), 3);
}

/// One step of a random history: a chunk loads (from what was saved), unloads (saving what it
/// holds), or a frame runs with a budget.
#[derive(Clone, Debug)]
enum Step {
    Load(bool),
    Unload(bool),
    Frame(usize),
}

fn step() -> impl proptest::strategy::Strategy<Value = Step> {
    use proptest::prelude::*;
    prop_oneof![
        any::<bool>().prop_map(Step::Load),
        any::<bool>().prop_map(Step::Unload),
        (0usize..6).prop_map(Step::Frame),
    ]
}

/// The blocks that stand once every consequence is drawn on the fully loaded world: pillars
/// without a supporting block under them removed until none is left (the brute-force fixpoint).
fn fixpoint(
    mut blocks: BTreeMap<BlockPos, BlockId>,
    pillar: BlockId,
) -> BTreeMap<BlockPos, BlockId> {
    loop {
        let fallen: Vec<BlockPos> = blocks
            .iter()
            .filter(|&(pos, &block)| {
                block == pillar && !blocks.contains_key(&BlockPos::new(pos.x, pos.y - 1, pos.z))
            })
            .map(|(&pos, _)| pos)
            .collect();
        if fallen.is_empty() {
            return blocks;
        }
        for pos in fallen {
            blocks.remove(&pos);
        }
    }
}

proptest::proptest! {
    /// Catch-up equivalence (INV-30, ADR 0038): whatever the loads, unloads and budgets in
    /// between, once both chunks are loaded and everything drained, the blocks standing are
    /// the brute-force fixpoint of the starting blocks on the fully loaded world.
    #[test]
    fn any_history_of_loads_and_budgets_ends_at_the_fixpoint(
        cells in proptest::collection::vec((0i32..4, 24i32..40, 0i32..4, 0usize..3), 0..80),
        history in proptest::collection::vec(step(), 0..24),
    ) {
        let registry = registry();
        let pillar = registry.id_of("mossholm:pillar").unwrap();
        let stone = registry.id_of("mossholm:stone").unwrap();
        let mut saved: BTreeMap<ChunkPos, ChunkStorage> =
            [(BELOW, ChunkStorage::default()), (ABOVE, ChunkStorage::default())].into();
        let mut start = BTreeMap::new();
        for &(x, y, z, kind) in &cells {
            let pos = BlockPos::new(x, y, z);
            let (chunk, local) = pos.split();
            let block = [BlockId::AIR, stone, pillar][kind];
            if let Some(storage) = saved.get_mut(&chunk) {
                storage.set(local, block);
            }
            if block == BlockId::AIR {
                start.remove(&pos);
            } else {
                start.insert(pos, block);
            }
        }
        let mut catch = Catch::new();
        let chunk_of = |below: bool| if below { BELOW } else { ABOVE };
        for step in history {
            match step {
                Step::Load(below) => {
                    let chunk = chunk_of(below);
                    if catch.world.chunk(chunk).is_none() {
                        let storage = saved[&chunk].clone();
                        catch.load(chunk, &storage);
                    }
                }
                Step::Unload(below) => {
                    let chunk = chunk_of(below);
                    if let Some(storage) = catch.world.chunk(chunk) {
                        saved.insert(chunk, ChunkStorage::clone(storage));
                        catch.world.remove_chunk(chunk);
                        catch.messages.0.remove(&chunk);
                        catch.updates.catch_up.unloaded(chunk);
                    }
                }
                Step::Frame(budget) => catch.frame(budget),
            }
        }
        for chunk in [BELOW, ABOVE] {
            if catch.world.chunk(chunk).is_none() {
                let storage = saved[&chunk].clone();
                catch.load(chunk, &storage);
            }
        }
        catch.drain(3);
        proptest::prop_assert_eq!(catch.blocks(), fixpoint(start, pillar));
    }
}

/// ADR 0056: a block of two cells across the border, whole or with a part gone while the server
/// was stopped: whichever chunk loads first, nothing breaks before the other is known, then the
/// part alone goes and the whole block stays.
#[test]
fn a_block_across_two_chunks_is_judged_once_both_are_there() {
    let registry = || {
        game_content::blocks::load_engine_pack(
            ENGINE_DIR,
            ENGINE_MANIFEST,
            &[
                ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
                (
                    "tall.ron",
                    "(color: (3, 3, 3), components: [multi_cell(cells: [(0, 1, 0), (0, 2, 0)])])",
                ),
            ],
        )
        .unwrap()
    };
    let parts = {
        let registry = registry();
        [0, 1, 2].map(|part| {
            let key = format!("mossholm:tall[part={part}]");
            registry.id_of(&key).unwrap()
        })
    };
    // Whole at x = 1; without its first part at x = 3, its second at x = 5, its last at x = 7.
    let cells: Vec<(BlockPos, BlockId)> = (0..4)
        .flat_map(|column: usize| {
            (0..3)
                .filter(move |&part| column != part + 1)
                .zip(std::iter::repeat(column))
        })
        .map(|(part, column)| {
            let [x, y] = [2 * column + 1, 30 + part].map(|at| i32::try_from(at).unwrap());
            (BlockPos::new(x, y, 4), parts[part])
        })
        .collect();
    let storage = |chunk: ChunkPos| {
        let mut storage = ChunkStorage::default();
        for &(pos, block) in &cells {
            let (at, local) = pos.split();
            if at == chunk {
                storage.set(local, block);
            }
        }
        storage
    };
    let whole: BTreeMap<BlockPos, BlockId> = cells
        .iter()
        .copied()
        .filter(|(pos, _)| pos.x == 1)
        .collect();
    for order in [[BELOW, ABOVE], [ABOVE, BELOW]] {
        let mut catch = Catch::of(registry());
        catch.load(order[0], &storage(order[0]));
        catch.drain(8);
        let known = catch.blocks();
        assert!(
            whole
                .iter()
                .filter(|(pos, _)| pos.chunk() == order[0])
                .all(|(pos, block)| known.get(pos) == Some(block)),
            "broke on a guess"
        );
        catch.load(order[1], &storage(order[1]));
        catch.drain(8);
        assert_eq!(catch.blocks(), whole, "{order:?}");
        assert_eq!(catch.updates.catch_up.waiting(), 0);
    }
}
