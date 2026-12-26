//! End to end, in one process (the [`Game`] harness of `edits.rs`): the look a client declares
//! reaches the server, which resolves it against its own player character, and every client
//! receives the result on that player (ADR 0043 amendment of 2026-12-21).

use bevy::prelude::*;
use game_net::PlayerAppearance;
use game_protocol::{Appearance, BoundedList, ColorChoice, LayerChoice, LookName};

use super::edits::Game;
use crate::content::{default_content_dir, load_player_characters};
use crate::net::appearance::DeclaredAppearance;
use crate::player::control::LocalPlayer;

fn name(text: &str) -> LookName {
    LookName::new(text).expect("a look name")
}

/// The looks a client shows on the players it receives: (is its own player, the look).
fn looks(client: &mut App) -> Vec<(bool, Appearance)> {
    client
        .world_mut()
        .query::<(&PlayerAppearance, Has<LocalPlayer>)>()
        .iter(client.world())
        .map(|(look, local)| (local, look.0.clone()))
        .collect()
}

fn layer_of<'a>(look: &'a Appearance, category: &str) -> Option<&'a str> {
    look.layers
        .as_slice()
        .iter()
        .find(|c| c.category.as_str() == category)
        .map(|c| c.layer.as_str())
}

/// Client 1 declares a look naming things the server does not know: both clients receive the
/// look the server resolved (its default shape, no unknown category), client 1 on its own
/// player and client 2 on the other one.
#[test]
fn each_client_receives_the_look_the_server_resolved_from_a_declaration() {
    let mut game = Game::new();
    let def = load_player_characters(&default_content_dir())
        .expect("the shipped player character")
        .first
        .def;
    let declared = Appearance {
        shape: name("giant"),
        layers: BoundedList::new(vec![
            LayerChoice {
                category: name("hair"),
                layer: name("hair/long"),
            },
            LayerChoice {
                category: name("cape"),
                layer: name("cape/red"),
            },
        ])
        .expect("within the cap"),
        colors: BoundedList::new(vec![ColorChoice {
            channel: name("hair"),
            entry: 3,
        }])
        .expect("within the cap"),
        // Of a pack this world does not play with.
        parts: BoundedList::new(vec![name("elsewhere:wings")]).expect("within the cap"),
    };
    game.clients[0]
        .0
        .insert_resource(DeclaredAppearance(declared.clone()));
    let worn = |look: &Appearance| layer_of(look, "hair") == Some("hair/long");
    game.step_until(|game| {
        let [(first, _), (second, _)] = &game.clients;
        let has = |app: &App, own: bool| {
            let mut state = app
                .world()
                .try_query::<(&PlayerAppearance, Has<LocalPlayer>)>();
            state.as_mut().is_some_and(|query| {
                query
                    .iter(app.world())
                    .any(|(look, local)| local == own && worn(&look.0))
            })
        };
        has(first, true) && has(second, false)
    });
    let resolved = game_sim::resolve_appearance(&def, &declared).expect("resolved");
    for (i, own) in [(0, true), (1, false)] {
        let seen = looks(&mut game.clients[i].0);
        let (_, look) = seen
            .iter()
            .find(|(local, _)| *local == own)
            .expect("the declaring player's look");
        assert_eq!(look, &resolved, "client {i} shows what the server resolved");
        assert_eq!(look.shape.as_str(), def.defaults.shape);
        assert_eq!(layer_of(look, "cape"), None);
        assert!(look.parts.as_slice().is_empty());
    }
    // Only the declaring client's player changed: the other one still wears the default,
    // and nothing waits on it on the server.
    let default = game_sim::appearance_of(&game_content::skins::resolve_look(&def, &def.defaults))
        .expect("the default look");
    for (i, own) in [(0, false), (1, true)] {
        let seen = looks(&mut game.clients[i].0);
        assert!(
            seen.iter()
                .any(|(local, look)| *local == own && *look == default),
            "client {i}: the other player keeps the default"
        );
    }
    let other = game.server_player(2);
    let request = game
        .server
        .world()
        .get::<game_server::AppearanceRequest>(other)
        .expect("the player's request");
    assert_eq!(request.superseded, 0);
}
