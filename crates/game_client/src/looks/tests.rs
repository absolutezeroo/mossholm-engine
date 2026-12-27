//! The shipped menus that only say something or ask one thing, laid out in every window. Those with
//! fields and lists have such a test of their own, beside what fills them.

use bevy::ecs::system::RunSystemOnce;

use super::*;
use crate::ui::test_support::{
    WINDOWS, add_layout, add_widgets, assert_reachable, bounds, show_in, wear_shipped,
};

#[derive(Component)]
struct Shown;

/// A sentence as long as what these menus are told.
const WORDS: &str = "The server closed the connection: this world was made with other packs";

fn show(app: &mut App, name: &'static str) {
    app.world_mut()
        .run_system_once(
            move |mut commands: Commands<'_, '_>,
                  menus: Res<'_, Menus>,
                  theme: Res<'_, UiTheme>,
                  texts: Res<'_, Texts>| {
                let parts = Parts {
                    menus: &menus,
                    theme: &theme,
                    texts: &texts,
                    server: None,
                };
                let facts = Facts {
                    holds: &|condition| condition == "local",
                    act: &|_, _, _| true,
                    value: &|_| Some(WORDS.to_owned()),
                    status: Some(Status {
                        words: WORDS.to_owned(),
                        mark: &|_| {},
                    }),
                    ..Facts::quiet(Color::NONE)
                };
                spawn(&mut commands, name, Shown, parts, facts).unwrap();
            },
        )
        .unwrap();
}

#[test]
fn the_menus_that_ask_one_thing_stand_in_every_window() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins).init_resource::<Texts>();
    add_widgets(&mut app);
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    for (name, asks) in [
        ("death", true),
        ("loading", true),
        ("saving", false),
        ("keep_display", true),
        ("key_capture", false),
    ] {
        show(&mut app, name);
        for size in WINDOWS {
            for factor in [0.5, 1.0, 1.5] {
                show_in(&mut app, size, factor);
                let case = format!("{name} in {size} at {factor}");
                if asks {
                    assert_reachable(&mut app, &case);
                }
                let window = Rect::from_corners(Vec2::ZERO, size.as_vec2()).inflate(1.0);
                let world = app.world_mut();
                let words: Vec<(Entity, String)> = world
                    .query::<(Entity, &Text)>()
                    .iter(world)
                    .map(|(entity, text)| (entity, text.0.clone()))
                    .collect();
                assert!(!words.is_empty(), "{case}");
                for (entity, text) in words {
                    let place = bounds(&app, entity);
                    assert!(
                        window.contains(place.min) && window.contains(place.max),
                        "{case}: \"{text}\" {place:?} is out of the window"
                    );
                }
            }
        }
        let world = app.world_mut();
        let shown = world
            .query_filtered::<Entity, With<Shown>>()
            .single(world)
            .unwrap();
        world.despawn(shown);
    }
}
