//! The tab strip headless: Right chooses the next tab at once, a tool chooses one by name, and
//! the strip is one Tab stop.

use super::super::test_support::{focused, kit_app, named, record, tap, theme, told};
use super::*;

#[test]
fn a_tab_is_chosen_by_key_or_by_name() {
    let mut app = kit_app();
    record::<Option<Entity>>(&mut app);
    let theme = theme(&app);
    app.world_mut()
        .commands()
        .spawn(Node::default())
        .with_children(|parent| {
            spawn_tabs(parent, &[("one", "One"), ("two", "Two")], 0, &theme);
        });
    app.update();
    let (one, two) = (named(&mut app, "one"), named(&mut app, "two"));
    assert_eq!(focused(&app), Some(one));
    tap(&mut app, KeyCode::ArrowRight);
    assert_eq!(told::<Option<Entity>>(&app), [(Some(two), true)]);
    app.update();
    assert_eq!(app.world().get::<TabIndex>(one).unwrap().0, -1);
    assert_eq!(app.world().get::<TabIndex>(two).unwrap().0, 0);
    // The tab already chosen tells nothing.
    for entity in [two, one] {
        app.world_mut().trigger(Activate { entity });
        app.update();
    }
    assert_eq!(
        told::<Option<Entity>>(&app),
        [(Some(two), true), (Some(one), true)]
    );
}

/// Failed before: the options screen builds itself again for another page, and the strip then
/// wrote its choice on its own despawned entity.
#[test]
fn a_strip_may_go_away_when_a_tab_is_chosen() {
    let mut app = kit_app();
    let theme = theme(&app);
    app.world_mut()
        .commands()
        .spawn(Node::default())
        .with_children(|parent| {
            spawn_tabs(parent, &[("one", "One"), ("two", "Two")], 0, &theme);
        });
    app.add_observer(
        |change: On<'_, '_, ValueChange<Option<Entity>>>, mut commands: Commands<'_, '_>| {
            commands.entity(change.source).despawn();
        },
    );
    app.update();
    let two = named(&mut app, "two");
    app.world_mut().trigger(Activate { entity: two });
    app.update();
    assert!(app.world().get_entity(two).is_err());
}
