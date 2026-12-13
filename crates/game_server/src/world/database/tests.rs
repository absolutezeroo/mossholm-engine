//! A world reopened with changing content keeps its block ids (ADR 0009), records the content
//! hash, and the tick drains the database's replies. Real files in a temporary folder.

use std::time::Duration;

use game_content::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};
use game_persistence::Request;
use game_voxel::BlockId;

use super::*;
use crate::open_world;
use crate::test_support::{TempDir, core_pack, wait_until, worlds_config};

/// The shipped core blocks, without the files named in `without`, plus `extra` ones.
fn content(without: &[&str], extra: &[&str]) -> BlockRegistry {
    let mut files: Vec<(String, String)> = CORE_BLOCK_FILES
        .iter()
        .filter(|(file, _)| !without.contains(file))
        .map(|(file, src)| ((*file).to_owned(), (*src).to_owned()))
        .collect();
    files.extend(
        extra
            .iter()
            .map(|file| ((*file).to_owned(), "(color: (1, 2, 3))".to_owned())),
    );
    files.sort();
    game_content::load_core_pack(CORE_DIR, CORE_MANIFEST, &files).unwrap()
}

/// Opens the configured world with `content`, the folder checked against the shipped pack.
fn open(worlds: &TempDir, content: &BlockRegistry) -> OpenedStore {
    let config = worlds_config(&worlds.0);
    let (pack_registry, pack) = core_pack();
    let opened = open_world(&config, &pack_registry, &pack).unwrap();
    open_world_database(&config, opened, content).unwrap()
}

#[test]
fn a_reopened_world_keeps_its_block_ids_whatever_the_content() {
    let worlds = TempDir::new("world-db", "ids");
    let core = content(&[], &[]);

    // A new world takes the content's ids.
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert!(world.report.created);
    assert_eq!(world.registry, core);
    assert_eq!(world.report.new_blocks.len(), core.len());
    assert_eq!(world.report.content, ContentChange::First);
    assert_eq!(world.report.content_hash, game_content::content_hash(&core));
    assert!(closer.lock_path().ends_with("world.lock"));
    let stone = world.registry.id_of("mossholm:stone").unwrap();
    drop(world);
    closer.close().unwrap();

    // Same content: nothing new, same hash.
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert!(!world.report.created);
    assert_eq!(world.registry, core);
    assert!(world.report.new_blocks.is_empty());
    assert_eq!(world.report.content, ContentChange::Same);
    drop(world);
    closer.close().unwrap();

    // A block added: sorted first by name in the content, last in the world.
    let added = content(&[], &["aaa.ron"]);
    assert_eq!(added.id_of("mossholm:aaa"), Some(BlockId(1)));
    let OpenedStore { world, closer } = open(&worlds, &added);
    let new_id = BlockId(u16::try_from(core.len()).unwrap());
    assert_eq!(world.registry.id_of("mossholm:aaa"), Some(new_id));
    assert_eq!(world.registry.id_of("mossholm:stone"), Some(stone));
    assert_eq!(world.report.new_blocks, ["mossholm:aaa"]);
    assert!(matches!(
        world.report.content,
        ContentChange::Changed { .. }
    ));
    drop(world);
    closer.close().unwrap();

    // Two blocks removed: placeholders with their names and ids, nothing reused.
    let removed = content(&["cobblestone.ron"], &[]);
    let OpenedStore { world, closer } = open(&worlds, &removed);
    assert_eq!(
        world.report.placeholders,
        ["mossholm:cobblestone", "mossholm:aaa"]
    );
    assert_eq!(world.registry.len(), core.len() + 1);
    assert_eq!(world.registry.id_of("mossholm:aaa"), Some(new_id));
    assert_eq!(
        world.registry.flags(new_id),
        game_voxel::BlockFlags::UNKNOWN_BLOCK
    );
    assert_eq!(world.registry.id_of("mossholm:stone"), Some(stone));
    drop(world);
    closer.close().unwrap();

    // The pack is back: the same ids, real definitions again.
    let OpenedStore { world, closer } = open(&worlds, &added);
    assert!(world.report.placeholders.is_empty() && world.report.new_blocks.is_empty());
    assert_eq!(world.registry.id_of("mossholm:aaa"), Some(new_id));
    assert!(!world.registry.is(new_id, game_voxel::BlockFlags::UNKNOWN));
    drop(world);
    closer.close().unwrap();
}

/// The world stays locked until its database is closed, then opens again.
#[test]
fn the_lock_is_held_until_the_database_is_closed() {
    let worlds = TempDir::new("world-db", "lock");
    let core = content(&[], &[]);
    let OpenedStore { world, closer } = open(&worlds, &core);
    let (pack_registry, pack) = core_pack();
    assert!(matches!(
        open_world(&worlds_config(&worlds.0), &pack_registry, &pack),
        Err(crate::WorldFolderError::Locked { .. })
    ));
    drop(world);
    closer.close().unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    drop(world);
    closer.close().unwrap();
}

/// INV-09: the tick only `try_send`s and drains replies; a reply arrives on a later tick.
#[test]
fn the_tick_drains_the_database_replies() {
    let worlds = TempDir::new("world-db", "drain");
    let OpenedStore { world, closer } = open(&worlds, &content(&[], &[]));
    let mut app = App::new();
    app.add_plugins(plugin).insert_resource(world.database);
    app.world_mut()
        .resource_mut::<WorldDatabase>()
        .0
        .try_send(Request::Flush)
        .unwrap();
    // The reply comes within 30 s.
    wait_until(Duration::from_secs(30), || {
        app.update();
        app.world().resource::<WorldDatabase>().0.pending() == 0
    });
    drop(app);
    closer.close().unwrap();
}

/// Step S4c-5a: the opened world gives its `PlayerId` allocator the database's floor, past
/// every id ever written (INV-29), and its player loads read what the ticks committed.
#[test]
fn a_reopened_world_allocates_player_ids_past_the_saved_ones() {
    use game_persistence::{IdentityKey, NewPlayer, PlayerLookup, PlayerSnapshot, TickBatch};
    use game_protocol::PlayerId;
    use game_voxel::SubBlockPos;

    let worlds = TempDir::new("world-db", "player-ids");
    let core = content(&[], &[]);
    let OpenedStore { mut world, closer } = open(&worlds, &core);
    let first = world.player_ids.allocate().unwrap();
    assert_eq!(first, PlayerId::FIRST, "a new world");
    world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            new_players: vec![NewPlayer {
                player: first,
                identity: IdentityKey::local_host(),
                snapshot: PlayerSnapshot {
                    pos: SubBlockPos::new(1, 2, 3),
                    yaw: 0,
                    flying: false,
                    noclip: false,
                },
            }],
            ..Default::default()
        }))
        .unwrap();
    drop(world);
    closer.close().unwrap();

    let OpenedStore { mut world, closer } = open(&worlds, &core);
    assert_eq!(world.player_ids.allocate(), first.next(), "never reused");
    let found = world
        .player_loads
        .0
        .load_blocking(IdentityKey::local_host());
    assert!(
        matches!(&found, Ok(PlayerLookup::Found(stored)) if stored.player == first),
        "{found:?}"
    );
    drop(world);
    closer.close().unwrap();
}
