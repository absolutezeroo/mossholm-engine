use std::collections::BTreeSet;

use game_content::pack::parse_manifest;
use game_content::screens::check_hud;

use super::*;
use crate::ui::origin::note;

/// A window 200 by 100 with the inspector, the pointer at `pointer`.
fn app(pointer: Vec2) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<DebugSettings>();
    plugin(&mut app);
    let mut window = Window {
        resolution: (200, 100).into(),
        ..default()
    };
    window.set_physical_cursor_position(Some(pointer.as_dvec2()));
    app.world_mut().spawn((window, PrimaryWindow));
    app
}

/// A box of a look, named `name`, over `place`; `stack`: the larger, the nearer.
fn draw(app: &mut App, name: &str, place: Rect, stack: u32) -> Entity {
    let manifest = r#"(id: "a", version: "0.1.0", api_version: 1, depends: [])"#;
    let manifest = parse_manifest(manifest).unwrap();
    let src = format!(r#"(root: (kind: Panel, name: "{name}"))"#);
    let look = check_hud("a/x.ron", &src, &manifest, &BTreeSet::new());
    let look = look.unwrap_or_else(|error| panic!("{error}")).look;
    let node = ComputedNode {
        size: place.size(),
        ..ComputedNode::DEFAULT
    };
    let at = UiGlobalTransform::from_translation(place.center());
    let mut commands = app.world_mut().commands();
    let mut entity = commands.spawn((node, at, ComputedStackIndex(stack)));
    entity.insert(InheritedVisibility::VISIBLE);
    note(&mut entity, &look.root);
    let entity = entity.id();
    app.world_mut().flush();
    entity
}

fn press(app: &mut App) {
    app.world_mut().write_message(DebugAction::Interface);
    app.update();
}

/// What the panel says; empty without one.
fn words(app: &mut App) -> String {
    let world = app.world_mut();
    let mut panels = world.query_filtered::<&Text, With<Mark>>();
    (panels.iter(world).next()).map_or_else(String::new, |text| text.0.clone())
}

fn marks(app: &mut App) -> usize {
    let world = app.world_mut();
    world.query::<&Mark>().iter(world).count()
}

/// The nearest is told, with those behind it; what is hidden is not there. Off again, nothing is left.
#[test]
fn the_element_in_front_is_told() {
    let mut app = app(Vec2::new(50.0, 50.0));
    draw(&mut app, "back", Rect::new(0.0, 0.0, 200.0, 100.0), 1);
    draw(&mut app, "front", Rect::new(40.0, 40.0, 60.0, 60.0), 5);
    draw(&mut app, "beside", Rect::new(80.0, 40.0, 90.0, 60.0), 9);
    let hidden = draw(&mut app, "hidden", Rect::new(0.0, 0.0, 200.0, 100.0), 10);
    app.world_mut()
        .entity_mut(hidden)
        .insert(InheritedVisibility::HIDDEN);
    app.update();
    assert_eq!(marks(&mut app), 0, "off");
    press(&mut app);
    let told = words(&mut app);
    for expected in [
        "Panel `front`",
        "a/x.ron",
        "20 x 20 at 40, 40",
        "  Panel back",
    ] {
        assert!(told.contains(expected), "no `{expected}` in {told}");
    }
    assert!(
        !told.contains("beside") && !told.contains("hidden"),
        "{told}"
    );
    assert_eq!(marks(&mut app), 2, "a border and a panel");
    press(&mut app);
    assert_eq!(marks(&mut app), 0);
}

/// Its state is told as it changes, and what goes past the window.
#[test]
fn its_state_is_told() {
    let mut app = app(Vec2::new(190.0, 50.0));
    let element = draw(&mut app, "x", Rect::new(150.0, 40.0, 220.0, 60.0), 1);
    press(&mut app);
    let told = words(&mut app);
    assert!(told.contains("out of the window"), "{told}");
    assert!(!told.contains("disabled"), "{told}");
    app.world_mut()
        .entity_mut(element)
        .insert(InteractionDisabled);
    app.update();
    assert!(words(&mut app).contains("disabled"));
    app.world_mut().despawn(element);
    app.update();
    assert_eq!(marks(&mut app), 0, "nothing is under the pointer");
}

/// None of what it shows takes a click, or is itself looked at.
#[test]
fn the_inspector_takes_nothing() {
    let mut app = app(Vec2::new(50.0, 50.0));
    draw(&mut app, "x", Rect::new(0.0, 0.0, 200.0, 100.0), 1);
    press(&mut app);
    let world = app.world_mut();
    let mut nodes = world.query_filtered::<(&Pickable, Has<DrawnFrom>), With<Mark>>();
    assert_eq!(nodes.iter(world).count(), 2);
    for (pickable, looked_at) in nodes.iter(world) {
        assert_eq!(*pickable, Pickable::IGNORE);
        assert!(!looked_at);
    }
}
