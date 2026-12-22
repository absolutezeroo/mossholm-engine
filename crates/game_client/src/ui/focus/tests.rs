//! Moving between rows headless: Up and Down stop on each row's first widget, from a slider
//! and from a text field alike, and stay at the ends; the focused widget is outlined.

use super::super::button::row_button;
use super::super::slider::{Travel, UiSlider, slider};
use super::super::test_support::{focus_on, focused, kit_app, named, record, tap, theme, told};
use super::super::text_field::text_field;
use super::*;

/// Rows: a slider and a button, a row with no widget, a text field.
fn rows_app() -> (App, [Entity; 2]) {
    let mut app = kit_app();
    record::<f64>(&mut app);
    let theme = theme(&app);
    let world = app.world_mut();
    let screen = world.spawn((Node::default(), RowNavigation)).id();
    let mut row = || world.spawn((Node::default(), UiRow, ChildOf(screen))).id();
    let [first, _empty, last] = [row(), row(), row()];
    let range = UiSlider::new(0.0, 10.0, Travel::Linear { step: 1.0 });
    let slider = world
        .spawn((slider(range, 5.0, None, &theme), ChildOf(first)))
        .id();
    world.spawn((row_button("reset", "Reset", &theme), ChildOf(first)));
    let field = world
        .spawn((text_field("1".to_owned(), false, &theme), ChildOf(last)))
        .id();
    app.update();
    (app, [slider, field])
}

#[test]
fn up_and_down_go_from_row_to_row_and_leave_the_sliders_arrows() {
    let (mut app, [slider, field]) = rows_app();
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(focused(&app), Some(slider), "from nothing: the first row");
    tap(&mut app, KeyCode::ArrowRight);
    assert_eq!(focused(&app), Some(slider));
    assert_eq!(told::<f64>(&app), [(6.0, true)]);
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(focused(&app), Some(field), "over the row without a widget");
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(focused(&app), Some(field), "the last row");
    tap(&mut app, KeyCode::ArrowUp);
    assert_eq!(focused(&app), Some(slider));
    tap(&mut app, KeyCode::ArrowUp);
    assert_eq!(focused(&app), Some(slider), "the first row");
    // From a row's second widget too.
    let reset = named(&mut app, "reset");
    focus_on(&mut app, reset);
    tap(&mut app, KeyCode::ArrowDown);
    assert_eq!(focused(&app), Some(field));
}

#[test]
fn the_keyboards_focus_is_outlined() {
    let (mut app, [slider, field]) = rows_app();
    focus_on(&mut app, slider);
    assert!(app.world().get::<Outline>(slider).is_none(), "a click");
    tap(&mut app, KeyCode::ArrowDown);
    assert!(app.world().get::<Outline>(field).is_some());
    tap(&mut app, KeyCode::ArrowUp);
    assert!(app.world().get::<Outline>(field).is_none());
    assert!(app.world().get::<Outline>(slider).is_some());
}
