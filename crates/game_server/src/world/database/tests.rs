//! A world reopened with changing content keeps its block ids (ADR 0009), records the content
//! hash, and the tick drains the database's replies. Real files in a temporary folder.

use std::path::Path;
use std::time::{Duration, Instant};

use game_content::test_support::{CORE_BLOCK_FILES, CORE_DIR, CORE_MANIFEST};
use game_persistence::Request;
use game_voxel::BlockId;

use super::*;
use crate::{PackWorldgen, open_world};

/// A fresh worlds folder, removed when dropped (after the world, which holds its lock).
struct TempWorlds(PathBuf);

impl TempWorlds {
    fn new(test: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("voxel-world-db-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Self(dir)
    }

    fn config(&self) -> ServerConfig {
        let dir = self.0.display().to_string();
        let env = move |name: &str| (name == crate::env::WORLDS_DIR).then(|| dir.clone());
        ServerConfig::from_env(&env).unwrap().config
    }
}

impl Drop for TempWorlds {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The repository's core pack, as the servers read it.
fn core_pack() -> (BlockRegistry, PackWorldgen) {
    crate::load_core_pack(Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../content"
    )))
    .unwrap()
}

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
fn open(worlds: &TempWorlds, content: &BlockRegistry) -> OpenedStore {
    let config = worlds.config();
    let (pack_registry, pack) = core_pack();
    let opened = open_world(&config, &pack_registry, &pack).unwrap();
    open_world_database(&config, opened, content).unwrap()
}

#[test]
fn a_reopened_world_keeps_its_block_ids_whatever_the_content() {
    let worlds = TempWorlds::new("ids");
    let core = content(&[], &[]);

    // A new world takes the content's ids.
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert!(world.report.created);
    assert_eq!(world.registry, core);
    assert_eq!(world.report.new_blocks.len(), core.len());
    assert_eq!(world.report.content, ContentChange::First);
    assert_eq!(world.report.content_hash, game_content::content_hash(&core));
    assert!(closer.lock_path().ends_with("world.lock"));
    let stone = world.registry.id_of("core:stone").unwrap();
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
    assert_eq!(added.id_of("core:aaa"), Some(BlockId(1)));
    let OpenedStore { world, closer } = open(&worlds, &added);
    let new_id = BlockId(u16::try_from(core.len()).unwrap());
    assert_eq!(world.registry.id_of("core:aaa"), Some(new_id));
    assert_eq!(world.registry.id_of("core:stone"), Some(stone));
    assert_eq!(world.report.new_blocks, ["core:aaa"]);
    assert!(matches!(
        world.report.content,
        ContentChange::Changed { .. }
    ));
    drop(world);
    closer.close().unwrap();

    // Two blocks removed: placeholders with their names and ids, nothing reused.
    let removed = content(&["cobblestone.ron"], &[]);
    let OpenedStore { world, closer } = open(&worlds, &removed);
    assert_eq!(world.report.placeholders, ["core:cobblestone", "core:aaa"]);
    assert_eq!(world.registry.len(), core.len() + 1);
    assert_eq!(world.registry.id_of("core:aaa"), Some(new_id));
    assert_eq!(
        world.registry.flags(new_id),
        game_voxel::BlockFlags::UNKNOWN_BLOCK
    );
    assert_eq!(world.registry.id_of("core:stone"), Some(stone));
    drop(world);
    closer.close().unwrap();

    // The pack is back: the same ids, real definitions again.
    let OpenedStore { world, closer } = open(&worlds, &added);
    assert!(world.report.placeholders.is_empty() && world.report.new_blocks.is_empty());
    assert_eq!(world.registry.id_of("core:aaa"), Some(new_id));
    assert!(!world.registry.is(new_id, game_voxel::BlockFlags::UNKNOWN));
    drop(world);
    closer.close().unwrap();
}

/// The world stays locked until its database is closed, then opens again.
#[test]
fn the_lock_is_held_until_the_database_is_closed() {
    let worlds = TempWorlds::new("lock");
    let core = content(&[], &[]);
    let OpenedStore { world, closer } = open(&worlds, &core);
    let (pack_registry, pack) = core_pack();
    assert!(matches!(
        open_world(&worlds.config(), &pack_registry, &pack),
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
    let worlds = TempWorlds::new("drain");
    let OpenedStore { world, closer } = open(&worlds, &content(&[], &[]));
    let mut app = App::new();
    app.add_plugins(plugin).insert_resource(world.database);
    app.world_mut()
        .resource_mut::<WorldDatabase>()
        .0
        .try_send(Request::Flush)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while app.world().resource::<WorldDatabase>().0.pending() > 0 {
        assert!(Instant::now() < deadline, "the reply never came");
        app.update();
        std::thread::sleep(Duration::from_millis(1));
    }
    drop(app);
    closer.close().unwrap();
}
