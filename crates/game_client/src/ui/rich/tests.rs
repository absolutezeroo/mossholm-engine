use bevy::ecs::system::RunSystemOnce;

use super::*;
use crate::texts::texts_of;

const FILE: &str = r#"(
    texts: {
        "a.plain": "One of {0}",
        "a.cost": "Costs <warning>{0}</> <item:{1}> <gone>today</>",
    },
)"#;

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, plugin))
        .init_resource::<UiTheme>()
        .insert_resource(texts_of("en", &[("a", "en.ron", FILE)]));
    app
}

fn say(app: &mut App, key: &str, args: &[&str]) -> Entity {
    let worded = Worded {
        key: key.to_owned(),
        args: args.iter().map(|&arg| arg.to_owned()).collect(),
    };
    let white = TextColor(Color::WHITE);
    let text = (Text::default(), TextFont::from_font_size(10.0), white);
    let text = app.world_mut().spawn((text, worded)).id();
    app.update();
    text
}

/// The words of a text and of its parts, with their colours, and how many pictures it has.
fn shown(app: &App, text: Entity) -> (Vec<(String, Color)>, usize) {
    let world = app.world();
    let own = world.get::<Text>(text).unwrap().0.clone();
    let mut words = vec![(own, world.get::<TextColor>(text).unwrap().0)];
    let mut pictures = 0;
    let children = world.get::<Children>(text);
    for &part in children.into_iter().flatten() {
        if let Some(span) = world.get::<TextSpan>(part) {
            words.push((span.0.clone(), world.get::<TextColor>(part).unwrap().0));
        }
        pictures += usize::from(world.get::<InlineImage>(part).is_some());
    }
    (words, pictures)
}

#[test]
fn a_text_without_parts_is_one_text() {
    let mut app = app();
    let text = say(&mut app, "a.plain", &["<warning>nine</>"]);
    let words = vec![("One of <warning>nine</>".to_owned(), Color::WHITE)];
    assert_eq!(shown(&app, text), (words, 0));
    assert!(app.world().get::<Children>(text).is_none());
}

/// Each part has its colour; one of a role no theme has is as the words around it. An argument that changes leaves
/// nothing of what was written before.
#[test]
fn the_parts_of_a_text_follow_its_arguments_and_its_theme() {
    let mut app = app();
    let text = say(&mut app, "a.cost", &["3", "ns:coin"]);
    let warning = app.world().resource::<UiTheme>().roles["warning"];
    let said = |count: &str, warning: Color| {
        vec![
            ("Costs ".to_owned(), Color::WHITE),
            (count.to_owned(), warning),
            (" ".to_owned(), Color::WHITE),
            ("Coin".to_owned(), Color::WHITE),
            (" ".to_owned(), Color::WHITE),
            ("today".to_owned(), Color::WHITE),
        ]
    };
    assert_eq!(shown(&app, text), (said("3", warning), 1));

    let mut worded = app.world_mut().get_mut::<Worded>(text).unwrap();
    worded.args[0] = "4".to_owned();
    app.update();
    assert_eq!(shown(&app, text), (said("4", warning), 1));

    let mut theme = app.world_mut().resource_mut::<UiTheme>();
    theme.roles.insert("warning".to_owned(), Color::BLACK);
    app.update();
    assert_eq!(shown(&app, text), (said("4", Color::BLACK), 1));
    let mut parts = app.world_mut().query::<&Part>();
    assert_eq!(parts.iter(app.world()).count(), 6, "none is left over");
}

/// A picture takes no room before it is there.
#[test]
fn a_picture_waits_with_no_height() {
    let mut app = app();
    say(&mut app, "a.cost", &["3", "ns:coin"]);
    let height = |places: Query<'_, '_, (&ItemPicture, &InlineImage)>| {
        let (place, image) = places.single().unwrap();
        (place.height, image.height)
    };
    let found = app.world_mut().run_system_once(height).unwrap();
    assert_eq!(found, (10.0, Some(0.0)));
}
