//! The list of the player's statuses: which are in it, when it is built again, the time left of each.

use std::sync::Arc;

use game_content::status_looks::StatusLook;
use game_protocol::{BoundedList, ContentName};
use game_sim::{BodyChange, HandsChange};

use super::*;
use crate::app_state::AppState;
use crate::content::default_content_dir;
use crate::ui::places::Form;

const S: u32 = TICK_HZ;

fn look(harmful: bool, hidden: bool) -> Arc<StatusLook> {
    Arc::new(StatusLook {
        harmful,
        hidden,
        ..StatusLook::default()
    })
}

/// In game, with the shipped list, and a player with no status.
fn app() -> (App, Entity) {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        crate::app_state::plugin,
        crate::ui::theme::plugin,
        crate::hud::plugin,
        crate::statuses::plugin,
    ))
    .add_message::<crate::skies::looks::ReadAgain>()
    .init_resource::<crate::skies::looks::WorldPacks>()
    .init_resource::<crate::player::camera::Lean>()
    .init_resource::<Texts>()
    .init_resource::<Tick>()
    .add_sub_state::<ClientPhase>();
    let (menus, _, problems) = looks::load(&default_content_dir());
    assert!(problems.is_empty(), "{problems:?}");
    let statuses = [
        ("a:bad", look(true, false)),
        ("a:good", look(false, false)),
        ("a:secret", look(false, true)),
    ];
    let known = StatusLooks {
        statuses: statuses.map(|(name, look)| (name.to_owned(), look)).into(),
        ..StatusLooks::default()
    };
    app.insert_resource(menus).insert_resource(Looks(known));
    app.update();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    let player = app
        .world_mut()
        .spawn((LocalPlayer, Statuses::default(), MoveAbilities::default()))
        .id();
    app.update();
    (app, player)
}

fn has(app: &mut App, player: Entity, statuses: &[(&str, u8, Option<u32>)]) {
    let statuses = (statuses.iter())
        .map(|&(name, times, until)| Status {
            name: ContentName::new(name).unwrap(),
            times,
            until,
            body: BodyChange::default(),
            hands: HandsChange::default(),
        })
        .collect();
    let statuses = Statuses(BoundedList::new(statuses).unwrap());
    app.world_mut().entity_mut(player).insert(statuses);
}

/// Whether `entity` is in the list as it is where there is room for it: it has a shorter form too, built beside.
fn is_whole(world: &World, entity: Entity) -> bool {
    let mut above = std::iter::successors(Some(entity), |&at| Some(world.get::<ChildOf>(at)?.0));
    !above
        .find_map(|at| world.get::<Form>(at))
        .expect("in a form of the list")
        .short
}

/// What the list says of each status, by its name: `name`, `times`, `time`.
fn said(app: &mut App) -> Vec<(String, String, String)> {
    let mut texts = (app.world_mut()).query::<(Entity, &OfItem, &MenuValue, &Text)>();
    let world = app.world();
    let mut found: Vec<_> = texts
        .iter(world)
        .filter(|(entity, ..)| is_whole(world, *entity))
        .map(|(_, of, value, text)| (of.0.clone(), value.0.clone(), text.0.clone()))
        .collect();
    found.sort();
    found
}

fn list(app: &mut App) -> Option<Entity> {
    let mut lists = app.world_mut().query_filtered::<Entity, With<Listed>>();
    lists.single(app.world()).ok()
}

fn of(item: &str, value: &str, words: &str) -> (String, String, String) {
    (item.to_owned(), value.to_owned(), words.to_owned())
}

#[test]
fn each_status_is_listed_with_the_time_left_of_it() {
    let (mut app, player) = app();
    assert_eq!(list(&mut app), None);
    let held = [
        ("a:bad", 1, Some(65 * S)),
        ("a:good", 3, None),
        ("a:secret", 1, None),
        ("a:unknown", 1, Some(5 * S)),
    ];
    has(&mut app, player, &held);
    app.update();
    let expected = [
        of("a:bad", "name", "bad"),
        of("a:bad", "time", "1:05"),
        of("a:good", "name", "good"),
        of("a:good", "times", "x3"),
        of("a:unknown", "name", "unknown"),
        of("a:unknown", "time", "0:05"),
    ];
    assert_eq!(said(&mut app), expected);

    // Time passes on the same list.
    let built = list(&mut app);
    app.insert_resource(Tick(S + 1));
    app.update();
    assert_eq!(list(&mut app), built);
    assert!(said(&mut app).contains(&of("a:bad", "time", "1:04")));
    // One is over by itself, whatever the server is yet to say.
    app.insert_resource(Tick(5 * S));
    app.update();
    assert!(said(&mut app).iter().all(|(id, ..)| id != "a:unknown"));
    assert_ne!(list(&mut app), built);
}

#[test]
fn only_an_icon_about_to_end_blinks() {
    let (mut app, player) = app();
    let held = [("a:bad", 1, Some(60 * S)), ("a:good", 1, None)];
    has(&mut app, player, &held);
    app.update();
    let faded = |app: &mut App| {
        let mut icons = app
            .world_mut()
            .query::<(&OfItem, &Blinks, &mut ImageNode)>();
        let mut found = Vec::new();
        for (of, _, mut icon) in icons.iter_mut(app.world_mut()) {
            // Another alpha than any it would have by itself: only what is kept in step loses it.
            found.push((of.0.clone(), icon.color.alpha()));
            icon.color.set_alpha(0.1);
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found
    };
    faded(&mut app);
    app.update();
    // In the whole form of the list and in the short one.
    let whole = ["a:bad", "a:bad", "a:good", "a:good"].map(|name| (name.to_owned(), 1.0));
    assert_eq!(faded(&mut app), whole);
    for (moment, alpha) in [(0.0, 1.0), (0.5, BLINK_LEAST), (1.0, 1.0)] {
        assert!((blink(moment) - alpha).abs() < 1e-6, "{moment}");
    }
}

#[test]
fn nothing_is_listed_of_the_dead_nor_out_of_the_game() {
    let (mut app, player) = app();
    has(&mut app, player, &[("a:good", 1, None)]);
    app.update();
    assert!(list(&mut app).is_some());
    let inert = |app: &mut App, inert| {
        let mut player = app.world_mut().entity_mut(player);
        player.get_mut::<MoveAbilities>().unwrap().inert = inert;
        app.update();
    };
    inert(&mut app, true);
    assert_eq!(list(&mut app), None);
    inert(&mut app, false);
    assert!(list(&mut app).is_some());
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Title);
    app.update();
    assert_eq!(list(&mut app), None);
}

#[test]
fn a_time_is_read_in_minutes_and_its_last_second_counts() {
    for (ticks, words) in [
        (1, "0:01"),
        (S, "0:01"),
        (S + 1, "0:02"),
        (60 * S, "1:00"),
        (3_725 * S, "1:02:05"),
    ] {
        assert_eq!(written(ticks), words, "{ticks}");
    }
}
