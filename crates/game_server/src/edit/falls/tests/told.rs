//! What clients are told of a fall.

use game_protocol::WorldToClient;

use super::up;
use crate::edit::falls::*;
use crate::edit::test_game::{Game, apply};

/// What a client is told: the edit, the column, then the cells it left and landed in, and the
/// block that stood on it on its own; nothing of it without a chunk the column crosses.
#[test]
fn clients_are_told_the_column_then_its_cells() {
    let mut game = Game::new();
    game.stack(34, &["rock", "heap", "heap", "flower"]);
    let mut seen = game.world.clone();
    let frame = game.tick(&[(up(34), "air")]);
    let (low, high) = (up(2).chunk(), up(34).chunk());
    let told = |held: &[ChunkPos]| {
        let mut out = Vec::new();
        frame.fallen.told(|chunk| held.contains(&chunk), &mut out);
        out
    };
    let column = FallenColumn {
        bottom: up(35),
        height: 2,
        distance: 32,
    };
    let all = told(&[low, high]);
    let WorldToClient::ColumnsFell { columns } = &all[0] else {
        panic!("{all:?}");
    };
    assert_eq!(columns.as_slice(), [column]);
    assert_eq!(all.len(), 4, "{all:?}");
    assert!(matches!(
        all[3],
        WorldToClient::BlockChanged { pos, block: BlockId::AIR, .. } if pos == up(37)
    ));
    // The edit went before.
    seen.set_block(up(34), BlockId::AIR);
    let mut revisions = BTreeMap::from([(high, 1)]);
    apply(&mut seen, &game.registry, &mut revisions, &all);
    for y in 0..40 {
        assert_eq!(seen.cell(up(y)), game.world.cell(up(y)), "y = {y}");
    }
    let half = told(&[low]);
    assert_eq!(half.len(), 2, "the column, and the cells there: {half:?}");
    assert_eq!(half[0], all[0]);
    assert!(told(&[ChunkPos::new(1, 0, 0)]).is_empty());
}

/// Blocks that end differently are told apart: what broke, then what landed.
#[test]
fn a_column_that_breaks_in_part_is_told_in_parts() {
    let mut game = Game::new();
    game.set(up(3), "post");
    game.stack(9, &["rock", "turns", "turns", "heap", "heap"]);
    let frame = game.tick(&[(up(9), "air")]);
    game.holds(3, &["post", "crust", "turns", "heap", "heap", "air"]);
    let mut out = Vec::new();
    frame.fallen.told(|_| true, &mut out);
    let WorldToClient::ColumnsFell { columns } = &out[0] else {
        panic!("{out:?}");
    };
    // One of each type: two falls.
    let columns: Vec<_> = columns
        .as_slice()
        .iter()
        .map(|column| (column.bottom.y, column.height, column.distance))
        .collect();
    assert_eq!(columns, [(10, 2, 6), (12, 2, 6)]);
}
