//! A spawn area that cannot be read, on real worlds: refused with the token of exactly its
//! chunks and nothing lost, listed for a repair, generated again after a backup with that token
//! only, once.

use std::fs;

use game_persistence::{TickBatch, WorldProbe};
use game_voxel::{BlockId, ChunkRevision};

use super::*;
use crate::opening::OpenedStore;
use crate::opening::missing_content::BACKUP_MANIFEST;
use crate::opening::missing_content::tests::{backups, commit, content, store};
use crate::test_support::{TempDir, uniform_checkpoint, worlds_config};
use crate::world::folder::WORLD_FILE;
use crate::{ServerWorld, StartConsents};

/// Opens the world, does `act` with it and closes it.
fn with_world<T>(worlds: &TempDir, act: impl FnOnce(&mut LoadedWorld) -> T) -> T {
    let OpenedStore { mut world, closer } = store(worlds, &content(&[]), None).unwrap();
    let done = act(&mut world);
    drop(world);
    closer.close().unwrap();
    done
}

/// Starts the world as both binaries do, up to its spawn area.
fn start(worlds: &TempDir, consent: Option<&ConsentToken>) -> anyhow::Result<ServerWorld> {
    let mut config = worlds_config(&worlds.0);
    config.spawn_pregen_radius.value = 1;
    with_world(worlds, |world| {
        let consents = StartConsents {
            regenerate: consent,
            ..StartConsents::default()
        };
        Ok(crate::generate_world(&config, world, consents)?.spawn)
    })
}

/// Saves `chunks` full of `block` at `revision`; a block past the world's table makes them
/// unreadable.
fn save(worlds: &TempDir, chunks: &[ChunkPos], block: BlockId, revision: u32) {
    let checkpoints = chunks
        .iter()
        .map(|&pos| uniform_checkpoint(pos, ChunkRevision(revision), block))
        .collect();
    with_world(worlds, |world| {
        commit(
            world,
            TickBatch {
                checkpoints,
                ..TickBatch::default()
            },
        );
    });
}

const UNKNOWN: BlockId = BlockId(60_000);
/// The first block after air: any the world knows.
const KNOWN: BlockId = BlockId(1);

fn folder(worlds: &TempDir) -> PathBuf {
    worlds.0.join("default")
}

/// A pack put back makes the chunks readable without a start in between: the list still offers the
/// repair, the person accepts it, and the world opens, nothing lost. Failed before: refused with
/// "remove the --regenerate-spawn-chunks option", which nobody in a single player gave.
#[test]
fn a_repair_accepted_for_chunks_that_can_be_read_again_opens_the_world() {
    let worlds = TempDir::new("spawn-repair", "readable-again");
    let fresh = start(&worlds, None).unwrap();
    let damaged = [*fresh.spawn_area.iter().next().unwrap()];
    save(&worlds, &damaged, UNKNOWN, 3);
    let refused = start(&worlds, None).err().unwrap().to_string();
    // The id is not the world's: another version of the packs may be why, and loses nothing.
    assert!(
        refused.contains("put its earlier version back")
            && refused.contains("world.sqlite-wal")
            && refused.contains("--regenerate-spawn-chunks="),
        "{refused}"
    );
    let listed = damaged_spawn(&folder(&worlds)).unwrap().unwrap();
    save(&worlds, &damaged, KNOWN, 4);

    start(&worlds, Some(&listed.token)).unwrap();
    assert!(backups(&worlds).is_empty(), "nothing was repaired");
    assert_eq!(damaged_spawn(&folder(&worlds)).unwrap(), None);
    // Once: left in a service's command line, it is refused as ever.
    let left = start(&worlds, Some(&listed.token)).err().unwrap();
    assert!(
        left.to_string().contains("remove the --regenerate"),
        "{left}"
    );
}

/// Failed before: one unreadable chunk among those around the spawn point closed
/// the world for good, "restore a backup of the world" being the only way out.
#[test]
fn unreadable_spawn_chunks_are_generated_again_with_their_token_after_a_backup() {
    let worlds = TempDir::new("spawn-repair", "repaired");
    let fresh = start(&worlds, None).unwrap();
    let area: Vec<ChunkPos> = fresh.spawn_area.iter().copied().collect();
    let (damaged, kept) = (&area[..2], area[2]);
    save(&worlds, damaged, UNKNOWN, 3);
    save(&worlds, &[kept], KNOWN, 2);

    // Refused: every damaged chunk counted, the token given and listed, nothing changed.
    let refused = start(&worlds, None).err().unwrap().to_string();
    let listed = damaged_spawn(&folder(&worlds)).unwrap().unwrap();
    assert_eq!(listed.chunks, 2);
    let command = format!("--regenerate-spawn-chunks={}", listed.token);
    assert!(
        refused.contains("2 saved chunks") && refused.contains(&command),
        "{refused}"
    );
    let another = ConsentToken::for_chunks("default", 0, &BTreeSet::from([kept]));
    let wrong = start(&worlds, Some(&another)).err().unwrap().to_string();
    assert!(wrong.contains("is not this one"), "{wrong}");
    assert!(backups(&worlds).is_empty());
    with_world(&worlds, |world| {
        for &pos in damaged {
            let saved = world.loads.0.load_blocking(ChunkKey::main(pos).unwrap());
            assert!(saved.unwrap().is_some(), "{pos:?} is still there");
        }
    });

    // Accepted: a backup of the world as it was, then only those chunks generated again.
    let repaired = start(&worlds, Some(&listed.token)).unwrap();
    assert_eq!(repaired.on_disk, [(kept, 0)]);
    for &pos in damaged {
        assert_eq!(repaired.voxels.chunk(pos), fresh.voxels.chunk(pos));
        assert_eq!(repaired.messages.revision(pos), Some(ChunkRevision(0)));
    }
    let made = backups(&worlds);
    let [backup] = made.as_slice() else {
        panic!("{made:?}");
    };
    assert!(backup.to_string_lossy().ends_with(BACKUP_KIND));
    let manifest = fs::read_to_string(backup.join(BACKUP_MANIFEST)).unwrap();
    let pos = damaged[0];
    let row = format!("({}, {}, {}),", pos.x, pos.y, pos.z);
    assert!(manifest.contains(&row), "{manifest}");
    assert!(backup.join(WORLD_FILE).is_file());
    let mut copy = WorldProbe::open(&backup.join(DATABASE_FILE))
        .unwrap()
        .unwrap();
    assert_eq!(copy.chunk_keys(None, 10).unwrap().rows, 3);
    copy.close().unwrap();
    assert_eq!(damaged_spawn(&folder(&worlds)).unwrap(), None);

    // The option left in place is refused, then the world opens as any other.
    let left = start(&worlds, Some(&listed.token))
        .err()
        .unwrap()
        .to_string();
    assert!(
        left.contains("remove the --regenerate-spawn-chunks"),
        "{left}"
    );
    start(&worlds, None).unwrap();

    // The same chunks damaged again: the first token consents to nothing more.
    save(&worlds, damaged, UNKNOWN, 1);
    let again = start(&worlds, Some(&listed.token))
        .err()
        .unwrap()
        .to_string();
    assert!(again.contains("is not this one"), "{again}");
    assert_eq!(backups(&worlds).len(), 1);
}

/// A world whose chunks can be read again (a backup restored, a build that knows more) opens
/// without a token, and the world list no longer offers to repair it.
#[test]
fn a_spawn_area_that_can_be_read_again_is_no_longer_listed() {
    let worlds = TempDir::new("spawn-repair", "restored");
    let area = start(&worlds, None).unwrap().spawn_area;
    let first = *area.first().unwrap();
    save(&worlds, &[first], UNKNOWN, 1);
    assert!(start(&worlds, None).is_err());
    assert!(damaged_spawn(&folder(&worlds)).unwrap().is_some());

    save(&worlds, &[first], KNOWN, 2);
    let opened = start(&worlds, None).unwrap();
    assert_eq!(opened.on_disk, [(first, 0)]);
    assert_eq!(damaged_spawn(&folder(&worlds)).unwrap(), None);
    assert!(backups(&worlds).is_empty());
}

/// A damaged record never closes the world: it counts as none.
#[test]
fn a_damaged_record_is_no_record() {
    assert_eq!(Repairs::parse(Some("not json")), Repairs::default());
    assert_eq!(Repairs::parse(None), Repairs::default());
    let record = Repairs {
        repairs: 2,
        unreadable: BTreeSet::from([ChunkPos::new(-1, 0, 3)]),
    };
    let text = record.change().value.unwrap();
    assert_eq!(Repairs::parse(Some(&text)), record);
}
