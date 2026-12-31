use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy::picking::hover::Hovered;
use bevy::prelude::*;
use bevy::ui::{InteractionDisabled, VisualBox};
use bevy::ui_widgets::{Activate, ValueChange};
use game_content::{
    pack::parse_manifest,
    screens::{Screen, ScreenPack, ValueKind, load_screens},
};
use game_protocol::{InputAnswer, InputValue, ScreenValue as WireValue};

use super::made;
use super::preview::{Preview, answer, made_up};
use super::room::scale_for;
use super::server;
use super::state::{OpError, ScreenOp, ScreenState, ScreenValue};
use super::view::{FillWindow, SlotNode, ViewElement, click, close, open, sync};
use super::{ScreenAction, ScreenRoot};
use crate::content::ContentDir;
use crate::net::inventory::{ScreenRequest, ScreenTold, ServerScreens};
use crate::player::input_gate::KeysTaken;
use crate::texts::{Texts, texts_of};
use crate::ui::button::UiButton;
use crate::ui::theme::UiTheme;

const DEFINITION: &str = r#"(
    slots: [(name: "bag", count: 4)],
    values: [
        (name: "progress", kind: Number(min: 0, max: 200)),
        (name: "ready", kind: Flag),
        (name: "label", kind: Text(max_length: 4)),
    ],
    actions: ["work"],
)"#;

const LOOK: &str = r#"(root: (
    kind: Panel,
    image: "back",
    layout: (width: Px(100), height: Px(60), direction: Column),
    children: [
        (name: "title", kind: Text(value: "label")),
        (name: "heading", kind: Text(text: "ns.heading")),
        (name: "gauge", kind: Image(texture: "back", fill: (value: "progress", toward: Right)),
            layout: (width: Px(20), height: Px(10))),
        (name: "work", kind: Button(on_click: [Action("work")])),
        (name: "more", kind: Button(on_click: [Toggle("details")]), enabled_if: "ready"),
        (name: "details", kind: Panel, visible: false),
        (name: "lamp", kind: Panel, visible_if: "ready"),
        (name: "bag", kind: SlotGrid(group: "bag", columns: 2)),
    ],
))"#;

fn screens() -> BTreeMap<String, Screen> {
    screens_of(LOOK)
}

fn screens_of(look: &str) -> BTreeMap<String, Screen> {
    let manifest = parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1, depends: [])"#)
        .expect("test manifest");
    load_screens(&[ScreenPack {
        dir: "dir",
        manifest: &manifest,
        definitions: &[("demo.ron", DEFINITION)],
        looks: &[("demo.ron", look)],
        textures: &["back.png", "grey.png", "lit.png"],
    }])
    .expect("test screen")
}

fn demo() -> Arc<Screen> {
    Arc::new(screens().remove("ns:demo").expect("the screen"))
}

fn app() -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .init_resource::<UiTheme>()
        .init_resource::<Texts>()
        .add_message::<ScreenAction>()
        .add_observer(click)
        .add_observer(close)
        .add_systems(Update, sync);
    app
}

fn set(name: &str, value: ScreenValue) -> ScreenOp {
    ScreenOp::Set(name.to_owned(), value)
}

fn opened(ready: bool) -> App {
    let mut app = app();
    let ops = vec![
        set("label", ScreenValue::Text("abcdef".to_owned())),
        set("progress", ScreenValue::Number(100)),
        set("ready", ScreenValue::Flag(ready)),
    ];
    open(
        &mut app.world_mut().commands(),
        "ns:demo".to_owned(),
        demo(),
        ops,
    );
    app.world_mut().flush();
    app.update();
    app
}

/// A slot that a look builds takes the colour of its element, over the screen's.
#[test]
fn a_slot_of_a_look_says_its_colour_under_the_pointer() {
    let grid = r#"SlotGrid(group: "bag", columns: 2"#;
    let look = LOOK.replace(grid, &format!(r#"{grid}, slot: (hover: "ff000080")"#));
    let look = look.replacen("(root:", r#"(slot: (hover: "00ff0080"), root:"#, 1);
    let mut app = app();
    app.add_observer(super::hover::highlight);
    let screen = Arc::new(screens_of(&look).remove("ns:demo").expect("the screen"));
    let mut commands = app.world_mut().commands();
    open(&mut commands, "ns:demo".to_owned(), screen, Vec::new());
    app.world_mut().flush();
    let world = app.world_mut();
    let mut slots = world.query_filtered::<Entity, With<SlotNode>>();
    let slot = slots.iter(world).next().expect("a slot");
    let inside = |app: &App| -> Vec<Color> {
        let children = app.world().get::<Children>(slot);
        let colours = children.into_iter().flatten();
        colours
            .filter_map(|&child| app.world().get::<BackgroundColor>(child))
            .map(|colour| colour.0)
            .collect()
    };
    assert!(inside(&app).is_empty());
    app.world_mut().entity_mut(slot).insert(Hovered(true));
    let red = Color::from(Srgba::hex("ff000080").expect("a colour"));
    assert_eq!(inside(&app), [red]);
    app.world_mut().entity_mut(slot).insert(Hovered(false));
    assert!(inside(&app).is_empty());
}

fn element(app: &mut App, name: &str) -> Entity {
    let mut elements = app.world_mut().query::<(Entity, &ViewElement)>();
    elements
        .iter(app.world())
        .find(|(_, element)| element.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no element `{name}`"))
        .0
}

fn display(app: &mut App, name: &str) -> Display {
    let entity = element(app, name);
    app.world().get::<Node>(entity).expect("a node").display
}

fn click_on(app: &mut App, name: &str) {
    let entity = element(app, name);
    app.world_mut().trigger(Activate { entity });
    app.update();
}

fn asked(app: &mut App) -> Vec<String> {
    app.world_mut()
        .resource_mut::<Messages<ScreenAction>>()
        .drain()
        .map(|message| message.action)
        .collect()
}

#[test]
fn a_screen_opens_with_its_values() {
    let mut app = opened(true);
    let title = element(&mut app, "title");
    // Cut to the definition's four characters.
    assert_eq!(app.world().get::<Text>(title).expect("a text").0, "abcd");
    let mut windows = app.world_mut().query_filtered::<&Node, With<FillWindow>>();
    let window = windows.single(app.world()).expect("one fill");
    assert_eq!(window.width, Val::Percent(50.0));
    let mut slots = app.world_mut().query::<&SlotNode>();
    let mut placed: Vec<(&str, u16)> = slots
        .iter(app.world())
        .map(|slot| (slot.group.as_str(), slot.index))
        .collect();
    placed.sort_unstable();
    assert_eq!(placed, [("bag", 0), ("bag", 1), ("bag", 2), ("bag", 3)]);
    assert_eq!(display(&mut app, "details"), Display::None);
    assert_eq!(display(&mut app, "lamp"), Display::Flex);
}

/// A sentence takes the values of its screen, cut as they are where they stand alone.
#[test]
fn a_sentence_has_the_values_of_the_screen() {
    let heading = r#"Text(text: "ns.heading")"#;
    let sentence = r#"Text(text: "ns.heading", with: ["label", "progress"])"#;
    let screen = screens_of(&LOOK.replace(heading, sentence)).remove("ns:demo");
    let mut app = app();
    let ops = vec![
        set("label", ScreenValue::Text("abcdef".to_owned())),
        set("progress", ScreenValue::Number(100)),
    ];
    open(
        &mut app.world_mut().commands(),
        "ns:demo".to_owned(),
        Arc::new(screen.expect("the screen")),
        ops,
    );
    app.world_mut().flush();
    app.update();
    let heading = element(&mut app, "heading");
    let worded = app.world().get::<crate::ui::rich::Worded>(heading);
    let worded = worded.expect("a sentence");
    assert_eq!(worded.key, "ns.heading");
    assert_eq!(worded.args, ["abcd", "100"]);
}

/// ADR 0073: a look names its texts; one without words shows its key.
#[test]
fn a_fixed_text_is_the_words_of_its_key() {
    let heading = |app: &mut App| {
        let entity = element(app, "heading");
        app.world().get::<Text>(entity).expect("a text").0.clone()
    };
    assert_eq!(heading(&mut opened(true)), "ns.heading");

    let mut app = app();
    app.insert_resource(texts_of(
        "xx",
        &[("ns", "xx.ron", r#"(texts: {"ns.heading": "Kop"})"#)],
    ));
    open(
        &mut app.world_mut().commands(),
        "ns:demo".to_owned(),
        demo(),
        Vec::new(),
    );
    app.world_mut().flush();
    assert_eq!(heading(&mut app), "Kop");
}

/// Seen in the game: a panel's background was drawn inside its padding, its content over its
/// edges.
#[test]
fn a_background_covers_the_padding() {
    let mut app = opened(true);
    let mut images = app.world_mut().query::<&ImageNode>();
    let mut seen = 0;
    for image in images.iter(app.world()) {
        assert_eq!(image.visual_box, VisualBox::BorderBox);
        seen += 1;
    }
    // The panel's background and the gauge's texture.
    assert_eq!(seen, 2);
}

/// A screen's button shows its states by the rule the menus' have (`ui::button::face`).
#[test]
fn a_textured_button_shows_its_states() {
    let mut app = app();
    app.add_plugins((
        bevy::asset::AssetPlugin::default(),
        crate::ui::button::plugin,
    ))
    .init_asset::<Image>();
    let look = LOOK.replace(
        r#"kind: Button(on_click: [Toggle("details")])"#,
        r#"slice: 4, layout: (width: Px(9), height: Px(9)),
                kind: Button(on_click: [Toggle("details")],
                textures: (normal: "back", hover: "lit", disabled: "grey"))"#,
    );
    let screen = Arc::new(screens_of(&look).remove("ns:demo").expect("the screen"));
    open(
        &mut app.world_mut().commands(),
        "ns:demo".to_owned(),
        screen,
        Vec::new(),
    );
    app.world_mut().flush();
    app.update();
    // What the flag changes is applied with the frame.
    app.update();
    let more = element(&mut app, "more");
    let shown = |app: &App| {
        let node = app.world().get::<ImageNode>(more).expect("a texture");
        node.image.path().expect("a file").to_string()
    };
    assert_eq!(shown(&app), "ns/assets/textures/gui/grey.png", "not ready");
    let mut states = app.world_mut().query::<&mut ScreenState>();
    let mut state = states.single_mut(app.world_mut()).expect("the screen");
    state.apply(set("ready", ScreenValue::Flag(true))).unwrap();
    app.world_mut().entity_mut(more).insert(Hovered(true));
    app.update();
    app.update();
    assert_eq!(shown(&app), "ns/assets/textures/gui/lit.png");
}

#[test]
fn a_click_asks_the_server_or_changes_the_screen_alone() {
    let mut app = opened(true);
    click_on(&mut app, "work");
    assert_eq!(asked(&mut app), ["work"]);
    click_on(&mut app, "more");
    assert_eq!(display(&mut app, "details"), Display::Flex);
    assert!(asked(&mut app).is_empty());
}

#[test]
fn a_disabled_button_does_nothing() {
    let mut app = opened(false);
    let more = element(&mut app, "more");
    assert!(app.world().get::<InteractionDisabled>(more).is_some());
    click_on(&mut app, "more");
    assert_eq!(display(&mut app, "details"), Display::None);
    assert_eq!(display(&mut app, "lamp"), Display::None);
}

#[test]
fn opening_twice_in_one_frame_leaves_one_screen() {
    let mut app = app();
    let mut commands = app.world_mut().commands();
    open(&mut commands, "ns:first".to_owned(), demo(), Vec::new());
    open(&mut commands, "ns:second".to_owned(), demo(), Vec::new());
    app.world_mut().flush();
    let mut roots = app.world_mut().query::<&ScreenRoot>();
    assert_eq!(
        roots.single(app.world()).expect("one screen").id,
        "ns:second"
    );
}

/// The player stands still behind it (`player::input_gate`), until its root is gone.
#[test]
fn an_open_screen_takes_the_keys_from_the_player() {
    let mut app = opened(true);
    let mut taken = app
        .world_mut()
        .query_filtered::<(), (With<ScreenRoot>, With<KeysTaken>)>();
    assert_eq!(taken.iter(app.world()).count(), 1);
}

#[test]
fn closing_the_root_takes_the_whole_screen() {
    let mut app = opened(true);
    let mut roots = app.world_mut().query_filtered::<Entity, With<ScreenRoot>>();
    let root = roots.single(app.world()).expect("one screen");
    app.world_mut().trigger(Activate { entity: root });
    app.update();
    let mut elements = app.world_mut().query::<&ViewElement>();
    assert_eq!(elements.iter(app.world()).count(), 0);
}

#[test]
fn a_change_that_does_not_fit_changes_nothing() {
    let mut state = ScreenState::new(&demo());
    let mut apply = |op| state.apply(op);
    assert_eq!(
        apply(set("none", ScreenValue::Flag(true))),
        Err(OpError::UnknownValue("none".to_owned()))
    );
    assert_eq!(
        apply(set("ready", ScreenValue::Number(1))),
        Err(OpError::WrongKind("ready".to_owned()))
    );
    assert_eq!(
        apply(ScreenOp::Show("none".to_owned())),
        Err(OpError::UnknownElement("none".to_owned()))
    );
    apply(set("progress", ScreenValue::Number(999))).expect("brought back to the bounds");
    assert_eq!(state.text("progress"), "200");
    assert!(!state.flag("ready"));
}

#[test]
fn the_preview_gives_every_value_something() {
    let screen = demo();
    let mut state = ScreenState::new(&screen);
    for op in made_up(&screen) {
        state.apply(op).expect("fits the definition");
    }
    assert_eq!(state.text("progress"), "100");
    assert!(state.flag("ready"));
}

#[test]
fn the_scale_is_whole_and_never_below_one() {
    assert_eq!(scale_for(Vec2::new(1280.0, 720.0), 1.0), 3.0);
    assert_eq!(scale_for(Vec2::new(640.0, 480.0), 1.0), 2.0);
    assert_eq!(scale_for(Vec2::new(100.0, 100.0), 1.0), 1.0);
    // Bevy multiplies it by the interface's size: whole window pixels again, never more than fit.
    for interface in [0.5, 0.75, 1.25, 2.0] {
        let pixels = scale_for(Vec2::new(1280.0, 720.0), interface) * interface;
        assert_eq!(
            pixels,
            if interface < 1.0 {
                (3.0_f32 * interface).floor()
            } else {
                3.0
            }
        );
    }
    assert_eq!(scale_for(Vec2::new(100.0, 100.0), 0.5) * 0.5, 1.0);
}

#[test]
fn a_read_that_fails_keeps_the_last_screens() {
    let mut preview = Preview::default();
    preview.keep(Ok(screens()));
    preview.keep(Err("a broken file".to_owned()));
    let (id, _) = preview.next(None).expect("the last screens stay");
    assert_eq!(id, "ns:demo");
    assert!(preview.next(Some("ns:demo")).is_none());
}

#[test]
fn the_shipped_screens_load() {
    let screens = crate::content::load_screens(&crate::content::default_content_dir())
        .expect("the shipped screens");
    for id in [
        "mossholm_survival:chest",
        "mossholm_survival:inventory",
        "mossholm_survival:preview",
    ] {
        assert!(screens[id].look.is_some(), "{id}");
    }
}

fn told(app: &mut App, message: ScreenTold) {
    app.world_mut().write_message(message);
    app.update();
}

fn requested(app: &mut App) -> Vec<ScreenRequest> {
    app.world_mut()
        .resource_mut::<Messages<ScreenRequest>>()
        .drain()
        .collect()
}

fn roots(app: &mut App) -> Vec<Entity> {
    app.world_mut()
        .query_filtered::<Entity, With<ScreenRoot>>()
        .iter(app.world())
        .collect()
}

/// Opens the server's `screen` and waits for the task that reads its look.
fn opened_by_the_server(app: &mut App, session: u16, screen: u16) {
    told(app, ScreenTold::Open { session, screen });
    let deadline = Instant::now() + Duration::from_secs(60);
    while roots(app).is_empty() {
        assert!(Instant::now() < deadline, "never drawn");
        app.update();
    }
    app.update();
}

#[test]
fn a_screen_closed_before_it_is_drawn_takes_the_one_it_replaced() {
    let screens = game_content::test_support::shipped().screens;
    let screen = screens
        .number_of("mossholm_survival:preview")
        .expect("the shipped screen");
    let mut app = app();
    app.add_message::<ScreenTold>()
        .add_message::<ScreenRequest>()
        .insert_resource(ContentDir(crate::content::default_content_dir()))
        .insert_resource(ServerScreens(screens))
        .init_resource::<server::ServerScreen>()
        .init_resource::<made::Answer>()
        .add_systems(Update, (server::follow_server, server::draw).chain());
    opened_by_the_server(&mut app, 1, screen);
    let session = 2;
    app.world_mut()
        .write_message(ScreenTold::Open { session, screen });
    told(&mut app, ScreenTold::Close { session });
    assert!(roots(&mut app).is_empty());
}

#[test]
fn the_servers_screen_follows_its_session() {
    let screens = game_content::test_support::shipped().screens;
    let screen = screens
        .number_of("mossholm_survival:preview")
        .expect("the shipped screen");
    let mut app = app();
    app.add_message::<ScreenTold>()
        .add_message::<ScreenRequest>()
        .insert_resource(ContentDir(crate::content::default_content_dir()))
        .insert_resource(ServerScreens(screens))
        .init_resource::<server::ServerScreen>()
        .init_resource::<made::Answer>()
        .init_resource::<Preview>()
        .add_systems(
            Update,
            (
                server::tell_actions,
                server::tell_closed,
                server::follow_server,
                server::draw,
                answer,
            )
                .chain()
                .before(sync),
        );

    opened_by_the_server(&mut app, 4, screen);
    // `ready`, the second value: the button that asks is enabled by it.
    told(
        &mut app,
        ScreenTold::Value {
            session: 4,
            value: 1,
            now: WireValue::Flag(true),
        },
    );
    let work = app
        .world_mut()
        .query::<(Entity, &UiButton)>()
        .iter(app.world())
        .find(|(_, button)| button.name == "screen:work")
        .expect("the button")
        .0;
    let progress = |app: &mut App| {
        app.world_mut()
            .query::<&ScreenState>()
            .single(app.world())
            .expect("one screen")
            .value("progress")
            .cloned()
    };
    let before = progress(&mut app);
    app.world_mut().trigger(Activate { entity: work });
    app.update();
    assert_eq!(
        requested(&mut app),
        [ScreenRequest::Action {
            session: 4,
            action: 0
        }]
    );
    // The preview answers its own screens alone.
    assert_eq!(progress(&mut app), before);

    // A close of another session is dropped.
    told(&mut app, ScreenTold::Close { session: 3 });
    let open = roots(&mut app);
    assert_eq!(open.len(), 1);
    // Closed by the player, as Escape does: the server is told, once.
    app.world_mut().trigger(Activate { entity: open[0] });
    app.update();
    app.update();
    assert_eq!(requested(&mut app), [ScreenRequest::Close { session: 4 }]);

    // Closed by the server: it is not told back.
    opened_by_the_server(&mut app, 5, screen);
    told(&mut app, ScreenTold::Close { session: 5 });
    app.update();
    assert!(roots(&mut app).is_empty());
    assert_eq!(requested(&mut app), []);
}

#[test]
fn a_slot_looks_as_the_screens_file_says() {
    let manifest = parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1, depends: [])"#)
        .expect("test manifest");
    let look = r#"(
        backdrop: "102030",
        slot: (side: 20, background: "000000", border: "ff0000", border_width: 2),
        root: (kind: Panel, children: [
            (name: "plain", kind: SlotGrid(group: "bag", columns: 2, count: 2), layout: (gap: 3)),
            (kind: Slot(group: "bag", index: 2, slot: (border: "00ff00"))),
        ]),
    )"#;
    let screen = load_screens(&[ScreenPack {
        dir: "dir",
        manifest: &manifest,
        definitions: &[("demo.ron", DEFINITION)],
        looks: &[("demo.ron", look)],
        textures: &[] as &[&str],
    }])
    .expect("test screen")
    .remove("ns:demo")
    .expect("the screen");
    let mut app = app();
    open(
        &mut app.world_mut().commands(),
        "ns:demo".to_owned(),
        Arc::new(screen),
        Vec::new(),
    );
    app.world_mut().flush();
    app.update();
    // Two slots of 20 and the gap between them.
    let grid = element(&mut app, "plain");
    assert_eq!(
        app.world().get::<Node>(grid).expect("a node").width,
        Val::Px(43.0)
    );
    let mut slots = app
        .world_mut()
        .query::<(&SlotNode, &Node, &BorderColor, &BackgroundColor)>();
    let mut borders: Vec<(u16, Color)> = Vec::new();
    for (slot, node, border, background) in slots.iter(app.world()) {
        assert_eq!(node.width, Val::Px(20.0));
        assert_eq!(node.border, UiRect::all(Val::Px(2.0)));
        assert_eq!(
            background.0,
            Color::from(Srgba::hex("000000").expect("a colour"))
        );
        borders.push((slot.index, border.top));
    }
    borders.sort_by_key(|(index, _)| *index);
    let of = |hex| Color::from(Srgba::hex(hex).expect("a colour"));
    assert_eq!(
        borders,
        [(0, of("ff0000")), (1, of("ff0000")), (2, of("00ff00"))]
    );
}

/// A number told to go somewhere gets there in its time, whole when shown and even when drawn, and another
/// word on it ends that.
#[test]
fn a_number_goes_evenly_where_it_is_told() {
    let mut state = ScreenState::new(&demo());
    let (name, min, max) = demo()
        .definition
        .values
        .iter()
        .find_map(|value| match value.kind {
            ValueKind::Number { min, max } => Some((value.name.clone(), min, max)),
            _ => None,
        })
        .expect("a number");
    let run = |from, to, ticks| ScreenOp::Run {
        value: name.clone(),
        from,
        to,
        ticks,
    };
    // Two seconds.
    state
        .apply(run(min, max, 60))
        .expect("a number of the screen");
    assert!(state.runs());
    assert_eq!(state.value(&name), Some(&ScreenValue::Number(min)));
    state.run(1.0);
    assert!((state.fraction(&name) - 0.5).abs() < 0.001);
    state.run(1.5);
    assert_eq!(state.value(&name), Some(&ScreenValue::Number(max)));
    assert!(!state.runs());
    // At once.
    state
        .apply(run(max, min, 0))
        .expect("a number of the screen");
    assert_eq!(state.value(&name), Some(&ScreenValue::Number(min)));
    assert!(!state.runs());
    // Told again while it goes.
    state
        .apply(run(min, max, 60))
        .expect("a number of the screen");
    state
        .apply(set(&name, ScreenValue::Number(min)))
        .expect("a number of the screen");
    state.run(1.0);
    assert_eq!(state.value(&name), Some(&ScreenValue::Number(min)));
    let unknown = ScreenOp::Run {
        value: "none".to_owned(),
        from: 0,
        to: 1,
        ticks: 30,
    };
    assert!(matches!(
        state.apply(unknown),
        Err(OpError::UnknownValue(_))
    ));
}

/// A screen that asks for a way and commits the player to it, drawn by `widget`.
fn asking(widget: &str) -> Arc<Screen> {
    let manifest = parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1, depends: [])"#)
        .expect("test manifest");
    let definition = r#"(
        actions: ["leave", "go"],
        inputs: [(name: "way", kind: Choice(options: ["left", "right"]))],
        confirms: [(action: "go", of: ["way"])],
    )"#;
    let look = format!(
        r#"(root: (kind: Panel, children: [
            (name: "way", kind: {widget}(of: "way")),
            (name: "said", kind: Text(value: "way.choice")),
            (name: "due", kind: Panel, visible_if: "go.due"),
            (name: "go", kind: Button(on_click: [Action("go")])),
            (name: "leave", kind: Button(on_click: [Action("leave")])),
        ]))"#
    );
    let screens = load_screens(&[ScreenPack {
        dir: "dir",
        manifest: &manifest,
        definitions: &[("ask.ron", definition)],
        looks: &[("ask.ron", look.as_str())],
        textures: &[],
    }]);
    Arc::new(
        screens
            .expect("loads")
            .remove("ns:ask")
            .expect("the screen"),
    )
}

/// Whichever widget draws it, a choice and a press change the same state, and the button follows the offers.
#[test]
fn a_choice_and_what_it_commits_to_follow_the_state() {
    for widget in ["Radio", "Dropdown"] {
        let mut app = app();
        app.add_observer(super::inputs::choose);
        let mut commands = app.world_mut().commands();
        open(
            &mut commands,
            "ns:ask".to_owned(),
            asking(widget),
            Vec::new(),
        );
        app.world_mut().flush();
        app.update();
        assert_eq!(display(&mut app, "due"), Display::Flex);
        click_on(&mut app, "go");
        assert!(asked(&mut app).is_empty(), "nothing to commit to yet");
        let root = roots(&mut app)[0];
        let apply = |app: &mut App, op| {
            let mut state = app.world_mut().get_mut::<ScreenState>(root).expect("open");
            state.apply(op).expect("fits");
            app.update();
        };
        let offer = |offer| ScreenOp::Offer {
            action: 1,
            offer: Some(offer),
        };
        apply(&mut app, offer(1));
        assert_eq!(display(&mut app, "due"), Display::None);

        let source = element(&mut app, "way");
        app.world_mut().trigger(ValueChange {
            source,
            value: 1_usize,
            is_final: true,
        });
        app.update();
        let said = element(&mut app, "said");
        let words = app.world().get::<Text>(said).expect("a text");
        assert_eq!(words.0, "ns.screen.ask.way.right");
        click_on(&mut app, "go");
        assert!(asked(&mut app).is_empty(), "the choice is on its way");
        let mut state = app.world_mut().get_mut::<ScreenState>(root).expect("open");
        assert_eq!(state.asked.take_unsent(), [(0, InputValue::Choice(1))]);
        let taken = ScreenOp::Input {
            input: 0,
            now: InputValue::Choice(1),
            answer: Some(InputAnswer::Accepted),
        };
        apply(&mut app, taken);
        apply(&mut app, offer(2));
        click_on(&mut app, "go");
        click_on(&mut app, "go");
        assert_eq!(asked(&mut app), ["go"], "{widget}: once for two clicks");
        click_on(&mut app, "leave");
        assert_eq!(asked(&mut app), ["leave"]);
    }
}
