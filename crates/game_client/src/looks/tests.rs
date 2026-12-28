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
            ..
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

/// The buttons of the shipped menus have the style of what they are for, whole: its texture, its slice, and the colour of the
/// words in it. Which colour is the pack's affair, the same on every button of a style.
#[test]
fn the_shipped_buttons_wear_the_style_of_what_they_are_for() {
    let (menus, _, errors) = load(&content::default_content_dir());
    assert_eq!(errors, Vec::<String>::new());
    let found: Vec<Dressed> = dressed(&menus)
        .into_iter()
        .filter(|(_, _, normal, ..)| normal.starts_with("mossholm_survival:mh_"))
        // Never written by hand: it came after the styles.
        .filter(|(menu, ..)| menu != game_content::screens::CHOICES)
        .collect();
    let ink = |menu: &str, does: &str| {
        let button = found
            .iter()
            .find(|(of, what, ..)| of == menu && what == does);
        button.and_then(|(.., colors)| colors.first().cloned().flatten())
    };
    let action = ink("solo", "play");
    assert!(
        action.is_some(),
        "the words on the bright button have a colour of their own"
    );
    let soft: Option<String> = None;
    let (quit, delete) = (ink("title", "quit"), ink("solo", "delete"));
    assert!(
        quit.is_some() && delete.is_some(),
        "what cannot be undone is told apart"
    );
    let expected: [(&str, &str, &str, Option<String>); 28] = [
        ("create", "cancel", "soft", soft.clone()),
        ("create", "create", "action", action.clone()),
        ("death", "come-back", "action", action.clone()),
        ("loading", "cancel-loading", "soft", soft.clone()),
        ("multiplayer", "back", "soft", soft.clone()),
        ("multiplayer", "join", "action", action.clone()),
        ("options", "done", "action", action.clone()),
        ("pause", "resume", "action", action.clone()),
        ("pause", "open-lan", "soft", soft.clone()),
        ("pause", "options", "soft", soft.clone()),
        ("pause", "quit-to-title", "soft", soft.clone()),
        ("pause", "quit-to-title", "soft", soft.clone()),
        ("solo", "new-world", "action", action.clone()),
        ("solo", "back", "soft", soft.clone()),
        ("solo", "clear-search", "soft", soft.clone()),
        ("solo", "reverse-order", "soft", soft.clone()),
        ("solo", "confirm-rename", "action", action.clone()),
        ("solo", "cancel-rename", "soft", soft.clone()),
        ("solo", "play", "action", action.clone()),
        ("solo", "open", "soft", soft.clone()),
        ("solo", "rename", "soft", soft.clone()),
        ("solo", "copy", "soft", soft.clone()),
        ("solo", "show-folder", "soft", soft.clone()),
        ("solo", "delete", "soft", delete),
        ("title", "solo", "action", action.clone()),
        ("title", "multiplayer", "soft", soft.clone()),
        ("title", "options", "soft", soft.clone()),
        ("title", "quit", "soft", quit),
    ];
    for (menu, does, style, color) in expected {
        let button = (
            menu.to_owned(),
            does.to_owned(),
            format!("mossholm_survival:mh_{style}"),
            Some(4),
            vec![color],
        );
        assert!(found.contains(&button), "no {button:?} in {found:#?}");
    }
    assert!(found.iter().all(|(_, _, _, slice, _)| *slice == Some(4)));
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

/// What the menus are read from, copied in a folder of the test `name`, with a pack `a_change` that needs the
/// survival pack and says nothing yet. It is read before that pack, in the order of the folders.
fn with_a_change(name: &str) -> PathBuf {
    let content = content::default_content_dir();
    let dir = std::env::temp_dir().join(format!("game_client_{name}_{}", std::process::id()));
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
    let other = dir.join("a_change");
    std::fs::create_dir_all(other.join("assets/ui")).unwrap();
    std::fs::create_dir_all(other.join("assets/textures/gui")).unwrap();
    std::fs::write(
        other.join("pack.ron"),
        r#"(id: "a_change", version: "1.0.0", api_version: 1,
            depends: [(id: "mossholm_survival", version: "*")])"#,
    )
    .unwrap();
    image_of_one_pixel(&other.join("assets/textures/gui/mine.png"));
    dir
}

/// A pack that holds one style file and no menu gives Solo's Play, the creation form's Create and the
/// pause's Resume another texture, and leaves the other buttons alone.
#[test]
fn one_change_of_a_style_reaches_every_menu() {
    let dir = with_a_change("styles");
    let before = dressed(&load(&dir).0);
    std::fs::write(
        dir.join("a_change/assets/ui/styles.ron"),
        r#"(styles: {"mossholm_survival:action": (textures: (normal: "mine"))})"#,
    )
    .unwrap();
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
    // The choice made too, in a list that opens and among radio buttons.
    assert_eq!(changed.len(), 11);
    for button in [
        "solo play",
        "create create",
        "pause resume",
        "choices choose",
    ] {
        assert!(changed.iter().any(|name| name == button), "{changed:?}");
    }
}

fn image_of_one_pixel(path: &Path) {
    ::image::RgbaImage::new(1, 1).save(path).unwrap();
}

/// Solo's four questions, by the condition each is shown on: the actions of its buttons, and its pictures. The new name of a
/// world is asked by a form of its own, not by the component they share.
fn questions(menus: &Menus) -> Vec<(String, Vec<String>, Vec<String>)> {
    fn inside(element: &Element, does: &mut Vec<String>, pictures: &mut Vec<String>) {
        match &element.kind {
            ElementKind::Button { on_click, .. } => {
                does.extend(on_click.iter().filter_map(|click| match click {
                    Click::Do(action) => Some(action.clone()),
                    _ => None,
                }));
            }
            ElementKind::Image { texture, .. } => pictures.push(texture.clone()),
            _ => {}
        }
        for child in &element.children {
            inside(child, does, pictures);
        }
    }
    fn gather(element: &Element, found: &mut Vec<(String, Vec<String>, Vec<String>)>) {
        if let Some(asked) = element.visible_if.as_deref()
            && asked.starts_with("ask-")
            && asked != "ask-rename"
        {
            let (mut does, mut pictures) = (Vec::new(), Vec::new());
            inside(element, &mut does, &mut pictures);
            found.push((asked.to_owned(), does, pictures));
        }
        for child in &element.children {
            gather(child, found);
        }
    }
    let mut found = Vec::new();
    gather(&menus.0["solo"].look.root, &mut found);
    found
}

/// A pack that holds one component and no menu changes Solo's four questions, each with its own answers.
/// One that could not be used as the first was changes nothing, and is told.
#[test]
fn a_component_of_another_pack_reaches_every_use() {
    let dir = with_a_change("components");
    let (menus, _, errors) = load(&dir);
    assert_eq!(errors, Vec::<String>::new());
    let before = questions(&menus);
    let asked = |name: &str, pictures: &[&str]| {
        (
            format!("ask-{name}"),
            vec![format!("confirm-{name}"), format!("cancel-{name}")],
            pictures
                .iter()
                .map(|&name| name.to_owned())
                .collect::<Vec<String>>(),
        )
    };
    let names = ["delete", "remove-missing", "repair", "new-land"];
    let as_shipped = names.map(|name| {
        let trash: &[&str] = if name == "delete" { &["mh_trash"] } else { &[] };
        asked(name, trash)
    });
    assert_eq!(before, as_shipped);

    let folder = dir.join("a_change/assets/ui/components/mossholm_survival");
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("question.ron");
    let changed = r#"(
        texts: ["yes"],
        actions: ["yes", "no"],
        images: {"icon": Optional(None)},
        styles: {"yes": Optional(None)},
        root: (kind: Panel, image: "mine", children: [
            (kind: Image(texture: "mine"), layout: (width: Px(9), height: Px(9))),
            (kind: List(of: "question"), children: [(kind: Text(value: "line"))]),
            (kind: Button(on_click: [Do("$yes")]), children: [(kind: Text(text: "$yes"))]),
            (kind: Button(on_click: [Do("$no")]), children: [(kind: Text(text: "mossholm.menu.cancel"))]),
        ]),
    )"#;
    std::fs::write(&file, changed).unwrap();
    let (menus, _, errors) = load(&dir);
    assert_eq!(errors, Vec::<String>::new());
    assert_eq!(
        questions(&menus),
        names.map(|name| asked(name, &["a_change:mine"]))
    );

    let more = changed.replace(r#"["yes"],"#, r#"["yes", "more"],"#);
    let words = r#"(kind: Text(text: "$yes"))"#;
    let more = more.replace(words, &format!(r#"{words}, (kind: Text(text: "$more"))"#));
    std::fs::write(&file, more).unwrap();
    let (menus, _, errors) = load(&dir);
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(questions(&menus), before);
    assert!(
        errors
            .iter()
            .any(|error| error.contains("nothing gives it `more` of its `texts`")),
        "{errors:?}"
    );
}

/// The effects of a look on what is built, and none on what says none.
#[test]
fn what_a_look_says_of_its_effects_is_on_its_nodes() {
    let mut app = App::new();
    app.init_resource::<Texts>()
        .init_resource::<UiTheme>()
        .init_resource::<Menus>();
    let build = |app: &mut App, src: &'static str| -> Entity {
        let build = move |menus: Res<'_, Menus>,
                          theme: Res<'_, UiTheme>,
                          texts: Res<'_, Texts>,
                          mut commands: Commands<'_, '_>| {
            let title = &menus.0["title"];
            let mut builder = Builder {
                parts: Parts {
                    menus: &menus,
                    theme: &theme,
                    texts: &texts,
                    server: None,
                },
                facts: Facts::quiet(Color::NONE),
                look: &title.look,
                pack: &title.pack,
                focused: false,
                over_game: false,
                gauges: None,
                pixels: OF_MENUS,
            };
            let element: Element = ron::Options::default()
                .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
                .from_str(src)
                .unwrap();
            let mut built = None;
            commands.spawn(Node::default()).with_children(|root| {
                built = builder.element(root, &element, Within::default());
            });
            built.unwrap()
        };
        app.world_mut().run_system_once(build).unwrap()
    };
    let boxed = build(
        &mut app,
        r#"(kind: Panel, frame: (
            gradient: (toward: Right, colors: ["ff0000", "00ff0000"]),
            shadow: (color: "00000080", at: (x: 1, y: 4), blur: 12),
        ), breathes: (ms: 1000, least: 0))"#,
    );
    let world = app.world();
    let Gradient::Linear(gradient) = &world.get::<BackgroundGradient>(boxed).unwrap().0[0] else {
        panic!("another gradient");
    };
    assert_eq!(gradient.angle, LinearGradient::TO_RIGHT);
    let colors: Vec<Color> = gradient.stops.iter().map(|stop| stop.color).collect();
    let red = Color::from(Srgba::hex("ff0000").unwrap());
    assert_eq!(colors[0], red);
    assert_eq!(colors[1].alpha(), 0.0);
    let shadow = world.get::<BoxShadow>(boxed).unwrap().0[0];
    assert_eq!((shadow.x_offset, shadow.y_offset), (px(1), px(4)));
    assert_eq!(shadow.blur_radius, px(12));
    assert!(world.get::<Breathes>(boxed).is_some());

    let words = build(
        &mut app,
        r#"(kind: Text(text: "a.b", shadow: (color: "ff0000", at: (x: 1, y: 2))))"#,
    );
    let shadow = app.world().get::<TextShadow>(words).unwrap();
    assert_eq!((shadow.offset, shadow.color), (Vec2::new(1.0, 2.0), red));
    let picture = build(
        &mut app,
        r#"(kind: Image(texture: "sun", tint: "ff0000"), layout: (width: Px(9), height: Px(9)))"#,
    );
    assert_eq!(app.world().get::<ImageNode>(picture).unwrap().color, red);

    let plain = build(&mut app, r#"(kind: Panel, frame: (background: "ff0000"))"#);
    let world = app.world();
    assert!(world.get::<BackgroundGradient>(plain).is_none());
    assert!(world.get::<BoxShadow>(plain).is_none());
    assert!(world.get::<Breathes>(plain).is_none());
}
