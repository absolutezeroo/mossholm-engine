//! The notices headless: absent while all is well, each there for as long as what it says is true,
//! gone with the session.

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
    let mut roots = world.query_filtered::<(), With<Notices>>();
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

/// Audit CLIENT-08: a silent server is told while it is silent, beside what lasts.
#[test]
fn a_silent_server_is_told_until_it_answers() {
    for local in [false, true] {
        let mut app = session_app();
        if local {
            app.insert_resource(LocalWorld);
        }
        let told = |app: &mut App, text: &str| texts(app).iter().filter(|t| *t == text).count();
        app.insert_resource(ServerSilence::default());
        app.update();
        assert_eq!(notices(&mut app), 0, "it answers");
        app.insert_resource(ServerSilence::told());
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(notices(&mut app), 1);
        assert_eq!(told(&mut app, silent_text(local)), 1);
        app.insert_resource(SavesStopped);
        app.update();
        assert_eq!(notices(&mut app), 1, "one column");
        assert_eq!(told(&mut app, silent_text(local)), 1);
        assert_eq!(told(&mut app, unsaved_text(local)), 1);
        app.insert_resource(ServerSilence::default());
        app.update();
        assert_eq!(told(&mut app, silent_text(local)), 0);
        assert_eq!(told(&mut app, unsaved_text(local)), 1, "that one lasts");
    }
}

/// One tells the player what to do on this computer, the other who has to do it.
#[test]
fn a_world_of_ones_own_and_a_servers_have_their_own_text() {
    assert!(unsaved_text(true).contains("disk"));
    assert!(unsaved_text(false).contains("server"));
}
