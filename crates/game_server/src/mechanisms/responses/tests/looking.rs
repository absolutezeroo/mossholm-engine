//! What a rule looks at before it answers: the blocks around, far away, the sky, the sides.

use game_voxel::chunk::ColumnMask;

use super::{ABOVE, AT, BLOCKS, EAST, HERE, east};
use crate::edit::test_game::{Game, at};
use crate::mechanisms::responses::*;
use crate::world::SkyFacts;

/// What is further than beside it is read when something has it look, up to where it says; what is
/// not loaded settles nothing before it is there.
#[test]
fn a_block_looks_around_it() {
    let mut game = Game::answering();
    game.row(&["switch", "scout"]);
    let scout = east(1);
    let around = |x: i32, y: i32, z: i32| at(scout.x + x, scout.y + y, scout.z + z);
    // The far corner of what it looks at.
    game.set(around(2, 1, -2), "rock");
    assert!(!game.asked(AT, scout), "one is not enough");
    for beyond in [
        around(3, 0, 0),
        around(0, 0, -3),
        around(0, 2, 0),
        around(0, -1, 0),
    ] {
        game.set(beyond, "rock");
    }
    assert!(!game.asked(AT, scout), "those are too far");
    game.set(around(0, 0, 1), "rock");
    assert!(game.asked(AT, scout));

    // One of the two is across the border.
    let (switch, scout) = (at(30, 5, 20), at(31, 5, 20));
    game.set(switch, "switch");
    game.set(scout, "scout");
    game.set(at(31, 5, 21), "rock");
    assert!(!game.asked(switch, scout));
    let rock = game.id("rock");
    let far = LocalPos::new(1, 5, 20).unwrap();
    let blocks = ChunkStorage::from_fn(|local| if local == far { rock } else { BlockId::AIR });
    game.load(EAST, blocks);
    game.ticks(5);
    assert!(game.is_on(scout), "it looks again once the chunk is there");
}

/// The tick's budget counts what a rule reads, not only that it was judged.
#[test]
fn a_rule_that_looks_far_takes_more_of_the_tick() {
    let looking = |within: u8| {
        format!(
            "(color: (1, 1, 1), components: [responds(rules: [(on: [loaded],
                if: near(blocks: [\"mossholm:close\"], within: {within}, up: 1),
                do: [tell(word: \"mossholm:go\")])])])"
        )
    };
    let (close, far) = (looking(1), looking(4));
    let game = Game::of(&[BLOCKS[0], ("close.ron", &close), ("far.ron", &far)]);
    let cost = |name: &str, event| game.updates.responses.rules.cost(game.id(name), event);
    // 17 cells, then 161.
    assert_eq!(cost("close", Event::Loaded), 1);
    assert_eq!(cost("far", Event::Loaded), 1 + 161 / CELLS_AN_EVENT);
    assert_eq!(cost("far", Event::Changed), 1, "no rule of its looks then");
}

/// The sky is open above a block when nothing stops its fall, in its chunk nor in those above; a
/// block of several cells is no roof of its own.
#[test]
fn a_block_looks_at_the_sky() {
    let mut game = Game::answering();
    game.row(&["switch", "dish"]);
    let dish = east(1);
    let top = at(dish.x, 31, dish.z);
    assert!(game.asked(AT, dish));
    game.set(top, "rock");
    assert!(!game.asked(AT, dish), "a roof at the top of its chunk");
    game.set(top, "mist");
    assert!(game.asked(AT, dish), "what is seen through is no roof");

    let mut roof = ColumnMask::EMPTY;
    roof.insert(6, 5);
    let facts = SkyFacts::default();
    game.sky.integrate(ABOVE, roof, facts, &mut game.messages);
    assert!(!game.asked(AT, dish), "a roof in the chunk above");

    let (switch, mast) = (at(20, 5, 5), at(21, 5, 5));
    game.set(switch, "switch");
    game.set(mast, "mast");
    game.set(at(21, 6, 5), "mast[part=1]");
    assert!(game.asked(switch, mast));
    game.set(at(21, 7, 5), "rock");
    assert!(!game.asked(switch, mast));
}

/// What is around a block is read when its rule runs, whoever changed it and whatever the event
/// said; a side its file does not name tells it nothing.
#[test]
fn a_block_follows_what_is_beside_it() {
    let mut game = Game::answering();
    game.set(AT, "probe");
    game.tick(&[(east(1), "rock")]);
    assert!(!game.is_on(AT));
    game.tick(&[]);
    assert!(game.is_on(AT));
    game.tick(&[(east(1), "air")]);
    game.settle();
    assert!(!game.is_on(AT));
    assert_eq!(game.ran(), (2, 0));

    // Come and gone before it looked: nothing to answer.
    game.tick(&[(east(1), "rock"), (east(1), "air")]);
    game.settle();
    assert_eq!(game.ran(), (2, 0));

    game.tick(&[(east(-1), "rock")]);
    assert!(game.updates.responses.is_empty());

    // Missed while it was away: found when it comes.
    game.set(east(1), "rock");
    game.settle();
    assert!(!game.is_on(AT));
    game.reload(HERE);
    game.settle();
    assert!(game.is_on(AT));
}

/// A test that needs a cell not loaded is not answered, one way or the other, before it is; one
/// whose other sides settle it is.
#[test]
fn a_test_waits_for_the_chunk_it_reads() {
    let mut game = Game::answering();
    let edge = at(31, 5, 5);
    game.tick(&[(edge, "probe")]);
    game.reload(HERE);
    game.ticks(3);
    assert!(!game.is_on(edge));
    assert_eq!(game.updates.responses.len(), 1, "parked");
    let mut blocks = ChunkStorage::default();
    blocks.set(LocalPos::new(0, 5, 5).unwrap(), game.id("rock"));
    game.load(EAST, blocks);
    game.tick(&[]);
    assert!(game.is_on(edge));

    // Going again, it takes nothing with it: what is on is not known to be wrong.
    game.unload(EAST);
    game.reload(HERE);
    game.ticks(3);
    assert!(game.is_on(edge));
    assert_eq!(game.updates.responses.len(), 1);
    game.unload(HERE);
    assert!(game.updates.responses.is_empty());

    // Any side will do for `first`: the rock on the other one settles it.
    let mut game = Game::answering();
    game.set(edge, "first");
    game.set(at(30, 5, 5), "rock");
    game.set(at(31, 6, 5), "switch");
    game.press(at(31, 6, 5));
    game.settle();
    assert_eq!(game.value(edge, "stage"), 2);
}

/// Its sides are its own: they turn with it, for what it tells as for what it hears.
#[test]
fn sides_turn_with_the_block() {
    let mut game = Game::answering();
    game.row(&["lamp", "air", "lamp"]);
    let above = at(AT.x + 1, AT.y + 1, AT.z);
    game.set(above, "lamp");
    game.tick(&[(east(1), "arrow[facing=east]")]);
    game.settle();
    assert!(game.is_on(east(2)));
    assert!(!game.is_on(AT) && !game.is_on(above));
    game.tick(&[(east(1), "arrow[facing=up]")]);
    game.settle();
    assert!(game.is_on(above) && game.is_on(east(2)) && !game.is_on(AT));

    let mut game = Game::answering();
    game.set(AT, "switch");
    game.set(east(1), "ear[facing=east]");
    game.set(east(-1), "ear[facing=east]");
    game.press(AT);
    game.settle();
    assert!(game.is_on(east(1)), "the switch is behind it");
    assert!(!game.is_on(east(-1)), "the switch is before it");
}
