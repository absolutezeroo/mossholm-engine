//! The Solo screen headless: the rows from a `WorldList`, Play asked once, Delete only after
//! its confirmation, every action waiting while the binary is busy.

use std::time::{Duration, SystemTime};

use bevy::ui::InteractionDisabled;

use super::super::title::tests::{Requests, button, menu_app, press, screen, texts};
use super::*;
use crate::ui::test_support::{add_layout, bounds};

fn world(id: &str, status: WorldStatus) -> WorldEntry {
    WorldEntry {
        id: id.to_owned(),
        name: format!("World {id}"),
        last_played: None,
        status,
        packs: Vec::new(),
        mode: None,
        allow_cheats: false,
        cheats_used: false,
    }
}

/// The Solo screen over three worlds: ready, locked, partly deleted.
fn solo_app() -> App {
    let mut app = menu_app(true, None);
    press(&mut app, "solo");
    app.update();
    *app.world_mut().resource_mut::<WorldList>() = WorldList {
        worlds: vec![
            world("a", WorldStatus::Ready),
            world("b", WorldStatus::Locked),
            world("c", WorldStatus::PartlyDeleted),
        ],
        loaded: true,
        busy: false,
        error: None,
    };
    app.update();
    app.world_mut().resource_mut::<Requests>().0.clear();
    app
}

fn enabled(app: &mut App, name: &str) -> bool {
    let entity = button(app, name).unwrap_or_else(|| panic!("no button `{name}`"));
    !app.world().entity(entity).contains::<InteractionDisabled>()
}

#[test]
fn each_world_offers_what_its_status_allows() {
    let mut app = solo_app();
    assert!(texts(&mut app).iter().any(|text| text == "World a"));
    assert!(enabled(&mut app, "play:a"));
    assert!(enabled(&mut app, "delete:a"));
    assert!(!enabled(&mut app, "play:b"), "open elsewhere");
    assert!(!enabled(&mut app, "delete:b"), "open elsewhere");
    assert!(!enabled(&mut app, "play:c"), "partly deleted");
    assert!(
        enabled(&mut app, "delete:c"),
        "partly deleted: delete again"
    );
}

#[test]
fn play_asks_once_and_disables_the_actions() {
    let mut app = solo_app();
    let play = button(&mut app, "play:a").unwrap();
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: play });
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: play });
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::Play("a".to_owned())]
    );
    assert!(!enabled(&mut app, "play:a"));
    assert!(!enabled(&mut app, "delete:a"));
}

#[test]
fn delete_waits_for_its_confirmation() {
    let mut app = solo_app();
    press(&mut app, "delete:a");
    assert!(app.world().resource::<Requests>().0.is_empty());
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.contains("Delete \"World a\"?"))
    );
    press(&mut app, "cancel-delete");
    assert!(app.world().resource::<Requests>().0.is_empty());
    assert!(button(&mut app, "play:a").is_some(), "the list is back");

    press(&mut app, "delete:a");
    press(&mut app, "confirm-delete");
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::Delete("a".to_owned())]
    );
}

#[test]
fn every_action_waits_while_the_binary_is_busy_and_errors_show() {
    let mut app = solo_app();
    {
        let mut list = app.world_mut().resource_mut::<WorldList>();
        list.busy = true;
        list.error = Some("deleting: in use".to_owned());
    }
    app.update();
    assert!(!enabled(&mut app, "play:a"));
    assert!(!enabled(&mut app, "delete:a"));
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text == "deleting: in use")
    );
}

#[test]
fn back_returns_to_the_main_screen() {
    let mut app = solo_app();
    press(&mut app, "back");
    app.update();
    assert_eq!(screen(&app), MenuScreen::Main);
}

#[test]
fn last_played_reads_as_a_duration() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(100 * 86_400);
    let texts = crate::texts::Texts::default();
    let ago = |secs: u64| last_played_text(Some(now - Duration::from_secs(secs)), now, &texts);
    assert_eq!(ago(5), "played just now");
    assert_eq!(ago(300), "played 5 min ago");
    assert_eq!(ago(7_200), "played 2 h ago");
    assert_eq!(ago(3 * 86_400), "played 3 days ago");
    assert_eq!(ago(65 * 86_400), "played 2 months ago");
    assert_eq!(last_played_text(None, now, &texts), "");
    // A clock set back: never a negative duration.
    assert_eq!(
        last_played_text(Some(now + Duration::from_secs(60)), now, &texts),
        "played just now"
    );
}

/// A world that allows cheats says so in its row; the others say nothing of it.
#[test]
fn a_world_that_allows_cheats_says_so_in_its_row() {
    let mut app = solo_app();
    assert!(
        !texts(&mut app)
            .iter()
            .any(|text| text.contains("Cheats allowed"))
    );
    app.world_mut().resource_mut::<WorldList>().worlds[0].allow_cheats = true;
    app.update();
    let rows = texts(&mut app);
    assert_eq!(
        rows.iter()
            .filter(|text| text.contains("Cheats allowed"))
            .count(),
        1,
        "{rows:?}"
    );
}

/// Each world says the mode its players start in (ADR 0099), by the words of its name without a text.
#[test]
fn a_world_says_its_mode() {
    let mut app = solo_app();
    app.world_mut().resource_mut::<WorldList>().worlds[0].mode = Some("ns:very_hard".to_owned());
    app.update();
    let rows = texts(&mut app);
    assert!(rows.iter().any(|row| row.contains("Very hard")), "{rows:?}");
}

/// A world where a cheat was used says so instead of "allowed".
#[test]
fn a_world_where_a_cheat_was_used_says_so() {
    let mut app = solo_app();
    {
        let mut list = app.world_mut().resource_mut::<WorldList>();
        list.worlds[0].allow_cheats = true;
        list.worlds[0].cheats_used = true;
    }
    app.update();
    let rows = texts(&mut app);
    assert!(
        rows.iter().any(|text| text.contains("Cheats used")),
        "{rows:?}"
    );
    assert!(
        !rows.iter().any(|text| text.contains("Cheats allowed")),
        "{rows:?}"
    );
}

fn missing(blocks: usize) -> MissingSummary {
    MissingSummary {
        packs: vec![("forest".to_owned(), blocks)],
        blocks: (0..blocks).map(|i| format!("forest:block_{i}")).collect(),
        token: "0123456789ab".to_owned(),
    }
}

/// The Solo screen over a world missing content and one whose removal was interrupted.
fn missing_app() -> App {
    let mut app = solo_app();
    *app.world_mut().resource_mut::<WorldList>() = WorldList {
        worlds: vec![
            world("m", WorldStatus::MissingContent(missing(7))),
            world("r", WorldStatus::RemovalInterrupted),
        ],
        loaded: true,
        busy: false,
        error: None,
    };
    app.update();
    app
}

/// ADR 0037: a world with missing content says so in its row; its Play opens a panel that
/// names the packs and a few blocks and says what removing them does; Cancel changes nothing,
/// and only "Back up and remove" plays it, with the list's token, once.
#[test]
fn a_world_missing_content_is_played_only_after_its_panel() {
    let mut app = missing_app();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.contains("missing content: 7 blocks from forest (7)")),
        "{:?}",
        texts(&mut app)
    );
    assert!(enabled(&mut app, "play:m"));
    press(&mut app, "play:m");
    assert!(
        app.world().resource::<Requests>().0.is_empty(),
        "nothing yet"
    );
    let shown = texts(&mut app);
    assert!(
        shown.iter().any(|t| t.contains("\"World m\" holds blocks")),
        "{shown:?}"
    );
    assert!(shown.iter().any(|t| t.ends_with("and 2 more")), "{shown:?}");
    assert!(
        shown
            .iter()
            .any(|t| t.contains("A backup of the world is saved first"))
    );
    assert!(
        button(&mut app, "play:m").is_none(),
        "the panel replaces the list"
    );

    press(&mut app, "cancel-remove-missing");
    assert!(app.world().resource::<Requests>().0.is_empty());
    assert!(button(&mut app, "play:m").is_some(), "the list is back");

    press(&mut app, "play:m");
    let confirm = button(&mut app, "confirm-remove-missing").unwrap();
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: confirm });
    app.world_mut()
        .trigger(bevy::ui_widgets::Activate { entity: confirm });
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::PlayRemovingMissing {
            id: "m".to_owned(),
            token: "0123456789ab".to_owned(),
        }]
    );
}

/// A world whose spawn chunks cannot be read says so in its row; its Play opens a
/// panel that says what a repair loses; Cancel changes nothing, and only "Back up and repair"
/// plays it, with the list's token, once.
#[test]
fn a_world_with_a_damaged_spawn_is_played_only_after_its_panel() {
    let mut app = solo_app();
    let damaged = DamagedSummary {
        chunks: 3,
        token: "0123456789ab".to_owned(),
    };
    app.world_mut().resource_mut::<WorldList>().worlds =
        vec![world("d", WorldStatus::DamagedSpawn(damaged))];
    app.update();
    let rows = texts(&mut app);
    assert!(
        rows.iter()
            .any(|text| text.contains("3 chunks around the spawn point cannot be read")),
        "{rows:?}"
    );
    press(&mut app, "play:d");
    assert!(
        app.world().resource::<Requests>().0.is_empty(),
        "nothing yet"
    );
    let shown = texts(&mut app);
    assert!(
        shown
            .iter()
            .any(|t| t.contains("what was built there is lost")),
        "{shown:?}"
    );
    // And the ways that lose nothing.
    assert!(
        shown
            .iter()
            .any(|t| t.contains("earlier version") && t.contains("world.sqlite-wal")),
        "{shown:?}"
    );
    press(&mut app, "cancel-repair");
    assert!(app.world().resource::<Requests>().0.is_empty());

    press(&mut app, "play:d");
    let confirm = button(&mut app, "confirm-repair").unwrap();
    for _ in 0..2 {
        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: confirm });
    }
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::PlayRegeneratingSpawn {
            id: "d".to_owned(),
            token: "0123456789ab".to_owned(),
        }]
    );
}

/// An interrupted removal resumes on Play, without a panel.
#[test]
fn an_interrupted_removal_plays_without_asking() {
    let mut app = missing_app();
    assert!(
        texts(&mut app)
            .iter()
            .any(|text| text.contains("interrupted: resumes on Play"))
    );
    press(&mut app, "play:r");
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::Play("r".to_owned())]
    );
}

/// However many worlds there are, the buttons under them stay on screen, whole and below the
/// list, which scrolls: they were pushed out of it, with no way to reach them.
#[test]
fn the_buttons_stay_on_screen_under_a_long_list() {
    let mut app = solo_app();
    add_layout(&mut app, UVec2::new(1280, 720));
    app.world_mut().resource_mut::<WorldList>().worlds = (0..30)
        .map(|id| world(&id.to_string(), WorldStatus::Ready))
        .collect();
    app.update();
    let shown = |app: &mut App, name: &str| {
        let entity = button(app, name).unwrap();
        bounds(app, entity)
    };
    let world = app.world_mut();
    let list = world
        .query_filtered::<Entity, With<MenuScroll>>()
        .single(world)
        .unwrap();
    let list_at = bounds(&app, list);
    assert!(list_at.min.y >= 0.0, "{list_at:?}");
    let (first, second) = (shown(&mut app, "play:0"), shown(&mut app, "play:1"));
    assert!(first.min.y >= list_at.min.y && first.max.y <= second.min.y);
    let (new_world, back) = (shown(&mut app, "new-world"), shown(&mut app, "back"));
    assert!(
        list_at.max.y <= new_world.min.y,
        "{list_at:?} {new_world:?}"
    );
    assert!(
        new_world.max.y <= back.min.y && back.max.y <= 720.0,
        "{back:?}"
    );
    let node = app.world().get::<ComputedNode>(list).unwrap();
    assert!(node.content_size().y > node.size().y, "it scrolls");
}

/// A world an older generator made says so in its row; its Play opens a panel that says what is kept
/// and what changes; Cancel changes nothing, and only "Back up and play" plays it, with the list's
/// token, once. Failed before: such a world could not be played at all.
#[test]
fn a_world_of_an_older_generator_is_played_only_after_its_panel() {
    let mut app = solo_app();
    let land = NewLandSummary {
        token: "0123456789ab".to_owned(),
    };
    app.world_mut().resource_mut::<WorldList>().worlds =
        vec![world("o", WorldStatus::NewLand(land))];
    app.update();
    let rows = texts(&mut app);
    assert!(
        rows.iter()
            .any(|text| text.contains("an older version of the game")),
        "{rows:?}"
    );
    press(&mut app, "play:o");
    assert!(
        app.world().resource::<Requests>().0.is_empty(),
        "nothing yet"
    );
    let shown = texts(&mut app);
    for said in ["explored or built stays", "a seam", "a backup of the world"] {
        assert!(shown.iter().any(|t| t.contains(said)), "{said}: {shown:?}");
    }
    press(&mut app, "cancel-new-land");
    assert!(app.world().resource::<Requests>().0.is_empty());
    assert!(button(&mut app, "play:o").is_some(), "the list is back");

    press(&mut app, "play:o");
    let confirm = button(&mut app, "confirm-new-land").unwrap();
    for _ in 0..2 {
        app.world_mut()
            .trigger(bevy::ui_widgets::Activate { entity: confirm });
    }
    app.update();
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::PlayWithNewLand {
            id: "o".to_owned(),
            token: "0123456789ab".to_owned(),
        }]
    );
}
