//! The notice headless: absent while the world saves, there once and for the whole session when
//! it stopped, gone with the session.

use super::super::title::tests::{menu_app, texts};
use super::*;

fn session_app() -> App {
    let mut app = menu_app(true, None);
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app
}

fn notices(app: &mut App) -> usize {
    let world = app.world_mut();
    let mut roots = world.query_filtered::<(), With<UnsavedNotice>>();
    roots.iter(world).count()
}

#[test]
fn the_notice_lasts_as_long_as_the_session() {
    for local in [false, true] {
        let mut app = session_app();
        if local {
            app.insert_resource(LocalWorld);
        }
        app.update();
        assert_eq!(notices(&mut app), 0, "the world saves");
        app.insert_resource(SavesStopped);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(notices(&mut app), 1);
        let shown = texts(&mut app);
        assert!(
            shown.iter().any(|text| text == unsaved_text(local)),
            "{shown:?}"
        );
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Title);
        app.update();
        assert_eq!(notices(&mut app), 0);
    }
}

/// One tells the player what to do on this computer, the other who has to do it.
#[test]
fn a_world_of_ones_own_and_a_servers_have_their_own_text() {
    assert!(unsaved_text(true).contains("disk"));
    assert!(unsaved_text(false).contains("server"));
}
