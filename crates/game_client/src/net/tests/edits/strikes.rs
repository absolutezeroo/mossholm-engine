//! A player strikes another as its own client draws it (ADR 0101), over the real server: one walks across, the other
//! looks at where it sees it, which is where it was.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::sync::Arc;

use bevy::prelude::*;
use game_content::pack_rules::{HarmSource, load_harms};
use game_content::test_support::{GAME_DIR, GAME_HARM_FILES, GAME_PACK_ID, shipped};
use game_net::{LocalInputMarker, MoveAction, MoveActionState, PlayerHurt, WriteMoveInput};
use game_protocol::{ClientIntent, MoveInput};
use game_server::{ContentRules, MainState as _, PackScreens, PlayersHarmPlayers, TouchRules};
use game_sim::{Bodies, BodyState, SimPos, Tick};
use game_voxel::{Aabb, SUB_BLOCK_UNITS, SubBlockPos};

use super::game::Game;
use crate::local_player::LocalPlayer;
use crate::net::players::PlayersHarmPlayers as Told;
use crate::net::players::smoothing::{DrawnClock, OtherPlayer};

const U: i32 = SUB_BLOCK_UNITS;

/// What the player of a client does at each tick.
#[derive(Resource, Clone, Copy, Default)]
struct Does(MoveInput);

fn write(
    does: Res<'_, Does>,
    mut inputs: Query<'_, '_, &mut MoveActionState, With<LocalInputMarker>>,
) {
    for mut action in &mut inputs {
        action.0 = MoveAction(does.0);
    }
}

/// Two players of a world with the game's harms, gauges and bare hand, where players harm one another as `harm` says.
fn game(harm: bool) -> Game {
    let content = shipped();
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest: content.manifest(GAME_PACK_ID).unwrap(),
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &content).unwrap();
    let touch = TouchRules::new(&content.rules.touch, &harms, &content.registry);
    let rules = ContentRules {
        touch: touch.into(),
        striking: content.rules.striking.clone().into(),
        ..ContentRules::default()
    };
    let registry = content.registry.clone();
    let mut game = Game::with_rules(content.registry, |server| {
        game_server::insert_world_registry(
            server,
            registry,
            content.items,
            &Default::default(),
            PackScreens::default(),
            Default::default(),
            &content.gauges,
            Default::default(),
            Default::default(),
            &[],
        )
        .unwrap();
        game_server::insert_content_rules(server, Arc::new(rules));
        server.insert_main(PlayersHarmPlayers(harm));
    });
    for (app, _) in &mut game.clients {
        app.init_resource::<Does>()
            .init_resource::<Told>()
            .add_systems(FixedPreUpdate, write.in_set(WriteMoveInput));
    }
    game
}

/// The box of the other player as client 0 draws it.
fn drawn(game: &mut Game) -> Option<Aabb> {
    let world = game.clients[0].0.world_mut();
    let mut others = world.query::<&OtherPlayer>();
    let other = others.single(world).ok()?;
    other.box_drawn(&Bodies::default())
}

/// The way from the eyes of client 0's player to the middle of `body`.
fn look_at(game: &mut Game, body: Aabb) -> MoveInput {
    let world = game.clients[0].0.world_mut();
    let mut own = world.query_filtered::<(&SimPos, Option<&BodyState>), With<LocalPlayer>>();
    let (feet, state) = own.single(world).unwrap();
    let eyes = SubBlockPos {
        y: feet.0.y + Bodies::default().of(state).eyes,
        ..feet.0
    };
    let way = |low: i32, high: i32, from: i32| (i32::midpoint(low, high) - from) as f32;
    let x = way(body.min.x, body.max.x, eyes.x);
    let y = way(body.min.y, body.max.y, eyes.y);
    let z = way(body.min.z, body.max.z, eyes.z);
    let yaw = (-x).atan2(-z) / TAU * 65_536.0;
    let pitch = y.atan2(x.hypot(z)) / FRAC_PI_2 * 127.0;
    MoveInput {
        yaw: (yaw.round() as i32).rem_euclid(65_536) as u16,
        pitch: pitch.round() as i8,
        ..MoveInput::default()
    }
}

/// Client 1 walks east, two blocks north of client 0, which keeps its eyes on it as it draws it and strikes once as
/// it comes across. How many harms struck the one that walks. `behind`: what client 0 says of how late it sees it.
fn struck_as_it_walks(game: &mut Game, behind: impl Fn(&DrawnClock, Tick) -> u8) -> u8 {
    game.step_until(|game| {
        let world = game.clients[0].0.world();
        (world.try_query::<&OtherPlayer>())
            .is_some_and(|mut others| others.iter(world).any(|other| other.drawn().is_some()))
    });
    let start = SubBlockPos::new(-3 * U, U, -2 * U + U / 2);
    game.teleport(2, start);
    for _ in 0..30 {
        game.step();
    }
    // Yaw goes to the left from the north.
    game.clients[1].0.insert_resource(Does(MoveInput {
        yaw: 49_152,
        buttons: MoveInput::FORWARD,
        ..MoveInput::default()
    }));
    let mut pressed = false;
    for _ in 0..60 {
        let body = drawn(game).unwrap();
        let look = look_at(game, body);
        game.clients[0].0.insert_resource(Does(look));
        if !pressed && body.max.x > -U / 2 {
            pressed = true;
            let world = game.clients[0].0.world();
            let now = *world.resource::<Tick>();
            let players_behind = behind(world.resource::<DrawnClock>(), now);
            game.tell(0, |tick| ClientIntent::Strike {
                tick,
                players_behind,
                creatures_behind: 0,
            });
        }
        game.step();
    }
    assert!(pressed, "it walked across");
    let player = game.server_player(2);
    game.server.world().get::<PlayerHurt>(player).unwrap().times
}

#[test]
fn a_player_that_walks_is_struck_where_the_other_sees_it() {
    let late = |clock: &DrawnClock, now| clock.behind(now).0;
    let mut game = game(true);
    assert_eq!(struck_as_it_walks(&mut game, late), 1);
    // Its own client learns of the push, and comes to rest where the server has it.
    game.clients[1].0.insert_resource(Does::default());
    for _ in 0..60 {
        game.step();
    }
    let player = game.server_player(2);
    let there = *game.server.world().get::<SimPos>(player).unwrap();
    let world = game.clients[1].0.world_mut();
    let mut own = world.query_filtered::<&SimPos, With<LocalPlayer>>();
    assert_eq!(*own.single(world).unwrap(), there);
}

/// One that says it sees the others in time is judged by where they are: the same look finds nobody.
#[test]
fn a_look_at_where_one_was_finds_nobody_there_now() {
    let mut game = game(true);
    assert_eq!(struck_as_it_walks(&mut game, |_, _| 0), 0);
}

#[test]
fn players_strike_each_other_only_where_the_world_lets_them() {
    let told =
        |game: &Game| (game.clients.each_ref()).map(|(app, _)| app.world().resource::<Told>().0);
    let mut calm = game(false);
    let late = |clock: &DrawnClock, now| clock.behind(now).0;
    assert_eq!(struck_as_it_walks(&mut calm, late), 0);
    assert_eq!(told(&calm), [false; 2]);
    // Each client is told as that changes, and one time.
    calm.server.insert_main(PlayersHarmPlayers(true));
    calm.step_until(|game| told(game) == [true; 2]);
    calm.server.insert_main(PlayersHarmPlayers(false));
    calm.step_until(|game| told(game) == [false; 2]);
}
