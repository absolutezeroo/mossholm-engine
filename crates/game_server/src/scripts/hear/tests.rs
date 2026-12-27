//! Which scripts hear a change, and of which block.

use std::collections::BTreeMap;
use std::sync::Arc;

use game_content::blocks::{ScriptParam, ScriptedBlock};
use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_voxel::{BlockRegistry, ChunkRevision, ChunkStorage};

use super::*;
use crate::edit::FrameEdits;
use crate::world::ChunkMessages;

const AT: BlockPos = BlockPos::new(1, 2, 3);
const BESIDE: BlockPos = BlockPos::new(2, 2, 3);

/// Air, two blocks of two scripts and one of none.
fn blocks() -> Blocks {
    let registry: BlockRegistry = game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            ("one.ron", "(color: (1, 1, 1))"),
            ("other.ron", "(color: (2, 2, 2))"),
            ("plain.ron", "(color: (3, 3, 3))"),
        ],
    )
    .unwrap();
    Blocks(registry)
}

fn scripted() -> BlockScripts {
    let named = |script: &str| ScriptedBlock {
        script: script.to_owned(),
        params: ScriptParam::Bool(true),
    };
    BlockScripts(Arc::new(BTreeMap::from([
        ("mossholm:one".to_owned(), named("ns:one")),
        ("mossholm:other".to_owned(), named("ns:other")),
    ])))
}

fn cell(blocks: &Blocks, name: &str) -> Cell {
    Cell::single(blocks.id_of(name).unwrap())
}

/// Air all round, but for `beside` next to the cell that changes.
fn world(blocks: &Blocks, beside: &str) -> VoxelWorld {
    let mut world = VoxelWorld::default();
    world.insert_chunk(AT.chunk(), ChunkStorage::Uniform(BlockId::AIR));
    let id = blocks.id_of(beside).unwrap();
    world.set_block(BESIDE, id).unwrap();
    world
}

/// Each event as the script told, its name and what it says of blocks.
fn told(heard: &Heard) -> Vec<(String, String)> {
    (heard.0.iter())
        .map(|happened| match happened {
            Happened::Told(script, Event::BlocksChanged(event)) => (
                script.clone(),
                format!("changed {} to {}", event.was, event.block),
            ),
            Happened::Told(script, Event::BlocksNeighborChanged(event)) => (
                script.clone(),
                format!("beside {}: {}", event.block, event.there),
            ),
            other => panic!("{other:?}"),
        })
        .collect()
}

fn hear(beside: &str, was: &str, now: &str) -> Vec<(String, String)> {
    let blocks = blocks();
    let world = world(&blocks, beside);
    let change = CellChanged {
        pos: AT,
        was: cell(&blocks, was),
        now: cell(&blocks, now),
        revision: ChunkRevision(1),
        quiet: false,
        unnetworked: false,
    };
    let mut heard = Heard::default();
    changes(&mut heard, &blocks, &world, &scripted(), &[change]);
    told(&heard)
}

fn line(script: &str, what: &str) -> (String, String) {
    (script.to_owned(), what.to_owned())
}

#[test]
fn a_script_hears_its_block_come_and_go_and_no_other() {
    let air = "mossholm:air";
    assert_eq!(
        hear(air, air, "mossholm:one"),
        [line("ns:one", "changed mossholm:air to mossholm:one")]
    );
    assert_eq!(
        hear(air, "mossholm:one", air),
        [line("ns:one", "changed mossholm:one to mossholm:air")]
    );
    assert_eq!(hear(air, air, "mossholm:plain"), []);
}

#[test]
fn one_block_for_another_is_heard_by_both_scripts() {
    assert_eq!(
        hear("mossholm:air", "mossholm:one", "mossholm:other"),
        [
            line("ns:one", "changed mossholm:one to mossholm:other"),
            line("ns:other", "changed mossholm:one to mossholm:other"),
        ]
    );
}

#[test]
fn a_block_beside_a_change_hears_of_it() {
    assert_eq!(
        hear("mossholm:one", "mossholm:air", "mossholm:plain"),
        [line("ns:one", "beside mossholm:one: mossholm:plain")]
    );
}

/// The loop rule: what is made quietly is kept, for the networks of blocks, and told to no script; what only
/// its fluid changes is not even kept.
#[test]
fn a_quiet_change_is_not_told_and_one_of_no_block_not_kept() {
    let blocks = blocks();
    let one = cell(&blocks, "mossholm:one");
    let none = cell(&blocks, "mossholm:air");
    let mut messages = ChunkMessages::default();
    let message = crate::chunk_data(AT.chunk(), &ChunkStorage::default()).unwrap();
    messages.0.insert(AT.chunk(), message);
    let mut frame = FrameEdits::default();
    frame.quietly(true, false);
    frame.record(&mut messages, AT, [none, one], BlockId::AIR);
    frame.quietly(false, false);
    frame.record(&mut messages, AT, [one, one], BlockId::AIR);
    let quiet = frame.take_changed();
    let cells: Vec<(Cell, Cell, bool)> = (quiet.iter())
        .map(|change| (change.was, change.now, change.quiet))
        .collect();
    assert_eq!(cells, [(none, one, true)]);
    let mut heard = Heard::default();
    let world = world(&blocks, "mossholm:one");
    changes(&mut heard, &blocks, &world, &scripted(), &quiet);
    assert_eq!(told(&heard), []);
    frame.record(&mut messages, AT, [one, none], BlockId::AIR);
    let taken = frame.take_changed();
    let cells: Vec<(BlockPos, Cell, Cell)> = (taken.iter())
        .map(|change| (change.pos, change.was, change.now))
        .collect();
    assert_eq!(cells, [(AT, one, none)]);
}
