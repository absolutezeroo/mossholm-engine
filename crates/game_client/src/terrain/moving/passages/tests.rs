//! Parts set off, interrupted, sent back, gone; and the slots they take and give back.

use std::sync::Arc;

use game_voxel::appearance::MovingLooks;

use super::super::pose::place;
use super::super::tests::{EASE_MS, OPEN, OTHER, SHUT, SPUN, WIDE, panels, panels_spun};
use super::*;

const POS: BlockPos = BlockPos::new(3, 4, 5);
const CHUNK: ChunkPos = ChunkPos::new(0, 0, 0);

struct Scene {
    registry: BlockRegistry,
    looks: Arc<BlockAppearances>,
    rows: PoseRows,
    passages: Passages,
}

impl Scene {
    fn new() -> Self {
        let (registry, looks) = panels();
        Self {
            registry,
            rows: PoseRows::new(looks.moving().poses()),
            looks: Arc::new(looks),
            passages: Passages::default(),
        }
    }

    fn write_at(&mut self, pos: BlockPos, old: Cell, new: Cell, ms: f64) {
        let written = CellWritten { pos, old, new };
        self.passages
            .follow(&written, &self.looks, &self.rows, &self.registry, ms);
        // As when its chunk is meshed in the same frame.
        let cells = self.passages.chunks.get_mut(&pos.chunk());
        if let Some(moving) = cells.and_then(|cells| cells.get_mut(&pos.split().1)) {
            moving.begin(ms);
        }
    }

    /// As [`Self::write`], its chunk being meshed later.
    fn write_unseen(&mut self, old: BlockId, new: BlockId, ms: f64) {
        let written = CellWritten {
            pos: POS,
            old: Cell::single(old),
            new: Cell::single(new),
        };
        self.passages
            .follow(&written, &self.looks, &self.rows, &self.registry, ms);
    }

    fn write(&mut self, old: BlockId, new: BlockId, ms: f64) {
        self.write_at(POS, Cell::single(old), Cell::single(new), ms);
    }

    fn moving(&self) -> &MovingLooks {
        self.looks.moving()
    }

    /// The slot a mesh made now gives `part` of `block`.
    fn slot(&self, block: BlockId, part: u8) -> Option<u16> {
        let live = self.passages.live_in(CHUNK);
        live.slot(POS.split().1, block, part)
    }

    /// How far `part` of `block` is turned about y at `ms`, in degrees from 0 to 360, to the
    /// tenth; `None` without a slot.
    fn turned(&self, block: BlockId, part: u8, ms: f64) -> Option<f32> {
        let slot = self.slot(block, part)?;
        self.turned_slot(slot, ms)
    }

    fn turned_slot(&self, slot: u16, ms: f64) -> Option<f32> {
        let mut placed = self.passages.placed(self.moving().poses(), &self.rows, ms);
        let (_, matrix) = placed.find(|(placed, _)| *placed == slot)?;
        Some(degrees(matrix))
    }
}

/// How far `matrix` turns about y, from 0 to 360, to the tenth.
fn degrees(matrix: Affine3A) -> f32 {
    let degrees = (-matrix.x_axis.z).atan2(matrix.x_axis.x).to_degrees();
    ((degrees * 10.0).round() / 10.0).rem_euclid(360.0)
}

#[test]
fn a_part_goes_from_where_it_was_to_where_its_state_holds_it() {
    let mut scene = Scene::new();
    let first = scene.passages.live_in(CHUNK);
    scene.write(SHUT, OPEN, 1000.0);
    assert_eq!(scene.passages.in_use(), 2);
    for (after, turned) in [(0.0, 0.0), (50.0, 45.0), (100.0, 90.0), (5000.0, 90.0)] {
        // The handle, which only its panel moves, goes with it.
        for part in [0, 1] {
            assert_eq!(scene.turned(OPEN, part, 1000.0 + after), Some(turned));
        }
    }
    // A mesh of what the cell held before names none.
    assert_eq!(scene.slot(SHUT, 0), None);

    let end = 1000.0 + f64::from(EASE_MS);
    assert!(scene.passages.settle(end - 1.0, false).is_empty());
    let slot = scene.slot(OPEN, 0).unwrap();
    let during = scene.passages.live_in(CHUNK);
    assert_eq!(scene.passages.settle(end, false), BTreeSet::from([CHUNK]));
    assert!(scene.passages.settle(end + 1.0, false).is_empty(), "once");
    // The mesh shown still names it: it stays where it got.
    assert_eq!(scene.slot(OPEN, 0), None);
    assert_eq!(scene.turned_slot(slot, end + 500.0), Some(90.0));
    for old in [first, during] {
        scene.passages.shown(CHUNK, old.turn(), 0.0);
        assert_eq!(scene.passages.in_use(), 2);
    }
    let after = scene.passages.live_in(CHUNK);
    scene
        .passages
        .shown(ChunkPos::new(1, 0, 0), after.turn(), 0.0);
    assert_eq!(scene.passages.in_use(), 2, "another chunk's mesh");
    scene.passages.shown(CHUNK, after.turn(), 0.0);
    assert_eq!(scene.passages.in_use(), 0);
    assert!(scene.passages.is_empty());
}

/// Changed again on its way, a part goes on from where it is, in the same slots.
#[test]
fn an_interrupted_part_never_jumps() {
    let mut scene = Scene::new();
    scene.write(SHUT, OPEN, 0.0);
    let slots = [0, 1].map(|part| scene.slot(OPEN, part));
    scene.write(OPEN, WIDE, 50.0);
    assert_eq!([0, 1].map(|part| scene.slot(WIDE, part)), slots);
    for (ms, turned) in [(50.0, 45.0), (100.0, 112.5), (150.0, 180.0)] {
        assert_eq!(scene.turned(WIDE, 0, ms), Some(turned));
    }
    // Back to where it came from, half way.
    scene.write(WIDE, OPEN, 100.0);
    scene.write(OPEN, SHUT, 100.0);
    for (ms, turned) in [(100.0, 112.5), (120.0, 90.0), (200.0, 0.0)] {
        assert_eq!(scene.turned(SHUT, 0, ms), Some(turned));
    }
    assert_eq!(scene.passages.in_use(), 2);
    // And once it is there, before its chunk was meshed again.
    assert_eq!(scene.passages.settle(300.0, false).len(), 1);
    scene.write(SHUT, OPEN, 300.0);
    assert_eq!([0, 1].map(|part| scene.slot(OPEN, part)), slots);
    assert_eq!(scene.turned(OPEN, 0, 350.0), Some(45.0));
    let live = scene.passages.live_in(CHUNK);
    scene.passages.shown(CHUNK, live.turn(), 0.0);
    assert_eq!(scene.passages.in_use(), 2, "it is on its way again");
}

/// From or to a part that spins, by the shortest turn, never back through all it turned.
#[test]
fn a_spin_stops_and_starts_from_where_it_is() {
    let mut scene = Scene::new();
    // 342° of its turn are done: 18 to go.
    scene.write(SHUT, SPUN, 5950.0);
    for (ms, turned) in [(5950.0, 0.0), (6000.0, 9.0), (6050.0, 18.0), (6250.0, 90.0)] {
        assert_eq!(scene.turned(SPUN, 0, ms), Some(turned));
    }
    // A part the block did not have is where it goes at once.
    assert_eq!(scene.slot(SPUN, 2), None);
    // Stopped a quarter of a turn on.
    scene.write(SPUN, SHUT, 6250.0);
    for (ms, turned) in [(6250.0, 90.0), (6300.0, 45.0), (6350.0, 0.0)] {
        assert_eq!(scene.turned(SHUT, 0, ms), Some(turned));
    }
}

/// A part that each block shows at another moment sets off from where its own shows it, whether
/// there were rows for every phase or not.
#[test]
fn a_scattered_part_sets_off_from_where_it_is_drawn() {
    let (registry, looks) = panels_spun(true);
    let spun = looks.moving().boxes()[usize::from(looks.moving().of(SPUN)[0])].pose;
    let of_all = PoseRows::new(looks.moving().poses());
    let phase = moving_phase(POS);
    assert_ne!(phase, 0);
    assert_eq!(of_all.phase(spun, phase), phase);
    let mut scene = Scene {
        registry,
        looks: Arc::new(looks),
        rows: PoseRows::default(),
        passages: Passages::default(),
    };
    for rows in [PoseRows::default(), of_all] {
        let drawn = place(scene.moving().poses(), spun, 250.0, rows.phase(spun, phase));
        scene.rows = rows;
        scene.write(SPUN, SHUT, 250.0);
        assert_eq!(scene.turned(SHUT, 0, 250.0), Some(degrees(drawn)));
        assert_eq!(scene.turned(SHUT, 0, 350.0), Some(0.0));
        scene.passages.unload(CHUNK);
    }
}

/// Only a block that stays the same but for its state moves its parts.
#[test]
fn another_block_is_there_at_once() {
    let mut scene = Scene::new();
    let mixed = Cell {
        first: OPEN,
        second: OTHER,
    };
    for (old, new) in [
        (Cell::single(SHUT), Cell::single(OTHER)),
        (Cell::single(BlockId::AIR), Cell::single(OPEN)),
        (Cell::single(SHUT), Cell::single(BlockId::AIR)),
        (Cell::single(SHUT), mixed),
        (mixed, Cell::single(SHUT)),
        (Cell::single(SHUT), Cell::single(SHUT)),
        // A block no registry knows.
        (Cell::single(BlockId(900)), Cell::single(BlockId(901))),
    ] {
        scene.write_at(POS, old, new, 0.0);
        assert!(scene.passages.is_empty(), "{old:?} to {new:?}");
    }
    assert_eq!(scene.passages.in_use(), 0);

    // On its way when it goes: its slots wait for the mesh without it.
    scene.write(SHUT, OPEN, 0.0);
    let during = scene.passages.live_in(CHUNK);
    scene.write(OPEN, BlockId::AIR, 10.0);
    assert!(scene.passages.is_empty());
    scene.passages.shown(CHUNK, during.turn(), 0.0);
    assert_eq!(scene.passages.in_use(), 2);
    let after = scene.passages.live_in(CHUNK);
    scene.passages.shown(CHUNK, after.turn(), 0.0);
    assert_eq!(scene.passages.in_use(), 0);
}

#[test]
fn an_unloaded_chunk_gives_its_slots_back() {
    let mut scene = Scene::new();
    let far = BlockPos::new(-1, 4, 5);
    scene.write_at(far, Cell::single(SHUT), Cell::single(OPEN), 0.0);
    scene.write(SHUT, OPEN, 0.0);
    scene.write(OPEN, BlockId::AIR, 0.0);
    scene.write(SHUT, WIDE, 0.0);
    assert_eq!(scene.passages.in_use(), 6);
    scene.passages.unload(CHUNK);
    assert_eq!(scene.passages.in_use(), 2);
    scene.passages.unload(far.chunk());
    assert_eq!(scene.passages.in_use(), 0);
    assert!(scene.passages.is_empty());
}

/// Past the slots there are, the parts are at once where they go; those given back serve again.
#[test]
fn there_are_only_so_many_slots() {
    let mut scene = Scene::new();
    let at = |n: usize| BlockPos::new(n as i32 % 32, n as i32 / 32, 0);
    let blocks = MAX_LIVE / 2;
    for n in 0..blocks + 5 {
        scene.write_at(at(n), Cell::single(SHUT), Cell::single(OPEN), 0.0);
    }
    assert_eq!(scene.passages.in_use(), MAX_LIVE);
    let live = scene.passages.live_in(CHUNK);
    let slot = |n: usize, part| live.slot(at(n).split().1, OPEN, part);
    let named: BTreeSet<u16> = (0..blocks)
        .flat_map(|n| [slot(n, 0), slot(n, 1)])
        .map(Option::unwrap)
        .collect();
    assert_eq!(named.len(), MAX_LIVE);
    assert!(named.iter().all(|&slot| usize::from(slot) < MAX_LIVE));
    assert_eq!(slot(blocks, 0), None);

    // All there at once, the option off.
    assert_eq!(scene.passages.settle(0.0, true).len(), 1);
    let live = scene.passages.live_in(CHUNK);
    scene.passages.shown(CHUNK, live.turn(), 0.0);
    assert_eq!(scene.passages.in_use(), 0);
    scene.write(SHUT, OPEN, 0.0);
    assert_eq!(scene.passages.in_use(), 2);
}

/// What the server changes is meshed off the frame: a part sets off once a mesh that names its
/// slot shows, not one made before, and goes all its way from there.
#[test]
fn a_part_waits_for_the_mesh_that_shows_it() {
    let mut scene = Scene::new();
    let before = scene.passages.live_in(CHUNK).turn();
    scene.write_unseen(SHUT, OPEN, 1000.0);
    scene.passages.shown(CHUNK, before, 1040.0);
    assert!(scene.passages.settle(1200.0, false).is_empty());
    assert_eq!(scene.turned(OPEN, 0, 1200.0), Some(0.0));
    let named = scene.passages.live_in(CHUNK).turn();
    scene.passages.shown(CHUNK, named, 1200.0);
    // Meshed again on its way: it goes on.
    scene.passages.shown(CHUNK, named, 1230.0);
    for (ms, turned) in [(1200.0, 0.0), (1250.0, 45.0), (1300.0, 90.0)] {
        assert_eq!(scene.turned(OPEN, 0, ms), Some(turned));
    }

    // Changed again half way, then once more before that shows: from where it is.
    scene.write_unseen(OPEN, SHUT, 1250.0);
    assert_eq!(scene.turned(SHUT, 0, 1290.0), Some(45.0));
    scene.write_unseen(SHUT, WIDE, 1290.0);
    let named = scene.passages.live_in(CHUNK).turn();
    scene.passages.shown(CHUNK, named, 1320.0);
    for (ms, turned) in [(1320.0, 45.0), (1370.0, 112.5), (1420.0, 180.0)] {
        assert_eq!(scene.turned(WIDE, 0, ms), Some(turned));
    }
    scene.passages.unload(CHUNK);

    // Its chunk is never meshed: it goes unseen, and gives its slots back once it is.
    scene.write_unseen(SHUT, OPEN, 0.0);
    assert!(scene.passages.settle(LONGEST_WAIT_MS, false).is_empty());
    let end = LONGEST_WAIT_MS + f64::from(EASE_MS);
    assert_eq!(scene.passages.settle(end, false).len(), 1);
    assert_eq!(scene.passages.in_use(), 2);
    // The option off: there at once.
    scene.passages.unload(CHUNK);
    scene.write_unseen(SHUT, OPEN, 0.0);
    assert_eq!(scene.passages.settle(0.0, true).len(), 1);
}
