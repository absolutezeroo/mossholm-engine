//! The cycler headless: arrows, by key and by click, round the ends.

use super::super::test_support::{focus_on, kit_app, named, record, tap, theme, told};
use super::*;

#[test]
fn the_arrows_go_through_the_choices_and_round_the_ends() {
    let mut app = kit_app();
    record::<usize>(&mut app);
    let theme = theme(&app);
    let choices = ["a", "b", "c"].map(str::to_owned).to_vec();
    let entity = app
        .world_mut()
        .spawn(cycler("pick", choices, 2, &theme))
        .id();
    focus_on(&mut app, entity);
    tap(&mut app, KeyCode::ArrowRight);
    tap(&mut app, KeyCode::ArrowLeft);
    let previous = named(&mut app, "pick:previous");
    app.world_mut().trigger(Activate { entity: previous });
    app.update();
    assert_eq!(told::<usize>(&app), [(0, true), (2, true), (1, true)]);
    let world = app.world_mut();
    let shown = world
        .query_filtered::<&Text, With<Choice>>()
        .single(world)
        .unwrap();
    assert_eq!(shown.0, "b");
}
