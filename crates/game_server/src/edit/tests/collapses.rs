//! A structure that loses its support: admitted whole, and sent as one event.

use crate::mechanisms::CollapseRules;
use std::collections::BTreeMap;

use game_protocol::{Edit, MAX_CHANGED_CELLS, PlayerId};
use game_sim::Applied;
use game_voxel::{BlockId, Cell, ChunkRevision, ChunkStorage, Face, SubBlockPos};

use super::outcome::stream_holding;
use super::{NOW, editor_of};
use crate::edit::*;
use crate::world::{ChunkResidency, ModifiedCaps, chunk_data};

/// ADR 0045: a collapse's records go to a client holding its chunk as one
/// `StructureCollapsed`, then `BlocksChanged` of at most `MAX_CHANGED_CELLS` cells, each with
/// the revision of its last cell, after the frame's other changes before it; a client holding
/// none of its chunks gets none of it.
#[test]
fn a_collapse_is_sent_as_one_event_and_batches_of_its_chunk() {
    let chunk = ChunkPos::new(0, 0, 0);
    let mut messages = ChunkMessages(BTreeMap::from([(
        chunk,
        chunk_data(chunk, &ChunkStorage::Uniform(BlockId::AIR)).unwrap(),
    )]));
    let mut frame = FrameEdits::default();
    let cut = BlockPos::new(1, 1, 1);
    frame.record(
        &mut messages,
        cut,
        [Cell::single(BlockId::AIR); 2],
        BlockId::AIR,
    );
    let start = frame.records.len();
    let cells: Vec<BlockPos> = (0..130)
        .map(|i| BlockPos::new(i % 32, 2 + i / 32, 5))
        .collect();
    for &pos in &cells {
        frame.record(
            &mut messages,
            pos,
            [Cell::single(BlockId::AIR); 2],
            BlockId::AIR,
        );
    }
    let event = WorldToClient::StructureCollapsed {
        cut,
        toward: Face::NegZ,
        seed: 7,
    };
    frame.collapsed(start, event.clone());
    let sent: Vec<WorldToClient> = frame.changes_for(Some(&stream_holding(chunk))).collect();
    assert_eq!(sent.len(), 4, "{sent:#?}");
    assert!(matches!(
        sent[0],
        WorldToClient::BlockChanged { pos, revision: ChunkRevision(1), .. } if pos == cut
    ));
    assert_eq!(sent[1], event);
    let batch = |message: &WorldToClient| match message {
        WorldToClient::BlocksChanged {
            chunk: at,
            revision,
            cells,
        } if *at == chunk => (revision.0, cells.as_slice().to_vec()),
        other => panic!("expected the chunk's changes, got {other:?}"),
    };
    let (first_revision, first) = batch(&sent[2]);
    let (last_revision, last) = batch(&sent[3]);
    assert_eq!((first.len(), first_revision), (MAX_CHANGED_CELLS, 129));
    assert_eq!((last.len(), last_revision), (2, 131));
    let indexes: Vec<u16> = first.iter().chain(&last).map(|cell| cell.index).collect();
    let expected: Vec<u16> = cells
        .iter()
        .map(|pos| u16::try_from(pos.split().1.index()).unwrap())
        .collect();
    assert_eq!(indexes, expected);
    assert_eq!(
        frame
            .changes_for(Some(&stream_holding(ChunkPos::new(50, 0, 0))))
            .count(),
        0
    );
}

/// Failed before: every client's messages were built from the collapse's records again, tens of
/// thousands of reads in one tick for a large structure with many players around. They are built
/// once; a client gets those of the chunks it holds, after the event.
#[test]
fn a_collapse_is_built_once_and_each_client_gets_the_chunks_it_holds() {
    let (left, right) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
    let air = |chunk| {
        let message = chunk_data(chunk, &ChunkStorage::Uniform(BlockId::AIR)).unwrap();
        (chunk, message)
    };
    let mut messages = ChunkMessages(BTreeMap::from([air(left), air(right)]));
    let mut frame = FrameEdits::default();
    let cut = BlockPos::new(30, 1, 1);
    for x in 30..34 {
        let pos = BlockPos::new(x, 2, 1);
        frame.record(
            &mut messages,
            pos,
            [Cell::single(BlockId::AIR); 2],
            BlockId::AIR,
        );
    }
    let event = WorldToClient::StructureCollapsed {
        cut,
        toward: Face::PosX,
        seed: 1,
    };
    frame.collapsed(0, event.clone());
    // What a client is sent no longer reads them.
    frame.records.clear();
    for held in [left, right] {
        let sent: Vec<WorldToClient> = frame.changes_for(Some(&stream_holding(held))).collect();
        assert_eq!(sent.len(), 2, "{sent:#?}");
        assert_eq!(sent[0], event);
        assert!(matches!(
            &sent[1],
            WorldToClient::BlocksChanged { chunk, cells, .. }
                if *chunk == held && cells.as_slice().len() == 2
        ));
    }
    let far = stream_holding(ChunkPos::new(50, 0, 0));
    assert_eq!(frame.changes_for(Some(&far)).count(), 0);
}

/// ADR 0045: a collapse is all or nothing against the modified chunks' bound: when the chunks
/// it changes cannot all be admitted, nothing but the cut changes; with room, every cell goes
/// in the frame, each chunk marked modified.
#[test]
fn a_collapse_is_admitted_whole_or_not_at_all() {
    let loaded = game_content::test_support::shipped();
    let registry = loaded.registry.clone();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (stone, trunk, limb) = (
        id("mossholm_survival:stone"),
        id("mossholm_survival:oak_branch[radius=8]"),
        id("mossholm_survival:oak_branch[radius=1]"),
    );
    let (left, right) = (ChunkPos::new(0, 0, 0), ChunkPos::new(1, 0, 0));
    let cut = BlockPos::new(31, 1, 5);
    let fallen = [BlockPos::new(31, 2, 5), BlockPos::new(32, 2, 5)];
    // `global` and `quota` the modified chunks' caps, the editor player 7, `cached` whether
    // the right chunk has its message.
    let run = |global: usize, quota: usize, cached: bool| {
        let mut world = VoxelWorld::default();
        for pos in [left, right] {
            world.insert_chunk(pos, ChunkStorage::Uniform(BlockId::AIR));
        }
        for x in 30..=33 {
            world.set_block(BlockPos::new(x, 0, 5), stone);
        }
        world.set_block(cut, trunk);
        world.set_block(fallen[0], trunk);
        world.set_block(fallen[1], limb);
        let mut messages = ChunkMessages(
            [left, right]
                .into_iter()
                .filter(|&pos| cached || pos == left)
                .map(|pos| (pos, chunk_data(pos, world.chunk(pos).unwrap()).unwrap()))
                .collect(),
        );
        let mut rules = CollapseRules::new(&loaded.rules.collapse, &registry);
        let mut residency = ChunkResidency::default();
        // The cut, applied as the edit path applies it: its chunk marked first.
        world.set_block(cut, BlockId::AIR);
        let player = PlayerId::new(7).unwrap();
        residency.mark_modified_by(left, Some(player));
        let mut frame = FrameEdits::default();
        frame.record(
            &mut messages,
            cut,
            [Cell::single(BlockId::AIR); 2],
            BlockId::AIR,
        );
        frame.collapse_from(
            &mut EditContext {
                world: &mut world,
                registry: &registry,
                players: &[],
                residency: &mut residency,
                caps: ModifiedCaps {
                    global,
                    per_client: quota,
                },
                now: NOW,
                scheduled: None,
                timed: None,
                worked: None,
            },
            &mut messages,
            &mut rules,
            &Applied {
                pos: cut,
                old: Cell::single(trunk),
                new: Cell::single(BlockId::AIR),
                old_fluid: BlockId::AIR,
                new_fluid: BlockId::AIR,
                others: Vec::new(),
            },
            Some(Editor {
                feet: SubBlockPos::from_block(BlockPos::new(28, 1, 5)),
                body: game_sim::BodyMotion::DEFAULT,
                player,
                may_build: true,
                may_interact: true,
                breaks_at_once: false,
                hand: None,
                hands: game_sim::HandsChange::default(),
            }),
            4096,
        );
        let blocks = fallen.map(|pos| world.block(pos));
        (
            blocks,
            frame.records.len(),
            rules.not_admitted,
            residency.is_modified(right),
        )
    };
    let refused = ([Some(trunk), Some(limb)], 1, 1, false);
    // One modified chunk at most: the right one cannot be admitted, nothing falls.
    assert_eq!(run(1, usize::MAX, true), refused);
    // The editor's quota of one: the same.
    assert_eq!(run(usize::MAX, 1, true), refused);
    // A chunk without its cached message (never expected): checked before anything changes.
    assert_eq!(run(usize::MAX, usize::MAX, false), refused);
    // Room for both: everything above the cut falls.
    assert_eq!(
        run(2, 2, true),
        ([Some(BlockId::AIR), Some(BlockId::AIR)], 3, 0, true)
    );
}

/// ADR 0045: a member that leaves another block in its place (ADR 0033, amendment of 2026-12-23)
/// was cut like any other: what is left holds up the rest or not, as that block does anywhere.
#[test]
fn a_cut_that_leaves_a_block_is_a_cut() {
    let pillar = |leaves: &str| {
        format!(
            "(color: (1, 1, 1), components: [collapse(structure: \"test:pillars\", cap: 8), becomes(on_break: \"mossholm_survival:{leaves}\")])"
        )
    };
    let (on_full, on_open) = (pillar("full"), pillar("open"));
    let loaded = game_content::test_support::shipped_with(&[
        ("full.ron", "(color: (1, 1, 1))"),
        ("on_full.ron", on_full.as_str()),
        ("on_open.ron", on_open.as_str()),
        (
            "open.ron",
            "(solid: false, opaque: false, color: (1, 1, 1))",
        ),
    ])
    .unwrap();
    let id = |name: &str| {
        let key = format!("mossholm_survival:{name}");
        loaded.registry.id_of(&key).unwrap()
    };
    let chunk = ChunkPos::new(0, 0, 0);
    let [ground, cut, over] = [0, 1, 2].map(|y| BlockPos::new(5, y, 5));
    for (pillar, left, falls) in [("on_full", "full", false), ("on_open", "open", true)] {
        let mut world = VoxelWorld::default();
        world.insert_chunk(chunk, ChunkStorage::Uniform(BlockId::AIR));
        world.set_block(ground, id("full"));
        world.set_block(cut, id(pillar));
        world.set_block(over, id(pillar));
        let mut messages = ChunkMessages(BTreeMap::from([(
            chunk,
            chunk_data(chunk, world.chunk(chunk).unwrap()).unwrap(),
        )]));
        let mut rules = CollapseRules::new(&loaded.rules.collapse, &loaded.registry);
        let mut residency = ChunkResidency::default();
        let mut limiter = EditLimiter::new(NOW, &EditLimits::default());
        let mut frame = FrameEdits::default();
        let mut ctx = EditContext {
            world: &mut world,
            registry: &loaded.registry,
            players: &[],
            residency: &mut residency,
            caps: ModifiedCaps {
                global: 10,
                per_client: 10,
            },
            now: NOW,
            scheduled: None,
            timed: None,
            worked: None,
        };
        let editor = editor_of(1, SubBlockPos::from_block(BlockPos::new(5, 1, 7)));
        let from = Requester {
            areas: None,
            judge: None,
            holds: None,
            stocked: true,
            asked_at: NOW,
            link: Entity::PLACEHOLDER,
            host: false,
            editor,
            limiter: &mut limiter,
        };
        let applied = frame
            .request(&mut ctx, &mut messages, from, 1, Edit::Break { block: cut })
            .unwrap();
        assert_eq!(applied.new, Cell::single(id(left)));
        frame.collapse_from(&mut ctx, &mut messages, &mut rules, &applied, editor, 4096);
        assert_eq!(world.block(cut), Some(id(left)), "what is left stays");
        let above = if falls { BlockId::AIR } else { id(pillar) };
        assert_eq!(world.block(over), Some(above), "over {left}");
    }
}
