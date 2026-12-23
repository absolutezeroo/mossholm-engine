//! The cycler headless: arrows, by key and by click, round the ends.

use super::super::test_support::{
    add_layout, bounds, focus_on, kit_app, named, record, tap, theme, told,
};
use super::*;

/// Failed before: a pack's choice of up to 48 characters wrapped out of a widget of one line,
/// over the rows around it.
#[test]
fn a_long_choice_stays_between_the_arrows() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(super::super::theme::plugin);
    add_layout(&mut app, UVec2::new(1280, 720));
    let theme = theme(&app);
    let choices = vec!["a choice whose label takes some three lines here".to_owned()];
    let entity = app
        .world_mut()
        .spawn(Node {
            align_items: AlignItems::Start,
            ..default()
        })
        .with_child(cycler("pick", choices, 0, &theme))
        .id();
    app.update();
    let cycler = app.world().get::<Children>(entity).unwrap()[0];
    let (previous, next) = (
        named(&mut app, "pick:previous"),
        named(&mut app, "pick:next"),
    );
    let world = app.world_mut();
    let choice = world
        .query_filtered::<Entity, With<Choice>>()
        .single(world)
        .unwrap();
    let [whole, previous, next, choice] =
        [cycler, previous, next, choice].map(|entity| bounds(&app, entity));
    assert_eq!(whole.width(), theme.row_widget_width);
    assert!(
        choice.min.y >= whole.min.y && choice.max.y <= whole.max.y,
        "{choice:?} in {whole:?}"
    );
    assert!(
        previous.max.x <= choice.min.x && choice.max.x <= next.min.x,
        "{choice:?} between {previous:?} and {next:?}"
    );
}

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
