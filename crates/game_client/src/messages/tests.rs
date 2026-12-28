//! What is told, for how long and how much of it; then on the screen, over a menu that goes on.

use bevy::input_focus::InputFocus;
use bevy::time::TimeUpdateStrategy;

use super::*;
use crate::ui::test_support::{WINDOWS, add_layout, add_widgets, bounds, show_in, wear_shipped};

const fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

fn deleted(name: impl ToString) -> PlayerMessage {
    PlayerMessage::WorldDeleted {
        name: name.to_string(),
    }
}

fn shown(messages: &Messages) -> Vec<PlayerMessage> {
    let shown = messages.shown.iter();
    shown.map(|(message, _)| message.clone()).collect()
}

#[test]
fn three_are_shown_and_the_others_take_their_turn() {
    let mut messages = Messages::default();
    for name in 0..40 {
        messages.tell(deleted(name), seconds(0));
    }
    assert_eq!(shown(&messages), [0, 1, 2].map(deleted));
    messages.step(Duration::from_millis(3_999));
    assert_eq!(shown(&messages), [0, 1, 2].map(deleted));
    let mut told = Vec::new();
    for turn in 1..20 {
        messages.step(seconds(4 * turn));
        told.extend(shown(&messages));
    }
    // Sixteen waited, each for all its time; the rest is left out.
    let expected: Vec<PlayerMessage> = (3..19).map(deleted).collect();
    assert_eq!(told, expected);
}

#[test]
fn one_told_again_stays_longer_and_is_there_once() {
    let mut messages = Messages::default();
    for second in 0..10 {
        messages.tell(deleted("a"), seconds(second));
        messages.step(seconds(second));
        assert_eq!(shown(&messages), [deleted("a")]);
    }
    messages.step(seconds(12));
    assert_eq!(shown(&messages), [deleted("a")]);
    messages.step(seconds(13));
    assert!(messages.shown.is_empty());

    // Nor twice among those that wait.
    for name in ["a", "b", "c", "d", "d", "d"] {
        messages.tell(deleted(name), seconds(20));
    }
    assert_eq!(messages.waiting, [deleted("d")]);
}

#[test]
fn an_error_stays_twice_as_long() {
    let mut messages = Messages::default();
    messages.tell(PlayerMessage::OrderNotKept, seconds(0));
    messages.tell(deleted("a"), seconds(0));
    messages.step(seconds(4));
    assert_eq!(shown(&messages), [PlayerMessage::OrderNotKept]);
    messages.step(seconds(8));
    assert!(messages.shown.is_empty());
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins);
    add_widgets(&mut app);
    app.add_plugins(super::plugin);
    let step = Duration::from_millis(100);
    app.insert_resource(TimeUpdateStrategy::ManualDuration(step));
    app
}

fn words(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut texts = world.query::<&Text>();
    texts.iter(world).map(|text| text.0.clone()).collect()
}

/// Told, read, gone; the player's place in the menu does not move.
#[test]
fn a_message_is_read_then_goes() {
    let mut app = app();
    let button = app.world_mut().spawn_empty().id();
    let mut focus = app.world_mut().resource_mut::<InputFocus>();
    focus.set(button, bevy::input_focus::FocusCause::Navigated);
    app.world_mut().trigger(Tell(deleted("Home")));
    app.update();
    assert_eq!(words(&mut app), ["\"Home\" is deleted."]);
    let world = app.world_mut();
    let mut nodes = world.query_filtered::<Option<&Pickable>, With<Node>>();
    assert!(
        nodes
            .iter(world)
            .all(|node| node == Some(&Pickable::IGNORE))
    );
    for _ in 0..42 {
        app.update();
    }
    assert!(words(&mut app).is_empty());
    assert_eq!(app.world().resource::<InputFocus>().get(), Some(button));
}

/// The words of `text`, and how each node from it to its root was laid out, for a test that fails.
fn laid_out(app: &App, text: Entity) -> String {
    let world = app.world();
    let mut told = format!("{:?}", world.get::<Text>(text).map(|text| &text.0));
    let measured = world.get::<bevy::text::TextLayoutInfo>(text);
    told += &format!(", drawn in {:?}", measured.map(|info| info.size));
    let mut next = Some(text);
    while let Some(entity) = next {
        let node = world.get::<ComputedNode>(entity).unwrap();
        let at = world.get::<Node>(entity).unwrap();
        let since = world.entity(entity).get_ref::<Node>().unwrap().added();
        told += &format!(
            "\n  {entity} of {:?}: {:?}, {:?} by {:?}, at most {:?}, scale {}, built at {since:?}",
            world.read_change_tick(),
            node.size(),
            at.width,
            at.height,
            at.max_width,
            node.inverse_scale_factor()
        );
        next = world.get::<ChildOf>(entity).map(ChildOf::parent);
    }
    told
}

/// As every pack draws them, with the longest words, in every window.
#[test]
fn three_long_messages_are_whole_in_every_window() {
    let mut app = app();
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    // They stay for the whole test.
    app.insert_resource(TimeUpdateStrategy::ManualDuration(Duration::ZERO));
    let reason = "cannot write the file: there is no space left on the device (os error 28)";
    for message in [
        PlayerMessage::SettingsNotSaved {
            reason: reason.to_owned(),
        },
        PlayerMessage::OrderNotKept,
        deleted("A world with a rather long name "),
    ] {
        app.world_mut().trigger(Tell(message));
    }
    for size in WINDOWS {
        show_in(&mut app, size, 1.0);
        let window = Rect::from_corners(Vec2::ZERO, size.as_vec2()).inflate(1.0);
        let world = app.world_mut();
        let mut texts = world.query_filtered::<Entity, With<Text>>();
        let texts: Vec<Entity> = texts.iter(world).collect();
        assert_eq!(texts.len(), 3, "{size}");
        for text in texts {
            let place = bounds(&app, text);
            // Failed before: a text that may shrink had no size, and a message was as wide as its picture.
            assert!(!place.is_empty(), "{size}: {}", laid_out(&app, text));
            assert!(
                window.contains(place.min) && window.contains(place.max),
                "{size}: {place:?}"
            );
        }
    }
}
