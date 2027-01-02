//! A call that writes on blocks: what is made together, and what a write is refused for.

use std::collections::BTreeSet;
use std::sync::Arc;

use game_content::test_support::{ENGINE_DIR, ENGINE_MANIFEST};
use game_script::{BlocksSetCommand, BlocksSetDataCommand, Pos};
use game_voxel::ChunkStorage;

use super::*;
use crate::world::ChunkSaves;
use game_persistence::RealmId;

const AT: BlockPos = BlockPos::new(1, 2, 3);
const BESIDE: BlockPos = BlockPos::new(2, 2, 3);
const LIMITS: BlockDataLimits = BlockDataLimits {
    block_bytes: 20,
    chunk_bytes: 30,
};

/// Air, a block that keeps data and one that does not.
fn registry() -> BlockRegistry {
    game_content::blocks::load_engine_pack(
        ENGINE_DIR,
        ENGINE_MANIFEST,
        &[
            ("air.ron", "(solid: false, opaque: false, color: (0, 0, 0))"),
            (
                "keeper.ron",
                "(color: (1, 1, 1), components: [keeps_data, push(reaction: stays)])",
            ),
            ("plain.ron", "(color: (2, 2, 2))"),
        ],
    )
    .unwrap()
}

struct Blocks {
    world: VoxelWorld,
    registry: BlockRegistry,
    data: BlockData,
    saves: ChunkSaves,
    written: (Written, usize),
}

impl Blocks {
    /// A chunk full of the block that keeps data.
    fn new() -> Self {
        let registry = registry();
        let mut world = VoxelWorld::default();
        let keeper = registry.id_of("mossholm:keeper").unwrap();
        world.insert_chunk(AT.chunk(), ChunkStorage::Uniform(keeper));
        Self {
            world,
            registry,
            data: BlockData::default(),
            saves: ChunkSaves::default(),
            written: (Written::default(), 1000),
        }
    }

    fn keeping() -> BlocksKeeping {
        BlocksKeeping(Arc::new(BTreeSet::from(["mossholm:keeper".to_owned()])))
    }

    fn work_out(
        &mut self,
        planned: &mut Planned,
        pos: BlockPos,
        to: Option<&str>,
        value: Option<&[u8]>,
    ) -> Result<(), String> {
        if let Some(name) = to {
            let to = self.registry.id_of(name).unwrap();
            planned.places((&self.world, &self.registry), pos, to);
        }
        planned.work_out(
            (&self.data, &Self::keeping(), &LIMITS),
            (&self.world, &self.registry),
            pos,
            ("ns", value),
            &mut self.written,
        )
    }

    /// One write, made at once.
    fn set(&mut self, pos: BlockPos, value: Option<&[u8]>) -> Result<(), String> {
        let mut planned = Planned::default();
        self.work_out(&mut planned, pos, None, value)?;
        planned.write(&mut self.data, &mut self.saves.of_mut(RealmId::MAIN));
        Ok(())
    }

    fn read(&self, pos: BlockPos) -> Option<Vec<u8>> {
        let data = self.data.get(&self.world, &self.registry, pos)?;
        StackData::new(data).compartment("ns").map(<[u8]>::to_vec)
    }
}

#[test]
fn a_write_is_read_back_and_nil_takes_it_away() {
    let mut blocks = Blocks::new();
    blocks.set(AT, Some(b"one")).unwrap();
    assert_eq!(blocks.read(AT), Some(b"one".to_vec()));
    assert_eq!(blocks.read(BESIDE), None);
    blocks.set(AT, None).unwrap();
    assert_eq!(blocks.read(AT), None);
}

#[test]
fn what_changes_nothing_is_not_written() {
    let mut blocks = Blocks::new();
    blocks.set(AT, None).unwrap();
    assert!(blocks.saves.of(RealmId::MAIN).pending_data().is_empty());
}

#[test]
fn only_a_loaded_block_that_keeps_data_takes_a_write() {
    let mut blocks = Blocks::new();
    let mut planned = Planned::default();
    for (pos, to) in [
        (BlockPos::new(1000, 0, 0), None),
        (BlockPos::new(i32::MAX, 0, 0), None),
        (AT, Some("mossholm:plain")),
    ] {
        assert!(blocks.work_out(&mut planned, pos, to, Some(b"x")).is_err());
    }
}

/// Each compartment costs its pack's name, two bytes, and five of its own.
#[test]
fn the_sizes_of_a_block_and_of_a_chunk_hold() {
    let mut blocks = Blocks::new();
    assert!(blocks.set(AT, Some(&[0; 14])).is_err());
    blocks.set(AT, Some(&[0; 13])).unwrap();
    assert!(blocks.set(BESIDE, Some(&[0; 4])).is_err());
    blocks.set(BESIDE, Some(&[0; 3])).unwrap();
    // What one call writes counts together.
    blocks.set(AT, None).unwrap();
    blocks.set(BESIDE, None).unwrap();
    let mut planned = Planned::default();
    blocks
        .work_out(&mut planned, AT, None, Some(&[0; 13]))
        .unwrap();
    assert!(
        blocks
            .work_out(&mut planned, BESIDE, None, Some(&[0; 4]))
            .is_err()
    );
}

/// A block set away and back within a call leaves nothing of what the cell kept.
#[test]
fn a_block_replaced_on_the_way_gives_nothing_back() {
    let mut blocks = Blocks::new();
    blocks.set(AT, Some(b"old")).unwrap();
    let mut planned = Planned::default();
    let plain = blocks.registry.id_of("mossholm:plain").unwrap();
    planned.places((&blocks.world, &blocks.registry), AT, plain);
    blocks
        .work_out(&mut planned, AT, Some("mossholm:keeper"), None)
        .unwrap();
    assert!(planned.cells.is_empty(), "nothing was there to take away");
}

#[test]
fn a_pack_writes_no_more_than_its_tick_allows() {
    let mut blocks = Blocks::new();
    blocks.written.1 = 5;
    blocks.set(AT, Some(b"abc")).unwrap();
    assert!(blocks.set(BESIDE, Some(b"abc")).is_err());
}

fn asked(command: Command) -> Asked {
    Asked {
        script: "ns:test".to_owned(),
        command,
        of_a_refusal: false,
        of_a_change: false,
        of_a_network: false,
    }
}

fn set(x: i32) -> Command {
    Command::BlocksSet(BlocksSetCommand {
        at: Pos {
            x,
            y: 0,
            z: 0,
            realm: None,
        },
        block: "ns:block".to_owned(),
        was: None,
    })
}

fn set_data(x: i32) -> Command {
    Command::BlocksSetData(BlocksSetDataCommand {
        at: Pos {
            x,
            y: 0,
            z: 0,
            realm: None,
        },
        value: None,
    })
}

#[test]
fn a_block_set_where_data_is_written_later_goes_with_it() {
    let batch = vec![
        asked(set(1)),
        asked(set(2)),
        asked(set_data(1)),
        asked(set(1)),
        asked(Command::BlocksSet(BlocksSetCommand {
            at: Pos {
                x: 3,
                y: 0,
                z: 0,
                realm: None,
            },
            block: "ns:block".to_owned(),
            was: None,
        })),
    ];
    let (together, rest) = part(batch, false);
    let together: Vec<Command> = together.into_iter().map(|asked| asked.command).collect();
    assert!(matches!(
        together.as_slice(),
        [Command::BlocksSet(_), Command::BlocksSetData(_)]
    ));
    assert_eq!(rest.len(), 3);
}

/// So is one set where a fluid is poured later, at either end of a move.
#[test]
fn a_block_set_where_a_fluid_goes_later_goes_with_it() {
    let at = |x| Pos {
        x,
        y: 0,
        z: 0,
        realm: None,
    };
    let moved = Command::FluidsMove(game_script::FluidsMoveCommand {
        at: at(1),
        to: at(2),
        amount: 5,
    });
    let batch = [set(1), set(2), set(3), moved, set_data(4), set(1)];
    let (together, rest) = part(batch.map(asked).into(), false);
    let count = |part: &[Asked]| {
        let sets = |asked: &&Asked| matches!(asked.command, Command::BlocksSet(_));
        part.iter().filter(sets).count()
    };
    assert_eq!((together.len(), count(&together)), (4, 2));
    assert_eq!((rest.len(), count(&rest)), (2, 2));
}

/// The same numbers are another cell in another realm.
#[test]
fn a_block_set_in_another_realm_does_not_go_with_what_is_written_here() {
    let there = |mut command: Command| {
        if let Command::BlocksSet(set) = &mut command {
            set.at.realm = Some(3);
        }
        command
    };
    let batch = [there(set(1)), set(1), set_data(1)];
    let (together, rest) = part(batch.map(asked).into(), false);
    assert_eq!((together.len(), rest.len()), (2, 1));
    assert!(matches!(&rest[0].command, Command::BlocksSet(set) if set.at.realm == Some(3)));
}
