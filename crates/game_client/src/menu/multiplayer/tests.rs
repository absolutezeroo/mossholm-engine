//! The Multiplayer screen headless. Tests build without the `dev` feature: Join is disabled
//! with its reason, and a Join forced through says why it cannot connect, never starting a
//! session.

use std::net::SocketAddr;

use bevy::ui::InteractionDisabled;

use super::super::title::tests::{button, menu_app, press, screen, texts};
use super::*;

fn multiplayer_app() -> App {
    let mut app = menu_app(true, None);
    app.insert_resource(JoinDefaults {
        address: "127.0.0.1:5000".parse().unwrap(),
        client_id: None,
    });
    press(&mut app, "multiplayer");
    app.update();
    assert_eq!(screen(&app), MenuScreen::Multiplayer);
    app
}

#[test]
fn addresses_are_an_ip_and_a_port() {
    let parsed = |text: &str| parse_address(text).ok();
    assert_eq!(
        parsed(" 192.168.1.20:5000 "),
        Some(SocketAddr::from(([192, 168, 1, 20], 5000)))
    );
    assert_eq!(parsed("[::1]:5000"), "[::1]:5000".parse().ok());
    assert_eq!(
        parsed("localhost:5000"),
        Some(SocketAddr::from(([127, 0, 0, 1], 5000)))
    );
    for invalid in [
        "",
        "192.168.1.20",
        "server.example:5000",
        "localhost:99999",
        "1.2.3.4:",
    ] {
        assert!(parse_address(invalid).is_err(), "{invalid:?}");
    }
}

#[test]
fn without_a_dev_build_join_is_disabled_and_says_why() {
    let mut app = multiplayer_app();
    let join = button(&mut app, "join").unwrap();
    assert!(app.world().entity(join).contains::<InteractionDisabled>());
    assert!(
        texts(&mut app)
            .iter()
            .any(|t| t.contains("development build"))
    );
    let world = app.world_mut();
    let typed: Vec<String> = world
        .query::<&EditableText>()
        .iter(world)
        .map(|field| field.value().to_string())
        .collect();
    assert_eq!(typed, ["127.0.0.1:5000"], "prefilled from client.ron");
}

/// A Join that cannot authenticate (no `dev`) shows the reason and starts nothing.
#[test]
fn a_join_that_cannot_connect_says_why_and_stays() {
    let mut app = multiplayer_app();
    let join = button(&mut app, "join").unwrap();
    app.world_mut()
        .entity_mut(join)
        .remove::<InteractionDisabled>();
    press(&mut app, "join");
    app.update();
    assert_eq!(
        *app.world().resource::<State<AppState>>().get(),
        AppState::Title
    );
    assert!(!app.world().contains_resource::<ServerConnection>());
    assert!(texts(&mut app).iter().any(|t| t.contains("connect token")));
}

#[test]
fn back_returns_to_the_main_screen() {
    let mut app = multiplayer_app();
    press(&mut app, "back");
    app.update();
    assert_eq!(screen(&app), MenuScreen::Main);
}
