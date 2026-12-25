//! Mining over the network (ADR 0023): the server takes the break of a block that takes time
//! only once it was mined that long, with what the client says it holds.

use game_protocol::Edit;
use game_server::EditLimits;
use game_sim::{Items, VoxelWorld};
use game_voxel::{BlockId, BlockPos, BlockRegistry};

use super::game::{Game, NEAR};

/// Ticks a break takes with a tool of the block's class at a hand's speed; three times that by
/// hand.
pub(super) const TICKS: u32 = 24;

/// The shipped packs with a stone that takes [`TICKS`].
pub(super) fn slow_stone() -> BlockRegistry {
    let mut files =
        game_content::test_support::without_mining(&game_content::test_support::GAME_BLOCK_FILES);
    for (file, src) in &mut files {
        if file == "stone.ron" {
            *src = format!(
                r#"(color: (1, 2, 3), mining: (ticks: {TICKS}, tool: "mossholm_survival:pickaxe"))"#
            );
        }
    }
    game_content::test_support::shipped_with(&files)
        .unwrap()
        .registry
}

/// Client 0 clicks `NEAR` away and waits for the server's answer; then whether it stayed gone,
/// the same on both sides.
fn broke(game: &mut Game) -> bool {
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| game.pending(0) == 0);
    let server = Game::block(&game.server, NEAR);
    assert_eq!(Game::block(&game.clients[0].0, NEAR), server);
    server == Some(BlockId::AIR)
}

fn wait(game: &mut Game, ticks: u32) {
    for _ in 0..ticks {
        game.step();
    }
}

/// Whoever breaks a block and starts the next at once sends both in one frame. Failed before: past
/// the edit requests a frame may hold, the start was dropped unsaid, and the block refused once
/// mined for its whole time.
#[test]
fn a_start_is_heard_past_the_edit_requests_of_a_frame() {
    let mut game = Game::with_rules(slow_stone(), |server| {
        server.insert_resource(EditLimits {
            max_requests_per_frame: 1,
            ..EditLimits::default()
        });
    });
    let beside = BlockPos::new(NEAR.x, NEAR.y, NEAR.z + 1);
    game.mine(0, beside, None);
    game.mine(0, NEAR, None);
    wait(&mut game, 3 * TICKS);
    assert!(broke(&mut game));
}

#[test]
fn a_block_that_takes_time_breaks_only_once_mined_with_what_is_held() {
    let items = game_content::test_support::shipped().items;
    let pickaxe = items.id_of("mossholm_survival:wooden_pickaxe");
    assert!(pickaxe.is_some());
    let mut game = Game::with_rules(slow_stone(), |server| {
        server.insert_resource(EditLimits::default());
        server.insert_resource(Items(items));
    });
    let stone = game.stone;

    // Clicked and gone at once: the server refuses it, and the client puts it back.
    assert!(!broke(&mut game));
    // The wooden pickaxe takes half of TICKS: long enough with it, far from it by hand.
    game.mine(0, NEAR, None);
    wait(&mut game, TICKS / 2);
    assert!(!broke(&mut game));
    game.mine(0, NEAR, pickaxe);
    wait(&mut game, TICKS / 2);
    assert!(broke(&mut game));

    // The same block back in its place is mined from the start again.
    for app in [&mut game.server, &mut game.clients[0].0] {
        app.world_mut()
            .resource_mut::<VoxelWorld>()
            .set_block(NEAR, stone);
    }
    wait(&mut game, game_sim::EDIT_COOLDOWN_TICKS + 2);
    assert!(!broke(&mut game));
}
