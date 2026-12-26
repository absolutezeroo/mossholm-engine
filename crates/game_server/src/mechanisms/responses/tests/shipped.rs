//! The shipped blocks that answer.

use super::{AT, HERE, east};
use crate::edit::test_game::{Game, at, body};
use crate::mechanisms::responses::*;

/// The shipped plate, door and piston: what a player walks on opens and pushes until they go, and
/// what was opened by hand stays so when something else changes beside it.
#[test]
fn the_shipped_signals_open_and_push() {
    let mut game = Game::with(game_content::test_support::shipped());
    game.load(HERE, ChunkStorage::default());
    let block = |name: &str| format!("mossholm_survival:{name}");
    let (plate, door, piston) = (AT, east(1), at(AT.x, AT.y, AT.z + 1));
    let upper = at(door.x, door.y + 1, door.z);
    game.fill(0..16, 4..5, 0..16, &block("stone"));
    game.set(plate, &block("stone_pressure_plate"));
    game.set(door, &block("oak_door"));
    game.set(upper, &block("oak_door[part=1]"));
    game.set(piston, &block("piston[facing=up]"));
    let seen = |game: &Game| {
        [
            game.value(plate, "pressed"),
            game.value(door, "open"),
            game.value(upper, "open"),
            game.value(piston, "extended"),
        ]
    };
    game.bodies = vec![body(plate)];
    game.ticks(30);
    assert_eq!(seen(&game), [1; 4]);
    game.bodies.clear();
    game.ticks(30);
    assert_eq!(seen(&game), [0; 4]);

    game.press(door);
    let stone = block("stone");
    game.tick(&[(east(2), stone.as_str())]);
    game.ticks(30);
    assert_eq!(seen(&game), [0, 1, 1, 0]);
}

/// The shipped lever is a signal until it is pressed again.
#[test]
fn a_shipped_lever_holds_a_door_open() {
    let block = |name: &str| format!("mossholm_survival:{name}");
    let (lever, door) = (AT, east(1));
    let upper = at(door.x, door.y + 1, door.z);
    // On its wall, on the floor, under a ceiling.
    for (mount, held_by) in [
        ("behind", at(AT.x, AT.y, AT.z + 1)),
        ("below", at(AT.x, AT.y - 1, AT.z)),
        ("above", at(AT.x, AT.y + 1, AT.z)),
    ] {
        let mut game = Game::with(game_content::test_support::shipped());
        game.load(HERE, ChunkStorage::default());
        game.fill(0..16, 4..5, 0..16, &block("stone"));
        game.set(held_by, &block("stone"));
        game.set(lever, &block(&format!("lever[facing=north,mount={mount}]")));
        game.set(door, &block("oak_door"));
        game.set(upper, &block("oak_door[part=1]"));
        for held in [1, 0] {
            game.press(lever);
            game.ticks(100);
            let seen = [(lever, "pressed"), (door, "open"), (upper, "open")];
            assert_eq!(
                seen.map(|(pos, of)| game.value(pos, of)),
                [held; 3],
                "{mount}"
            );
        }
    }
}

/// A block set beside a signal that is already there answers it, and a pressed plate that comes where
/// no one is, as when a push carries it off from under a player, comes up again.
#[test]
fn the_shipped_blocks_look_when_they_come() {
    let mut game = Game::with(game_content::test_support::shipped());
    game.load(HERE, ChunkStorage::default());
    let block = |name: &str| format!("mossholm_survival:{name}");
    game.fill(0..16, 4..5, 0..16, &block("stone"));
    game.set(AT, &block("stone_pressure_plate"));
    game.bodies = vec![body(AT)];
    game.ticks(3);
    assert_eq!(game.value(AT, "pressed"), 1);
    let piston = block("piston[facing=up]");
    game.tick(&[(east(1), piston.as_str())]);
    game.ticks(30);
    assert_eq!(game.value(east(1), "extended"), 1);

    let pressed = block("stone_pressure_plate[pressed=true]");
    game.tick(&[(east(3), pressed.as_str())]);
    game.ticks(3);
    assert_eq!(game.value(east(3), "pressed"), 0);
}
