//! What a client sees another player do (ADR 0074): where it looks, what it holds, mines and places,
//! and the emote it plays, from the client that does it, through the server, to the one that draws it.

use bevy::ecs::system::RunSystemOnce;
use bevy::prelude::*;
use game_content::emotes::EmoteRule;
use game_net::{
    Act, LocalInputMarker, MoveAction, MoveActionState, PlayerAction, PlayerEmote, WriteMoveInput,
};
use game_protocol::{ClientIntent, Edit, EmoteName, MoveInput, PlaceAim};
use game_server::{EditLimits, EmoteRules};
use game_sim::{Items, Tick};
use game_voxel::{Face, ItemTypeId};

use super::game::{FAR, Game, NEAR};
use super::mining::{TICKS, slow_stone};
use crate::local_player::{LocalHand, LocalPlayer};
use crate::net::emotes::AskEmote;
use crate::net::players::smoothing::{DrawnAct, OtherPlayer};
use crate::player::aim::TargetedBlock;
use crate::player::control::{
    Consuming, Hotbar, Mining, SelectedBlock, edit_from_mouse, mine_nothing,
};

/// By hand.
const NEEDED: u32 = 3 * TICKS;

/// Two players in a world whose stone takes time, each seen by the other.
fn game() -> Game {
    let mut game = Game::with_rules(slow_stone(), |server| {
        server.insert_resource(EditLimits::default());
    });
    game.step_until(|game| {
        (game.clients.iter()).all(|(app, _)| {
            let world = app.world();
            (world.try_query::<&OtherPlayer>())
                .is_some_and(|mut others| others.iter(world).any(|other| other.drawn().is_some()))
        })
    });
    game
}

/// The one other player as `app` draws it.
fn other(app: &mut App) -> &OtherPlayer {
    let world = app.world_mut();
    world.query::<&OtherPlayer>().single(world).unwrap()
}

/// Client 1 sees client 0 mining.
fn seen(game: &mut Game) -> Option<DrawnAct> {
    other(&mut game.clients[1].0).mining()
}

/// Steps until client 1 sees client 0 mining, or no more.
fn step_until_seen(game: &mut Game, mining: bool) -> u32 {
    for steps in 0..300 {
        if seen(game).is_some() == mining {
            return steps;
        }
        game.step();
    }
    panic!("never seen, mining: {mining}");
}

/// Steps `steps` times; how many blocks client 1 saw client 0 break.
fn breaks_seen(game: &mut Game, steps: u32) -> u32 {
    (0..steps)
        .map(|_| {
            game.step();
            u32::from(other(&mut game.clients[1].0).broke())
        })
        .sum()
}

#[test]
fn the_others_see_where_a_player_looks() {
    #[derive(Resource)]
    struct Turned(MoveInput);
    fn turn(
        turned: Res<'_, Turned>,
        mut inputs: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>,
    ) {
        for mut action in &mut inputs {
            action.0 = MoveAction(turned.0);
        }
    }
    let mut game = game();
    let input = MoveInput {
        yaw: 0xC000,
        pitch: -64,
        ..MoveInput::default()
    };
    game.clients[0]
        .0
        .insert_resource(Turned(input))
        .add_systems(FixedPreUpdate, turn.in_set(WriteMoveInput));
    for _ in 0..30 {
        game.step();
    }
    let look = other(&mut game.clients[1].0).gaze().unwrap();
    // A quarter turn to the right, which is three to the left; half way down.
    let quarter = std::f32::consts::FRAC_PI_2;
    let turned = (look.yaw + quarter).rem_euclid(4.0 * quarter);
    assert!(turned < 0.01 || turned > 4.0 * quarter - 0.01, "{look:?}");
    assert!((look.pitch + quarter / 2.0).abs() < 0.01, "{look:?}");
}

/// From its start to the block that goes: the time the arm is fitted to is the block's, and the
/// block goes once.
#[test]
fn the_others_see_a_player_mine_and_the_block_go() {
    let mut game = game();
    assert_eq!(seen(&mut game), None);
    game.mine(0, NEAR, None);
    step_until_seen(&mut game, true);
    let first = seen(&mut game).unwrap();
    assert_eq!(u32::from(first.needed), NEEDED);
    assert!(first.elapsed < 3.0, "seen from its start: {first:?}");
    assert_eq!(breaks_seen(&mut game, NEEDED), 0);
    let later = seen(&mut game).unwrap();
    assert_eq!(later.start, first.start);
    let elapsed = later.elapsed - first.elapsed;
    assert!((elapsed - f64::from(NEEDED)).abs() < 2.0, "{elapsed}");

    game.edit(0, Edit::Break { block: NEAR });
    assert_eq!(breaks_seen(&mut game, 30), 1);
    assert_eq!(seen(&mut game), None);
}

/// Let go, refused, out of reach: nobody is seen mining for it, and no block is seen going.
#[test]
fn what_is_not_mined_is_not_seen_mined() {
    let mut game = game();
    game.mine(0, NEAR, None);
    step_until_seen(&mut game, true);
    game.tell(0, |tick| ClientIntent::StopMining { tick });
    assert!(step_until_seen(&mut game, false) < NEEDED);
    // Started, then broken much too early.
    game.mine(0, NEAR, None);
    step_until_seen(&mut game, true);
    game.edit(0, Edit::Break { block: NEAR });
    assert_eq!(breaks_seen(&mut game, 30), 0);
    assert_eq!(seen(&mut game), None);

    game.mine(0, FAR, None);
    for _ in 0..30 {
        game.step();
        assert_eq!(seen(&mut game), None);
    }
}

/// The client says so itself: when the button is let go, and when a menu takes the keys.
#[test]
fn letting_go_and_opening_a_menu_are_told() {
    let mut game = game();
    let app = &mut game.clients[0].0;
    // Its actions, none held.
    crate::input::ensure_keymap(app);
    app.init_resource::<TargetedBlock>()
        .init_resource::<SelectedBlock>()
        .init_resource::<Consuming>()
        .init_resource::<crate::cooldowns::Cooldowns>()
        .init_resource::<Hotbar>();
    for menu in [false, true] {
        game.mine(0, NEAR, None);
        let app = &mut game.clients[0].0;
        let tick = *app.world().resource::<Tick>();
        app.insert_resource(Mining::started(NEAR, tick));
        step_until_seen(&mut game, true);
        let world = game.clients[0].0.world_mut();
        if menu {
            world.run_system_once(mine_nothing).unwrap();
        } else {
            assert_eq!(world.run_system_once(edit_from_mouse).unwrap(), None);
        }
        assert!(step_until_seen(&mut game, false) < NEEDED, "menu: {menu}");
    }
}

/// A stop also ends what the server times: the block is then mined from its start.
#[test]
fn a_block_let_go_is_not_mined_meanwhile() {
    let mut game = game();
    game.mine(0, NEAR, None);
    game.tell(0, |tick| ClientIntent::StopMining { tick });
    for _ in 0..NEEDED {
        game.step();
    }
    game.edit(0, Edit::Break { block: NEAR });
    game.step_until(|game| game.pending(0) == 0);
    assert_eq!(Game::block(&game.server, NEAR), Some(game.stone));
}

/// A client that never says it stopped is seen to stop, though the server knows of nothing.
#[test]
fn a_mining_never_ended_is_seen_to_end() {
    let mut game = game();
    game.mine(0, NEAR, None);
    step_until_seen(&mut game, true);
    let steps = step_until_seen(&mut game, false);
    let most = NEEDED + Act::MINING_KEPT_TICKS;
    assert!(steps.abs_diff(most) < 5, "{steps} steps");
    let player = game.server_player(1);
    let action = game.server.world().get::<PlayerAction>(player).unwrap();
    assert_ne!(action.act, Act::Nothing);
}

/// Who arrives in the middle sees the arm where it is, and no block that went before.
#[test]
fn who_arrives_late_sees_what_goes_on() {
    let mut game = game();
    game.mine(0, NEAR, None);
    for _ in 0..NEEDED {
        game.step();
    }
    game.edit(0, Edit::Break { block: NEAR });
    assert_eq!(breaks_seen(&mut game, 30), 1);
    let beside = game_voxel::BlockPos::new(NEAR.x, NEAR.y, NEAR.z + 1);
    game.mine(0, beside, None);
    for _ in 0..20 {
        game.step();
    }
    let mut late = game.extra_client(3, 6103);
    let (mut elapsed, mut broke) = (None, false);
    for _ in 0..NEEDED {
        game.step_with(&mut [&mut late.app]);
        let world = late.app.world_mut();
        for other in world.query::<&OtherPlayer>().iter(world) {
            broke |= other.broke();
            elapsed = elapsed.or(other.mining().map(|mining| mining.elapsed));
        }
    }
    assert!(!broke);
    assert!(elapsed.is_some_and(|elapsed| elapsed > 15.0), "{elapsed:?}");
}

/// From the slot picked to the hand the others draw: what is held, its change, and nothing for a
/// number that names no item, whatever a client says.
#[test]
fn the_others_see_what_a_player_holds() {
    let items = game_content::test_support::shipped().items;
    let count = u16::try_from(items.len()).unwrap();
    let mut game = Game::with_rules(slow_stone(), |server| {
        server.insert_resource(Items(items));
    });
    let held = |game: &mut Game, item: Option<u16>| {
        for _ in 0..20 {
            game.step();
        }
        let seen = other(&mut game.clients[1].0).item();
        assert_eq!(seen, item.map(ItemTypeId));
    };
    held(&mut game, None);
    for lie in [count, u16::MAX] {
        game.tell(0, |_| ClientIntent::Hold {
            item: Some(ItemTypeId(lie)),
        });
        held(&mut game, None);
    }
    for item in [Some(3), Some(count - 1), None, Some(0)] {
        game.clients[0].0.insert_resource(LocalHand {
            item: item.map(ItemTypeId),
            improved: false,
            used: 0,
        });
        held(&mut game, item);
    }
    let mut late = game.extra_client(3, 6103);
    for _ in 0..60 {
        game.step_with(&mut [&mut late.app]);
    }
    let world = late.app.world_mut();
    let seen: Vec<_> = (world.query::<&OtherPlayer>().iter(world))
        .filter_map(OtherPlayer::item)
        .collect();
    assert_eq!(seen, [ItemTypeId(0)], "who arrives late");
}

/// The emote client 0's player plays, as that client knows it, and as client 1 draws it with the ticks
/// since it started.
fn emotes(game: &mut Game) -> (Option<String>, Option<(String, f64)>) {
    let world = game.clients[0].0.world_mut();
    let mut own = world.query_filtered::<&PlayerEmote, With<LocalPlayer>>();
    let own = own.single(world).unwrap().played.as_ref();
    let own = own.map(|played| played.emote.as_str().to_owned());
    let seen = other(&mut game.clients[1].0).emote();
    let seen = seen.map(|(played, elapsed)| (played.emote.as_str().to_owned(), elapsed));
    (own, seen)
}

/// From the wheel to the others and back to one's own player: what is played, since when, its end by
/// a step, and nothing for an emote no pack of the server has. Who arrives late is in step.
#[test]
fn the_others_see_an_emote_until_its_player_walks() {
    #[derive(Resource, Default)]
    struct Walks(bool);
    fn walk(
        walks: Res<'_, Walks>,
        mut inputs: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>,
    ) {
        for mut action in &mut inputs {
            action.0.0.buttons = if walks.0 { MoveInput::FORWARD } else { 0 };
        }
    }
    let mut game = Game::with_rules(slow_stone(), |server| {
        let sit = ("a:sit".to_owned(), EmoteRule::default());
        server.insert_resource(EmoteRules([sit].into_iter().collect()));
    });
    (game.clients[0].0)
        .init_resource::<Walks>()
        .add_systems(FixedPreUpdate, walk.in_set(WriteMoveInput));
    // Both are there, drawn, and on the ground.
    for _ in 0..90 {
        game.step();
    }
    let ask = |game: &mut Game, name: &str| {
        let emote = AskEmote(EmoteName::new(name));
        game.clients[0].0.world_mut().write_message(emote);
        for _ in 0..30 {
            game.step();
        }
        emotes(game)
    };
    assert_eq!(ask(&mut game, "a:other"), (None, None));
    let (own, seen) = ask(&mut game, "a:sit");
    assert_eq!(own.as_deref(), Some("a:sit"));
    let (name, elapsed) = seen.unwrap();
    assert_eq!(name, "a:sit");
    assert!((10.0..30.0).contains(&elapsed), "{elapsed}");

    game.clients[0].0.insert_resource(Walks(true));
    for _ in 0..30 {
        game.step();
    }
    assert_eq!(emotes(&mut game), (None, None));

    // Asked as its player stops: the server has not simulated its last steps yet.
    game.clients[0].0.insert_resource(Walks(false));
    let (own, _) = ask(&mut game, "a:sit");
    assert_eq!(own.as_deref(), Some("a:sit"));

    // Last: client 1 then sees two others.
    let mut late = game.extra_client(3, 6103);
    for _ in 0..60 {
        game.step_with(&mut [&mut late.app]);
    }
    let elapsed = |app: &mut App| {
        let world = app.world_mut();
        let all: Vec<f64> = (world.query::<&OtherPlayer>().iter(world))
            .filter_map(|other| other.emote().map(|(_, elapsed)| elapsed))
            .collect();
        assert_eq!(all.len(), 1);
        all[0]
    };
    let (late, before) = (elapsed(&mut late.app), elapsed(&mut game.clients[1].0));
    assert!(
        before > 60.0 && (late - before).abs() < 5.0,
        "{late}, {before}"
    );
}

/// A block placed is one use for the others, and one for the arm of who places it; a refused one is
/// none.
#[test]
fn the_others_see_a_block_placed() {
    let mut game = game();
    game.clients[0].0.init_resource::<LocalHand>();
    let place = |game: &mut Game, against: game_voxel::BlockPos| {
        let block = game.stone;
        game.edit(
            0,
            Edit::Place {
                against,
                face: Face::PosY,
                block,
                aim: PlaceAim::at_face_centre(Face::PosY),
            },
        );
        (0..30)
            .map(|_| {
                game.step();
                u32::from(other(&mut game.clients[1].0).used())
            })
            .sum::<u32>()
    };
    let own = |game: &Game| game.clients[0].0.world().resource::<LocalHand>().used;
    assert_eq!(place(&mut game, NEAR), 1);
    assert_eq!(own(&game), 1);
    // Its own rules let it reach that far, the server's do not.
    assert_eq!(place(&mut game, FAR), 0);
    // Where a block already is: its own rules refuse, nothing is sent.
    let before = own(&game);
    assert_eq!(place(&mut game, NEAR), 0);
    assert_eq!(own(&game), before);
}
