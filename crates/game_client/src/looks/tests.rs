//! The shipped menus that only say something or ask one thing, laid out in every window. Those with
//! fields and lists have such a test of their own, beside what fills them. Then the styles of the shipped
//! menus, as the loader leaves them in the looks.

use bevy::ecs::system::RunSystemOnce;
use bevy::ecs::world::CommandQueue;
use game_content::gauges::{GaugeBounds, GaugeTable};
use game_content::screens::{Direction, SCREEN_TEXT_SIZE, ScreenDefs};
use game_protocol::MAX_DEATH_LINES;
use game_sim::GaugeNames;

use super::*;
use crate::previews::{PreviewStamp, Previewed};
use crate::ui::fit::Covering;
use crate::ui::test_support::{
    WINDOWS, add_layout, add_widgets, assert_reachable, bounds, show_in, wear_shipped,
};

#[derive(Component)]
struct Shown;

/// A sentence as long as what these menus are told.
const WORDS: &str = "The server closed the connection: this world was made with other packs";

/// What led to a death, in as many lines as the server sends.
fn harms() -> Vec<Item> {
    let line = |at: usize| Item {
        values: vec![
            ("name", format!("Poison of the marsh {at}")),
            ("took", "-12.5".to_owned()),
            ("ago", "27 s ago".to_owned()),
        ],
        ..Item::default()
    };
    (0..MAX_DEATH_LINES).map(line).collect()
}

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
                    items: &|list| {
                        if list == "harms" { harms() } else { Vec::new() }
                    },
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
                if name == "death" {
                    let lines = words.iter().filter(|(_, text)| text == "-12.5").count();
                    assert_eq!(lines, MAX_DEATH_LINES, "{case}: what led to the death");
                }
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
/// words in it. Which colour is the pack's affair, the same on every button of a style. Those of the title have styles of their
/// own: the way in, the others, and the way out.
#[test]
fn the_shipped_buttons_wear_the_style_of_what_they_are_for() {
    let (menus, _, errors) = load(&content::default_content_dir());
    assert_eq!(errors, Vec::<String>::new());
    let found: Vec<Dressed> = dressed(&menus)
        .into_iter()
        .filter(|(_, _, normal, ..)| {
            let name = normal.strip_prefix("mossholm_survival:");
            name.is_some_and(|name| name.starts_with("mh_") || name.starts_with("lm_"))
        })
        // Never written by hand: it came after the styles.
        .filter(|(menu, ..)| menu != game_content::screens::CHOICES)
        .collect();
    let ink = |menu: &str, does: &str| {
        let button = found
            .iter()
            .find(|(of, what, ..)| of == menu && what == does);
        button.and_then(|(.., colors)| colors.first().cloned().flatten())
    };
    let (action, way_in) = (ink("solo", "play"), ink("title", "solo"));
    assert!(
        action.is_some() && way_in.is_some(),
        "the words on the bright buttons have a colour of their own"
    );
    let others = ink("title", "options");
    let soft: Option<String> = None;
    let (quit, delete) = (ink("title", "quit"), ink("solo", "delete"));
    assert!(
        quit.is_some() && delete.is_some(),
        "what cannot be undone is told apart"
    );
    assert_ne!(quit, others, "the way out is told from the others");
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
        ("title", "solo", "jade", way_in),
        ("title", "multiplayer", "slate", others.clone()),
        ("title", "options", "slate", others),
        ("title", "quit", "exit", quit),
    ];
    for (menu, does, style, color) in expected {
        let (drawn, slice) = if menu == "title" {
            ("lm", 6)
        } else {
            ("mh", 4)
        };
        let button = (
            menu.to_owned(),
            does.to_owned(),
            format!("mossholm_survival:{drawn}_{style}"),
            Some(slice),
            vec![color],
        );
        assert!(found.contains(&button), "no {button:?} in {found:#?}");
    }
    for (menu, does, normal, slice, _) in &found {
        let of_style = if normal.contains(":lm_") { 6 } else { 4 };
        assert_eq!(*slice, Some(of_style), "{menu} {does}");
    }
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
/// pause's Resume another texture, and leaves the other buttons alone: the title's Solo, which begins with that style, has
/// textures of its own.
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
    assert_eq!(changed.len(), 11, "{changed:?}");
    for button in [
        "solo play",
        "create create",
        "pause resume",
        "choices choose",
        "arrange arrange-done",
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
                reads: None,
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

/// Where and with what an element is built.
#[derive(Default)]
struct Place<'a> {
    within: Within<'a>,
    reads: Option<Reads<'a>>,
    over_game: bool,
    /// A mod's screen, one of whose pixels takes two.
    of_a_screen: bool,
}

/// What `src` builds in a menu of the pack `a` that has `facts`.
fn built(app: &mut App, src: &str, facts: Facts<'_>, place: Place<'_>) -> Option<Entity> {
    let element: Element = ron::Options::default()
        .with_default_extension(ron::extensions::Extensions::IMPLICIT_SOME)
        .from_str(src)
        .unwrap();
    let mut queue = CommandQueue::default();
    let world = app.world();
    let menus = world.resource::<Menus>();
    let mut builder = Builder {
        parts: Parts {
            menus,
            theme: world.resource::<UiTheme>(),
            texts: world.resource::<Texts>(),
            server: None,
        },
        facts,
        look: &menus.0["title"].look,
        pack: "a",
        focused: false,
        over_game: place.over_game,
        reads: place.reads,
        pixels: if place.of_a_screen {
            Pixels {
                scale: 2.0,
                source: "",
                of_a_screen: true,
            }
        } else {
            OF_MENUS
        },
    };
    let mut entity = None;
    let mut commands = Commands::new(&mut queue, world);
    commands.spawn(Node::default()).with_children(|root| {
        entity = builder.element(root, &element, place.within);
    });
    queue.apply(app.world_mut());
    entity
}

fn app_of_looks() -> App {
    let mut app = App::new();
    app.init_resource::<Texts>()
        .init_resource::<UiTheme>()
        .init_resource::<Menus>();
    app
}

fn red() -> Color {
    Color::from(Srgba::hex("ff0000").unwrap())
}

#[derive(Component)]
struct Followed;

/// What a menu that has something of everything to say says.
fn telling() -> Facts<'static> {
    Facts {
        value: &|name| (name == "line").then(|| "the menu's".to_owned()),
        notice: Some("why"),
        status: Some(Status {
            words: "now".to_owned(),
            mark: &|entity| {
                entity.insert(Followed);
            },
        }),
        ..Facts::quiet(Color::NONE)
    }
}

/// The words of `entity`, their size, their colour and the side they start from.
fn said(app: &App, entity: Entity) -> (String, f32, Color, Justify) {
    let world = app.world();
    let size = world.get::<TextFont>(entity).unwrap().font_size;
    let size = crate::ui::scale::pixels(size).expect("words that follow the player's size");
    (
        world.get::<Text>(entity).unwrap().0.clone(),
        size,
        world.get::<TextColor>(entity).unwrap().0,
        world.get::<TextLayout>(entity).unwrap().justify,
    )
}

/// Each element that is words says its own, in its size and its colour unless the look says others.
#[test]
fn each_element_of_words_says_its_own_in_its_size_and_colour() {
    let mut app = app_of_looks();
    let theme = app.world().resource::<UiTheme>().clone();
    let texts = app.world().resource::<Texts>().clone();
    let notice = theme.notice_font_size;
    let of_version = (version(&texts), theme.small_font_size, theme.faint_text);
    let cases = [
        (
            r#"(kind: Text(text: "a.b"))"#,
            (texts.get("a.b"), notice, theme.text),
        ),
        ("(kind: Text())", (String::new(), notice, theme.text)),
        (
            r#"(kind: Text(value: "line", size: 30, color: "ff0000"))"#,
            ("the menu's".to_owned(), 30.0, red()),
        ),
        (
            "(kind: GameName())",
            (
                crate::GAME_TITLE.to_owned(),
                theme.title_font_size,
                theme.text,
            ),
        ),
        (
            "(kind: Notice())",
            ("why".to_owned(), notice, theme.notice_text),
        ),
        ("(kind: Version())", of_version),
        ("(kind: Status())", ("now".to_owned(), notice, theme.text)),
    ];
    for (src, (words, size, color)) in cases {
        let entity = built(&mut app, src, telling(), Place::default()).unwrap();
        assert_eq!(
            said(&app, entity),
            (words, size, color, Justify::Center),
            "{src}"
        );
        let world = app.world();
        let shows = world.get::<MenuValue>(entity).map(|value| value.0.as_str());
        let of_line = src.contains("line").then_some("line");
        assert_eq!(shows, of_line, "{src}");
        let followed = world.get::<Followed>(entity).is_some();
        assert_eq!(followed, src.contains("Status"), "{src}");
        assert!(world.get::<TextShadow>(entity).is_none(), "{src}");
    }
}

/// An element whose words there are not is not built, an empty one no more than any other.
#[test]
fn words_that_there_are_not_are_not_built() {
    let mut app = app_of_looks();
    for src in [
        r#"(kind: Text(value: "line"))"#,
        "(kind: Notice())",
        "(kind: Status())",
    ] {
        let quiet = Facts::quiet(Color::NONE);
        assert!(
            built(&mut app, src, quiet, Place::default()).is_none(),
            "{src}"
        );
    }
}

/// The words of an item come before the menu's. Where they are says their size and the side they start from.
#[test]
fn words_go_by_the_item_and_the_place_they_are_in() {
    let mut app = app_of_looks();
    let theme = app.world().resource::<UiTheme>().clone();
    let item = Item {
        id: "one".to_owned(),
        values: vec![("line", "the item's".to_owned())],
        ..Item::default()
    };
    let src = r#"(kind: Text(value: "line"))"#;
    let of_item = Within {
        item: Some(&item),
        ..Within::default()
    };
    let mut says = |place: Place<'_>| {
        let entity = built(&mut app, src, telling(), place).unwrap();
        let of = app.world().get::<OfItem>(entity).map(|of| of.0.clone());
        let (words, size, _, side) = said(&app, entity);
        (words, size, side, of)
    };
    let words = || "the item's".to_owned();
    let left = Within {
        left: true,
        ..of_item
    };
    let place = |within| Place {
        within,
        ..Place::default()
    };
    let notice = theme.notice_font_size;
    assert_eq!(
        says(place(left)),
        (words(), notice, Justify::Left, None),
        "in a row"
    );
    let button = Within {
        button: true,
        ..left
    };
    assert_eq!(
        says(place(button)),
        (words(), theme.button_font_size, Justify::Center, None),
        "in a button"
    );
    let screen = Place {
        of_a_screen: true,
        ..place(button)
    };
    let of_screen = 2.0 * f32::from(SCREEN_TEXT_SIZE);
    assert_eq!(
        says(screen),
        (words(), of_screen, Justify::Center, None),
        "on a mod's screen"
    );
    let over = Place {
        over_game: true,
        ..place(of_item)
    };
    assert_eq!(
        says(over),
        (words(), notice, Justify::Center, Some("one".to_owned())),
        "over the game"
    );
}

/// A bar of the menu waits, hidden and empty; its two colours are the theme's or the look's.
#[test]
fn a_bar_of_a_menu_waits_empty_and_hidden() {
    let mut app = app_of_looks();
    let theme = app.world().resource::<UiTheme>().clone();
    for (src, back, filled) in [
        ("(kind: Progress())", theme.faint_text, theme.text),
        (
            r#"(kind: Progress(color: "ff0000", back: "text"))"#,
            theme.text,
            red(),
        ),
    ] {
        let quiet = Facts::quiet(Color::NONE);
        let bar = built(&mut app, src, quiet, Place::default()).unwrap();
        let world = app.world();
        assert!(world.get::<MenuProgress>(bar).is_some());
        assert_eq!(world.get::<Visibility>(bar), Some(&Visibility::Hidden));
        assert_eq!(world.get::<BackgroundColor>(bar).unwrap().0, back);
        let inside = world.get::<Children>(bar).unwrap()[0];
        assert!(world.get::<MenuProgressFill>(inside).is_some());
        assert_eq!(world.get::<BackgroundColor>(inside).unwrap().0, filled);
        assert_eq!(world.get::<Node>(inside).unwrap().width, Val::ZERO);
    }
}

/// An item's icon and its picture: one without is built all the same, for the place it takes.
#[test]
fn an_item_has_its_icon_and_its_picture() {
    let mut app = app_of_looks();
    let key = PreviewKey {
        id: "one".to_owned(),
        stamp: PreviewStamp {
            modified: None,
            bytes: 1,
        },
    };
    let full = Item {
        id: "one".to_owned(),
        icon: Some("a:icon".to_owned()),
        preview: Some(key.clone()),
        ..Item::default()
    };
    for item in [&full, &Item::default()] {
        let is_full = !item.id.is_empty();
        let place = || Place {
            within: Within {
                item: Some(item),
                ..Within::default()
            },
            ..Place::default()
        };
        let quiet = || Facts::quiet(Color::NONE);
        let icon = built(&mut app, "(kind: Icon(blinks_s: 3))", quiet(), place()).unwrap();
        let src = r#"(kind: Preview(fallback: ["a", "b"]))"#;
        let preview = built(&mut app, src, quiet(), place()).unwrap();
        let world = app.world();
        assert_eq!(world.get::<ImageNode>(icon).is_some(), is_full);
        assert_eq!(world.get::<Blinks>(icon), Some(&Blinks(3.0)));
        assert!(world.get::<ImageNode>(preview).is_some());
        assert!(world.get::<Covering>(preview).is_some(), "never stretched");
        let previewed = world.get::<Previewed>(preview).map(|of| &of.key);
        assert_eq!(previewed, is_full.then_some(&key));
    }
}

/// A picture is on its own node; one that a gauge reveals is in a window, and is not built in a world without that
/// gauge. A scene behind the menu is not clicked on.
#[test]
fn a_picture_is_whole_or_revealed_by_a_gauge() {
    let mut app = app_of_looks();
    let quiet = || Facts::quiet(Color::NONE);
    for (src, covers) in [
        (r#"(kind: Image(texture: "sun"))"#, false),
        (r#"(kind: Image(texture: "sun", fit: Cover))"#, true),
    ] {
        let picture = built(&mut app, src, quiet(), Place::default()).unwrap();
        let world = app.world();
        assert!(world.get::<ImageNode>(picture).is_some());
        assert_eq!(world.get::<Covering>(picture).is_some(), covers);
        let is_passed = world.get::<Pickable>(picture) == Some(&Pickable::IGNORE);
        assert_eq!(is_passed, covers);
    }

    let bounds = GaugeBounds {
        min: 0,
        max: 20_000,
    };
    let table = GaugeTable::new(vec![("a:life".to_owned(), bounds)]).unwrap();
    let gauges = GaugeNames(table);
    let mut display = app.world().resource::<Menus>().0["title"].clone();
    display.pack = "a".to_owned();
    let none = ScreenDefs::default();
    let reads = Reads::of(&display, &gauges, &none).unwrap();
    let of_gauge = |name: &str| {
        format!(
            r#"(kind: Image(texture: "sun", tint: "ff0000", fill: (value: "{name}", toward: Up)),
                layout: (width: Px(9), height: Px(7)))"#
        )
    };
    let place = || Place {
        reads: Some(reads),
        over_game: true,
        ..Place::default()
    };
    assert!(built(&mut app, &of_gauge("gone"), quiet(), place()).is_none());
    let picture = built(&mut app, &of_gauge("life"), quiet(), place()).unwrap();
    let world = app.world();
    assert!(world.get::<ImageNode>(picture).is_none());
    let window = world.get::<Children>(picture).unwrap()[0];
    let fill = world.get::<HudFill>(window).unwrap();
    assert_eq!((fill.by, fill.toward), (Measure::Gauge(0), Direction::Up));
    let whole = world.get::<Children>(window).unwrap()[0];
    assert_eq!(world.get::<ImageNode>(whole).unwrap().color, red());
    let node = world.get::<Node>(whole).unwrap();
    assert_eq!((node.width, node.height), (px(9), px(7)));
}
