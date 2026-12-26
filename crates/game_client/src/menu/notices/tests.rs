//! The notices headless: absent while all is well, each there for as long as what it says is true,
//! gone with the session.

use bevy::time::TimeUpdateStrategy;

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
            shown
                .iter()
                .any(|text| *text == unsaved_text(local, &Texts::default())),
            "{shown:?}"
        );
        app.world_mut()
            .resource_mut::<NextState<AppState>>()
            .set(AppState::Title);
        app.update();
        assert_eq!(notices(&mut app), 0);
    }
}

/// A silent server is told while it is silent, beside what lasts.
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
        assert_eq!(told(&mut app, &silent_text(local, &Texts::default())), 1);
        app.insert_resource(SavesStopped);
        app.update();
        assert_eq!(notices(&mut app), 1, "one column");
        assert_eq!(told(&mut app, &silent_text(local, &Texts::default())), 1);
        assert_eq!(told(&mut app, &unsaved_text(local, &Texts::default())), 1);
        app.insert_resource(ServerSilence::default());
        app.update();
        assert_eq!(told(&mut app, &silent_text(local, &Texts::default())), 0);
        assert_eq!(
            told(&mut app, &unsaved_text(local, &Texts::default())),
            1,
            "that one lasts"
        );
    }
}

/// Said when it happens, then left to the options' row.
#[test]
fn a_view_distance_lowered_for_the_memory_is_told_for_a_while() {
    let mut app = session_app();
    let setting = ViewDistance::from_clamped(32);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::from_millis(
        200,
    )))
    .insert_resource(setting)
    .insert_resource(VideoSettings {
        memory_notice_s: 1,
        ..VideoSettings::default()
    });
    let now = app.world().resource::<Time<Virtual>>().elapsed();
    let mut limit = ViewLimit::default();
    limit.lower(setting, 22, now);
    app.insert_resource(limit);
    let told = |app: &mut App| texts(app).contains(&lowered_text(32, 22, &Texts::default()));
    for _ in 0..4 {
        app.update();
        assert!(told(&mut app));
    }
    for _ in 0..2 {
        app.update();
    }
    assert!(!told(&mut app));
    assert_eq!(notices(&mut app), 0);
}

/// One tells the player what to do on this computer, the other who has to do it.
#[test]
fn a_world_of_ones_own_and_a_servers_have_their_own_text() {
    assert!(unsaved_text(true, &Texts::default()).contains("disk"));
    assert!(unsaved_text(false, &Texts::default()).contains("server"));
}

#[test]
fn a_mods_lines_are_shown_for_their_time_and_so_many_at_once() {
    let at = Duration::from_secs;
    let mut said = ModNotices::default();
    said.add("one\nline", 5, at(10));
    assert_eq!(said.shown(at(14)).collect::<Vec<_>>(), ["oneline"]);
    assert_eq!(said.shown(at(15)).count(), 0);
    for text in ["a", "b", "c", "d", "e"] {
        said.add(text, 0, at(20));
    }
    assert_eq!(said.shown(at(20)).collect::<Vec<_>>(), ["b", "c", "d", "e"]);
}
