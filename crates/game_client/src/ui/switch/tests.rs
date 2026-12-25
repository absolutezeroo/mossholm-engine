//! The switch headless: Space, Enter and a tool's activation ask for the other state; it shows
//! only what the app says.

use super::super::test_support::{focus_on, kit_app, label, record, tap, theme, told};
use super::*;

#[test]
fn keys_and_tools_flip_it_and_the_app_shows_it() {
    let mut app = kit_app();
    record::<bool>(&mut app);
    let theme = theme(&app);
    let entity = app
        .world_mut()
        .spawn(switch("s".to_owned(), "OFF".to_owned(), &theme))
        .id();
    assert_eq!(label(&app, entity), "OFF");
    focus_on(&mut app, entity);
    tap(&mut app, KeyCode::Space);
    assert_eq!(told::<bool>(&app), [(true, true)]);
    assert_eq!(label(&app, entity), "OFF", "the app did not answer yet");

    show_switch(
        &mut app.world_mut().commands(),
        entity,
        true,
        "ON".to_owned(),
    );
    app.update();
    assert_eq!(label(&app, entity), "ON");
    app.world_mut().trigger(Activate { entity });
    app.update();
    assert_eq!(told::<bool>(&app), [(true, true), (false, true)]);
}
