//! The displays made less opaque, whoever writes their colours.

use super::*;
use crate::texts::texts_of;
use crate::ui::rich::Worded;
use crate::ui::theme::UiTheme;

const FILE: &str = r#"(texts: { "a.cost": "Costs <a_role>{0}</> today" })"#;

fn app(left: f32) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, super::super::rich::plugin, plugin))
        .init_resource::<UiTheme>()
        .insert_resource(texts_of("en", &[("a", "en.ron", FILE)]))
        .insert_resource(InterfaceSettings {
            hud_opacity: left,
            ..InterfaceSettings::default()
        });
    app
}

fn leave(app: &mut App, left: f32) {
    app.world_mut()
        .resource_mut::<InterfaceSettings>()
        .hud_opacity = left;
    app.update();
}

fn colour(alpha: f32) -> Color {
    Color::srgba(1.0, 0.5, 0.25, alpha)
}

/// The display `id`, a box with words and a picture in it: the box, the words, the picture.
fn display(app: &mut App, id: &str) -> [Entity; 3] {
    let world = app.world_mut();
    let shown = OverGame {
        id: id.to_owned(),
        place: None,
    };
    let root = world.spawn((Node::default(), shown)).id();
    let boxed = (
        Node::default(),
        BackgroundColor(colour(0.8)),
        BorderColor::all(colour(1.0)),
        ChildOf(root),
    );
    let boxed = world.spawn(boxed).id();
    let words = (Text::new("a"), TextColor(colour(1.0)), ChildOf(boxed));
    let words = world.spawn(words).id();
    let picture = (ImageNode::solid_color(colour(0.6)), ChildOf(boxed));
    let picture = world.spawn(picture).id();
    [boxed, words, picture]
}

/// The opacity of the box, its border, the words and the picture.
fn opacities(app: &App, [boxed, words, picture]: [Entity; 3]) -> [f32; 4] {
    let world = app.world();
    [
        world.get::<BackgroundColor>(boxed).unwrap().0,
        world.get::<BorderColor>(boxed).unwrap().top,
        world.get::<TextColor>(words).unwrap().0,
        world.get::<ImageNode>(picture).unwrap().color,
    ]
    .map(|color| color.alpha())
}

fn assert_near(found: [f32; 4], expected: [f32; 4]) {
    let far = std::iter::zip(found, expected).map(|(found, expected)| (found - expected).abs());
    assert!(far.fold(0.0, f32::max) < 0.001, "{found:?} {expected:?}");
}

/// However many frames go by, and back to what it was.
#[test]
fn a_display_is_as_opaque_as_asked_and_whole_again() {
    let mut app = app(1.0);
    let shown = display(&mut app, "ns:a");
    app.update();
    assert_near(opacities(&app, shown), [0.8, 1.0, 1.0, 0.6]);
    leave(&mut app, 0.5);
    for _ in 0..5 {
        app.update();
        assert_near(opacities(&app, shown), [0.4, 0.5, 0.5, 0.3]);
    }
    leave(&mut app, 0.75);
    assert_near(opacities(&app, shown), [0.6, 0.75, 0.75, 0.45]);
    leave(&mut app, 1.0);
    assert_near(opacities(&app, shown), [0.8, 1.0, 1.0, 0.6]);
    app.update();
    let world = app.world_mut();
    let left = world.query::<&Faded>().iter(world).count();
    assert_eq!(left, 0);
}

#[test]
fn what_has_to_be_read_stays_whole() {
    let mut app = app(0.3);
    let shown = NEVER_HIDDEN.map(|id| display(&mut app, id));
    app.update();
    for shown in shown {
        assert_near(opacities(&app, shown), [0.8, 1.0, 1.0, 0.6]);
    }
}

/// What a display's own system writes is a whole colour, each frame or now and then.
#[test]
fn a_colour_written_again_is_faded_once() {
    let mut app = app(0.5);
    let shown = display(&mut app, "ns:a");
    app.update();
    for alpha in [1.0, 0.2, 0.2, 0.9] {
        let mut picture = app.world_mut().get_mut::<ImageNode>(shown[2]).unwrap();
        picture.color.set_alpha(alpha);
        app.update();
        app.update();
        assert_near(opacities(&app, shown), [0.4, 0.5, 0.5, alpha / 2.0]);
    }
}

/// Nothing is written in a frame where nothing changed: what is written is drawn from nothing again.
#[test]
fn a_display_that_does_not_change_is_not_written() {
    #[derive(Resource, Default)]
    struct Written(usize);
    let mut app = app(0.5);
    app.init_resource::<Written>().add_systems(
        Last,
        |boxes: Query<'_, '_, (), Changed<BackgroundColor>>, mut written: ResMut<'_, Written>| {
            written.0 += boxes.iter().count();
        },
    );
    display(&mut app, "ns:a");
    app.update();
    app.update();
    let before = app.world().resource::<Written>().0;
    app.update();
    assert_eq!(app.world().resource::<Written>().0, before);
}

/// The parts of a sentence are made again from the colour of its first words: the whole one, not what is left of it.
#[test]
fn a_sentence_said_again_does_not_fade_away() {
    let mut app = app(0.5);
    let [boxed, ..] = display(&mut app, "ns:a");
    let worded = |count: &str| Worded {
        key: "a.cost".to_owned(),
        args: vec![count.to_owned()],
    };
    let sentence = (
        Text::default(),
        TextFont::default(),
        TextColor(colour(1.0)),
        worded("1"),
        ChildOf(boxed),
    );
    let sentence = app.world_mut().spawn(sentence).id();
    for count in ["2", "3", "4"] {
        app.world_mut().entity_mut(sentence).insert(worded(count));
        app.update();
        let world = app.world();
        let parts = world.get::<Children>(sentence).unwrap();
        assert_eq!(parts.len(), 2);
        for part in std::iter::once(sentence).chain(parts.iter()) {
            let alpha = world.get::<TextColor>(part).unwrap().0.alpha();
            assert!((alpha - 0.5).abs() < 0.001, "{count}: {alpha}");
        }
    }
}
