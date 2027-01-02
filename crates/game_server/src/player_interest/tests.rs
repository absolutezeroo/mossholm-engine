//! When the nearest players are chosen again, without a link (nothing is sent): the pure layers
//! have their own tests, and `game_client`'s `net/tests/interest.rs` the whole.

use bevy::ecs::world::CommandQueue;
use game_persistence::RealmId;
use game_voxel::BlockPos;

use super::*;

/// A player's entity.
fn player(raw: u32) -> Entity {
    Entity::from_raw_u32(raw).unwrap()
}

/// Puts `player` at block `x`, as a join does.
fn join(interest: &mut PlayerInterest, commands: &mut Commands<'_, '_>, player: Entity, x: i32) {
    let mut changes = Vec::new();
    let cell = Cell::of(RealmId::MAIN, BlockPos::new(x, 0, 0).chunk());
    interest.feet.insert(player, (x, 0));
    interest.grid.place(player, cell, &mut changes);
    interest.follow(&changes, commands);
}

/// Failed before: every player in turn had its nearest chosen again, its candidates read and
/// sorted, even when its client received them all and nothing could change (32 a tick for ever,
/// on every server without a crowd). A player past the cap, or that lost one of those it
/// received, still has its turn.
#[test]
fn the_nearest_are_chosen_again_only_where_a_choice_is_left() {
    let world = World::new();
    let mut queue = CommandQueue::default();
    let mut commands = Commands::new(&mut queue, &world);
    let mut interest = PlayerInterest {
        cap: VisibleCap::new(2, 0),
        ..PlayerInterest::default()
    };
    let [a, b, c, d] = [1, 2, 3, 4].map(player);
    for (player, x) in [(a, 0), (b, 10), (c, 20)] {
        join(&mut interest, &mut commands, player, x);
    }
    for observer in [a, b, c] {
        interest.recompute(observer, &mut commands);
        assert_eq!(interest.visible_count(observer), 2, "everybody");
    }
    assert_eq!(interest.recomputes, 0, "nothing to choose");

    // One more than a client receives, nearer to `a` than `c`.
    join(&mut interest, &mut commands, d, 5);
    interest.recompute(a, &mut commands);
    assert_eq!(interest.recomputes, 1);
    assert!(interest.sees(a, b) && interest.sees(a, d) && !interest.sees(a, c));

    // `b` leaves: `a` has room for `c`, then receives everybody again.
    interest.grid.remove(b, &mut Vec::new());
    interest.cap.remove(b, &mut Vec::new());
    for _ in 0..3 {
        interest.recompute(a, &mut commands);
        assert!(interest.sees(a, c) && interest.sees(a, d));
    }
    assert_eq!(interest.recomputes, 2);
}
