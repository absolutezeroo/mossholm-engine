//! The leaving screen headless: "Saving world..." while work is left behind, "Leaving..."
//! otherwise, gone on the title.

use super::super::title::tests::{menu_app, texts};
use super::*;

fn leaving_app(work: bool) -> (App, Option<Entity>) {
    let mut app = menu_app(true, None);
    let work = work.then(|| app.world_mut().spawn(LeavingWork).id());
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Leaving);
    app.update();
    (app, work)
}

#[test]
fn saving_is_shown_while_the_work_lasts() {
    let (mut app, work) = leaving_app(true);
    assert!(texts(&mut app).iter().any(|t| t == "Saving world..."));
    app.world_mut().entity_mut(work.unwrap()).despawn();
    app.update();
    assert!(texts(&mut app).iter().any(|t| t == "Leaving..."));
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Title);
    app.update();
    assert!(!texts(&mut app).iter().any(|t| t.ends_with("...")));
}

#[test]
fn a_leave_without_work_just_says_leaving() {
    let (mut app, _) = leaving_app(false);
    assert!(texts(&mut app).iter().any(|t| t == "Leaving..."));
}
