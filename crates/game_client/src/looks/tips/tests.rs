//! When a tip shows and when it goes, on a clock of the test's; then where it stands.

use bevy::ecs::system::RunSystemOnce;
use bevy::time::TimeUpdateStrategy;
use bevy::ui::InteractionDisabled;

use super::*;
use crate::ui::test_support::{
    WINDOWS, add_layout, add_widgets, bounds, focus_on, named, show_in, tap, wear_shipped,
};

fn entity(number: u32) -> Entity {
    Entity::from_raw_u32(number).unwrap()
}

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

#[test]
fn the_last_to_move_has_the_tip() {
    let (a, b) = (Some(entity(1)), Some(entity(2)));
    let mut resting = Resting::default();
    assert_eq!(resting.step(a, None, false, ms(0)), None);
    assert_eq!(resting.step(a, None, false, ms(499)), None);
    assert_eq!(resting.step(a, None, false, ms(500)), a);
    // The keyboard goes elsewhere, by a key, while the pointer stays where it was left.
    assert_eq!(resting.step(a, b, true, ms(600)), None);
    assert_eq!(resting.step(a, b, false, ms(1_100)), b);
    // A key that goes nowhere takes it away for good.
    assert_eq!(resting.step(a, b, true, ms(1_200)), None);
    assert_eq!(resting.step(a, b, false, ms(9_000)), None);
    // The pointer moves again: to another, to none, and back.
    assert_eq!(resting.step(b, b, false, ms(9_100)), None, "the same one");
    assert_eq!(resting.step(None, b, false, ms(9_200)), None);
    assert_eq!(resting.step(a, b, false, ms(9_300)), None);
    assert_eq!(resting.step(a, b, false, ms(9_800)), a);
}

/// A page with, at its bottom, two buttons of a row whose item has the value `status`: the second is disabled and says
/// it.
fn page(status: &str) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins).init_resource::<Texts>();
    add_widgets(&mut app);
    app.add_plugins(super::plugin);
    app.init_resource::<Pointer>()
        .add_systems(Update, point.before(crate::schedule::ClientSet::Motion));
    app.insert_resource(TimeUpdateStrategy::ManualDuration(ms(100)));
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    let status = status.to_owned();
    app.world_mut()
        .run_system_once(
            move |sources: Sources<'_>, mut commands: Commands<'_, '_>| {
                let parts = sources.parts();
                let menu = parts.menus.0.get("title").unwrap();
                let act = |button: &mut EntityCommands<'_>, action: &str, _: Option<&Item>| {
                    if action == "play" {
                        button.insert(InteractionDisabled);
                    }
                    true
                };
                let mut builder = Builder {
                    parts,
                    facts: Facts {
                        act: &act,
                        ..Facts::quiet(Color::NONE)
                    },
                    look: &menu.look,
                    pack: &menu.pack,
                    focused: false,
                    over_game: false,
                    gauges: None,
                    pixels: OF_MENUS,
                };
                let row: Element = ron::from_str(
                    r#"(kind: Panel, children: [
                        (kind: Button(on_click: [Do("other")]), tip: Some(Text("mossholm.solo.reverse_tip"))),
                        (kind: Button(on_click: [Do("play")]), tip: Some(Value("status"))),
                        (kind: Text(value: Some("status"))),
                    ])"#,
                )
                .unwrap();
                let item = Item {
                    values: vec![("status", status.clone())],
                    ..Item::default()
                };
                let within = Within {
                    item: Some(&item),
                    row: true,
                    ..Within::default()
                };
                let root = Node {
                    width: percent(100),
                    height: vh(100),
                    align_items: AlignItems::End,
                    ..default()
                };
                commands.spawn(root).with_children(|root| {
                    builder.element(root, &row, within);
                });
            },
        )
        .unwrap();
    app.update();
    app
}

fn tips(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut tips = world.query::<&super::Shown>();
    tips.iter(world).map(|tip| tip.words.clone()).collect()
}

/// What the pointer is on: Bevy's picking, without a pointer, says nothing is.
#[derive(Resource, Default)]
struct Pointer(Option<Entity>);

fn point(pointer: Res<'_, Pointer>, mut commands: Commands<'_, '_>) {
    if let Some(entity) = pointer.0 {
        commands.entity(entity).try_insert(Hovered(true));
    }
}

fn hover(app: &mut App, name: &str) {
    let button = named(app, name);
    app.insert_resource(Pointer(Some(button)));
}

fn wait(app: &mut App) {
    for _ in 0..8 {
        app.update();
    }
}

#[test]
fn a_disabled_button_says_why_and_any_key_takes_it_away() {
    let mut app = page("open in another game");
    hover(&mut app, "play");
    app.update();
    assert!(tips(&mut app).is_empty(), "not at once");
    wait(&mut app);
    assert_eq!(tips(&mut app), ["open in another game"]);
    tap(&mut app, KeyCode::ShiftLeft);
    app.update();
    assert!(tips(&mut app).is_empty());
    wait(&mut app);
    assert!(tips(&mut app).is_empty(), "the pointer did not move");

    // By the keyboard, once it is seen where it is.
    let other = named(&mut app, "other");
    app.world_mut().resource_mut::<InputFocusVisible>().0 = true;
    focus_on(&mut app, other);
    wait(&mut app);
    assert_eq!(tips(&mut app), ["Turns the order round"]);
    // It takes no click.
    let world = app.world_mut();
    let mut shown = world.query_filtered::<&Pickable, With<super::Shown>>();
    assert_eq!(*shown.single(world).unwrap(), Pickable::IGNORE);
}

/// A value with nothing to say has no tip; one written anew where it is shows the new words.
#[test]
fn a_tip_says_what_its_item_says_now() {
    let mut app = page("");
    hover(&mut app, "play");
    wait(&mut app);
    assert!(tips(&mut app).is_empty());
    let world = app.world_mut();
    let mut values = world.query::<(&MenuValue, &mut Text)>();
    show_value(&mut values.query_mut(world), "status", "damaged");
    wait(&mut app);
    assert_eq!(tips(&mut app), ["damaged"]);

    // The element goes, and its tip with it.
    let button = named(&mut app, "play");
    app.world_mut().despawn(button);
    app.update();
    app.update();
    assert!(tips(&mut app).is_empty());
}

#[test]
fn a_tip_is_whole_in_every_window() {
    let long = "missing content: 1200 blocks from a_pack, another_pack and a_third_one ".repeat(3);
    let mut app = page(&long);
    hover(&mut app, "play");
    wait(&mut app);
    for size in WINDOWS {
        show_in(&mut app, size, 1.0);
        let window = Rect::from_corners(Vec2::ZERO, size.as_vec2()).inflate(1.0);
        let world = app.world_mut();
        let mut shown = world.query_filtered::<Entity, With<super::Shown>>();
        let tip = shown.single(world).unwrap();
        assert_eq!(
            world.get::<Visibility>(tip),
            Some(&Visibility::Inherited),
            "{size}"
        );
        let place = bounds(&app, tip);
        assert!(!place.is_empty(), "{size}");
        assert!(
            window.contains(place.min) && window.contains(place.max),
            "{size}: {place:?}"
        );
    }
}
