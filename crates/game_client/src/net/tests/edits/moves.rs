//! Blocks and fluids the server moves: falls, pushes, felled structures, a flow.

use std::collections::BTreeSet;

use bevy::prelude::*;
use game_protocol::Edit;
use game_server::edit::CollapseRules;
use game_server::streaming::{Interest, StreamingLimits};
use game_server::{ChunkMessages, chunk_data};
use game_sim::VoxelWorld;
use game_voxel::{BlockId, BlockPos, Cell, ChunkPos, Face};

use super::game::SPAWN_AREA;
use super::{Game, NEAR, flat_world};
use crate::net::world_sync::ChunkRevisions;
use crate::settings::ViewDistance;
use crate::terrain::fall::StructureFell;

/// ADR 0045, step K12: blocks that lose what is under them, and one placed in the air, come down
/// on every client as on the server, at the same revisions; a client that draws has them come
/// down (step K13), one that does not keeps nothing of it.
#[test]
fn blocks_come_down_for_everyone() {
    use crate::terrain::chunks::ChunkMaterial;
    use crate::terrain::fall::columns::{Drops, Way};

    let packs = game_content::test_support::shipped();
    let registry = packs.registry;
    let sand = registry.id_of("mossholm_survival:sand").unwrap();
    let (prop, wall) = (BlockPos::new(1, 1, 3), BlockPos::new(3, 3, 1));
    let chunk = prop.chunk();
    let mut game = Game::start_with_registry(
        registry.clone(),
        |stone| {
            let mut world = flat_world(stone, SPAWN_AREA, SPAWN_AREA);
            world.voxels.set_block(prop, stone);
            for y in 2..5 {
                world.voxels.set_block(BlockPos { y, ..prop }, sand);
            }
            for y in 1..4 {
                world.voxels.set_block(BlockPos { y, ..wall }, stone);
            }
            let saved = chunk_data(chunk, world.voxels.chunk(chunk).unwrap()).unwrap();
            world.messages.0.insert(chunk, saved);
            world
        },
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    game_server::insert_content_rules(
        &mut game.server,
        CollapseRules::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        game_server::edit::FallRules::new(&packs.falls, &registry).into(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
    );
    game.clients[0]
        .0
        .insert_resource(ChunkMaterial(Handle::default()));
    game.step_until(|game| {
        let top = BlockPos { y: 4, ..prop };
        game.clients
            .iter()
            .all(|(app, _)| Game::block(app, top) == Some(sand))
    });
    for _ in 0..30 {
        game.step();
    }
    let column = |app: &App, foot: BlockPos| -> Vec<Option<BlockId>> {
        (1..6)
            .map(|y| Game::block(app, BlockPos { y, ..foot }))
            .collect()
    };
    let drops = |game: &Game, i: usize| {
        let drops = game.clients[i].0.world().resource::<Drops>();
        let pieces: Vec<_> = drops
            .pieces()
            .map(|piece| (piece.cells.len(), piece.trip.way))
            .collect();
        (drops.is_calm(), pieces)
    };
    let check = |game: &mut Game, foot: BlockPos, count: usize| {
        let mut expected = vec![Some(sand); count];
        expected.resize(5, Some(BlockId::AIR));
        game.step_until(|game| {
            game.pending(0) == 0
                && game
                    .clients
                    .iter()
                    .all(|(app, _)| column(app, foot) == expected)
        });
        assert_eq!(column(&game.server, foot), expected);
        let messages = game.server.world().resource::<ChunkMessages>();
        for (app, _) in &game.clients {
            let revisions = app.world().resource::<ChunkRevisions>();
            assert!(revisions.stale().is_empty(), "{:?}", revisions.stale());
            assert_eq!(revisions.get(chunk), messages.revision(chunk));
        }
    };

    game.edit(0, Edit::Break { block: prop });
    check(&mut game, prop, 3);
    let down = (3, Way::Down(1));
    assert_eq!(drops(&game, 0), (false, vec![down]), "on their way");
    assert_eq!(drops(&game, 1), (true, vec![]), "nothing to draw");
    for _ in 0..30 {
        game.step();
    }
    assert!(drops(&game, 0).0, "there");

    let foot = BlockPos::new(2, 1, 1);
    game.edit(
        0,
        Edit::Place {
            against: wall,
            face: Face::NegX,
            block: sand,
            aim: game_protocol::PlaceAim::at_face_centre(Face::NegX),
        },
    );
    check(&mut game, foot, 1);
    assert_eq!(drops(&game, 0), (false, vec![down, (1, Way::Down(2))]));
}

/// ADR 0057: a press sends a block's head out with the block before it, and another brings both back,
/// on every client as on the server, at the same revisions; a client that draws has them slide, one
/// that does not keeps nothing of it.
#[test]
fn a_push_is_the_same_for_everyone() {
    use crate::terrain::chunks::ChunkMaterial;
    use crate::terrain::fall::columns::{Drops, Way};

    let packs = game_content::test_support::shipped();
    let registry = packs.registry;
    let id = |key: String| registry.id_of(&key).unwrap();
    let mover = |extended: u8, on: bool| {
        id(format!(
            "mossholm_survival:sticky_piston[extended={extended},facing=east,on={on},powered=false]"
        ))
    };
    let head = id("mossholm_survival:sticky_piston_head[facing=east]".to_owned());
    let cell = BlockPos::new(1, 1, 3);
    let chunk = cell.chunk();
    let mut game = Game::start_with_registry(
        registry.clone(),
        |stone| {
            let mut world = flat_world(stone, SPAWN_AREA, SPAWN_AREA);
            world.voxels.set_block(cell, mover(0, false));
            world.voxels.set_block(Face::PosX.neighbor(cell), stone);
            let saved = chunk_data(chunk, world.voxels.chunk(chunk).unwrap()).unwrap();
            world.messages.0.insert(chunk, saved);
            world
        },
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    game_server::insert_content_rules(
        &mut game.server,
        CollapseRules::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        game_server::edit::PushRules::new(&packs.pushes, &registry).into(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
    );
    game.clients[0]
        .0
        .insert_resource(ChunkMaterial(Handle::default()));
    let line = |app: &App| -> Vec<Option<BlockId>> {
        (0..3)
            .map(|x| {
                let at = BlockPos {
                    x: cell.x + x,
                    ..cell
                };
                Game::block(app, at)
            })
            .collect()
    };
    let check = |game: &mut Game, expected: [BlockId; 3]| {
        let expected = expected.map(Some);
        game.step_until(|game| {
            game.pending(0) == 0 && game.clients.iter().all(|(app, _)| line(app) == expected)
        });
        assert_eq!(line(&game.server), expected);
        let messages = game.server.world().resource::<ChunkMessages>();
        for (app, _) in &game.clients {
            let revisions = app.world().resource::<ChunkRevisions>();
            assert!(revisions.stale().is_empty(), "{:?}", revisions.stale());
            assert_eq!(revisions.get(chunk), messages.revision(chunk));
        }
    };
    let slides = |game: &Game, i: usize| -> Vec<(usize, Way)> {
        let drops = game.clients[i].0.world().resource::<Drops>();
        drops
            .pieces()
            .map(|piece| (piece.cells.len(), piece.trip.way))
            .collect()
    };

    let (stone, air) = (game.stone, BlockId::AIR);
    let (within, without) = ([mover(0, false), stone, air], [mover(1, true), head, stone]);
    check(&mut game, within);
    let (out, back) = ((2, Way::Side(Face::PosX)), (2, Way::Side(Face::NegX)));
    for (before, after, slid) in [
        (within, without, vec![out]),
        (without, within, vec![back, out]),
    ] {
        for _ in 0..30 {
            game.step();
        }
        // Held there: the head stands on what holds it out.
        check(&mut game, before);
        game.edit(
            0,
            Edit::Interact {
                block: cell,
                face: Face::PosY,
                hit: [64, 255, 128],
                expected: before[0],
            },
        );
        check(&mut game, after);
        assert_eq!(slides(&game, 0), slid);
        assert!(slides(&game, 1).is_empty(), "nothing to draw");
    }
}

/// ADR 0045, forests stage X1: a structure of the survival pack's branching wood standing on
/// the floor, its base cut by one client: the server brings down everything above in the same
/// frame (with the leaves its thin limb owns) as one event, and both clients end with the
/// server's blocks at the server's revisions, nothing stale: the batched changes count as many
/// revisions as cells.
#[test]
fn a_felled_structure_falls_on_every_client_in_one_event() {
    let loaded = game_content::test_support::shipped();
    let registry = loaded.registry.clone();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (trunk, limb, leaf) = (
        id("mossholm_survival:oak_branch[radius=4]"),
        id("mossholm_survival:oak_branch[radius=1]"),
        id("mossholm_survival:oak_leaves[placed=false]"),
    );
    let base = BlockPos::new(3, 1, 3);
    let mut members = vec![];
    for y in 1..=4 {
        members.push((BlockPos::new(3, y, 3), trunk));
    }
    members.push((BlockPos::new(4, 4, 3), limb));
    members.push((BlockPos::new(5, 4, 3), limb));
    // Leaves around the limb, two of them across the chunk border at x = 6.. (chunk 0 holds
    // x 0 to 31: kept in one chunk; the event's cells all in chunk (0, 0, 0)).
    let leaves = [
        BlockPos::new(6, 4, 3),
        BlockPos::new(4, 4, 4),
        BlockPos::new(5, 4, 2),
        BlockPos::new(5, 5, 3),
    ];
    let placed: Vec<(BlockPos, BlockId)> = members
        .iter()
        .copied()
        .chain(leaves.iter().map(|&pos| (pos, leaf)))
        .collect();
    let mut game = Game::start_with_registry(
        registry.clone(),
        |stone| {
            let mut world = flat_world(stone, SPAWN_AREA, SPAWN_AREA);
            for &(pos, block) in &placed {
                world.voxels.set_block(pos, block);
            }
            let chunk = base.chunk();
            let storage = world.voxels.chunk(chunk).unwrap().clone();
            world
                .messages
                .0
                .insert(chunk, chunk_data(chunk, &storage).unwrap());
            world
        },
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    game.server
        .insert_resource(CollapseRules::new(&loaded.collapse, &registry));
    game.step_until(|game| {
        game.clients
            .iter()
            .all(|(app, _)| Game::block(app, base) == Some(trunk))
    });
    for (app, _) in &mut game.clients {
        app.init_resource::<Fell>()
            .add_systems(Update, collect_falls);
    }
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, Edit::Break { block: base });
    game.step_until(|game| {
        game.pending(0) == 0
            && game.clients.iter().all(|(app, _)| {
                placed
                    .iter()
                    .all(|&(pos, _)| Game::block(app, pos) == Some(BlockId::AIR))
            })
    });
    let rules = game.server.world().resource::<CollapseRules>();
    assert_eq!(
        (rules.made, rules.cells),
        (1, 9),
        "five members and four leaves"
    );
    for &(pos, _) in &placed {
        assert_eq!(
            Game::block(&game.server, pos),
            Some(BlockId::AIR),
            "{pos:?}"
        );
    }
    let chunk = base.chunk();
    let server_revision = game
        .server
        .world()
        .resource::<ChunkMessages>()
        .revision(chunk);
    for (app, _) in &game.clients {
        let revisions = app.world().resource::<ChunkRevisions>();
        assert!(revisions.stale().is_empty(), "{:?}", revisions.stale());
        assert_eq!(revisions.get(chunk), server_revision);
    }
    // The floor under the cut stays.
    assert_eq!(
        Game::block(&game.server, BlockPos::new(3, 0, 3)),
        Some(game.stone)
    );
    // Stage X2: each client copied what fell, as it was, once (the cut is its own change);
    // read by the collector in a later frame than its writing.
    for _ in 0..3 {
        game.step();
    }
    let mut expected: Vec<(BlockPos, Cell)> = placed
        .iter()
        .filter(|&&(pos, _)| pos != base)
        .map(|&(pos, block)| (pos, Cell::single(block)))
        .collect();
    expected.sort();
    for (app, _) in &game.clients {
        let fell = &app.world().resource::<Fell>().0;
        assert_eq!(fell.len(), 1, "{fell:?}");
        let mut cells = fell[0].cells.clone();
        cells.sort();
        assert_eq!((fell[0].cut, &cells), (base, &expected));
    }
}

/// The falls a client's `world_sync` copied (stage X2).
#[derive(Resource, Default)]
struct Fell(Vec<StructureFell>);

fn collect_falls(mut reader: MessageReader<'_, '_, StructureFell>, mut fell: ResMut<'_, Fell>) {
    fell.0.extend(reader.read().cloned());
}

/// Water flows on every client as on the server (ADR 0047), edits and a felled neighbour among
/// it, and stops: the same cells, the same revisions, nothing refused.
#[test]
fn a_flow_is_the_same_on_every_client() {
    let mut game = Game::new();
    let packs = game_content::test_support::shipped();
    let rules = game_server::edit::FlowRules::new(&packs.fluids, &packs.floodable, &packs.registry);
    game_server::insert_content_rules(
        &mut game.server,
        CollapseRules::default(),
        rules.into(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
    );
    let id = |name: &str| {
        let key = packs.registry.resolve_name(name).unwrap();
        packs.registry.id_of(&key).unwrap()
    };
    let (water, lava) = (id("mossholm_survival:water"), id("mossholm_survival:lava"));
    let pour = |game: &mut Game, pos, fluid| {
        let mut updates = game
            .server
            .world_mut()
            .resource_mut::<game_server::edit::BlockUpdates>();
        updates.flow.write(pos, fluid);
    };
    // Across two chunk borders, with lava to turn into stone.
    pour(&mut game, BlockPos::new(-2, 1, 3), water);
    pour(&mut game, BlockPos::new(5, 1, 3), lava);
    for step in 0..400 {
        if step == 20 {
            game.edit(0, Edit::Break { block: NEAR });
        }
        if step == 200 {
            pour(&mut game, BlockPos::new(-2, 1, 3), BlockId::AIR);
        }
        game.step();
    }
    let fluids = |app: &App| {
        let world = app.world().resource::<VoxelWorld>();
        let axis = || SPAWN_AREA.clone();
        axis()
            .flat_map(|x| axis().map(move |z| ChunkPos::new(x, 0, z)))
            .flat_map(|chunk| game_voxel::LocalPos::all().map(move |at| chunk.block(at)))
            .map(|pos| (world.fluid(pos), world.cell(pos)))
            .collect::<Vec<_>>()
    };
    let server = fluids(&game.server);
    let made = Some(Cell::single(id("mossholm_survival:cobblestone")));
    assert!(server.iter().any(|&(_, cell)| cell == made), "they met");
    let kinds: BTreeSet<_> = server.iter().filter_map(|&(fluid, _)| fluid).collect();
    assert!(!kinds.contains(&water), "drained");
    assert!(kinds.len() > 1, "the lava is still there");
    for (client, _) in &game.clients {
        assert!(fluids(client) == server);
        let revisions = client.world().resource::<ChunkRevisions>();
        let chunk = ChunkPos::new(0, 0, 0);
        assert!(revisions.stale().is_empty());
        assert_eq!(
            revisions.get(chunk),
            game.server
                .world()
                .resource::<ChunkMessages>()
                .revision(chunk)
        );
    }
}
