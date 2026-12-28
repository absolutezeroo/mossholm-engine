//! The value field headless: told once, on Enter or when the focus leaves, never before the
//! keys still queued are in the text; Escape gives the edit up.

use bevy::text::TextEdit;

use super::super::test_support::{focus_on, kit_app, record, tap, theme, told};
use super::*;

fn field_app(value: &str) -> (App, Entity) {
    let mut app = kit_app();
    record::<String>(&mut app);
    let theme = theme(&app);
    let field = app
        .world_mut()
        .spawn(text_field(value.to_owned(), false, &theme))
        .id();
    // A new text queues a cursor move, which Bevy's text system (not here) would apply.
    editable(&mut app, field).pending_edits.clear();
    focus_on(&mut app, field);
    (app, field)
}

fn editable(app: &mut App, field: Entity) -> Mut<'_, EditableText> {
    app.world_mut().get_mut::<EditableText>(field).unwrap()
}

#[test]
fn enter_tells_the_text_once_and_an_unchanged_one_never() {
    let (mut app, field) = field_app("5");
    tap(&mut app, KeyCode::Enter);
    assert!(told::<String>(&app).is_empty());
    editable(&mut app, field).editor.set_text("12");
    tap(&mut app, KeyCode::Enter);
    tap(&mut app, KeyCode::Enter);
    assert_eq!(told::<String>(&app), [("12".to_owned(), true)]);
}

/// Enter in the frame of the last digit: Bevy applies that digit in `PostUpdate`.
#[test]
fn enter_waits_for_the_keys_still_queued() {
    let (mut app, field) = field_app("1");
    editable(&mut app, field).queue_edit(TextEdit::Insert("2".into()));
    tap(&mut app, KeyCode::Enter);
    assert!(told::<String>(&app).is_empty());
    // What Bevy's text system does.
    let mut text = editable(&mut app, field);
    text.pending_edits.clear();
    text.editor.set_text("12");
    app.update();
    assert_eq!(told::<String>(&app), [("12".to_owned(), true)]);
}

#[test]
fn leaving_the_field_tells_its_text() {
    let (mut app, field) = field_app("5");
    editable(&mut app, field).editor.set_text("7");
    let other = app.world_mut().spawn_empty().id();
    focus_on(&mut app, other);
    app.update();
    assert_eq!(told::<String>(&app), [("7".to_owned(), true)]);
}

#[test]
fn escape_gives_the_edit_up() {
    let (mut app, field) = field_app("5");
    editable(&mut app, field).editor.set_text("7");
    tap(&mut app, KeyCode::Escape);
    let other = app.world_mut().spawn_empty().id();
    focus_on(&mut app, other);
    app.update();
    assert!(told::<String>(&app).is_empty());
    assert_eq!(editable(&mut app, field).value().to_string(), "5");
}

/// A screen that goes away takes what is still typed.
#[test]
fn the_edits_not_told_can_be_taken() {
    let (mut app, field) = field_app("5");
    assert!(take_edits(app.world_mut()).is_empty());
    editable(&mut app, field).editor.set_text("7");
    assert_eq!(take_edits(app.world_mut()), [(field, "7".to_owned())]);
    assert!(take_edits(app.world_mut()).is_empty());
}

/// The words over a field are there only while nothing is typed.
#[test]
fn a_hint_goes_with_the_first_letter() {
    let (mut app, field) = field_app("");
    let hint = app.world_mut().spawn((Node::default(), FieldHint(field)));
    let hint = hint.id();
    for (typed, shown) in [
        ("", Display::Flex),
        ("a", Display::None),
        ("", Display::Flex),
    ] {
        replace(&mut editable(&mut app, field), typed);
        app.update();
        assert_eq!(app.world().get::<Node>(hint).unwrap().display, shown);
    }
}
