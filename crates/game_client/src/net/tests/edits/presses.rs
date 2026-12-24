//! Blocks pressed, and what they do afterwards by themselves.

use bevy::prelude::*;
use game_protocol::Edit;
use game_server::chunk_data;
use game_server::edit::CollapseRules;
use game_server::streaming::{Interest, StreamingLimits};
use game_voxel::{BlockId, BlockPos, Face};

use super::game::SPAWN_AREA;
use super::{FAR, Game, NEAR, flat_world};
use crate::settings::ViewDistance;

/// ADR 0041's amendment: a press on the shipped lamp puts it out on every machine, its light
/// with it; of two presses in one frame the second is stale, never lighting it again.
#[test]
fn a_pressed_lamp_goes_out_for_everyone() {
    let registry = game_content::test_support::shipped_registry();
    let id = |lit: bool| {
        registry
            .id_of(&format!("mossholm_survival:amber_lamp[lit={lit}]"))
            .unwrap()
    };
    let (lit, out) = (id(true), id(false));
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let above = Face::PosY.neighbor(cell);
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: lit,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(lit)
    });
    for _ in 0..30 {
        game.step();
    }
    let press = Edit::Interact {
        block: cell,
        face: Face::PosY,
        hit: [128, 255, 128],
        expected: lit,
    };
    game.edit(0, press);
    game.edit(1, press);
    assert_eq!(
        Game::block(&game.clients[0].0, cell),
        Some(out),
        "predicted"
    );
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    assert_eq!(Game::block(&game.server, cell), Some(out));
    for (app, _) in &game.clients {
        assert_eq!(Game::block(app, cell), Some(out));
        let light = app
            .world()
            .resource::<crate::terrain::light::TerrainLight>()
            .light(above);
        assert_eq!(
            light.map(|light| [light[0], light[1], light[2]]),
            Some([0; 3])
        );
    }
}

/// ADR 0056: a block of two cells is one edit for its player, both cells predicted and undone
/// together, and the same two cells for everyone: placed, opened, broken by its other part, and
/// gone with the floor it stood on.
#[test]
fn a_block_of_two_cells_is_one_for_everyone() {
    let registry = game_content::test_support::shipped_registry();
    let mut game = Game::with_registry(registry.clone());
    let door = registry
        .resolve_name("mossholm_survival:oak_door")
        .and_then(|key| registry.id_of(&key))
        .unwrap();
    let part = |open: bool, part: u8| {
        let key = format!(
            "mossholm_survival:oak_door[facing=south,open={open},part={part},powered=false]"
        );
        registry.id_of(&key).unwrap()
    };
    let cells = |floor| {
        let lower = Face::PosY.neighbor(floor);
        [lower, Face::PosY.neighbor(lower)]
    };
    let holds = |app: &App, floor: BlockPos, blocks: [BlockId; 2]| {
        cells(floor).map(|cell| Game::block(app, cell)) == blocks.map(Some)
    };
    let everywhere = |game: &Game, blocks| {
        let (clients, server) = (&game.clients, &game.server);
        clients.iter().all(|(app, _)| holds(app, NEAR, blocks)) && holds(server, NEAR, blocks)
    };
    // Client `i` edits, predicts `blocks` at once, and both machines end with them.
    let done = |game: &mut Game, i: usize, edit: Edit, blocks| {
        game.edit(i, edit);
        assert_eq!(game.pending(i), 1, "one edit: {edit:?}");
        assert!(holds(&game.clients[i].0, NEAR, blocks), "{edit:?}");
        game.step_until(|game| game.pending(i) == 0 && everywhere(game, blocks));
        // The edit's cooldown, and time for anything else to show.
        for _ in 0..30 {
            game.step();
        }
        assert!(everywhere(game, blocks), "{edit:?}");
    };
    let place = |against| Edit::Place {
        against,
        face: Face::PosY,
        block: door,
        aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
    };
    let (closed, open) = (
        [part(false, 0), part(false, 1)],
        [part(true, 0), part(true, 1)],
    );
    let gone = [BlockId::AIR; 2];
    let upper = cells(NEAR)[1];
    done(&mut game, 0, place(NEAR), closed);
    let press = Edit::Interact {
        block: upper,
        face: Face::PosZ,
        hit: [128, 128, 255],
        expected: closed[1],
    };
    done(&mut game, 1, press, open);
    done(&mut game, 0, Edit::Break { block: upper }, gone);

    // Refused by the server, out of reach: both cells come back.
    game.edit(0, place(FAR));
    assert!(holds(&game.clients[0].0, FAR, closed), "predicted");
    game.step_until(|game| game.pending(0) == 0);
    assert!(holds(&game.clients[0].0, FAR, gone), "rolled back");
    assert!(holds(&game.server, FAR, gone));
    for _ in 0..30 {
        game.step();
    }

    done(&mut game, 1, place(NEAR), closed);
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| game.pending(0) == 0 && everywhere(game, gone));
}

/// ADR 0041: a button pressed by one player comes back by itself for both, once its time has
/// passed, and answers again; a press while it is in changes nothing.
#[test]
fn a_pressed_button_comes_back_for_everyone() {
    let packs = game_content::test_support::shipped();
    let registry = packs.registry;
    let id = |pressed: bool| {
        let key =
            format!("mossholm_survival:stone_button[facing=north,mount=behind,pressed={pressed}]");
        registry.id_of(&key).unwrap()
    };
    let (rest, pressed) = (id(false), id(true));
    let mut game = Game::with_registry(registry.clone());
    game_server::insert_content_rules(
        &mut game.server,
        CollapseRules::default(),
        std::sync::Arc::default(),
        game_server::edit::RevertRules::new(&packs.reverts, &registry).into(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
        std::sync::Arc::default(),
    );
    // A wall on the floor, the button on its north side.
    let wall = Face::PosY.neighbor(NEAR);
    let cell = Face::NegZ.neighbor(wall);
    let place = |against, face, block| Edit::Place {
        against,
        face,
        block,
        aim: game_protocol::PlaceAim::at_face_centre(face),
    };
    game.edit(0, place(NEAR, Face::PosY, game.stone));
    game.step_until(|game| game.pending(0) == 0);
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, place(wall, Face::NegZ, rest));
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(rest)
    });
    for _ in 0..30 {
        game.step();
    }
    let press = |expected| Edit::Interact {
        block: cell,
        face: Face::NegZ,
        hit: [128, 128, 224],
        expected,
    };
    for _ in 0..2 {
        game.edit(0, press(rest));
        assert_eq!(Game::block(&game.clients[0].0, cell), Some(pressed));
        game.step_until(|game| {
            game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(pressed)
        });
        game.edit(1, press(pressed));
        assert_eq!(game.pending(1), 0, "nothing to predict nor to send");
        game.step_until(|game| {
            game.clients
                .iter()
                .all(|(app, _)| Game::block(app, cell) == Some(rest))
        });
        assert_eq!(Game::block(&game.server, cell), Some(rest));
        for _ in 0..10 {
            game.step();
        }
    }
}

/// ADR 0052: a block pressed when its world stopped comes back once players see it, its spawn
/// chunk telling so as it enters the server.
#[test]
fn a_block_left_pressed_comes_back_after_a_restart() {
    let packs = game_content::test_support::shipped();
    let registry = packs.registry;
    let id = |pressed: bool| {
        let key =
            format!("mossholm_survival:stone_button[facing=north,mount=behind,pressed={pressed}]");
        registry.id_of(&key).unwrap()
    };
    let (rest, pressed) = (id(false), id(true));
    let cell = BlockPos::new(3, 1, 3);
    let (chunk, local) = cell.split();
    let reverts = game_server::edit::RevertRules::new(&packs.reverts, &registry);
    let mut game = Game::start_with_rules(
        registry.clone(),
        |server| {
            game_server::insert_content_rules(
                server,
                CollapseRules::default(),
                std::sync::Arc::default(),
                reverts.into(),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
            );
        },
        |stone| {
            let mut world = flat_world(stone, SPAWN_AREA, SPAWN_AREA);
            // Behind it, the wall it hangs on.
            world.voxels.set_block(Face::PosZ.neighbor(cell), stone);
            world.voxels.set_block(cell, pressed);
            let saved = chunk_data(chunk, world.voxels.chunk(chunk).unwrap()).unwrap();
            world.messages.0.insert(chunk, saved);
            world.reverts = vec![(chunk, vec![local])];
            world
        },
        StreamingLimits {
            interest: Interest::new(2, 1).unwrap(),
            ..StreamingLimits::default()
        },
        [ViewDistance::default(); 2],
    );
    game.step_until(|game| {
        game.clients
            .iter()
            .all(|(app, _)| Game::block(app, cell) == Some(rest))
    });
    assert_eq!(Game::block(&game.server, cell), Some(rest));
}
