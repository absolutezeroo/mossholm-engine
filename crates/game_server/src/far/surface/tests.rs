use std::sync::Arc;
use std::time::{Duration, Instant};

use game_protocol::TilePayload;
use game_voxel::{BlockId, ChunkStorage, SurfaceTile, far::Under};

use super::*;
use crate::far::FAR_THREAD_NAME;
use crate::far::cache::TileCache;
use crate::far::works::FarWorks;
use crate::world::WorkPlaces;

const MAIN: RealmId = RealmId::MAIN;
use crate::far::build::apply_edits;

const GROUND: Top = Top {
    height: 10,
    block: BlockId(1),
};

fn flat(_: TileKey) -> SurfaceTile {
    SurfaceTile::from_fn(|_, _| GROUND)
}

fn top(height: i16) -> Top {
    Top {
        height,
        block: BlockId(5),
    }
}

fn payload() -> Arc<TilePayload> {
    Arc::new(TilePayload::try_from(vec![1, 2, 3]).unwrap())
}

/// Polls `surface`'s builds until none is left (they run on `_pool`).
fn finish_builds(surface: &mut ServerSurface, now: Tick, works: &mut FarWorks) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while surface.builds_len() > 0 {
        assert!(Instant::now() < deadline, "builds never finished");
        surface.collect_builds(64, now, &mut works.of(MAIN));
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn edited_columns_take_their_sample_and_raise_their_cell() {
    // Level 2: a sample every 4 blocks, a tile of 128 blocks (4 chunk columns).
    let key = TileKey::new(2, 0, 0).unwrap();
    let tile = flat(key);
    let stored: ColumnEntries = vec![((0, 0), vec![(4, top(50))])];
    let run: ColumnEntries = vec![
        (
            (0, 0),
            vec![
                // Sample (1, 0)'s own column, dug down: this run's entry wins over the stored.
                (4, top(3)),
                // Inside sample (2, 0)'s cell, built up: raises it.
                (9, top(20)),
                // Inside sample (3, 0)'s cell, dug down but not its column: no change.
                (13, top(5)),
            ],
        ),
        // Outside the tile: nothing.
        ((40, 0), vec![(0, top(90))]),
    ];
    let edited = apply_edits(&tile, key, &stored, &run);
    assert_eq!(edited.get(1, 0), top(3));
    assert_eq!(edited.get(2, 0), top(20));
    assert_eq!(edited.get(3, 0), GROUND);
    assert_eq!(edited.get(0, 0), GROUND);
    let changed = (0..32)
        .flat_map(|z| (0..32).map(move |x| (x, z)))
        .filter(|&(x, z)| edited.get(x, z) != GROUND)
        .count();
    assert_eq!(changed, 2);
    // Without edits, the generator's tile as it is.
    assert_eq!(apply_edits(&tile, key, &Vec::new(), &Vec::new()), tile);
}

/// What lies under a sample stays while its top does, and goes with it.
#[test]
fn an_edited_sample_has_nothing_known_under_it() {
    let key = TileKey::new(1, 0, 0).unwrap();
    let under = Under::hanging(2, 3, BlockId(7));
    assert_ne!(under, Under::NOTHING);
    let tile = SurfaceTile::from_samples(|_, _| (GROUND, under));
    // Sample (1, 0) is dug, (2, 0) raised by its cell, (3, 0) edited to the top it had.
    let run: ColumnEntries = vec![((0, 0), vec![(2, top(3)), (5, top(20)), (6, GROUND)])];
    let edited = apply_edits(&tile, key, &Vec::new(), &run);
    let known = |sx: usize| edited.under(sx, 0);
    assert_eq!(
        [known(0), known(1), known(2), known(3)],
        [under, Under::NOTHING, Under::NOTHING, under]
    );
}

#[test]
fn the_cache_keeps_the_most_recently_used() {
    let mut cache = TileCache::default();
    let keys: Vec<_> = (0..3)
        .map(|x| (MAIN, TileKey::new(1, x, 0).unwrap()))
        .collect();
    cache.insert(keys[0], 0, payload(), 2);
    cache.insert(keys[1], 0, payload(), 2);
    // A use keeps the first one: the second goes.
    assert!(cache.get(keys[0]).is_some());
    cache.insert(keys[2], 4, payload(), 2);
    assert_eq!(cache.len(), 2);
    assert_eq!(cache.revision(keys[0]), Some(0));
    assert_eq!(cache.revision(keys[1]), None);
    assert_eq!(cache.revision(keys[2]), Some(4));
    cache.remove(keys[2]);
    assert_eq!(cache.len(), 1);
}

#[test]
fn an_edit_dirties_its_tile_at_every_level_and_bumps_them_after_the_delay() {
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    let (x, z) = (-70, 300);
    let keys: Vec<TileKey> = (MIN_TILE_LEVEL..=MAX_TILE_LEVEL)
        .map(|level| TileKey::containing(level, x, z).unwrap())
        .collect();
    for &key in &keys {
        works.of(MAIN).keep(key, 0, payload(), 64);
    }
    surface.set_top(x, z, top(40), Tick(100));
    assert_eq!(surface.dirty_len(), 4);
    // The same top again: nothing new.
    surface.set_top(x, z, top(40), Tick(101));
    // Another column of the same tiles, later: coalesced, dated from the first.
    surface.set_top(x + 1, z, top(41), Tick(130));
    assert_eq!(surface.dirty_len(), 4);
    surface.age_dirty(Tick(159), 60, &mut works.of(MAIN));
    assert!(surface.take_bumped().is_empty());
    for &key in &keys {
        assert_eq!(surface.revision(key), 0);
        assert!(matches!(
            surface.lookup(key, None, &mut works.of(MAIN)),
            TileReady::Ready(0, _)
        ));
    }
    surface.age_dirty(Tick(160), 60, &mut works.of(MAIN));
    let mut bumped = surface.take_bumped();
    bumped.sort_unstable();
    assert_eq!(bumped, keys);
    for &key in &keys {
        assert_eq!(surface.revision(key), 1);
        // The old build is gone: a client holding revision 0 waits for the new one.
        assert!(matches!(
            surface.lookup(key, Some(0), &mut works.of(MAIN)),
            TileReady::Pending
        ));
        assert!(surface.needs_build(key, Some(0), &works.of(MAIN)));
        assert!(!surface.needs_build(key, Some(1), &works.of(MAIN)));
    }
    assert_eq!(surface.revisions_bumped, 4);
    assert_eq!(surface.dirty_len(), 0);
}

#[test]
fn the_edit_delay_counts_across_the_tick_wrap() {
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    surface.set_top(0, 0, top(1), Tick(u32::MAX - 10));
    surface.age_dirty(Tick(5), 30, &mut works.of(MAIN));
    assert!(surface.take_bumped().is_empty());
    surface.age_dirty(Tick(19), 30, &mut works.of(MAIN));
    assert_eq!(surface.take_bumped().len(), 4);
}

#[test]
fn rows_merge_the_stored_entries_with_this_runs() {
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    surface.set_top(3, 0, top(12), Tick(0));
    surface.set_top(-1, 0, top(7), Tick(0));
    // With a world database, nothing is written before the stored row is read.
    surface.advance_rows(true, None, 1, Tick(0), 30, &mut 32, &mut works.of(MAIN));
    assert!(surface.take_writes(MAIN).is_empty());
    assert!(surface.wants_row_reads());
    // Without one, a row is empty: this run's entries alone, one write per chunk column.
    surface.advance_rows(false, None, 1, Tick(0), 30, &mut 32, &mut works.of(MAIN));
    let writes = surface.take_writes(MAIN);
    assert_eq!(writes.len(), 2);
    let first = writes.iter().find(|w| w.column().x() == 0).unwrap();
    assert_eq!(
        first.entries(),
        &[SurfaceEntry {
            index: 3,
            top: top(12)
        }]
    );
    // Written: nothing more until an entry changes; then the whole row again.
    assert!(surface.take_writes(MAIN).is_empty());
    surface.set_top(5, 1, top(9), Tick(1));
    surface.advance_rows(false, None, 1, Tick(1), 30, &mut 32, &mut works.of(MAIN));
    let writes = surface.take_writes(MAIN);
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].entries().len(), 2);
    assert_eq!(surface.edited_top(5, 1), Some(top(9)));
}

#[test]
fn builds_are_cached_at_their_revision_and_stale_ones_thrown_away() {
    let generator = TileGenerator::from_fn(flat);
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    let key = TileKey::new(1, 2, -3).unwrap();
    assert!(surface.needs_build(key, None, &works.of(MAIN)));
    surface.start_build(
        key,
        1,
        &WorkPlaces::default(),
        &generator,
        None,
        &mut works.of(MAIN),
    );
    assert!(
        !surface.needs_build(key, None, &works.of(MAIN)),
        "being built"
    );
    finish_builds(&mut surface, Tick(0), &mut works);
    assert_eq!(surface.built, 1);
    let TileReady::Ready(0, payload) = surface.lookup(key, None, &mut works.of(MAIN)) else {
        panic!("not cached");
    };
    let tile = SurfaceTile::decode_compressed(payload.as_bytes()).unwrap();
    assert_eq!(tile, flat(key));
    // A build overtaken by an edit is thrown away.
    surface.set_top(130, -190, top(80), Tick(0));
    let edited = TileKey::containing(1, 130, -190).unwrap();
    surface.start_build(
        edited,
        1,
        &WorkPlaces::default(),
        &generator,
        None,
        &mut works.of(MAIN),
    );
    surface.age_dirty(Tick(0), 0, &mut works.of(MAIN));
    finish_builds(&mut surface, Tick(0), &mut works);
    assert_eq!(surface.discarded, 1);
    assert!(matches!(
        surface.lookup(edited, None, &mut works.of(MAIN)),
        TileReady::Pending
    ));
    // Built again, it carries the edit.
    surface.start_build(
        edited,
        1,
        &WorkPlaces::default(),
        &generator,
        None,
        &mut works.of(MAIN),
    );
    finish_builds(&mut surface, Tick(0), &mut works);
    let TileReady::Ready(1, payload) = surface.lookup(edited, None, &mut works.of(MAIN)) else {
        panic!("not cached at revision 1");
    };
    let tile = SurfaceTile::decode_compressed(payload.as_bytes()).unwrap();
    let (ox, oz) = edited.origin();
    let (sx, sz) = (
        usize::try_from((130 - ox) / 2).unwrap(),
        usize::try_from((-190 - oz) / 2).unwrap(),
    );
    assert_eq!(tile.get(sx, sz), top(80));
}

#[test]
fn a_build_that_panics_fails_its_tile_only() {
    let generator = TileGenerator::from_fn(|key| {
        assert!(key.x() != 0, "a generator bug at x 0");
        flat(key)
    });
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    let (bad, good) = (
        TileKey::new(1, 0, 0).unwrap(),
        TileKey::new(1, 1, 0).unwrap(),
    );
    surface.start_build(
        bad,
        1,
        &WorkPlaces::default(),
        &generator,
        None,
        &mut works.of(MAIN),
    );
    surface.start_build(
        good,
        1,
        &WorkPlaces::default(),
        &generator,
        None,
        &mut works.of(MAIN),
    );
    finish_builds(&mut surface, Tick(0), &mut works);
    assert_eq!(surface.build_failures, 1);
    assert!(matches!(
        surface.lookup(bad, None, &mut works.of(MAIN)),
        TileReady::Missing
    ));
    assert!(!surface.needs_build(bad, None, &works.of(MAIN)));
    assert!(matches!(
        surface.lookup(good, None, &mut works.of(MAIN)),
        TileReady::Ready(0, _)
    ));
}

/// Two tiles in three parts on one thread: the second begins once the first is ended, though the
/// thread is given back between two parts.
#[test]
fn a_tile_begun_is_ended_before_the_next_one() {
    let made = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&made);
    let generator = TileGenerator::from_fn(flat).in_parts(move |key, part| {
        seen.lock().unwrap().push(key);
        part < 2
    });
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    for x in 0..2 {
        let key = TileKey::new(1, x, 0).unwrap();
        surface.start_build(
            key,
            1,
            &WorkPlaces::default(),
            &generator,
            None,
            &mut works.of(MAIN),
        );
    }
    finish_builds(&mut surface, Tick(0), &mut works);
    let mut made = made.lock().unwrap().clone();
    assert_eq!(made.len(), 6);
    made.dedup();
    assert_eq!(made.len(), 2, "{made:?}");
    assert_eq!(surface.built, 2);
}

#[test]
fn a_frame_below_the_top_changes_no_surface() {
    let mut world = VoxelWorld::default();
    world.insert_chunk(game_voxel::ChunkPos::new(0, 0, 0), ChunkStorage::default());
    let registry = game_content::test_support::shipped_registry();
    let id = |name: &str| registry.id_of(name).unwrap();
    let (upper, lower) = (id("mossholm_survival:stone"), id("mossholm_survival:dirt"));
    let sky = ServerSky::default();
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    // A block placed on bare ground: the new top.
    world.set_block(BlockPos::new(3, 5, 3), upper);
    surface.cells_changed(&world, &registry, &sky, [BlockPos::new(3, 5, 3)], Tick(0));
    assert_eq!(
        surface.edited_top(3, 3),
        Some(Top {
            height: 5,
            block: upper
        })
    );
    assert_eq!(surface.dirty_len(), 4);
    surface.age_dirty(Tick(0), 0, &mut works.of(MAIN));
    surface.take_bumped();
    // A block placed under it: nothing changes on the surface.
    world.set_block(BlockPos::new(3, 2, 3), lower);
    surface.cells_changed(&world, &registry, &sky, [BlockPos::new(3, 2, 3)], Tick(1));
    assert_eq!(surface.dirty_len(), 0);
    assert_eq!(surface.edited_top(3, 3).map(|top| top.height), Some(5));
    // The top broken: the one under it shows.
    world.set_block(BlockPos::new(3, 5, 3), BlockId::AIR);
    surface.cells_changed(&world, &registry, &sky, [BlockPos::new(3, 5, 3)], Tick(2));
    assert_eq!(
        surface.edited_top(3, 3),
        Some(Top {
            height: 2,
            block: lower
        })
    );
    assert_eq!(surface.dirty_len(), 4);
}

/// Review of L4/L5: once its row is confirmed, a written chunk column leaves memory (a later
/// build reads its row from the database); never before, and never a column whose latest
/// entries are not written yet.
#[test]
fn written_columns_leave_memory_once_the_saves_are_confirmed() {
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    surface.set_top(3, 0, top(12), Tick(0));
    surface.advance_rows(false, None, 1, Tick(0), 30, &mut 32, &mut works.of(MAIN));
    assert_eq!(surface.take_writes(MAIN).len(), 1);
    surface.set_top(40, 0, top(5), Tick(1));
    surface.release_written(MAIN, |_| true);
    assert_eq!(
        surface.edited_top(3, 0),
        Some(top(12)),
        "not confirmed yet: kept"
    );
    surface.release_written(MAIN, |_| false);
    assert_eq!(
        surface.edited_top(3, 0),
        None,
        "written and confirmed: released"
    );
    assert_eq!(
        surface.edited_top(40, 0),
        Some(top(5)),
        "not written yet: kept"
    );
}

/// Tiles are built on the far view's own threads, never on the chunk generation pool: queued
/// there, they made the chunks around the players wait behind them (the `game` binary's
/// integrated tests timed out).
#[test]
fn tiles_are_built_on_the_far_views_own_threads() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let names = Arc::clone(&seen);
    let generator = TileGenerator::from_fn(move |key| {
        let name = std::thread::current().name().map(str::to_owned);
        names.lock().unwrap().push(name);
        flat(key)
    });
    let (mut surface, mut works) = (ServerSurface::default(), FarWorks::default());
    surface.start_build(
        TileKey::new(2, 0, 0).unwrap(),
        2,
        &WorkPlaces::default(),
        &generator,
        None,
        &mut works.of(MAIN),
    );
    finish_builds(&mut surface, Tick(0), &mut works);
    assert_eq!(works.threads(), Some(2));
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert!(
        seen[0]
            .as_deref()
            .is_some_and(|name| name.starts_with(FAR_THREAD_NAME)),
        "{seen:?}"
    );
}

/// The same tile of two realms: each has its own, built from its own land, in one cache and on one pool.
#[test]
fn two_realms_share_the_cache_and_the_threads_not_the_tiles() {
    let other = RealmId::new(3).unwrap();
    let key = TileKey::new(1, 0, 0).unwrap();
    let mut works = FarWorks::default();
    let mut tiles = Vec::new();
    for (realm, height) in [(MAIN, 10), (other, 70)] {
        let generator = TileGenerator::from_fn(move |_| SurfaceTile::from_fn(|_, _| top(height)));
        let mut surface = ServerSurface::default();
        assert!(surface.needs_build(key, None, &works.of(realm)));
        let places = WorkPlaces::default();
        surface.start_build(key, 1, &places, &generator, None, &mut works.of(realm));
        let deadline = Instant::now() + Duration::from_secs(30);
        while surface.builds_len() > 0 {
            assert!(Instant::now() < deadline, "the build never finished");
            surface.collect_builds(64, Tick(0), &mut works.of(realm));
            std::thread::sleep(Duration::from_millis(1));
        }
        tiles.push((realm, surface, height));
    }
    assert_eq!((works.cached_len(), works.threads()), (2, Some(1)));
    for (realm, surface, height) in &tiles {
        let TileReady::Ready(0, payload) = surface.lookup(key, None, &mut works.of(*realm)) else {
            panic!("{realm:?} has no tile");
        };
        let tile = SurfaceTile::decode_compressed(payload.as_bytes()).unwrap();
        assert_eq!(tile.get(0, 0), top(*height));
    }

    // A tile that changed in one is still good in the other.
    let (_, surface, _) = &mut tiles[1];
    surface.set_top(0, 0, top(80), Tick(0));
    surface.age_dirty(Tick(0), 0, &mut works.of(other));
    assert_eq!(works.cached_len(), 1);
    assert_eq!(works.of(MAIN).cached_at(key), Some(0));
    // And its row is one of its realm.
    surface.advance_rows(false, None, 1, Tick(0), 30, &mut 32, &mut works.of(other));
    let writes = surface.take_writes(other);
    assert_eq!(writes.len(), 1);
    assert_eq!(Some(writes[0].column()), ColumnKey::of(other, 0, 0));
}

/// A surface counts its revisions from 0 again when its realm opens again: a tile left from before would pass for one of now.
#[test]
fn the_tiles_of_a_realm_that_closes_are_forgotten() {
    let closes = RealmId::new(3).unwrap();
    let key = TileKey::new(1, 0, 0).unwrap();
    let mut app = App::new();
    let mut works = FarWorks::default();
    for realm in [MAIN, closes] {
        works.of(realm).keep(key, 5, payload(), 8);
    }
    app.insert_resource(works)
        .add_observer(FarWorks::forget_realm);
    crate::realm::open_realm(app.world_mut(), closes);
    assert!(crate::realm::close_realm(app.world_mut(), closes));
    let mut works = app.world_mut().resource_mut::<FarWorks>();
    assert_eq!(works.cached_len(), 1);
    assert_eq!(works.of(MAIN).cached_at(key), Some(5));
    assert_eq!(works.of(closes).cached_at(key), None);
}

/// The row of an edited column waits for the one the database has: its realm closes once it is recorded.
#[test]
fn a_realm_whose_surface_is_not_written_stays_open() {
    let realm = RealmId::new(3).unwrap();
    let mut app = App::new();
    app.add_plugins((crate::schedule::plugin, crate::far::plugin));
    let entity = crate::realm::open_realm(app.world_mut(), realm);
    let world = app.world_mut();
    assert!(!crate::realm::is_kept_open(world, realm));
    let mut surface = world.get_mut::<ServerSurface>(entity).unwrap();
    surface.set_top(3, 0, top(12), Tick(0));
    assert!(crate::realm::is_kept_open(world, realm));
    let mut works = FarWorks::default();
    let mut surface = world.get_mut::<ServerSurface>(entity).unwrap();
    surface.advance_rows(false, None, 1, Tick(0), 30, &mut 32, &mut works.of(realm));
    assert_eq!(surface.take_writes(realm).len(), 1);
    assert!(!crate::realm::is_kept_open(world, realm));
}
