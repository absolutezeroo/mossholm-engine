//! The Solo screen headless: the rows from a `WorldList`, Play asked once, Delete only after
//! its confirmation, every action waiting while the binary is busy.

use std::time::{Duration, SystemTime};

use bevy::input_focus::{FocusCause, InputFocus, InputFocusVisible};
use bevy::picking::hover::Hovered;
use bevy::text::EditableText;
use bevy::ui::{InteractionDisabled, Pressed};

use super::super::title::tests::{Requests, button, menu_app, press, screen, texts};
use super::*;
use crate::ui::button::UiButton;
use crate::ui::test_support::{
    WINDOWS, add_layout, add_layout_of_menus, assert_reachable, bounds, show_in, wear_shipped,
};
use crate::ui::text_field::replace;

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
        preview: None,
    }
}

/// The Solo screen over three worlds: ready, locked, partly deleted.
fn solo_app() -> App {
    let mut app = menu_app(true, None);
    open_solo(&mut app);
    app
}

/// Goes from the title to Solo, with three worlds in its list.
fn open_solo(app: &mut App) {
    press(app, "solo");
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
    let mut app = menu_app(true, None);
    // Before Solo and its search: Bevy's interface is added before the first field of text.
    add_layout(&mut app, UVec2::new(1280, 720));
    open_solo(&mut app);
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

/// Solo over three worlds, as a pack `other` lays it out: the engine's file with `from` as `to`, and
/// textures named as in no pack of ours. The pack is read from a folder, as the game does.
fn restyled(test: &str, replaced: &[(&str, &str)]) -> App {
    let dir = std::env::temp_dir().join(format!("game_client_{test}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let engine = game_content::pack::ENGINE_PACK_ID;
    let mut look =
        include_str!("../../../../../content/mossholm/assets/ui/menus/solo.ron").to_owned();
    for (from, to) in replaced {
        assert!(look.contains(from), "no `{from}`");
        look = look.replace(from, to);
    }
    for id in [engine, "other"] {
        let gui = dir.join(id).join("assets/textures/gui");
        std::fs::create_dir_all(&gui).unwrap();
        let manifest = format!(r#"(id: "{id}", version: "1.0.0", api_version: 1)"#);
        std::fs::write(dir.join(id).join("pack.ron"), manifest).unwrap();
    }
    let other = dir.join("other/assets");
    for name in ["plank", "plank_lit", "plank_down", "ash"] {
        ::image::RgbaImage::new(12, 12)
            .save(other.join(format!("textures/gui/{name}.png")))
            .unwrap();
    }
    std::fs::create_dir_all(other.join("ui/menus")).unwrap();
    std::fs::write(other.join("ui/menus/solo.ron"), look).unwrap();
    let (menus, _, errors) = crate::looks::load(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(errors, Vec::<String>::new());
    assert_eq!(menus.0["solo"].pack, "other");

    let mut app = menu_app(true, None);
    // The buttons' states are painted by the kit, which these menus alone have not.
    app.add_plugins(bevy::asset::AssetPlugin::default())
        .add_plugins(crate::ui::button::plugin)
        .init_asset::<Image>()
        .insert_resource(menus);
    press(&mut app, "solo");
    app.update();
    *app.world_mut().resource_mut::<WorldList>() = WorldList {
        worlds: vec![
            world("a", WorldStatus::Ready),
            world("b", WorldStatus::Locked),
        ],
        loaded: true,
        ..WorldList::default()
    };
    app.update();
    app.update();
    app.world_mut().resource_mut::<Requests>().0.clear();
    app
}

const PLAY: &str = r#"Button(on_click: [Do("play")])"#;

fn picture_of(app: &mut App, name: &str) -> Option<String> {
    let entity = button(app, name).unwrap();
    let picture = app.world().get::<ImageNode>(entity)?;
    Some(picture.image.path().expect("a file").to_string())
}

fn colour_of(app: &mut App, name: &str) -> Color {
    let entity = button(app, name).unwrap();
    app.world().get::<BackgroundColor>(entity).unwrap().0
}

/// Failed before: a menu took `textures` and drew none of them.
#[test]
fn play_shows_the_textures_of_its_states_and_asks_once() {
    let textures = r#"slice: 4, kind: Button(on_click: [Do("play")], textures: (
        normal: "plank", hover: "plank_lit", pressed: "plank_down", disabled: "ash"))"#;
    let mut app = restyled("states", &[(format!("kind: {PLAY}").as_str(), textures)]);
    let file = |name: &str| Some(format!("other/assets/textures/gui/{name}.png"));
    assert_eq!(picture_of(&mut app, "play:a"), file("plank"));
    assert_eq!(
        picture_of(&mut app, "play:b"),
        file("ash"),
        "open elsewhere"
    );
    let play = button(&mut app, "play:a").unwrap();
    app.world_mut().entity_mut(play).insert(Hovered(true));
    app.update();
    assert_eq!(picture_of(&mut app, "play:a"), file("plank_lit"));
    app.world_mut().entity_mut(play).insert(Pressed);
    app.update();
    assert_eq!(picture_of(&mut app, "play:a"), file("plank_down"));
    assert_eq!(button(&mut app, "play:a"), Some(play), "never built again");
    press(&mut app, "play:a");
    press(&mut app, "play:a");
    assert_eq!(
        app.world().resource::<Requests>().0,
        [SoloRequest::Play("a".to_owned())]
    );
}

/// A pack written before a menu's button took `textures`: its image stays, over the theme's colours.
#[test]
fn a_pack_without_textures_is_drawn_as_before() {
    let image = format!(r#"image: "plank", slice: 4, kind: {PLAY}"#);
    let mut app = restyled(
        "image",
        &[(format!("kind: {PLAY}").as_str(), image.as_str())],
    );
    let theme = app.world().resource::<crate::ui::theme::UiTheme>().clone();
    let plank = Some("other/assets/textures/gui/plank.png".to_owned());
    for (name, picture) in [("play:a", plank), ("delete:a", None)] {
        assert_eq!(picture_of(&mut app, name), picture);
        assert_eq!(colour_of(&mut app, name), theme.button);
        let entity = button(&mut app, name).unwrap();
        app.world_mut().entity_mut(entity).insert(Hovered(true));
        app.update();
        assert_eq!(picture_of(&mut app, name), picture, "{name} hovered");
        assert_eq!(colour_of(&mut app, name), theme.button_hovered);
    }
}

/// One of each status.
fn every_status() -> Vec<WorldStatus> {
    vec![
        WorldStatus::Ready,
        WorldStatus::Locked,
        WorldStatus::Unreadable("damaged".to_owned().into()),
        WorldStatus::PartlyDeleted,
        WorldStatus::MissingContent(missing(2)),
        WorldStatus::RemovalInterrupted,
        WorldStatus::DamagedSpawn(DamagedSummary {
            chunks: 2,
            token: "t".to_owned(),
        }),
        WorldStatus::NewLand(NewLandSummary {
            token: "t".to_owned(),
        }),
    ]
}

/// What a row may ask of its world agrees with what its buttons do, and is one of the cases the looks
/// are checked against.
#[test]
fn the_conditions_of_a_world_are_those_of_its_buttons() {
    let solo = (game_content::screens::MENUS.iter())
        .find(|spec| spec.name == "solo")
        .unwrap();
    let worlds = solo
        .lists
        .iter()
        .find(|list| list.name == "worlds")
        .unwrap();
    for status in every_status() {
        let world = world("a", status);
        let holds = conditions(&world, false);
        assert!(worlds.cases.contains(&holds.as_slice()), "{holds:?}");
        let (does, enabled) = play(&world, true);
        let asks = !matches!(does, SoloAction::Play(_));
        assert_eq!(holds.contains(&"can-play"), enabled, "{holds:?}");
        assert_eq!(holds.contains(&"asks"), asks, "{holds:?}");
        let locked = world.status == WorldStatus::Locked;
        assert_eq!(holds.contains(&"can-delete"), !locked, "{holds:?}");
    }
}

/// Allowed and used are two facts, each told, and what is not known is left out.
#[test]
fn a_world_says_each_thing_apart() {
    let texts = crate::texts::Texts::default();
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
    let mut world = world("a", WorldStatus::Ready);
    let names = |world: &WorldEntry| -> Vec<&'static str> {
        let values = values(world, now, &texts);
        values.into_iter().map(|(name, _)| name).collect()
    };
    assert_eq!(names(&world), ["name", "details"], "nothing known");
    world.allow_cheats = true;
    world.cheats_used = true;
    world.last_played = Some(now);
    world.mode = Some("ns:hard".to_owned());
    world.packs = vec!["Forest".to_owned()];
    world.status = WorldStatus::Locked;
    assert_eq!(
        names(&world),
        [
            "name",
            "details",
            "last-played",
            "mode",
            "packs",
            "cheats-allowed",
            "cheats-used",
            "status"
        ]
    );
    assert_eq!(
        conditions(&world, true),
        ["blocked", "has-preview", "cheats-allowed", "cheats-used"]
    );
}

/// A pack may leave out the button of a world that cannot be played, and word its trouble apart.
#[test]
fn a_row_shows_what_holds_of_its_world() {
    let hidden = format!(r#"visible_if: "can-play", kind: {PLAY}"#);
    let mut app = restyled(
        "conditions",
        &[
            (format!("kind: {PLAY}").as_str(), hidden.as_str()),
            (
                r#"(kind: Text(value: "details", size: 16))"#,
                r#"(visible_if: "blocked", kind: Text(value: "status"))"#,
            ),
        ],
    );
    assert!(button(&mut app, "play:a").is_some());
    assert!(button(&mut app, "play:b").is_none(), "open elsewhere");
    assert!(button(&mut app, "delete:b").is_some());
    let rows = texts(&mut app);
    let locked = rows.iter().filter(|text| *text == "open in another game");
    assert_eq!(locked.count(), 1, "{rows:?}");
    app.world_mut().resource_mut::<WorldList>().worlds[1].status = WorldStatus::Ready;
    app.update();
    assert!(button(&mut app, "play:b").is_some(), "closed there");
}

/// A world with a picture shows a texture of the pack until it is read, one without always; a picture
/// refused is as if there were none, and no row is gone.
#[test]
fn a_row_has_a_picture_of_its_world_or_what_stands_for_it() {
    use crate::previews::{Previewed, WorldPreviews};
    let details = r#"(kind: Text(value: "details", size: 16))"#;
    let picture = format!(
        r#"{details},
        (kind: Preview(fallback: ["plank"]), layout: (width: Px(128), height: Px(72))),
        (visible_if: "has-preview", kind: Text(value: "name"))"#
    );
    let mut app = restyled("preview", &[(details, picture.as_str())]);
    let previewed = |app: &mut App| -> Vec<String> {
        let world = app.world_mut();
        let mut rows = world.query::<(&Previewed, &ImageNode)>();
        rows.iter(world)
            .map(|(row, image)| {
                assert!(image.image.path().unwrap().to_string().contains("plank"));
                row.key.id.clone()
            })
            .collect()
    };
    let named = |app: &mut App| {
        let rows = texts(app);
        rows.iter().filter(|text| *text == "World a").count()
    };
    assert_eq!(previewed(&mut app), Vec::<String>::new(), "old worlds");
    assert_eq!(named(&mut app), 1);

    let stamp = PreviewStamp {
        modified: None,
        bytes: 9,
    };
    app.world_mut().resource_mut::<WorldList>().worlds[0].preview = Some(stamp);
    app.update();
    assert_eq!(previewed(&mut app), ["a"]);
    assert_eq!(named(&mut app), 2, "has-preview");

    // What would read it says it is damaged.
    let key = PreviewKey {
        id: "a".to_owned(),
        stamp,
    };
    let mut previews = app.world_mut().resource_mut::<WorldPreviews>();
    previews.expect(key.clone());
    previews.answer(key, Err("damaged".to_owned()));
    app.update();
    app.update();
    assert_eq!(previewed(&mut app), Vec::<String>::new());
    assert_eq!(named(&mut app), 1);
    assert!(button(&mut app, "play:a").is_some());
}

/// Solo as the packs of the content folder lay it out, over thirty worlds.
fn shipped_solo() -> App {
    let mut app = menu_app(true, None);
    add_layout_of_menus(&mut app);
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    press(&mut app, "solo");
    app.update();
    let mut worlds: Vec<WorldEntry> = (0..30)
        .map(|id| world(&id.to_string(), WorldStatus::Ready))
        .collect();
    worlds[0].name = "A long name for a world that was played for years".to_owned();
    *app.world_mut().resource_mut::<WorldList>() = WorldList {
        worlds,
        loaded: true,
        ..WorldList::default()
    };
    // The list shows them.
    app.update();
    app
}

fn at(app: &mut App, name: &str) -> Rect {
    let entity = button(app, name).unwrap_or_else(|| panic!("no button `{name}`"));
    bounds(app, entity)
}

fn column_of_worlds(app: &mut App) -> Entity {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<MenuScroll>>()
        .single(world)
        .unwrap()
}

/// In each window, at each size the player may choose: New world, Back and the buttons of every row can
/// be used, and the actions are beside the list or above it.
#[test]
fn every_action_is_in_the_window_or_in_the_list() {
    let mut app = shipped_solo();
    for size in WINDOWS {
        for factor in [0.5, 1.0, 1.5] {
            show_in(&mut app, size, factor);
            let case = format!("{size} at {factor}");
            assert_reachable(&mut app, &case);
            let column = column_of_worlds(&mut app);
            let list = bounds(&app, column);
            let first = at(&mut app, "play:0");
            assert!(
                first.min.y >= list.min.y && first.max.y <= list.max.y,
                "{case}"
            );
            if factor == 1.0 {
                let beside = size != UVec2::new(640, 360) && size != UVec2::new(800, 900);
                let new_world = at(&mut app, "new-world");
                assert_eq!(new_world.max.x <= list.min.x, beside, "{case}");
                assert_eq!(new_world.max.y <= list.min.y, !beside, "{case}");
            }
        }
    }
}

/// The answers of a question too, in sight without scrolling in the smallest window.
#[test]
fn a_question_can_be_answered_in_a_small_window() {
    let mut app = shipped_solo();
    press(&mut app, "delete:0");
    show_in(&mut app, UVec2::new(640, 360), 1.0);
    assert_reachable(&mut app, "the question");
    let column = column_of_worlds(&mut app);
    let list = bounds(&app, column);
    for name in ["confirm-delete", "cancel-delete"] {
        let place = at(&mut app, name);
        assert!(place.max.y <= list.max.y, "{name}: {place:?} {list:?}");
    }
}

/// Across the widths where Solo turns, again and again: one width, one layout, of the same nodes; the
/// focus where it was and in sight, and the list where the player scrolled it.
#[test]
fn solo_turns_without_building_anything_again() {
    let mut app = shipped_solo();
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    let column = column_of_worlds(&mut app);
    let names = ["new-world", "back", "play:5", "delete:5"];
    let all = |app: &mut App| names.map(|name| button(app, name).unwrap());
    let built = all(&mut app);
    app.world_mut()
        .get_mut::<ScrollPosition>(column)
        .unwrap()
        .0
        .y = 40.0;
    let mut seen = std::collections::BTreeMap::new();
    let mut sides = std::collections::BTreeSet::new();
    // At a scale of 0.8 the content is 94 % of a room of width / 0.8, less 44: 900 at 803.5.
    for width in [1280, 804, 803, 804, 803, 720, 803, 1280, 720, 804].repeat(3) {
        show_in(&mut app, UVec2::new(width, 720), 1.0);
        let places = names.map(|name| at(&mut app, name));
        assert_eq!(*seen.entry(width).or_insert(places), places, "{width}");
        assert_eq!(all(&mut app), built, "{width}: built again");
        assert_eq!(
            app.world().get::<ScrollPosition>(column).unwrap().0.y,
            40.0,
            "{width}"
        );
        let list = bounds(&app, column);
        let above = places[0].max.y <= list.min.y;
        assert_eq!(above, width <= 803, "{width}");
        sides.insert(above);
    }
    assert_eq!(sides.len(), 2, "it turned");

    let focused = button(&mut app, "delete:5").unwrap();
    app.world_mut().resource_mut::<InputFocusVisible>().0 = true;
    app.world_mut()
        .resource_mut::<InputFocus>()
        .set(focused, FocusCause::Navigated);
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    for width in [720, 1280, 720] {
        show_in(&mut app, UVec2::new(width, 720), 1.0);
        assert_eq!(
            app.world().resource::<InputFocus>().get(),
            Some(focused),
            "{width}"
        );
        let (list, place) = (bounds(&app, column), bounds(&app, focused));
        assert!(
            place.min.y >= list.min.y - 1.0 && place.max.y <= list.max.y + 1.0,
            "{width}: {place:?} in {list:?}"
        );
    }
}

/// Types `text` in the search, in the place of what is there, as Bevy's text system would.
fn look_for(app: &mut App, text: &str) {
    let world = app.world_mut();
    let mut fields = world.query_filtered::<&mut EditableText, With<SearchField>>();
    replace(&mut fields.single_mut(world).unwrap(), text);
    app.update();
}

fn search_field(app: &mut App) -> Entity {
    let world = app.world_mut();
    let mut fields = world.query_filtered::<Entity, With<SearchField>>();
    fields.single(world).unwrap()
}

/// The worlds of the list from the first, each with the entity of its Play.
fn rows(app: &mut App) -> Vec<(String, Entity)> {
    let column = column_of_worlds(app);
    let world = app.world_mut();
    let mut children = world.query::<&Children>();
    let mut buttons = world.query::<&UiButton>();
    let (children, buttons) = (children.query(world), buttons.query(world));
    children
        .iter_descendants_depth_first(column)
        .filter_map(|entity| {
            let name = buttons.get(entity).ok()?.name.strip_prefix("play:")?;
            Some((name.to_owned(), entity))
        })
        .collect()
}

fn ids(app: &mut App) -> Vec<String> {
    rows(app).into_iter().map(|(id, _)| id).collect()
}

fn says(app: &mut App, words: &str) -> bool {
    texts(app).iter().any(|text| text == words)
}

#[test]
fn a_search_leaves_what_it_finds_and_nothing_else_moves() {
    let mut app = solo_app();
    let (field, new_world) = (search_field(&mut app), button(&mut app, "new-world"));
    assert!(!enabled(&mut app, "clear-search"), "nothing to empty");
    look_for(&mut app, "WORLD  b");
    assert_eq!(ids(&mut app), ["b"]);
    assert!(says(&mut app, "1 of 3"));
    assert!(enabled(&mut app, "clear-search"));
    assert_eq!(search_field(&mut app), field, "not built again");
    assert_eq!(button(&mut app, "new-world"), new_world);

    // Nothing found is not a list without worlds.
    look_for(&mut app, "zzz");
    let english = crate::texts::Texts::default();
    let (none, no_match) = (
        english.get("mossholm.solo.none"),
        english.get("mossholm.solo.no_match"),
    );
    assert_eq!(ids(&mut app), Vec::<String>::new());
    assert!(says(&mut app, &no_match) && !says(&mut app, &none));
    app.world_mut().resource_mut::<WorldList>().worlds.clear();
    app.update();
    assert!(says(&mut app, &none) && !says(&mut app, &no_match));

    press(&mut app, "clear-search");
    app.update();
    assert!(!enabled(&mut app, "clear-search"));
    assert!(!says(&mut app, "0 of 0"));
}

/// Each letter that leaves the same worlds builds nothing.
#[test]
fn the_same_worlds_found_are_not_built_again() {
    let mut app = solo_app();
    look_for(&mut app, "w");
    let found = rows(&mut app);
    assert_eq!(found.len(), 3);
    for typed in ["wo", "wor", "world"] {
        look_for(&mut app, typed);
        assert_eq!(rows(&mut app), found, "{typed}");
    }
    look_for(&mut app, "world c");
    assert_eq!(ids(&mut app), ["c"]);
}

/// The search stays through a question, a list read again and the creation form; a world made, or the
/// title, ends it.
#[test]
fn a_search_ends_with_a_new_world_or_on_the_title() {
    let mut app = solo_app();
    look_for(&mut app, "world a");
    press(&mut app, "delete:a");
    press(&mut app, "cancel-delete");
    assert_eq!(ids(&mut app), ["a"]);
    let more = world("a2", WorldStatus::Ready);
    app.world_mut()
        .resource_mut::<WorldList>()
        .worlds
        .push(more);
    app.update();
    assert_eq!(ids(&mut app), ["a", "a2"]);

    press(&mut app, "new-world");
    app.update();
    assert_eq!(screen(&app), MenuScreen::CreateWorld);
    let go = |app: &mut App, to: MenuScreen| {
        app.world_mut()
            .resource_mut::<NextState<MenuScreen>>()
            .set(to);
        app.update();
        app.update();
    };
    go(&mut app, MenuScreen::Solo);
    assert_eq!(ids(&mut app), ["a", "a2"], "come back to");

    app.world_mut().trigger(SoloRequest::Create {
        name: "New".to_owned(),
        seed: None,
        allow_cheats: false,
        mode: None,
        on_death: None,
        game: None,
        packs: Vec::new(),
    });
    app.update();
    go(&mut app, MenuScreen::CreateWorld);
    go(&mut app, MenuScreen::Solo);
    assert_eq!(ids(&mut app).len(), 4, "the new one is to be seen");

    look_for(&mut app, "world a");
    go(&mut app, MenuScreen::Main);
    go(&mut app, MenuScreen::Solo);
    assert_eq!(ids(&mut app).len(), 4, "forgotten");
}

/// Without a file to keep it in, the order chosen still counts.
#[test]
fn the_order_is_chosen_and_turned_round() {
    let mut app = solo_app();
    let chooser = {
        let world = app.world_mut();
        let mut choosers = world.query_filtered::<Entity, With<OrderChooser>>();
        choosers.single(world).unwrap()
    };
    assert!(says(&mut app, "Latest first"));
    let trouble = WorldOrder::ALL
        .iter()
        .position(|order| *order == WorldOrder::Trouble)
        .unwrap();
    app.world_mut().trigger(ValueChange {
        source: chooser,
        value: trouble,
        is_final: true,
    });
    app.update();
    app.update();
    assert_eq!(ids(&mut app), ["b", "c", "a"]);
    assert!(says(&mut app, "Trouble first"));
    press(&mut app, "reverse-order");
    app.update();
    assert_eq!(ids(&mut app), ["a", "b", "c"]);
    assert!(says(&mut app, "Trouble last"));
}

/// A search begun half way down shows the first found; emptied, the same world is where it was, even in
/// another order of the list.
#[test]
fn an_emptied_search_goes_back_to_the_same_world() {
    let mut app = shipped_solo();
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    let column = column_of_worlds(&mut app);
    let scrolled = |app: &App| app.world().get::<ScrollPosition>(column).unwrap().0.y;
    let to = at(&mut app, "play:12").min.y - at(&mut app, "play:0").min.y;
    app.world_mut()
        .get_mut::<ScrollPosition>(column)
        .unwrap()
        .0
        .y = to;
    app.update();
    app.update();
    let before = at(&mut app, "play:12");
    look_for(&mut app, "world 2");
    assert_eq!(scrolled(&app), 0.0, "the first found is in sight");
    app.world_mut()
        .resource_mut::<WorldList>()
        .worlds
        .rotate_left(3);
    app.update();
    look_for(&mut app, "");
    for _ in 0..3 {
        app.update();
    }
    let after = at(&mut app, "play:12");
    assert!(
        (after.min.y - before.min.y).abs() <= 1.0,
        "{before:?} {after:?}"
    );
    assert_ne!(scrolled(&app), to, "it is elsewhere in the list");
}

/// What a letter costs with many worlds, layout included, printed for the owner to judge: whether the list has to
/// build only what is in sight (`docs/specs/ui-search.md`).
#[test]
#[ignore = "measurement: run it by hand, with --nocapture"]
fn measure_the_search_over_many_worlds() {
    for count in [100, 1_000, 10_000] {
        let mut app = shipped_solo();
        let worlds: Vec<WorldEntry> = (0..count)
            .map(|id| {
                let mut world = world(&id.to_string(), WorldStatus::Ready);
                world.packs = vec!["Forest".to_owned(), "Rivers".to_owned()];
                world
            })
            .collect();
        let mut timed = |what: &str, run: &mut dyn FnMut(&mut App)| {
            let start = std::time::Instant::now();
            run(&mut app);
            println!("{count:>6} worlds, {what:<28} {:>10.2?}", start.elapsed());
        };
        let mut worlds = Some(worlds);
        timed("the list read", &mut |app| {
            app.world_mut().resource_mut::<WorldList>().worlds = worlds.take().unwrap();
            app.update();
        });
        timed("a frame where nothing changes", &mut |app| app.update());
        timed("a letter that finds all", &mut |app| look_for(app, "w"));
        timed("one more, the same found", &mut |app| look_for(app, "wo"));
        timed("words that find a tenth", &mut |app| {
            look_for(app, "world 9")
        });
        timed("words that find nothing", &mut |app| look_for(app, "zzz"));
        timed("the search emptied", &mut |app| look_for(app, ""));
    }
}
