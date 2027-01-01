//! A look laid out for windows of several sizes: what is shown together, what stays through a change.

use std::sync::Arc;

use bevy::window::WindowResolution;
use game_content::pack::parse_manifest;
use game_content::screens::{Screen, ScreenPack, load_screens};

use super::*;
use crate::screens::state::ScreenOp;
use crate::screens::view::{open, rescale, sync};

const LOOK: &str = r#"(root: (
    kind: Panel,
    layout: (gap: 4, responsive: [(when: (min_width: 400), gap: 8)]),
    children: [
        (name: "book", kind: Panel, visible: false),
        (
            name: "figure",
            kind: Panel,
            layout: (width: Px(90), responsive: [(when: (max_width: 400), gives_way_to: "book", width: Px(80))]),
        ),
        (name: "leaf", kind: Panel, layout: (responsive: [(when: (max_width: 400), hidden: true)])),
    ],
))"#;

fn screen() -> Arc<Screen> {
    let manifest = parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1, depends: [])"#)
        .expect("test manifest");
    let mut screens = load_screens(&[ScreenPack {
        dir: "dir",
        manifest: &manifest,
        definitions: &[("demo.ron", "()")],
        looks: &[("demo.ron", LOOK)],
        textures: &[],
    }])
    .expect("test screen");
    Arc::new(screens.remove("ns:demo").expect("the screen"))
}

/// The screen open in a window of this size.
fn app(width: u32, height: u32) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<UiTheme>()
        .init_resource::<Texts>()
        .add_systems(Update, (rescale, follow, sync).chain());
    let window = Window {
        resolution: WindowResolution::new(width, height),
        ..default()
    };
    app.world_mut().spawn((window, PrimaryWindow));
    let mut commands = app.world_mut().commands();
    open(&mut commands, "ns:demo".to_owned(), screen(), Vec::new());
    app.world_mut().flush();
    app.update();
    app
}

fn resize(app: &mut App, width: f32, height: f32) {
    let world = app.world_mut();
    let mut windows = world.query::<&mut Window>();
    let mut window = windows.single_mut(world).unwrap();
    window.resolution.set(width, height);
    app.update();
}

fn apply(app: &mut App, op: ScreenOp) {
    let world = app.world_mut();
    let mut states = world.query::<&mut ScreenState>();
    states.single_mut(world).unwrap().apply(op).unwrap();
    app.update();
}

fn element(app: &mut App, name: &str) -> (Entity, Node) {
    let world = app.world_mut();
    let mut elements = world.query::<(Entity, &ViewElement, &Node)>();
    let found = elements
        .iter(world)
        .find(|(_, element, _)| element.name.as_deref() == Some(name));
    let (entity, _, node) = found.expect(name);
    (entity, node.clone())
}

/// Which of the book, the figure and the leaf are shown.
fn shown(app: &mut App) -> [bool; 3] {
    ["book", "figure", "leaf"].map(|name| element(app, name).1.display == Display::Flex)
}

/// 3 pixels each in both: 427 by 240, then 341 by 256.
#[test]
fn two_things_are_shown_together_where_there_is_room() {
    let mut app = app(1280, 720);
    assert_eq!(shown(&mut app), [false, true, true]);
    apply(&mut app, ScreenOp::Show("book".to_owned()));
    assert_eq!(shown(&mut app), [true, true, true]);
    let before = element(&mut app, "figure");
    assert_eq!(before.1.width, px(270));

    resize(&mut app, 1024.0, 768.0);
    assert_eq!(shown(&mut app), [true, false, false]);
    let after = element(&mut app, "figure");
    assert_eq!(
        (after.0, after.1.width),
        (before.0, px(240)),
        "the same node"
    );
    // One takes the place of the other, both ways, whichever is asked for.
    apply(&mut app, ScreenOp::Toggle("book".to_owned()));
    assert_eq!(shown(&mut app), [false, true, false]);
    apply(&mut app, ScreenOp::Toggle("book".to_owned()));

    for _ in 0..3 {
        resize(&mut app, 1280.0, 720.0);
        assert_eq!(shown(&mut app), [true, true, true]);
        resize(&mut app, 1024.0, 768.0);
        assert_eq!(shown(&mut app), [true, false, false]);
    }
}

/// Another scale builds the nodes again: in the room there then is.
#[test]
fn a_screen_built_again_is_in_its_room() {
    let mut app = app(1280, 720);
    resize(&mut app, 640.0, 480.0);
    assert_eq!(shown(&mut app), [false, true, false]);
    assert_eq!(element(&mut app, "figure").1.width, px(160));
    // 3 again: this interface is drawn at 1, smaller than that window's own.
    resize(&mut app, 1920.0, 1080.0);
    assert_eq!(shown(&mut app), [false, true, true]);
    assert_eq!(element(&mut app, "figure").1.width, px(270));
}

/// Nothing is written while the window stays, whatever else changes.
#[test]
fn a_window_that_stays_changes_nothing() {
    #[derive(Resource, Default)]
    struct Written(usize);
    let mut app = app(1024, 768);
    app.init_resource::<Written>().add_systems(
        Last,
        |nodes: Query<'_, '_, (), Changed<Node>>, mut written: ResMut<'_, Written>| {
            written.0 = nodes.iter().count();
        },
    );
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Written>().0, 0);
}
