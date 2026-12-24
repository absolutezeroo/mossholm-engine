//! Oriented blocks, halves and gates: each machine ends with the same cell.

use bevy::prelude::*;
use game_protocol::Edit;
use game_voxel::{BlockId, BlockPos, BlockRegistry, Face};

use super::{Game, NEAR};

/// ADR 0033's confirmation, step B1-9: on a real oriented block of the shipped packs, the state
/// the client predicts from its aim is the one the server places, and the other client sees it.
/// A log stood on the floor, then a second one placed against its east face lies along `x`.
#[test]
fn an_oriented_placement_is_predicted_exactly_as_the_server_places_it() {
    let mut game = Game::new();
    let registry = game.server.world().resource::<game_sim::Blocks>().0.clone();
    let log = |axis: &str| {
        registry
            .id_of(&format!("mossholm_survival:oak_log[axis={axis}]"))
            .unwrap()
    };
    let standing = BlockPos::new(2, 1, 0);
    let lying = BlockPos::new(3, 1, 0);
    let place = |against, face| Edit::Place {
        against,
        face,
        block: log("y"),
        aim: game_protocol::PlaceAim::at_face_centre(face),
    };
    for (edit, cell, expected) in [
        (place(NEAR, game_voxel::Face::PosY), standing, log("y")),
        (place(standing, game_voxel::Face::PosX), lying, log("x")),
    ] {
        game.edit(0, edit);
        // Predicted at once, before any network step.
        assert_eq!(Game::block(&game.clients[0].0, cell), Some(expected));
        game.step_until(|game| game.pending(0) == 0);
        for app in game
            .clients
            .iter()
            .map(|(app, _)| app)
            .chain([&game.server])
        {
            assert_eq!(Game::block(app, cell), Some(expected));
        }
        // Past the edit cooldown before the next one.
        for _ in 0..30 {
            game.step();
        }
    }
    game.step_until(|game| Game::block(&game.clients[1].0, lying) == Some(log("x")));
}

/// The shipped packs and a stone slab (the `half_cell` trait, a lower half: step B3-2b), for the
/// end-to-end placement tests until the pack ships a slab (it needs B3-4's meshing).
fn registry_with_a_slab() -> BlockRegistry {
    let mut files: Vec<(&str, &str)> = game_content::test_support::GAME_BLOCK_FILES.to_vec();
    files.push((
        "test_slab.ron",
        "(color: (1, 1, 1), components: [half_cell, shape(collision: boxes([(0, 0, 0, 16, 8, 16)]))])",
    ));
    files.sort();
    game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry
}

/// ADR 0035's confirmation: a slab placed, then completed by a click on its top half, is
/// predicted exactly as the server resolves it, and the other client sees the double slab.
#[test]
fn a_completed_slab_is_predicted_exactly_as_the_server_resolves_it() {
    let registry = registry_with_a_slab();
    let slab = |half: &str| {
        registry
            .id_of(&format!("mossholm_survival:test_slab[half_cell={half}]"))
            .unwrap()
    };
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let place = |against, face, hit| Edit::Place {
        against,
        face,
        block: slab("bottom"),
        aim: game_protocol::PlaceAim {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        },
    };
    for (edit, expected) in [
        (place(NEAR, Face::PosY, [128, 255, 128]), slab("bottom")),
        (place(cell, Face::PosY, [128, 128, 128]), slab("double")),
    ] {
        game.edit(0, edit);
        // Predicted at once, before any network step.
        assert_eq!(Game::block(&game.clients[0].0, cell), Some(expected));
        game.step_until(|game| game.pending(0) == 0);
        for app in game
            .clients
            .iter()
            .map(|(app, _)| app)
            .chain([&game.server])
        {
            assert_eq!(Game::block(app, cell), Some(expected));
        }
        // Past the edit cooldown before the next one.
        for _ in 0..30 {
            game.step();
        }
    }
    game.step_until(|game| Game::block(&game.clients[1].0, cell) == Some(slab("double")));
    assert_eq!(
        Game::block(&game.server, Face::PosY.neighbor(cell)),
        Some(BlockId::AIR),
        "nothing placed above"
    );
}

/// The study's test 5: two clients complete one slab in one frame. The server merges the
/// first; the second's click no longer lies on the slab's top (now a full block's): refused,
/// its prediction rolled back to the double slab, and nothing is placed above it.
#[test]
fn two_clients_completing_one_slab_make_one_double_and_nothing_above() {
    let registry = registry_with_a_slab();
    let slab = |half: &str| {
        registry
            .id_of(&format!("mossholm_survival:test_slab[half_cell={half}]"))
            .unwrap()
    };
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: slab("bottom"),
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) == Some(slab("bottom"))
    });
    let complete = Edit::Place {
        against: cell,
        face: Face::PosY,
        block: slab("bottom"),
        aim: game_protocol::PlaceAim {
            hit: [128, 128, 128],
            yaw: 0,
            pitch: 0,
            sneak: false,
        },
    };
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, complete);
    game.edit(1, complete);
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    for app in game
        .clients
        .iter()
        .map(|(app, _)| app)
        .chain([&game.server])
    {
        assert_eq!(Game::block(app, cell), Some(slab("double")));
        assert_eq!(
            Game::block(app, Face::PosY.neighbor(cell)),
            Some(BlockId::AIR),
            "never redirected above"
        );
    }
}

/// Step M6d (ADR 0036 amendment): a slab of another material placed in a slab's empty half
/// makes a mixed cell, predicted exactly as the server writes it, sent to the other client as
/// a `CellChanged`; breaking the top half (`BreakPart`, the hit names it) leaves the bottom
/// slab everywhere.
#[test]
fn a_mixed_slab_cell_is_made_and_broken_a_part_at_a_time_on_every_machine() {
    let registry = registry_with_a_slab();
    let id = |key: &str| registry.id_of(key).unwrap();
    let (cobble, test_slab) = (
        id("mossholm_survival:cobblestone_slab[half_cell=bottom]"),
        id("mossholm_survival:test_slab[half_cell=bottom]"),
    );
    let top = id("mossholm_survival:test_slab[half_cell=top]");
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let place = |against, block, hit| Edit::Place {
        against,
        face: Face::PosY,
        block,
        aim: game_protocol::PlaceAim {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        },
    };
    let mixed = game_voxel::Cell {
        first: cobble,
        second: top,
    };
    for (edit, expected) in [
        (
            place(NEAR, cobble, [128, 255, 128]),
            game_voxel::Cell::single(cobble),
        ),
        (place(cell, test_slab, [128, 128, 128]), mixed),
        (
            Edit::BreakPart {
                block: cell,
                face: Face::PosY,
                hit: [128, 255, 128],
            },
            game_voxel::Cell::single(cobble),
        ),
    ] {
        game.edit(0, edit);
        // Predicted at once, before any network step.
        assert_eq!(
            Game::cell(&game.clients[0].0, cell),
            Some(expected),
            "{edit:?}"
        );
        game.step_until(|game| game.pending(0) == 0);
        assert_eq!(Game::cell(&game.server, cell), Some(expected), "{edit:?}");
        game.step_until(|game| Game::cell(&game.clients[1].0, cell) == Some(expected));
        assert_eq!(
            Game::cell(&game.clients[0].0, cell),
            Some(expected),
            "{edit:?}"
        );
        // Past the edit cooldown before the next one.
        for _ in 0..30 {
            game.step();
        }
    }
}

/// Step M6d (review): two clients fill one slab's empty half in one frame, one with another
/// material (a mixed cell), one with the same slab (its double). The server takes the first
/// it reads; the other's click no longer lies on a half's top, so it is refused and its
/// prediction rolled back to the server's cell, mixed or double: every machine ends alike.
#[test]
fn two_clients_filling_one_half_end_with_the_servers_cell() {
    let registry = registry_with_a_slab();
    let id = |key: &str| registry.id_of(key).unwrap();
    let cobble = id("mossholm_survival:cobblestone_slab[half_cell=bottom]");
    let other = id("mossholm_survival:test_slab[half_cell=bottom]");
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    let place = |against, block, hit| Edit::Place {
        against,
        face: Face::PosY,
        block,
        aim: game_protocol::PlaceAim {
            hit,
            yaw: 0,
            pitch: 0,
            sneak: false,
        },
    };
    game.edit(0, place(NEAR, cobble, [128, 255, 128]));
    game.step_until(|game| {
        game.pending(0) == 0
            && Game::cell(&game.clients[1].0, cell) == Some(game_voxel::Cell::single(cobble))
    });
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, place(cell, other, [128, 128, 128]));
    game.edit(1, place(cell, cobble, [128, 128, 128]));
    let (mixed, double) = (
        game_voxel::Cell {
            first: cobble,
            second: id("mossholm_survival:test_slab[half_cell=top]"),
        },
        game_voxel::Cell::single(id("mossholm_survival:cobblestone_slab[half_cell=double]")),
    );
    assert_eq!(
        Game::cell(&game.clients[0].0, cell),
        Some(mixed),
        "predicted"
    );
    assert_eq!(
        Game::cell(&game.clients[1].0, cell),
        Some(double),
        "predicted"
    );
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    let server = Game::cell(&game.server, cell).unwrap();
    assert!(server == mixed || server == double, "{server:?}");
    game.step_until(|game| {
        game.clients
            .iter()
            .all(|(app, _)| Game::cell(app, cell) == Some(server))
    });
    assert_eq!(
        Game::block(&game.server, Face::PosY.neighbor(cell)),
        Some(BlockId::AIR),
        "never redirected above"
    );
}

/// ADR 0041: an interact with a gate is predicted exactly as the server decides it (the side
/// it opens toward, from each player's own position), and two clients interacting with it in
/// one frame end on the server's state: the first applies, the second is refused as stale and
/// rolled back, never undoing the first.
#[test]
fn a_gate_opens_once_for_two_clients_and_every_machine_agrees() {
    let registry = game_content::test_support::shipped_registry();
    let gate = registry
        .resolve_name("mossholm_survival:oak_planks_gate")
        .and_then(|name| registry.id_of(&name))
        .unwrap();
    let mut game = Game::with_registry(registry.clone());
    let cell = Face::PosY.neighbor(NEAR);
    game.edit(
        0,
        Edit::Place {
            against: NEAR,
            face: Face::PosY,
            block: gate,
            aim: game_protocol::PlaceAim::at_face_centre(Face::PosY),
        },
    );
    game.step_until(|game| {
        game.pending(0) == 0
            && Game::block(&game.clients[1].0, cell).is_some_and(|b| b != BlockId::AIR)
    });
    let closed = Game::block(&game.server, cell).unwrap();
    // The top of one of its posts, wherever its facing turned them.
    let hit = match registry.front_face(closed) {
        Some(Face::PosX | Face::NegX) => [128, 255, 8],
        _ => [8, 255, 128],
    };
    let interact = |expected| Edit::Interact {
        block: cell,
        face: Face::PosY,
        hit,
        expected,
    };
    for _ in 0..30 {
        game.step();
    }
    game.edit(0, interact(closed));
    game.step_until(|game| {
        game.pending(0) == 0 && Game::block(&game.clients[1].0, cell) != Some(closed)
    });
    let open = Game::block(&game.server, cell).unwrap();
    assert_ne!(open, closed, "the gate opened");
    for (app, _) in &game.clients {
        assert_eq!(
            Game::block(app, cell),
            Some(open),
            "the prediction is the server's"
        );
    }
    for _ in 0..30 {
        game.step();
    }
    // Both close it in one frame: one closing applies, the other is stale.
    game.edit(0, interact(open));
    game.edit(1, interact(open));
    game.step_until(|game| game.pending(0) == 0 && game.pending(1) == 0);
    let after = Game::block(&game.server, cell);
    assert_eq!(
        after,
        Some(closed),
        "closed once, never reopened by the second"
    );
    for (app, _) in &game.clients {
        assert_eq!(Game::block(app, cell), after);
    }
}
