//! A world reopened with changing content keeps its block ids (ADR 0009), records the content
//! hash, and the tick drains the database's replies. Real files in a temporary folder.

use crate::realm::MainState as _;
use std::time::Duration;

use game_persistence::{MetaChange, RealmId, Request, Rewrite};
use game_voxel::BlockId;

use super::*;
use crate::open_world;
use crate::test_support::{TempDir, shipped_content, wait_until, worlds_config};

/// The shipped blocks, without the game pack's files named in `without`, plus `extra` ones in
/// the game pack (`mossholm_survival:<stem>`).
fn content(without: &[&str], extra: &[&str]) -> BlockRegistry {
    let mut files: Vec<(String, String)> = game_content::test_support::GAME_BLOCK_FILES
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
    game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry
}

/// Opens the configured world with `content`, the folder checked against the shipped packs.
fn open(worlds: &TempDir, content: &BlockRegistry) -> OpenedStore {
    let config = worlds_config(&worlds.0);
    let (pack_registry, pack) = shipped_content();
    let opened = open_world(&config.world_to_open(), &pack_registry, &pack).unwrap();
    open_world_database(&config.world_store_settings(), opened, content).unwrap()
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
    assert_eq!(
        world.report.content_hash,
        game_content::content_hash(
            &core,
            &shipped_content().1.content.items,
            &shipped_content().1.content.bodies,
            &shipped_content().1.content.screens.defs,
            &shipped_content().1.content.skies,
            &shipped_content().1.content.gauges.table(),
            &shipped_content().1.content.recipes,
            &shipped_content().1.content.modes,
        )
    );
    assert!(closer.lock_path().ends_with("world.lock"));
    let stone = world.registry.id_of("mossholm_survival:stone").unwrap();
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
    assert_eq!(added.id_of("mossholm_survival:aaa"), Some(BlockId(1)));
    let OpenedStore { world, closer } = open(&worlds, &added);
    let new_id = BlockId(u16::try_from(core.len()).unwrap());
    assert_eq!(world.registry.id_of("mossholm_survival:aaa"), Some(new_id));
    assert_eq!(world.registry.id_of("mossholm_survival:stone"), Some(stone));
    assert_eq!(world.report.new_blocks, ["mossholm_survival:aaa"]);
    assert!(matches!(
        world.report.content,
        ContentChange::Changed { .. }
    ));
    drop(world);
    closer.close().unwrap();

    // Two blocks removed: placeholders with their names and ids, nothing reused.
    let removed = content(&["gold_ore.ron"], &[]);
    let OpenedStore { world, closer } = open(&worlds, &removed);
    assert_eq!(
        world.report.placeholders,
        ["mossholm_survival:gold_ore", "mossholm_survival:aaa"]
    );
    assert_eq!(world.registry.len(), core.len() + 1);
    assert_eq!(world.registry.id_of("mossholm_survival:aaa"), Some(new_id));
    assert_eq!(
        world.registry.flags(new_id),
        game_voxel::BlockFlags::UNKNOWN_BLOCK
    );
    assert_eq!(world.registry.id_of("mossholm_survival:stone"), Some(stone));
    drop(world);
    closer.close().unwrap();

    // The pack is back: the same ids, real definitions again.
    let OpenedStore { world, closer } = open(&worlds, &added);
    assert!(world.report.placeholders.is_empty() && world.report.new_blocks.is_empty());
    assert_eq!(world.registry.id_of("mossholm_survival:aaa"), Some(new_id));
    assert!(!world.registry.is(new_id, game_voxel::BlockFlags::UNKNOWN));
    drop(world);
    closer.close().unwrap();
}

/// What a world keeps is in the app of whoever runs it, as it was opened: most of it has an empty form in
/// an app that was given none, which nothing would tell from it.
#[test]
fn an_opened_world_goes_whole_into_its_app() {
    let worlds = TempDir::new("world-db", "insert");
    let (registry, _) = shipped_content();
    let OpenedStore { mut world, closer } = open(&worlds, &registry);
    let mut config = worlds_config(&worlds.0);
    config.spawn_pregen_radius.value = 1;
    let consents = crate::StartConsents::default();
    let spawn = crate::generate_world(&config, &mut world, consents).unwrap();
    // As one that ran, and says no more what an app without a world says.
    world.clock = WorldClock::at(1_234);
    world.players_harm = PlayersHarmPlayers(!PlayersHarmPlayers::default().0);
    let danger = WorldDanger::opened(
        crate::danger::tests::dangers(),
        Some("mossholm_survival:calm".to_owned()),
    );
    world.danger = danger.clone();
    let (harm, day, blocks) = (world.players_harm, world.day.clone(), world.registry.len());
    let (weather, next) = (world.weather.clone(), world.player_ids.next());

    let mut app = App::new();
    crate::add_server_plugins(&mut app, &config);
    crate::insert_world(&mut app, &config, world, spawn).unwrap();

    let kept = app.world();
    assert_eq!(kept.resource::<WorldClock>().ticks(), 1_234);
    assert_eq!(*kept.main_state::<PlayersHarmPlayers>().unwrap(), harm);
    assert_eq!(*kept.main_state::<WorldDanger>().unwrap(), danger);
    assert_eq!(*kept.main_state::<WorldDay>().unwrap(), day);
    assert_eq!(*kept.main_state::<WorldWeather>().unwrap(), weather);
    assert_eq!(kept.resource::<PlayerIds>().next(), next);
    assert_eq!(kept.resource::<game_sim::Blocks>().0.len(), blocks);
    // Without these a server runs, and loads or saves nothing.
    assert!(kept.contains_resource::<WorldDatabase>());
    assert!(kept.contains_resource::<WorldLoads>());
    assert!(kept.contains_resource::<WorldPlayerLoads>());
    assert!(kept.contains_resource::<ItemIds>());
    // And the content only the server knows.
    assert!(kept.contains_resource::<crate::emotes::EmoteRules>());
    assert!(kept.contains_resource::<crate::creatures::Kinds>());
    assert!(kept.contains_resource::<crate::creatures::WorldSpawns>());
    assert!(kept.contains_resource::<crate::loot::LootRules>());
    assert!(kept.contains_resource::<crate::ServedAssets>());
    drop(app);
    closer.close().unwrap();
}

/// A realm that opens in a world that runs has each state the main one has: a system that asks for one it lacks would
/// leave it out, and say nothing.
#[test]
fn a_realm_that_opens_lacks_nothing_the_main_one_has() {
    use std::any::TypeId;

    let worlds = TempDir::new("world-db", "realm");
    let (registry, _) = shipped_content();
    let OpenedStore { mut world, closer } = open(&worlds, &registry);
    let mut config = worlds_config(&worlds.0);
    config.spawn_pregen_radius.value = 1;
    let consents = crate::StartConsents::default();
    let spawn = crate::generate_world(&config, &mut world, consents).unwrap();
    let land = crate::RealmLand {
        generator: spawn.spawn.generator.clone(),
        tiles: spawn.tiles.clone(),
        spawn: spawn.spawn.spawn,
        edge: game_voxel::LandEdge::WORLD,
    };
    let (harm, day) = (world.players_harm, world.day.clone());
    let mut app = App::new();
    crate::add_server_plugins(&mut app, &config);
    crate::insert_world(&mut app, &config, world, spawn).unwrap();

    let number = RealmId::new(3).unwrap();
    let realm = crate::open_land(app.world_mut(), number, land);
    // Of the scripts, which know the main realm alone: the areas their packs protect, the networks they read.
    let of_scripts = [
        TypeId::of::<crate::protected::Areas>(),
        TypeId::of::<crate::mechanisms::networks::Networks>(),
    ];
    let mut lacks = crate::realm::lacks_of_main(app.world(), realm);
    lacks.retain(|(state, _)| !of_scripts.contains(state));
    assert!(lacks.is_empty(), "{lacks:?}");
    // And as the world has them.
    let world = app.world();
    assert_eq!(world.get::<PlayersHarmPlayers>(realm), Some(&harm));
    assert_eq!(world.get::<WorldDay>(realm), Some(&day));
    drop(app);
    closer.close().unwrap();
}

/// Whether a chunk generated in `world` has its interior judged, and whether its fluid is looked at,
/// as both binaries set it up.
fn distrusts(world: &LoadedWorld) -> (bool, bool) {
    let mut app = App::new();
    let blocks = crate::world::SavedBlocks::of(std::sync::Arc::new(world.registry.clone()));
    app.insert_resource(crate::world::WorldBlocks(blocks));
    crate::follow_content_change(&mut app, &world.report);
    let blocks = &app.world().resource::<crate::world::WorldBlocks>().0;
    (blocks.judges_generated(), blocks.distrusts_fluid())
}

fn judges_generated(world: &LoadedWorld) -> bool {
    distrusts(world).0
}

/// Opens the world with the shipped packs, their fluids thinning by `more` than shipped, and says
/// what it distrusts of what it generates.
fn distrusted_with(worlds: &TempDir, content: &BlockRegistry, more: u8) -> (bool, bool) {
    let config = worlds_config(&worlds.0);
    let (pack_registry, mut pack) = shipped_content();
    for rule in pack.rules.fluids.values_mut() {
        rule.spread.drop_off += more;
    }
    let opened = open_world(&config.world_to_open(), &pack_registry, &pack).unwrap();
    let OpenedStore { world, closer } =
        open_world_database(&config.world_store_settings(), opened, content).unwrap();
    let found = distrusts(&world);
    drop(world);
    closer.close().unwrap();
    found
}

/// Failed before, both ways: a block added made the world look at all the sea it
/// generates, for good; a changed `drop_off` left it trusting ramps that no longer rest.
#[test]
fn only_what_the_land_rests_on_makes_its_fluid_distrusted() {
    let worlds = TempDir::new("world-db", "fluid-rest");
    let core = content(&[], &[]);
    let added = content(&[], &["aaa.ron"]);
    for (blocks, more, found) in [
        (&core, 0, (false, false)),
        (&core, 1, (false, true)),
        (&core, 0, (false, false)),
        (&added, 0, (true, false)),
        (&added, 1, (true, true)),
    ] {
        assert_eq!(distrusted_with(&worlds, blocks, more), found);
    }
}

/// A world made before the fingerprint was kept: known from its next opening with the content it was
/// made with, distrusted as before otherwise.
#[test]
fn a_world_too_old_to_know_what_its_fluid_rests_on_learns_it_if_it_can() {
    let core = content(&[], &[]);
    let added = content(&[], &["aaa.ron"]);
    let old = |name| {
        let worlds = TempDir::new("world-db", name);
        let OpenedStore { mut world, closer } = open(&worlds, &core);
        let forgotten = Request::Rewrite(Rewrite {
            meta: vec![MetaChange {
                key: MetaKey::FluidRestHash,
                value: None,
            }],
            ..Rewrite::default()
        });
        world.database.0.call_blocking(forgotten).unwrap();
        drop(world);
        closer.close().unwrap();
        worlds
    };
    let same = old("fluid-learnt");
    assert_eq!(distrusted_with(&same, &core, 0), (false, false));
    assert_eq!(distrusted_with(&same, &added, 0), (true, false), "learnt");
    // The packs' fluids changed since, its blocks did not.
    let spread = old("fluid-spread");
    assert_eq!(distrusted_with(&spread, &core, 1), (false, true));
    assert_eq!(distrusted_with(&spread, &core, 0), (false, false));
    let changed = old("fluid-unknown");
    assert_eq!(distrusted_with(&changed, &added, 0), (true, true));
    assert_eq!(distrusted_with(&changed, &added, 0), (true, true));
}

/// Failed before: only the opening that found the change judged what the generator
/// writes. A chunk nobody visited in that session kept its unsupported blocks for good, since it
/// is generated again at each visit and every later opening found the same content.
#[test]
fn a_content_change_is_known_at_every_later_opening() {
    let worlds = TempDir::new("world-db", "content-as-made");
    let core = content(&[], &[]);
    let added = content(&[], &["aaa.ron"]);
    for (blocks, change, judged) in [
        (&core, "First", false),
        (&core, "Same", false),
        (&added, "Changed", true),
        (&added, "Same", true),
    ] {
        let OpenedStore { world, closer } = open(&worlds, blocks);
        let found = format!("{:?}", world.report.content);
        assert!(found.starts_with(change), "{found}, expected {change}");
        assert_eq!(judges_generated(&world), judged, "{change}");
        drop(world);
        closer.close().unwrap();
    }
}

/// The generator writes no item: a tool changed since the world was made judges nothing. Failed
/// before: every chunk generated in that world was judged for as long as the tool differed.
#[test]
fn a_change_of_the_items_alone_does_not_judge_what_is_generated() {
    let worlds = TempDir::new("world-db", "items-changed");
    let config = worlds_config(&worlds.0);
    let core = content(&[], &[]);
    let (pack_registry, mut pack) = shipped_content();
    for change in ["First", "Changed", "Same"] {
        let opened = open_world(&config.world_to_open(), &pack_registry, &pack).unwrap();
        let OpenedStore { world, closer } =
            open_world_database(&config.world_store_settings(), opened, &core).unwrap();
        let found = format!("{:?}", world.report.content);
        assert!(found.starts_with(change), "{found}, expected {change}");
        assert!(!judges_generated(&world), "{change}");
        drop(world);
        closer.close().unwrap();
        pack.content.items = game_content::items::ItemRegistry::default();
    }
}

/// A world made before the hash of its creation was kept cannot tell: judged.
#[test]
fn a_world_too_old_to_know_its_first_content_judges_what_is_generated() {
    let worlds = TempDir::new("world-db", "content-unknown");
    let core = content(&[], &[]);
    let OpenedStore { mut world, closer } = open(&worlds, &core);
    let forgotten = Request::Rewrite(Rewrite {
        meta: vec![MetaChange {
            key: MetaKey::CreationContentHash,
            value: None,
        }],
        ..Rewrite::default()
    });
    world.database.0.call_blocking(forgotten).unwrap();
    drop(world);
    closer.close().unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert_eq!(world.report.content, ContentChange::Same);
    assert!(judges_generated(&world));
    drop(world);
    closer.close().unwrap();
}

/// The world stays locked until its database is closed, then opens again.
#[test]
fn the_lock_is_held_until_the_database_is_closed() {
    let worlds = TempDir::new("world-db", "lock");
    let core = content(&[], &[]);
    let OpenedStore { world, closer } = open(&worlds, &core);
    let (pack_registry, pack) = shipped_content();
    assert!(matches!(
        open_world(
            &worlds_config(&worlds.0).world_to_open(),
            &pack_registry,
            &pack
        ),
        Err(crate::WorldFolderError::Locked { .. })
    ));
    drop(world);
    closer.close().unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    drop(world);
    closer.close().unwrap();
}

/// ADR 0080: the hour a tick saved is the hour of the world opened again, the clock is as it was
/// left, and a day nobody can read begins another one instead of refusing the world.
#[test]
fn a_world_opens_at_the_hour_it_was_left_at() {
    use game_persistence::TickBatch;

    let worlds = TempDir::new("world-db", "day");
    let core = content(&[], &[]);
    let OpenedStore { mut world, closer } = open(&worlds, &core);
    assert_eq!(world.day.anchor().hour(0), 7_500_000, "the shipped sky's");
    let night = world.day.anchor().forward_to(1_000, 0);
    let mut saves = crate::ChunkSaves::default();
    assert!(world.day.change(night.clone(), RealmId::MAIN, &mut saves));
    let value = Some(world.day.record().unwrap());
    let key = MetaKey::DayAnchor;
    world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            clock: Some(4_321),
            meta: vec![MetaChange { key, value }],
            ..Default::default()
        }))
        .unwrap();
    drop(world);
    closer.close().unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert_eq!(world.clock.ticks(), 4_321);
    assert_eq!(world.day.anchor(), &night);
    assert_eq!(world.report.day_unread, None);
    let path = world.dir.join(DATABASE_FILE);
    drop(world);
    closer.close().unwrap();

    game_persistence::set_meta_before_open(&path, key, "noon").unwrap();
    for unread in [true, false] {
        let OpenedStore { world, closer } = open(&worlds, &core);
        assert_eq!(world.report.day_unread.is_some(), unread);
        assert_eq!(world.day.anchor().hour(4_321), 7_500_000);
        drop(world);
        closer.close().unwrap();
    }
}

/// ADR 0081: a world draws its secret once, keeps what was asked for, and has another weather when
/// nobody can read it, instead of being refused.
#[test]
fn a_world_opens_with_the_weather_it_was_left_with() {
    use game_persistence::TickBatch;

    let worlds = TempDir::new("world-db", "weather");
    let core = content(&[], &[]);
    let OpenedStore { mut world, closer } = open(&worlds, &core);
    let first = world.weather.clone();
    let mut saves = crate::ChunkSaves::default();
    let asked = Some(("mossholm_survival:storm", None));
    assert_eq!(
        world.weather.force(asked, 0, (RealmId::MAIN, &mut saves)),
        Ok(())
    );
    let left = world.weather.clone();
    let key = MetaKey::Weather;
    let value = left.record().unwrap();
    assert!(value.is_some());
    world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            meta: vec![MetaChange { key, value }],
            ..Default::default()
        }))
        .unwrap();
    drop(world);
    closer.close().unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert_eq!(world.weather, left);
    assert_eq!(world.report.weather_unread, None);
    assert!(world.report.weathers_gone.is_empty());
    let path = world.dir.join(DATABASE_FILE);
    drop(world);
    closer.close().unwrap();

    game_persistence::set_meta_before_open(&path, key, "sunny").unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert!(world.report.weather_unread.is_some());
    // Drawn anew: neither the first nor what was asked for.
    assert_ne!(world.weather, left);
    assert_ne!(world.weather, first);
    let another = world.weather.clone();
    drop(world);
    closer.close().unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert_eq!(world.report.weather_unread, None);
    assert_eq!(world.weather, another);
    drop(world);
    closer.close().unwrap();
}

/// ADR 0101: players harm nobody in a new world, a world keeps what its operator said, and one whose word
/// nobody can read opens with none, instead of being refused.
#[test]
fn a_world_opens_with_what_was_said_of_players_harming_one_another() {
    use game_persistence::TickBatch;

    let worlds = TempDir::new("world-db", "players-harm");
    let core = content(&[], &[]);
    let OpenedStore { mut world, closer } = open(&worlds, &core);
    assert_eq!(world.players_harm, PlayersHarmPlayers(false));
    let key = MetaKey::PlayersHarmPlayers;
    let value = Some("yes".to_owned());
    world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            meta: vec![MetaChange { key, value }],
            ..Default::default()
        }))
        .unwrap();
    drop(world);
    closer.close().unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert_eq!(world.players_harm, PlayersHarmPlayers(true));
    assert_eq!(world.report.players_harm_unread, None);
    let path = world.dir.join(DATABASE_FILE);
    drop(world);
    closer.close().unwrap();

    game_persistence::set_meta_before_open(&path, key, "perhaps").unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert_eq!(world.players_harm, PlayersHarmPlayers(false));
    assert!(world.report.players_harm_unread.is_some());
    drop(world);
    closer.close().unwrap();
}

/// ADR 0108: kept by name; a name that no pack has is as none chosen, and is still there afterwards.
#[test]
fn a_world_opens_as_dangerous_as_it_was_left() {
    use game_persistence::TickBatch;

    let worlds = TempDir::new("world-db", "danger");
    let core = content(&[], &[]);
    let OpenedStore { mut world, closer } = open(&worlds, &core);
    let usual = Some("mossholm_survival:normal");
    assert_eq!((world.danger.name(), world.danger.gone()), (usual, None));
    let value = Some("some_mod:grim".to_owned());
    world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            meta: vec![MetaChange {
                key: MetaKey::Danger,
                value,
            }],
            ..Default::default()
        }))
        .unwrap();
    drop(world);
    closer.close().unwrap();
    for _ in 0..2 {
        let OpenedStore { world, closer } = open(&worlds, &core);
        assert_eq!(world.danger.gone(), Some("some_mod:grim"));
        assert_eq!(world.danger.name(), usual);
        drop(world);
        closer.close().unwrap();
    }
}

/// ADR 0052: a world opens with the clock it was left at, and a clock nobody can read
/// refuses the world with nothing written to it, instead of starting again at 0.
#[test]
fn a_world_opens_with_its_clock_or_not_at_all() {
    use game_persistence::TickBatch;

    let worlds = TempDir::new("world-db", "clock");
    let core = content(&[], &[]);
    let OpenedStore { mut world, closer } = open(&worlds, &core);
    assert_eq!(world.clock.ticks(), 0, "a new world");
    world
        .database
        .0
        .call_blocking(Request::CommitTick(TickBatch {
            clock: Some(4_321),
            ..Default::default()
        }))
        .unwrap();
    drop(world);
    closer.close().unwrap();
    let OpenedStore { world, closer } = open(&worlds, &core);
    assert_eq!(world.clock.ticks(), 4_321);
    let path = world.dir.join(DATABASE_FILE);
    drop(world);
    closer.close().unwrap();

    game_persistence::set_meta_before_open(&path, MetaKey::WorldClock, "noon").unwrap();
    let config = worlds_config(&worlds.0);
    let (pack_registry, pack) = shipped_content();
    let opened = open_world(&config.world_to_open(), &pack_registry, &pack).unwrap();
    let hash = || game_persistence::peek_meta(&path, MetaKey::ContentHash).unwrap();
    let before = hash();
    let refused = open_world_database(
        &config.world_store_settings(),
        opened,
        &content(&[], &["aaa.ron"]),
    );
    assert!(
        matches!(
            &refused,
            Err(WorldDatabaseError::Request {
                source: DbError::Corrupt {
                    table: "world_meta",
                    ..
                },
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(hash(), before, "refused before anything was written");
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

/// The opened world gives its `PlayerId` allocator the database's floor, past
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
                    realm: RealmId::MAIN,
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

/// The start-up report lists each resolved row in words, bounded.
#[test]
fn resolutions_are_reported_in_words_and_bounded() {
    let resolution = |id: u16, how: Vec<HowResolved>| Resolution {
        id: BlockId(id),
        key: format!("core:log{id}"),
        state: format!("mossholm:log{id}[axis=y]"),
        how,
    };
    let resolutions = vec![
        resolution(
            1,
            vec![
                HowResolved::BlockAlias,
                HowResolved::DefaultFilled("axis".to_owned()),
            ],
        ),
        resolution(
            2,
            vec![
                HowResolved::PropertyAlias {
                    from: "way".to_owned(),
                    to: "axis".to_owned(),
                },
                HowResolved::ValueAlias {
                    property: "axis".to_owned(),
                    from: "up".to_owned(),
                    to: "y".to_owned(),
                },
                HowResolved::ValueFallback {
                    property: "bark".to_owned(),
                    value: "thick".to_owned(),
                },
                HowResolved::DroppedProperty("wet".to_owned()),
                HowResolved::SharedState,
            ],
        ),
    ];
    let (lines, omitted) = resolution_lines(&resolutions, 32);
    assert_eq!(
        lines,
        [
            "1 core:log1 -> mossholm:log1[axis=y] (block alias, axis added: default)",
            "2 core:log2 -> mossholm:log2[axis=y] (way is axis now, axis=up aliased to y, bark=thick \
             removed: default, wet dropped, shares the state of a smaller id)",
        ]
    );
    assert_eq!(omitted, 0);
    let (lines, omitted) = resolution_lines(&resolutions, 1);
    assert_eq!((lines.len(), omitted), (1, 1));
}

/// A world of the `core` era opened with the renamed pack reports its rows as
/// resolved through the block aliases, and nothing else.
#[test]
fn a_core_era_world_reports_its_rows_resolved_through_aliases() {
    let temp = TempDir::new("world-db", "core_era");
    let config = worlds_config(&temp.0);
    let content = shipped_content();
    let opened = open_world(&config.world_to_open(), &content.0, &content.1).unwrap();
    let old: Vec<String> = content
        .0
        .iter()
        .map(|(_, name, _, _)| match name.strip_prefix("mossholm:") {
            Some(path) if name != game_voxel::AIR_NAME => format!("core:{path}"),
            Some(_) => "core:air".to_owned(),
            // ADR 0039: the game pack's rows never were `core:` ones.
            None => name.to_owned(),
        })
        .collect();
    let renamed = old.iter().filter(|name| name.starts_with("core:")).count();
    {
        let db = game_persistence::WorldDb::open(
            &opened.dir.join(DATABASE_FILE),
            config.database_settings(),
        )
        .unwrap();
        let mut client = db.client;
        client
            .record_block_names_blocking(
                old.iter()
                    .enumerate()
                    .map(|(id, name)| game_voxel::registry::BlockNameRow {
                        id: BlockId(u16::try_from(id).unwrap()),
                        name: name.clone(),
                    })
                    .collect(),
            )
            .unwrap();
        drop(client);
        db.writer.shutdown().unwrap();
    }
    let OpenedStore { world, closer } =
        open_world_database(&config.world_store_settings(), opened, &content.0).unwrap();
    let report = &world.report;
    assert!(report.new_blocks.is_empty() && report.placeholders.is_empty());
    // Every row of the renamed pack resolved through its block alias, air's included
    // (`core:air` is its row 0, `mossholm:air` the state); the game pack's rows exactly.
    assert_eq!(report.resolutions.len(), renamed);
    assert!(
        report
            .resolutions
            .iter()
            .all(|resolution| resolution.how == [HowResolved::BlockAlias])
    );
    drop(world);
    closer.close().unwrap();
}
