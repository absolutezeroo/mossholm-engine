//! The shipped menus that only say something or ask one thing, laid out in every window. Those with
//! fields and lists have such a test of their own, beside what fills them. Then the styles of the shipped
//! menus, as the loader leaves them in the looks.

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

/// Every button with textures: its menu, what it does, its texture at rest, its slice, and the colours of
/// the words in it.
type Dressed = (String, String, String, Option<u16>, Vec<Option<String>>);

fn dressed(menus: &Menus) -> Vec<Dressed> {
    fn words(element: &Element, colors: &mut Vec<Option<String>>) {
        if let ElementKind::Text { color, .. } = &element.kind {
            colors.push(color.clone());
        }
        for child in &element.children {
            words(child, colors);
        }
    }
    fn gather(menu: &str, element: &Element, found: &mut Vec<Dressed>) {
        if let ElementKind::Button {
            on_click,
            textures: Some(textures),
        } = &element.kind
        {
            let mut colors = Vec::new();
            words(element, &mut colors);
            let does = on_click.iter().map(|click| match click {
                Click::Do(action) => action.as_str(),
                _ => "",
            });
            found.push((
                menu.to_owned(),
                does.collect(),
                textures.normal.clone(),
                element.slice,
                colors,
            ));
        }
        for child in &element.children {
            gather(menu, child, found);
        }
    }
    let mut found = Vec::new();
    for (name, menu) in &menus.0 {
        gather(name, &menu.look.root, &mut found);
    }
    found
}

/// The buttons that were written out by hand, each with its four textures, before they had a style.
#[test]
fn the_shipped_buttons_are_drawn_as_before_they_had_a_style() {
    let (menus, _, errors) = load(&content::default_content_dir());
    assert_eq!(errors, Vec::<String>::new());
    let found: Vec<Dressed> = dressed(&menus)
        .into_iter()
        .filter(|(_, _, normal, ..)| normal.starts_with("mossholm_survival:mh_"))
        .collect();
    let (action, soft) = (Some("102321"), None);
    let quit = Some("ffc3b5");
    let expected = [
        ("create", "cancel", "soft", soft),
        ("create", "create", "action", action),
        ("death", "come-back", "action", action),
        ("loading", "cancel-loading", "soft", soft),
        ("multiplayer", "back", "soft", soft),
        ("multiplayer", "join", "action", action),
        ("options", "done", "action", action),
        ("pause", "resume", "action", action),
        ("pause", "open-lan", "soft", soft),
        ("pause", "options", "soft", soft),
        ("pause", "quit-to-title", "soft", soft),
        ("pause", "quit-to-title", "soft", soft),
        ("solo", "new-world", "action", action),
        ("solo", "back", "soft", soft),
        ("solo", "play", "action", action),
        ("title", "solo", "action", action),
        ("title", "multiplayer", "soft", soft),
        ("title", "options", "soft", soft),
        ("title", "quit", "soft", quit),
    ]
    .map(|(menu, does, style, color)| {
        (
            menu.to_owned(),
            does.to_owned(),
            format!("mossholm_survival:mh_{style}"),
            Some(4),
            vec![color.map(str::to_owned)],
        )
    });
    assert_eq!(found, expected);
}

/// A folder and what is in it, copied.
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let to = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).unwrap();
        }
    }
}

/// A pack that holds one style file and no menu gives Solo's Play, the creation form's Create and the
/// pause's Resume another texture, and leaves the other buttons alone.
#[test]
fn one_change_of_a_style_reaches_every_menu() {
    let content = content::default_content_dir();
    let dir = std::env::temp_dir().join(format!("game_client_styles_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for id in ["mossholm", "mossholm_survival"] {
        for part in ["assets/ui", "assets/textures/gui"] {
            let from = content.join(id).join(part);
            if from.is_dir() {
                copy(&from, &dir.join(id).join(part));
            }
        }
        std::fs::copy(
            content.join(id).join("pack.ron"),
            dir.join(id).join("pack.ron"),
        )
        .unwrap();
    }
    let before = dressed(&load(&dir).0);

    // Before the pack it changes, in the order of the folders.
    let other = dir.join("a_change");
    std::fs::create_dir_all(other.join("assets/ui")).unwrap();
    std::fs::create_dir_all(other.join("assets/textures/gui")).unwrap();
    std::fs::write(
        other.join("pack.ron"),
        r#"(id: "a_change", version: "1.0.0", api_version: 1,
            depends: [(id: "mossholm_survival", version: "*")])"#,
    )
    .unwrap();
    std::fs::write(
        other.join("assets/ui/styles.ron"),
        r#"(styles: {"mossholm_survival:action": (textures: (normal: "mine"))})"#,
    )
    .unwrap();
    image_of_one_pixel(&other.join("assets/textures/gui/mine.png"));
    let (menus, _, errors) = load(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(errors, Vec::<String>::new());

    let after = dressed(&menus);
    assert_eq!(after.len(), before.len());
    let mut changed = Vec::new();
    for (mut was, is) in before.into_iter().zip(after) {
        if was.2 == "mossholm_survival:mh_action" {
            was.2 = "a_change:mine".to_owned();
            changed.push(format!("{} {}", is.0, is.1));
        }
        assert_eq!(was, is);
    }
    assert_eq!(changed.len(), 8);
    for button in ["solo play", "create create", "pause resume"] {
        assert!(changed.iter().any(|name| name == button), "{changed:?}");
    }
}

fn image_of_one_pixel(path: &Path) {
    ::image::RgbaImage::new(1, 1).save(path).unwrap();
}
