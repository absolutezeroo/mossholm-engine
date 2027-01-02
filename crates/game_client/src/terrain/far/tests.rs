//! Tests of the far view's client side (ADR 0046): the inbox (order,
//! revisions, refused tiles, acknowledgements), the store's mesh results, headless apps that
//! mesh, replace, unload and reset tiles, the drawn mask, the camera's far plane, and the
//! shader's mirror of the mask.

use std::time::{Duration, Instant};

use bevy::camera::primitives::Aabb;
use bevy::camera::visibility::NoAutoAabb;
use bevy::prelude::*;
use bevy::tasks::{AsyncComputeTaskPool, TaskPool};
use game_protocol::{FarToClient, TilePayload, WireTileKey};
use game_sim::Blocks;
use game_voxel::{
    BlockId, BlockRegistry, ChunkPos, SurfaceTile, Top,
    appearance::BlockAppearances,
    far::{TileKey, Under},
};

use super::camera::far_plane;
use super::inbox::{FarInbox, TileError, ack_counts, decode_tile};
use super::mask::{DrawnMask, FRAGMENT_INSET, HEADER_WORDS, fragment_column};
use super::meshing::{build_tile_meshes, tiles_at_once};
use super::tiles::{FarTiles, Finished};
use super::{FarTileSlice, FarViewSettings};
use crate::app_state::AppState;
use crate::coords::tile_slice_origin;
use crate::session::land::ShownRealm;
use crate::terrain::chunks::{Bucket, ChunkEntities, MeshSize};
use crate::terrain::far::GrantedFarView;

/// A block of the shipped registry (any but air: drawn).
const DRAWN: BlockId = BlockId(1);
/// A block no registry of the shipped content holds.
const UNKNOWN: BlockId = BlockId(u16::MAX);

fn registry() -> BlockRegistry {
    let registry = crate::content::load_shipped_registry().expect("shipped content loads");
    assert!(registry.contains(DRAWN) && !registry.contains(UNKNOWN));
    registry
}

fn key(x: i32, z: i32) -> TileKey {
    TileKey::new(1, x, z).expect("a tile in the world")
}

/// A tile whose every sample is `block` at `height`.
fn flat(height: i16, block: BlockId) -> SurfaceTile {
    SurfaceTile::from_fn(|_, _| Top { height, block })
}

fn tile_message(key: TileKey, revision: u32, tile: &SurfaceTile) -> FarToClient {
    FarToClient::Tile {
        key: WireTileKey::from(key),
        revision,
        payload: TilePayload::try_from(tile.encode_compressed().unwrap()).expect("a tile fits"),
    }
}

fn unload(key: TileKey) -> FarToClient {
    FarToClient::TileUnload {
        key: WireTileKey::from(key),
    }
}

fn link() -> Entity {
    World::new().spawn_empty().id()
}

const NO_LIMIT: Duration = Duration::from_secs(60);

/// The messages apply in their order: a tile unloaded then sent again is held at its new
/// revision, and the far view granted is the last one.
#[test]
fn the_inbox_applies_tiles_in_order() {
    let registry = registry();
    let link = link();
    let (a, b) = (key(0, 0), key(1, -1));
    let mut inbox = FarInbox::default();
    let mut tiles = FarTiles::default();
    inbox.push(link, FarToClient::FarView { chunks: 32 });
    inbox.push(link, tile_message(a, 1, &flat(10, DRAWN)));
    inbox.push(link, unload(a));
    inbox.push(link, tile_message(b, 7, &flat(20, DRAWN)));
    inbox.push(link, tile_message(a, 2, &flat(30, DRAWN)));
    inbox.push(link, FarToClient::FarView { chunks: 64 });
    let applied = inbox.apply(&mut tiles, &mut ShownRealm::default(), &registry, NO_LIMIT);
    assert_eq!(applied.applied, 6);
    assert_eq!(applied.acks, [(link, 3)], "three tiles applied");
    assert_eq!(applied.granted, Some(64));
    assert!(applied.despawn.is_empty(), "nothing was meshed yet");
    assert_eq!(tiles.len(), 2);
    assert_eq!(tiles.revision(a), Some(2));
    assert_eq!(tiles.tile(a), Some(&flat(30, DRAWN)));
    assert_eq!(tiles.revision(b), Some(7));
    assert!(inbox.is_empty());

    // An unload of a tile not held is nothing.
    inbox.push(link, unload(key(5, 5)));
    inbox.push(link, unload(a));
    let applied = inbox.apply(&mut tiles, &mut ShownRealm::default(), &registry, NO_LIMIT);
    assert!(applied.acks.is_empty(), "unloads are not acknowledged");
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles.revision(a), None);
}

/// The player is in another realm (ADR 0109): what still comes of the one left is nothing, and no answer is owed for it.
#[test]
fn the_tiles_of_a_land_left_are_passed_over() {
    let registry = registry();
    let link = link();
    let mut world = World::new();
    crate::session::land::enter(&mut world, crate::session::land::tests::told(3));
    let mut shown = world.resource_mut::<ShownRealm>();
    let (a, b) = (key(0, 0), key(1, -1));
    let mut inbox = FarInbox::default();
    let mut tiles = FarTiles::default();
    inbox.push(link, tile_message(a, 1, &flat(10, DRAWN)));
    inbox.push(link, FarToClient::EnterRealm { epoch: 2 });
    inbox.push(link, tile_message(a, 2, &flat(10, DRAWN)));
    // It is of the link, whatever the land.
    inbox.push(link, FarToClient::FarView { chunks: 32 });
    inbox.push(link, FarToClient::EnterRealm { epoch: 3 });
    inbox.push(link, tile_message(b, 1, &flat(20, DRAWN)));
    let applied = inbox.apply(&mut tiles, &mut shown, &registry, NO_LIMIT);
    assert_eq!(applied.acks, [(link, 1)]);
    assert_eq!(applied.granted, Some(32));
    assert_eq!((tiles.revision(a), tiles.revision(b)), (None, Some(1)));
}

/// A new revision replaces the tile held; the same revision again is the same tile.
#[test]
fn a_new_revision_replaces_the_tile() {
    let registry = registry();
    let link = link();
    let a = key(-3, 4);
    let mut inbox = FarInbox::default();
    let mut tiles = FarTiles::default();
    inbox.push(link, tile_message(a, 1, &flat(10, DRAWN)));
    inbox.push(link, tile_message(a, 2, &flat(12, DRAWN)));
    let applied = inbox.apply(&mut tiles, &mut ShownRealm::default(), &registry, NO_LIMIT);
    assert_eq!(applied.acks, [(link, 2)]);
    assert_eq!(tiles.revision(a), Some(2));
    assert_eq!(tiles.tile(a), Some(&flat(12, DRAWN)));
    tiles.receive(a, 2, flat(99, DRAWN));
    assert_eq!(tiles.tile(a), Some(&flat(12, DRAWN)), "the same revision");
}

/// A payload that does not decode and a tile naming a block outside the registry are dropped
/// and counted, never stored, and still acknowledged; a valid tile beside them is kept.
#[test]
fn a_bad_payload_and_an_unknown_block_are_dropped_and_acknowledged() {
    let registry = registry();
    let link = link();
    let (a, b, c) = (key(0, 0), key(1, 0), key(2, 0));
    assert!(matches!(
        decode_tile(&[1, 2, 3], &registry),
        Err(TileError::Decode(_))
    ));
    assert_eq!(
        decode_tile(&flat(10, UNKNOWN).encode_compressed().unwrap(), &registry),
        Err(TileError::UnknownBlock(UNKNOWN))
    );
    let top = Top {
        height: 10,
        block: DRAWN,
    };
    let under = SurfaceTile::from_samples(|_, _| (top, Under::seen_through(UNKNOWN)));
    assert_eq!(
        decode_tile(&under.encode_compressed().unwrap(), &registry),
        Err(TileError::UnknownBlock(UNKNOWN)),
        "under a sample too"
    );
    let mut inbox = FarInbox::default();
    let mut tiles = FarTiles::default();
    inbox.push(
        link,
        FarToClient::Tile {
            key: WireTileKey::from(a),
            revision: 1,
            payload: TilePayload::try_from(vec![1, 2, 3]).expect("short"),
        },
    );
    inbox.push(link, tile_message(b, 1, &flat(10, UNKNOWN)));
    inbox.push(link, tile_message(c, 1, &flat(10, DRAWN)));
    let applied = inbox.apply(&mut tiles, &mut ShownRealm::default(), &registry, NO_LIMIT);
    assert_eq!(applied.acks, [(link, 3)]);
    assert_eq!(applied.dropped, 2);
    assert_eq!(tiles.dropped(), 2);
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles.revision(c), Some(1));

    // A bad update keeps the tile held.
    inbox.push(link, tile_message(c, 2, &flat(10, UNKNOWN)));
    inbox.apply(&mut tiles, &mut ShownRealm::default(), &registry, NO_LIMIT);
    assert_eq!(tiles.revision(c), Some(1));
}

/// With no time to spend, one message a frame: across the frames, every tile of every link
/// is acknowledged exactly once, by its own link.
#[test]
fn each_applied_tile_is_acknowledged_once() {
    let registry = registry();
    let mut world = World::new();
    let (first, second) = (world.spawn_empty().id(), world.spawn_empty().id());
    let mut inbox = FarInbox::default();
    let mut tiles = FarTiles::default();
    for x in 0..5 {
        inbox.push(first, tile_message(key(x, 0), 1, &flat(10, DRAWN)));
    }
    inbox.push(first, unload(key(0, 0)));
    inbox.push(second, tile_message(key(0, 1), 1, &flat(10, UNKNOWN)));
    inbox.push(second, tile_message(key(0, 2), 1, &flat(10, DRAWN)));
    let (mut acked, mut frames) = ([0_usize; 2], 0);
    while !inbox.is_empty() {
        let applied = inbox.apply(
            &mut tiles,
            &mut ShownRealm::default(),
            &registry,
            Duration::ZERO,
        );
        assert_eq!(applied.applied, 1, "at least one, no more without time");
        for (link, count) in applied.acks {
            acked[usize::from(link == second)] += count;
        }
        frames += 1;
    }
    assert_eq!(frames, 8);
    assert_eq!(acked, [5, 2]);
    assert_eq!(
        inbox.apply(&mut tiles, &mut ShownRealm::default(), &registry, NO_LIMIT),
        Default::default(),
        "an empty inbox acknowledges nothing"
    );
}

#[test]
fn ack_counts_cover_the_count_once() {
    assert_eq!(ack_counts(0).count(), 0);
    assert_eq!(ack_counts(9).collect::<Vec<_>>(), [9]);
    let big: Vec<_> = ack_counts(usize::from(u16::MAX) + 4).collect();
    assert_eq!(big, [u16::MAX, 4]);
}

/// A mesh built from a revision the store no longer holds is never shown, and replacing a
/// tile drops the task meshing the old one.
#[test]
fn a_mesh_of_an_older_revision_is_discarded() {
    let looks = BlockAppearances::new(Vec::new());
    let a = key(2, 2);
    let mut tiles = FarTiles::default();
    tiles.receive(a, 1, flat(10, DRAWN));
    let (meshing, revision, tile) = tiles.next_to_mesh().expect("queued");
    assert_eq!((meshing, revision), (a, 1));
    assert!(tiles.next_to_mesh().is_none(), "queued once");
    tiles.finish(Finished {
        key: a,
        revision: 1,
        meshes: build_tile_meshes(&tile, a, &looks),
    });
    tiles.receive(a, 2, flat(12, DRAWN));
    assert!(
        tiles.take_finished().is_none(),
        "revision 1's mesh is dropped"
    );
    let (_, revision, tile) = tiles.next_to_mesh().expect("queued again");
    assert_eq!((revision, &*tile), (2, &flat(12, DRAWN)));

    let pool = AsyncComputeTaskPool::get_or_init(TaskPool::new);
    tiles.start(a, 2, pool.spawn(async { Vec::new() }));
    assert_eq!(tiles.in_flight(), 1);
    tiles.receive(a, 3, flat(14, DRAWN));
    assert_eq!(tiles.in_flight(), 0, "the task of revision 2 is dropped");

    // An unloaded tile's result is dropped too.
    tiles.finish(Finished {
        key: a,
        revision: 3,
        meshes: Vec::new(),
    });
    assert!(tiles.unload(a).is_empty());
    assert!(tiles.take_finished().is_none());
}

/// A tile's meshes are in the terrain's packed vertex, positions within a chunk's range in
/// samples, with their bounds.
#[test]
fn tile_meshes_use_the_terrain_vertex() {
    use crate::terrain::vertex::TERRAIN_VERTEX;

    let looks = BlockAppearances::new(Vec::new());
    let a = key(0, 0);
    let meshes = build_tile_meshes(&flat(10, DRAWN), a, &looks);
    let mut slices: Vec<i32> = meshes.iter().map(|(slice, _)| *slice).collect();
    slices.sort_unstable();
    assert_eq!(
        slices,
        [-1, 0],
        "its ground, and what its border goes down to"
    );
    for (slice, mesh) in &meshes {
        assert_eq!(mesh.get_vertex_size(), 12, "slice {slice}");
        assert!(mesh.attribute(TERRAIN_VERTEX).is_some(), "slice {slice}");
        let bounds = mesh.final_aabb.expect("bounds in local units");
        assert!(
            bounds.min.min_element() >= 0.0 && bounds.max.max_element() <= 32.0,
            "slice {slice}"
        );
        assert_eq!((bounds.min.x, bounds.max.x), (0.0, 32.0), "slice {slice}");
    }
    assert_eq!(
        build_tile_meshes(&flat(10, BlockId::AIR), a, &looks).len(),
        0,
        "a tile of air has no face"
    );
}

/// A headless app with the far view's core and the session's state, in a session.
fn far_app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<Assets<Mesh>>()
        .insert_resource(Blocks(registry()))
        .add_plugins((
            crate::app_state::plugin,
            crate::terrain::chunks::plugin,
            crate::net::far_view::plugin,
            super::plugin,
        ));
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app
}

fn push(app: &mut App, link: Entity, message: FarToClient) {
    app.world_mut()
        .resource_mut::<FarInbox>()
        .push(link, message);
}

/// Runs frames until `done` holds (mesh tasks run on the task pool's threads).
fn update_until(app: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let start = Instant::now();
    while !done(app) {
        assert!(start.elapsed() < Duration::from_secs(10), "never: {what}");
        app.update();
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn slices(app: &App, key: TileKey) -> Vec<(i32, Entity)> {
    app.world().resource::<FarTiles>().slice_entities(key)
}

/// A tile arrives, is meshed and shown as scaled slices; a new revision replaces each slice's
/// mesh in place (the same entity); an unload despawns them.
#[test]
fn tiles_are_meshed_replaced_in_place_and_unloaded() {
    let mut app = far_app();
    let link = app.world_mut().spawn_empty().id();
    let a = key(-1, 3);
    push(&mut app, link, tile_message(a, 1, &flat(10, DRAWN)));
    update_until(&mut app, "the tile is shown", |app| {
        !slices(app, a).is_empty()
    });
    let shown = slices(&app, a);
    // The highest, that of its ground: the lowest holds only its border, the same whatever the ground.
    let (slice, entity) = shown[shown.len() - 1];
    let transform = *app
        .world()
        .get::<Transform>(entity)
        .expect("a slice entity");
    assert_eq!(transform.translation, tile_slice_origin(a, slice));
    assert_eq!(transform.scale, Vec3::splat(2.0), "two blocks per sample");
    assert_eq!(
        app.world().get::<FarTileSlice>(entity),
        Some(&FarTileSlice { key: a, slice })
    );
    let far = app.world().resource::<FarTiles>();
    // Its ground, and the slice under it its border goes down to.
    assert_eq!((far.len(), far.meshed(), far.entities()), (1, 1, 2));
    let first_vertices = far.totals().vertices;
    let bounds = |app: &App| {
        assert!(app.world().get::<NoAutoAabb>(entity).is_some());
        *app.world()
            .get::<Aabb>(entity)
            .expect("given with the mesh")
    };
    let flat_bounds = bounds(&app);
    assert!(first_vertices > 0);

    // A bumpier revision: the same entity, another mesh.
    let bumpy = SurfaceTile::from_fn(|x, z| Top {
        height: 10 + ((x + z) % 3) as i16,
        block: DRAWN,
    });
    push(&mut app, link, tile_message(a, 2, &bumpy));
    update_until(&mut app, "the new mesh is shown", |app| {
        app.world().resource::<FarTiles>().totals().vertices != first_vertices
    });
    assert_eq!(slices(&app, a), shown, "replaced in place");
    assert_ne!(bounds(&app), flat_bounds, "the new mesh's");
    assert_eq!(app.world().resource::<FarTiles>().meshed(), 1);

    push(&mut app, link, unload(a));
    app.update();
    assert!(app.world().get_entity(entity).is_err(), "despawned");
    let far = app.world().resource::<FarTiles>();
    assert_eq!(
        (far.len(), far.meshed(), far.entities(), far.totals()),
        (0, 0, 0, MeshSize::default())
    );
}

/// Leaving the session drops the tiles, their entities, the messages waiting and the far view
/// granted.
#[test]
fn a_session_reset_clears_the_far_view() {
    let mut app = far_app();
    let link = app.world_mut().spawn_empty().id();
    let a = key(0, 0);
    push(&mut app, link, FarToClient::FarView { chunks: 64 });
    push(&mut app, link, tile_message(a, 1, &flat(10, DRAWN)));
    update_until(&mut app, "the tile is shown", |app| {
        !slices(app, a).is_empty()
    });
    let entity = slices(&app, a)[0].1;
    assert_eq!(app.world().resource::<GrantedFarView>().0, Some(64));
    // One message a frame: the rest waits in the inbox.
    app.world_mut()
        .resource_mut::<FarViewSettings>()
        .inbox_budget_ms = 0.0;
    push(&mut app, link, tile_message(key(1, 0), 1, &flat(10, DRAWN)));
    push(&mut app, link, tile_message(key(2, 0), 1, &flat(10, DRAWN)));
    app.update();
    assert!(!app.world().resource::<FarInbox>().is_empty());

    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Title);
    app.update();
    assert!(app.world().get_entity(entity).is_err(), "despawned");
    let far = app.world().resource::<FarTiles>();
    assert_eq!((far.len(), far.entities(), far.in_flight()), (0, 0, 0));
    assert!(app.world().resource::<FarInbox>().is_empty());
    assert_eq!(app.world().resource::<GrantedFarView>().0, None);
    let mut query = app.world_mut().query::<&FarTileSlice>();
    assert_eq!(query.iter(app.world()).count(), 0);
}

fn chunk_entity(world: &mut World, entities: &mut ChunkEntities, pos: ChunkPos) {
    let entity = world.spawn_empty().id();
    entities.insert(
        (pos, Bucket::Opaque),
        entity,
        Handle::default(),
        MeshSize::default(),
    );
}

/// The mask's bits are the columns holding chunk entities within its square around the
/// camera's column; nothing without a camera.
#[test]
fn the_drawn_mask_follows_the_chunk_columns() {
    let mut world = World::new();
    let mut entities = ChunkEntities::default();
    chunk_entity(&mut world, &mut entities, ChunkPos::new(3, 1, -2));
    chunk_entity(&mut world, &mut entities, ChunkPos::new(3, -4, -2));
    let mut mask = DrawnMask::new(4);
    assert!(!mask.is_drawn(3, -2), "no camera yet");
    assert!(mask.follow(Some((0, 0)), &entities));
    assert!(mask.is_drawn(3, -2));
    assert!(!mask.is_drawn(2, -2) && !mask.is_drawn(3, -1));
    let revision = mask.revision();
    assert!(!mask.follow(Some((0, 0)), &entities), "nothing changed");
    assert_eq!(mask.revision(), revision);

    // One chunk of the column leaves: still drawn. The other: not any more.
    let _ = entities.remove((ChunkPos::new(3, 1, -2), Bucket::Opaque));
    assert!(
        !mask.follow(Some((0, 0)), &entities),
        "the column still holds one"
    );
    let _ = entities.remove((ChunkPos::new(3, -4, -2), Bucket::Opaque));
    assert!(mask.follow(Some((0, 0)), &entities));
    assert!(!mask.is_drawn(3, -2));

    // Outside the square around the camera's column: never masked.
    chunk_entity(&mut world, &mut entities, ChunkPos::new(3, 0, -2));
    mask.follow(Some((10, 0)), &entities);
    assert!(!mask.is_drawn(3, -2), "beyond the radius");
    assert!(mask.follow(Some((7, 0)), &entities));
    assert!(mask.is_drawn(3, -2), "at the radius");
    assert!(mask.follow(None, &entities));
    assert!(!mask.is_drawn(3, -2), "no camera, no mask");
}

/// In an app: the active camera's column centres the mask, which follows chunk entities as
/// they come and go, and a session's end clears it.
#[test]
fn the_drawn_mask_follows_the_camera_and_the_session() {
    let mut app = far_app();
    app.world_mut()
        .spawn((Camera3d::default(), Transform::from_xyz(40.0, 70.0, -10.0)));
    let entity = app.world_mut().spawn_empty().id();
    app.world_mut().resource_mut::<ChunkEntities>().insert(
        (ChunkPos::new(1, 2, -1), Bucket::Opaque),
        entity,
        Handle::default(),
        MeshSize::default(),
    );
    app.update();
    assert!(app.world().resource::<DrawnMask>().is_drawn(1, -1));
    let _ = app
        .world_mut()
        .resource_mut::<ChunkEntities>()
        .remove((ChunkPos::new(1, 2, -1), Bucket::Opaque));
    app.update();
    assert!(!app.world().resource::<DrawnMask>().is_drawn(1, -1));

    app.world_mut().resource_mut::<ChunkEntities>().insert(
        (ChunkPos::new(1, 2, -1), Bucket::Opaque),
        entity,
        Handle::default(),
        MeshSize::default(),
    );
    app.update();
    assert!(app.world().resource::<DrawnMask>().is_drawn(1, -1));
    let revision = app.world().resource::<DrawnMask>().revision();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Title);
    app.update();
    let mask = app.world().resource::<DrawnMask>();
    assert_ne!(mask.revision(), revision, "a new buffer content");
    assert!(!mask.is_drawn(1, -1), "cleared with the session");
}

/// The buffer: the first column, the side (0 without a mask), an unused word, the bits.
#[test]
fn the_drawn_mask_buffer_layout() {
    let mut world = World::new();
    let mut entities = ChunkEntities::default();
    chunk_entity(&mut world, &mut entities, ChunkPos::new(-1, 0, 2));
    let mut mask = DrawnMask::new(1);
    assert_eq!(DrawnMask::buffer_len(1), HEADER_WORDS + 1, "9 bits");
    assert_eq!(
        DrawnMask::buffer_len(36),
        HEADER_WORDS + (73 * 73_usize).div_ceil(32)
    );
    mask.follow(Some((0, 2)), &entities);
    let mut out = vec![7; DrawnMask::buffer_len(1)];
    assert!(mask.write_words(&mut out));
    // First column (-1, 1): column (-1, 2) is (dx 0, dz 1), bit 0 + 3 × 1.
    assert_eq!(out, [(-1_i32).cast_unsigned(), 1, 3, 0, 1 << 3]);
    assert!(!mask.write_words(&mut [0; 3]), "a buffer of another size");
    mask.clear();
    assert!(mask.write_words(&mut out));
    assert_eq!(out, [0; 5]);
}

/// A side face on a chunk column's border belongs to the column its sample stands in; a top
/// face to the column under it.
#[test]
fn a_far_fragment_belongs_to_its_samples_column() {
    let on_border = Vec3::new(32.0, 70.0, 5.0);
    assert_eq!(fragment_column(on_border, Vec3::X), (0, 0), "facing east");
    assert_eq!(
        fragment_column(on_border, Vec3::NEG_X),
        (1, 0),
        "facing west"
    );
    assert_eq!(
        fragment_column(Vec3::new(31.5, 70.0, -0.5), Vec3::Y),
        (0, -1)
    );
    // Within the world's rounding at its edge (1/256 block): the same column.
    let edge = Vec3::new(32_767.0, 0.0, -32_768.0 + 1.0 / 256.0);
    assert_eq!(fragment_column(edge, Vec3::Y), (1023, -1024));
}

/// The shader reads the mask as the Rust side writes it.
#[test]
fn the_shader_mirrors_the_drawn_mask() {
    const SOURCE: &str = include_str!("../terrain.wesl");
    let source = SOURCE.replace("\r\n", "\n");
    assert_eq!(
        crate::shading::shader_struct_fields(&source, "DrawnMask"),
        [
            "origin_x: i32,",
            "origin_z: i32,",
            "side: u32,",
            "unused: u32,",
            "bits: array<u32>,",
        ]
    );
    assert_eq!(HEADER_WORDS, 4, "four words before the bits");
    for part in [
        format!(
            "@binding({})\nvar<storage, read> drawn_mask: DrawnMask;",
            super::mask::DRAWN_MASK_BINDING
        ),
        format!("const CHUNK_SIZE: f32 = {}.0;", game_voxel::CHUNK_SIZE),
        format!("const FAR_FRAGMENT_INSET: f32 = {FRAGMENT_INSET};"),
        "let inside = world - normal * FAR_FRAGMENT_INSET;".to_owned(),
        "let index = u32(d.x + side * d.y);".to_owned(),
        "return (drawn_mask.bits[index >> 5u] & (1u << (index & 31u))) != 0u;".to_owned(),
    ] {
        assert!(source.contains(&part), "terrain.wesl lost `{part}`");
    }
}

/// The far plane reaches past the farthest tile the server can send; without a far view it
/// is Bevy's default.
#[test]
fn the_far_plane_follows_the_far_view() {
    let default = PerspectiveProjection::default().far;
    assert_eq!(far_plane(None), default);
    assert_eq!(far_plane(Some(0)), default);
    assert!(far_plane(Some(1)) >= default);
    let far = far_plane(Some(128));
    let corner = (128.0 * 32.0 + 512.0) * std::f32::consts::SQRT_2;
    assert!(far > corner, "{far} <= {corner}");
    assert!(far_plane(Some(64)) < far);

    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(super::camera::plugin);
    let camera = app.world_mut().spawn(Camera3d::default()).id();
    let plane = |app: &App| match app.world().get::<Projection>(camera) {
        Some(Projection::Perspective(perspective)) => perspective.far,
        _ => panic!("a perspective camera"),
    };
    app.update();
    assert_eq!(plane(&app), default, "no far view");
    app.insert_resource(GrantedFarView(Some(128)));
    app.update();
    assert_eq!(plane(&app), far);
    app.insert_resource(GrantedFarView(Some(0)));
    app.update();
    assert_eq!(plane(&app), default, "the far view turned off");
}

/// While chunks wait for their mesh, tiles are meshed one at a time, never none.
#[test]
fn tiles_let_the_chunks_go_first() {
    let settings = |max_tile_meshes_in_flight| FarViewSettings {
        max_tile_meshes_in_flight,
        ..FarViewSettings::default()
    };
    assert_eq!(tiles_at_once(&settings(4), false), 4);
    assert_eq!(tiles_at_once(&settings(4), true), 1);
    assert_eq!(tiles_at_once(&settings(0), false), 1);
    assert_eq!(tiles_at_once(&settings(0), true), 1);
}

#[test]
fn the_settings_stay_in_range() {
    let settings = FarViewSettings {
        drawn_mask_radius: 0,
        ..FarViewSettings::default()
    };
    assert_eq!(settings.mask_radius(), 1);
    let settings = FarViewSettings {
        drawn_mask_radius: 1_000,
        ..FarViewSettings::default()
    };
    assert_eq!(
        settings.mask_radius(),
        FarViewSettings::MAX_DRAWN_MASK_RADIUS
    );
    assert!(
        FarViewSettings::default().mask_radius() >= 34,
        "the largest view distance and the two chunks kept beyond it"
    );
}

/// Review of L6: a server ignoring the ack window cannot grow the client without end. Past
/// `max_inbox` waiting messages a received one is dropped, past `max_tiles_held` tiles a new
/// key is; both counted, and every dropped tile is still acknowledged (the server's window
/// never leaks), while a held key keeps taking new revisions.
#[test]
fn a_flood_of_tiles_stays_bounded_and_acknowledged() {
    let registry = registry();
    let link = link();
    let mut inbox = FarInbox::default();
    inbox.set_limits(&FarViewSettings {
        max_inbox: 16,
        max_tiles_held: 4,
        ..FarViewSettings::default()
    });
    let mut tiles = FarTiles::default();
    for x in 0..20 {
        inbox.push(link, tile_message(key(x, 0), 1, &flat(10, DRAWN)));
    }
    assert_eq!(inbox.overflowed, 4, "the queue holds 16");
    let applied = inbox.apply(&mut tiles, &mut ShownRealm::default(), &registry, NO_LIMIT);
    assert_eq!(tiles.len(), 4, "four tiles held at most");
    assert_eq!(applied.dropped, 12);
    assert_eq!(applied.acks, [(link, 20)], "every tile acknowledged once");
    // A held key still takes its new revision past the bound.
    inbox.push(link, tile_message(key(0, 0), 2, &flat(12, DRAWN)));
    let applied = inbox.apply(&mut tiles, &mut ShownRealm::default(), &registry, NO_LIMIT);
    assert_eq!(applied.dropped, 0);
    assert_eq!(tiles.revision(key(0, 0)), Some(2));
    assert!(inbox.is_empty());
}
