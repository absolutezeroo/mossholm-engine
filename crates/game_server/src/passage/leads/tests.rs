//! Who is led by a block, and when: on a world of air, with blocks that no body stops at.

use std::collections::BTreeMap;

use game_content::blocks::Leads;
use game_persistence::PlayerSession;
use game_protocol::MoveInput;
use game_sim::VoxelWorld;
use game_voxel::{BlockPos, ChunkPos, ChunkStorage, SUB_BLOCK_UNITS, SubBlockPos};

use super::*;
use crate::realm::MainState as _;
use crate::test_support::shipped_content;

const PLAYER: PlayerId = PlayerId::FIRST;
/// A block that leads to the realm `m:deep`, and one that leads to a realm of each player's after ten ticks.
const GATE: &str = "mossholm_survival:daisy";
const SLOW: &str = "mossholm_survival:dandelion";

struct Game {
    app: App,
    player: Entity,
}

impl Game {
    /// A player over the cell 0, with a gate in the cell 2 and a slow one in the cell 4, each along x.
    fn new() -> Self {
        let (registry, _) = shipped_content();
        let leads = |to: &str, whose, after_ms| {
            let to = LeadsTo::Realm(to.to_owned());
            Some(Leads {
                to,
                whose,
                after_ms,
            })
        };
        // Each has one state.
        let all = BTreeMap::from([
            (GATE.to_owned(), vec![leads("m:deep", None, 0)]),
            (
                SLOW.to_owned(),
                vec![leads("m:trial", Some(LeadsFor::Player), 333)],
            ),
        ]);
        let rules = LeadRules::new(&all, &registry);
        let mut world = VoxelWorld::default();
        world.insert_chunk(ChunkPos::new(0, 0, 0), ChunkStorage::default());
        for (x, name) in [(2, GATE), (4, SLOW)] {
            let block = registry.type_of(name).unwrap();
            let block = registry.default_state(block).unwrap();
            world.set_block(BlockPos::new(x, 0, 2), block);
        }
        let mut app = App::new();
        plugin(&mut app);
        app.insert_resource(rules)
            .insert_resource(Blocks(registry))
            .init_resource::<Bodies>()
            .insert_resource(Tick(0))
            .insert_main(RealmBlocks(world));
        let session = SessionPlayer {
            player: PLAYER,
            session: PlayerSession::FIRST,
        };
        let player = app.world_mut().spawn((
            session,
            PrevSimPos(SubBlockPos::new(0, 0, 0)),
            SimPos(SubBlockPos::new(0, 0, 0)),
            MoveState::default(),
        ));
        let player = player.id();
        Self { app, player }
    }

    /// `ticks` with the player in the middle of the cell `x`: where it goes, if it was led.
    fn stands(&mut self, x: i32, ticks: u32) -> Option<Destination> {
        let middle = SUB_BLOCK_UNITS / 2;
        let feet = SubBlockPos::new(
            x * SUB_BLOCK_UNITS + middle,
            0,
            2 * SUB_BLOCK_UNITS + middle,
        );
        for _ in 0..ticks {
            let mut player = self.app.world_mut().entity_mut(self.player);
            let before = std::mem::replace(&mut player.get_mut::<SimPos>().unwrap().0, feet);
            player.get_mut::<PrevSimPos>().unwrap().0 = before;
            let world = self.app.world_mut();
            world.resource_mut::<Tick>().0 += 1;
            world.run_schedule(FixedPostUpdate);
        }
        let mut player = self.app.world_mut().entity_mut(self.player);
        player.take::<Going>().map(|going| going.to)
    }

    /// Long enough for one to be sent again.
    fn waits(&mut self) {
        let ticks = RealmLimits::default().passage_cooldown_ticks;
        assert_eq!(self.stands(0, ticks), None);
    }
}

fn realm(name: &str, key: &str) -> Option<Destination> {
    Some(Destination::Realm {
        name: RealmName {
            name: name.to_owned(),
            key: key.to_owned(),
        },
        makes: match key {
            "" => MadeFor::Nobody,
            key => MadeFor::Player {
                player: PLAYER,
                alone: key != "everyone",
            },
        },
    })
}

/// It leads whoever walks in, once: who stays there, whatever became of it, is not sent again, nor is who was put there.
#[test]
fn a_block_leads_who_comes_into_it_once() {
    let mut game = Game::new();
    // It joins in one.
    assert_eq!(game.stands(2, 20), None);
    assert_eq!(game.stands(0, 1), None);
    assert_eq!(game.stands(2, 1), realm("m:deep", ""));
    assert_eq!(game.stands(2, 200), None, "it was refused, and stays");
    assert_eq!(game.stands(0, 1), None);
    assert_eq!(game.stands(2, 1), realm("m:deep", ""));

    // It is put in one out of another land, placed there in the very tick.
    game.waits();
    let mut player = game.app.world_mut().entity_mut(game.player);
    player.insert(Placing::at_place(Tick(0)));
    player.remove::<Placing>();
    assert_eq!(game.stands(2, 50), None);
    game.waits();
    assert_eq!(game.stands(2, 1), realm("m:deep", ""));
}

/// Back in it at once, it goes when it may be sent again, without having to come in once more.
#[test]
fn who_comes_back_too_soon_waits_in_it() {
    let mut game = Game::new();
    game.waits();
    assert_eq!(game.stands(2, 1), realm("m:deep", ""));
    assert_eq!(game.stands(0, 1), None);
    let ticks = RealmLimits::default().passage_cooldown_ticks;
    assert_eq!(game.stands(2, ticks - 2), None);
    assert_eq!(game.stands(2, 1), realm("m:deep", ""));
}

/// The time it asks is spent in it at one go, and a personal realm is told by the number of its player.
#[test]
fn a_block_waits_for_as_long_as_it_says() {
    let mut game = Game::new();
    game.waits();
    assert_eq!(game.stands(4, 10), None);
    assert_eq!(game.stands(0, 1), None);
    assert_eq!(game.stands(4, 10), None);
    assert_eq!(game.stands(4, 1), realm("m:trial", "player/1"));
}

/// Nobody sends others away by laying a block where they stand: it leads them once they walked into it.
#[test]
fn a_block_that_comes_to_somebody_leads_nobody() {
    let mut game = Game::new();
    game.waits();
    let gate = {
        let blocks = game.app.world().resource::<Blocks>();
        let block = blocks.type_of(GATE).unwrap();
        blocks.default_state(block).unwrap()
    };
    let mut world = game.app.world_mut().main_state_mut::<RealmBlocks>();
    (world.as_mut().unwrap()).set_block(BlockPos::new(0, 0, 2), gate);
    assert_eq!(game.stands(0, 50), None);
    assert_eq!(game.stands(1, 1), None);
    assert_eq!(game.stands(0, 1), realm("m:deep", ""));
}

/// From one it may not take yet, one steps at once into another that leads elsewhere.
#[test]
fn a_block_beside_another_leads_who_steps_into_it() {
    let mut game = Game::new();
    game.waits();
    assert_eq!(game.stands(2, 1), realm("m:deep", ""));
    assert_eq!(game.stands(2, 40), None);
    assert_eq!(game.stands(4, 11), realm("m:trial", "player/1"));
}

/// One whose body goes through blocks is in none.
#[test]
fn who_goes_through_blocks_is_not_led() {
    let mut game = Game::new();
    game.waits();
    let state = MoveState {
        prev_modes: MoveInput::NOCLIP,
        ..MoveState::default()
    };
    game.app.world_mut().entity_mut(game.player).insert(state);
    assert_eq!(game.stands(2, 20), None);
}

#[test]
fn a_block_leads_elsewhere_than_where_one_is() {
    let lead = |to, whose| Lead {
        to,
        whose,
        after: 0,
    };
    let deep = RealmName::only("m:deep");
    let (main, there) = ((true, None), (false, Some(&deep)));
    let goes = |to, here| destination(&lead(to, None), PLAYER, here);
    assert_eq!(goes(LeadsTo::Main, main), None);
    assert_eq!(goes(LeadsTo::Back, main), None);
    assert_eq!(goes(LeadsTo::Main, there), Some(Destination::Main));
    assert_eq!(goes(LeadsTo::Back, there), Some(Destination::Back));
    let to = || LeadsTo::Realm("m:deep".to_owned());
    assert_eq!(goes(to(), main), realm("m:deep", ""));
    assert_eq!(goes(to(), there), Some(Destination::Back));
    let all = lead(to(), Some(LeadsFor::Everyone));
    assert_eq!(destination(&all, PLAYER, main), realm("m:deep", "everyone"));
}
