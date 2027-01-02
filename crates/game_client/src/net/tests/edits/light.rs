//! Light that follows an edit, a refusal, and the server's sky.

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use game_protocol::Edit;
use game_server::{ChunkMessages, MainState as _, RealmBlocks, SkyFacts, chunk_data};
use game_voxel::{BlockId, BlockPos, ChunkPos, ChunkStorage, Face};

use super::{FAR, Game, NEAR};

/// ADR 0042: a lamp placed by one client lights the cells around it on every
/// client, the predicting one's and the other's (from the server's change) alike; broken,
/// its light goes everywhere.
#[test]
fn a_lamps_light_follows_it_on_every_client() {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_lamp.ron",
        "(color: (1, 1, 1), components: [light(level: 15, color: (255, 0, 0))])",
    ));
    files.sort();
    let registry = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let lamp = registry.id_of("mossholm_survival:test_lamp").unwrap();
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let above = Face::PosY.neighbor(cell);
    let light = |game: &Game, i: usize| {
        game.clients[i]
            .0
            .world()
            .resource::<crate::terrain::light::TerrainLight>()
            .light(above)
            // The block channels: the sky's is the stack's own (ADR 0042).
            .map(|light| [light[0], light[1], light[2]])
    };
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: lamp,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(lamp)
    });
    // The opaque lamp sends its own light out of every face: 14 red one cell above.
    for i in 0..2 {
        assert_eq!(light(&game, i), Some([14, 0, 0]), "client {i}");
    }
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, Edit::Break { block: cell });
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(BlockId::AIR)
    });
    for i in 0..2 {
        assert_eq!(light(&game, i), Some([0; 3]), "client {i}");
    }
}

/// Review of L4b-2: a lamp the server refuses (placed out of reach) lights the predicting
/// client's cells while predicted, and its light goes with the rollback.
#[test]
fn a_refused_lamps_light_goes_with_its_rollback() {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_lamp.ron",
        "(color: (1, 1, 1), components: [light(level: 15, color: (0, 0, 255))])",
    ));
    files.sort();
    let registry = game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry;
    let lamp = registry.id_of("mossholm_survival:test_lamp").unwrap();
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(FAR);
    let above = Face::PosY.neighbor(cell);
    let light = |game: &Game| {
        game.clients[0]
            .0
            .world()
            .resource::<crate::terrain::light::TerrainLight>()
            .light(above)
            // The block channels: the sky's is the stack's own (ADR 0042).
            .map(|light| [light[0], light[1], light[2]])
    };
    game.edit(
        0,
        Edit::Place {
            against: FAR,
            face: Face::PosY,
            block: lamp,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    assert_eq!(
        Game::block(&game.clients[0].0, cell),
        Some(lamp),
        "predicted"
    );
    // ADR 0042 amendment of 2026-12-21: the block shows at once, its light comes from the
    // light thread (inline in tests) when the frame applies the light's results.
    assert_eq!(light(&game), Some([0; 3]), "the light not yet published");
    game.clients[0]
        .0
        .world_mut()
        .run_system_once(crate::terrain::light::apply_light_results)
        .unwrap();
    assert_eq!(light(&game), Some([0, 0, 14]), "lit while predicted");
    game.step_until(|game| game.pending(0) == 0);
    assert_eq!(
        Game::block(&game.clients[0].0, cell),
        Some(BlockId::AIR),
        "rolled back"
    );
    assert_eq!(light(&game), Some([0; 3]), "its light went with it");
}

/// ADR 0042, end to end: a roof the clients do not hold (two layers above their
/// stack) closes the sky of every chunk below it on the server, which sends each holder a
/// `SkyChanged`; the clients' light under it goes dark, and comes back when it goes.
#[test]
fn a_roof_above_the_held_chunks_darkens_them_through_the_servers_sky() {
    let registry = game_content::test_support::shipped_registry();
    let stone = registry.id_of("mossholm_survival:stone").unwrap();
    let mut game = Game::with_registry(registry);
    // In the stack top the clients hold (layer 1), in the middle of the roofed columns.
    let cell = BlockPos::new(5, 40, 5);
    let sky = |game: &Game, i: usize| {
        game.clients[i]
            .0
            .world()
            .resource::<crate::terrain::light::TerrainLight>()
            .light(cell)
            .map(|light| light[3])
    };
    game.step_until(|game| (0..2).all(|i| sky(game, i).is_some()));
    for i in 0..2 {
        assert_eq!(sky(&game, i), Some(15), "client {i}: under the open sky");
    }
    let roofs: Vec<ChunkPos> = (-1..=1)
        .flat_map(|x| (-1..=1).map(move |z| ChunkPos::new(x, 2, z)))
        .collect();
    let set_roof = |game: &mut Game, block: BlockId| {
        let world = game.server.world_mut();
        world.resource_scope(|world, mut sky: Mut<'_, game_server::ServerSky>| {
            for &pos in &roofs {
                let chunk = ChunkStorage::Uniform(block);
                let message = chunk_data(pos, &chunk).unwrap();
                world.resource_mut::<ChunkMessages>().0.insert(pos, message);
                let mut blocks = world.main_state_mut::<RealmBlocks>().unwrap();
                blocks.insert_chunk(pos, chunk);
                let blockers = if block == BlockId::AIR {
                    game_voxel::chunk::ColumnMask::EMPTY
                } else {
                    game_voxel::chunk::ColumnMask::FULL
                };
                let mut messages = world.resource_mut::<ChunkMessages>();
                sky.integrate(pos, blockers, SkyFacts::default(), &mut messages);
            }
        });
    };
    set_roof(&mut game, stone);
    game.step_until(|game| (0..2).all(|i| sky(game, i) == Some(0)));
    set_roof(&mut game, BlockId::AIR);
    game.step_until(|game| (0..2).all(|i| sky(game, i) == Some(15)));
}

/// ADR 0042: a player's edit that opens a column (the floor's only blocker there)
/// opens it in the mask of the loaded chunk below, in the server's cached message.
#[test]
fn breaking_a_columns_only_blocker_opens_it_below_on_the_server() {
    let mut game = Game::new();
    let below = ChunkPos::new(0, -1, 0);
    let cached = |game: &Game| match game
        .server
        .world()
        .resource::<ChunkMessages>()
        .0
        .get(&below)
    {
        Some(game_protocol::WorldToClient::ChunkData { sky, .. }) => *sky,
        other => panic!("no chunk data: {other:?}"),
    };
    assert_eq!(cached(&game), game_protocol::SkyMask::Closed);
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, NEAR) == Some(BlockId::AIR)
    });
    let mut open = game_voxel::chunk::ColumnMask::EMPTY;
    open.insert(2, 0);
    assert_eq!(cached(&game), game_protocol::SkyMask::of(open));
}
