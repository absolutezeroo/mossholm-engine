use bevy::ecs::system::RunSystemOnce;

use super::*;
use crate::schedule;
use crate::ui::places::own::OwnPlace;

/// How often the looks were drawn again.
#[derive(Resource, Default)]
struct Again(usize);

fn app() -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, schedule::plugin, plugin))
        .init_resource::<Again>()
        .add_systems(super::super::DrawAgain, |mut again: ResMut<'_, Again>| {
            again.0 += 1;
        });
    app.update();
    app
}

fn scale(app: &App, name: &str) -> f32 {
    app.world().resource::<Menus>().0[name].scale
}

fn choose(app: &mut App, name: &str, size: u16) {
    let own = OwnPlace {
        size,
        ..OwnPlace::default()
    };
    let mut arrangement = app.world_mut().resource_mut::<Arrangement>();
    arrangement.places.insert(name.to_owned(), own);
    app.update();
    app.update();
}

/// Once for each change, and never for nothing; no menu is touched, whatever the file names.
#[test]
fn a_size_draws_what_has_it_once_more() {
    let mut app = app();
    assert_eq!(
        (scale(&app, "block_bar"), app.world().resource::<Again>().0),
        (1.0, 0)
    );
    choose(&mut app, "block_bar", 150);
    assert_eq!(scale(&app, "block_bar"), 1.5);
    assert_eq!(scale(&app, "statuses"), 1.0);
    assert_eq!(app.world().resource::<Again>().0, 1);
    for _ in 0..3 {
        app.update();
    }
    choose(&mut app, "title", 200);
    assert_eq!(scale(&app, "title"), 1.0);
    assert_eq!(app.world().resource::<Again>().0, 1);
}

/// The looks read again (F3+R) come as their files say: they get their sizes back.
#[test]
fn looks_read_again_keep_the_sizes() {
    let mut app = app();
    choose(&mut app, "statuses", 50);
    app.insert_resource(Menus::default());
    app.update();
    assert_eq!(scale(&app, "statuses"), 0.5);
}

/// The words are drawn at the size chosen, not stretched to it.
#[test]
fn a_size_is_that_of_the_words() {
    let mut app = app();
    app.init_resource::<crate::texts::Texts>()
        .init_resource::<crate::ui::theme::UiTheme>();
    choose(&mut app, "crowded", 200);
    let world = app.world_mut();
    world
        .run_system_once(
            |mut commands: Commands<'_, '_>,
             menus: Res<'_, Menus>,
             theme: Res<'_, crate::ui::theme::UiTheme>,
             texts: Res<'_, crate::texts::Texts>| {
                let parts = crate::looks::Parts {
                    menus: &menus,
                    theme: &theme,
                    texts: &texts,
                    server: None,
                };
                let facts = crate::looks::Facts {
                    value: &|_| Some("3".to_owned()),
                    ..crate::looks::Facts::quiet(Color::NONE)
                };
                crate::looks::spawn_over_game(&mut commands, "crowded", (), parts, facts).unwrap();
            },
        )
        .unwrap();
    let mut fonts = world.query_filtered::<&TextFont, With<Text>>();
    assert_eq!(
        fonts.single(world).unwrap().font_size,
        crate::ui::scale::text_size(26.0)
    );
}
