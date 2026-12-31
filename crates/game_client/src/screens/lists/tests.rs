//! A list of a mod's screen, from what the server tells to the nodes, laid out by Bevy.

use std::collections::BTreeSet;

use bevy::ecs::system::RunSystemOnce;
use bevy::input::InputPlugin;
use bevy::input_focus::{InputDispatchPlugin, InputFocusPlugin, InputFocusVisible};
use bevy::text::EditableText;
use bevy::ui::InteractionDisabled;
use bevy::ui_widgets::{Activate, ScrollArea, ScrollAreaPlugin, ValueChange};
use bevy::window::PrimaryWindow;
use game_content::pack::parse_manifest;
use game_content::screens::{ScreenPack, load_screens};
use game_protocol::{
    BoundedList, BoundedText, InputValue, ListRow, RowSays, ScreenValue as WireValue,
};

use super::*;
use crate::schedule::ClientSet;
use crate::screens::inputs::{ScreenChoice, choose, look_for, reach};
use crate::screens::state::ScreenOp;
use crate::screens::view::{click, open, sync};
use crate::screens::{ScreenAction, state};
use crate::ui::button::UiButton;
use crate::ui::long::LongLists;
use crate::ui::search::SearchField;
use crate::ui::test_support::{add_layout, bounds, focus_on, focused, named, tap};
use crate::ui::text_field::replace;

const DEFINITION: &str = r#"(
    values: [(name: "open", kind: Flag)],
    inputs: [(name: "offer", kind: Row(of: "offers"))],
    lists: [(
        name: "offers",
        columns: [
            (name: "price", kind: Number(min: 0, max: 9999)),
            (name: "seller", kind: Text(max_length: 64)),
        ],
        reasons: ["sold_out"],
        search: ["seller"],
        orders: ["price", "seller"],
    )],
)"#;

/// Rows of 20 of its pixels, in a column of 200.
const LOOK: &str = r#"(root: (kind: Panel, layout: (direction: Column), children: [
    (kind: Scroll, layout: (width: Px(200), height: Px(200)), children: [
        (kind: List(of: "offers"), children: [
            (kind: Button(on_click: [Do("choose")]), layout: (width: Px(150), height: Px(20)), children: [
                (kind: Text(value: "price")),
                (kind: Text(value: "why"), visible_if: "refused"),
                (kind: Panel, visible_if: "chosen"),
            ]),
        ]),
    ]),
    (name: "loading", kind: Panel, visible_if: "offers.loading"),
    (name: "empty", kind: Panel, visible_if: "offers.empty"),
]))"#;

/// [`LOOK`], with a search and an order.
fn arranged_look() -> String {
    LOOK.replace(
        r#"(name: "loading""#,
        r#"(kind: TextField(of: "offers.search")),
    (kind: Cycler(of: "offers.order")),
    (kind: Button(on_click: [Do("offers.clear")])),
    (kind: Button(on_click: [Do("offers.reverse")])),
    (kind: Text(value: "offers.found"), visible_if: "offers.searching"),
    (name: "loading""#,
    )
}

fn screen(look: &str) -> Arc<Screen> {
    let manifest = parse_manifest(r#"(id: "ns", version: "0.1.0", api_version: 1, depends: [])"#)
        .expect("test manifest");
    let screens = load_screens(&[ScreenPack {
        dir: "dir",
        manifest: &manifest,
        definitions: &[("market.ron", DEFINITION)],
        looks: &[("market.ron", look)],
        textures: &[],
    }]);
    let mut screens = screens.expect("loads");
    Arc::new(screens.remove("ns:market").expect("the screen"))
}

/// The screen drawn as `look` says, its list shown and told no row yet.
fn market(look: &str) -> App {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins((InputPlugin, InputFocusPlugin, InputDispatchPlugin))
        .add_plugins((ScrollAreaPlugin, crate::schedule::plugin))
        .add_plugins((crate::ui::theme::plugin, crate::ui::scroll::plugin))
        .add_plugins((
            crate::ui::focus::plugin,
            crate::ui::recall::plugin,
            crate::ui::cycler::plugin,
            crate::ui::search::plugin,
            long::plugin,
        ))
        .init_resource::<Texts>()
        .init_resource::<ItemIcons>()
        .init_resource::<WantedIcons>()
        .add_message::<ScreenAction>()
        .add_observer(click)
        .add_observer(choose)
        .add_observer(look_for)
        .add_systems(
            Update,
            (
                arrange.after(crate::ui::search::tell),
                follow.before(LongLists::Plan),
                build.in_set(LongLists::Build),
                (sync.after(LongLists::Place), draw_icons, reach).chain(),
            )
                .chain()
                .in_set(ClientSet::Ui),
        );
    add_layout(&mut app, UVec2::new(1280, 720));
    app.world_mut().spawn((Window::default(), PrimaryWindow));
    let mut commands = app.world_mut().commands();
    let ops = vec![ScreenOp::ListShown { list: 0 }];
    open(&mut commands, "ns:market".to_owned(), screen(look), ops);
    app.world_mut().flush();
    settle(&mut app);
    app
}

fn settle(app: &mut App) {
    for _ in 0..4 {
        app.update();
    }
}

fn state(app: &mut App) -> Mut<'_, state::ScreenState> {
    let world = app.world_mut();
    let mut states = world.query::<&mut state::ScreenState>();
    states.single_mut(world).expect("the screen")
}

fn row(number: u64, price: i32, refused: Option<u8>) -> ListRow {
    sold_by("Ada", (number, price, refused))
}

fn sold_by(seller: &str, (number, price, refused): (u64, i32, Option<u8>)) -> ListRow {
    let columns = vec![
        WireValue::Number(price),
        WireValue::Text(BoundedText::new(seller).unwrap()),
    ];
    ListRow {
        number: RowNumber(number),
        says: RowSays {
            refused,
            columns: BoundedList::new(columns).unwrap(),
        },
    }
}

/// Rows are told, as the server does, and drawn.
fn tell(app: &mut App, rows: Vec<ListRow>) {
    let told = ScreenOp::ListRows {
        list: 0,
        loaded: true,
        rows,
    };
    state(app).apply(told).expect("fits");
    settle(app);
}

fn gone(app: &mut App, rows: &[u64]) {
    let rows = rows.iter().map(|row| RowNumber(*row)).collect();
    let gone = ScreenOp::ListGone { list: 0, rows };
    state(app).apply(gone).expect("fits");
    settle(app);
}

fn stocked(look: &str, count: u64) -> App {
    let mut app = market(look);
    let rows = (0..count).map(|number| row(number, 5, None));
    tell(&mut app, rows.collect());
    app
}

/// The buttons of the rows built, by their numbers.
fn buttons(app: &mut App) -> BTreeSet<u64> {
    let world = app.world_mut();
    let mut buttons = world.query::<&UiButton>();
    buttons
        .iter(world)
        .filter_map(|button| button.name.strip_prefix("offers:")?.parse().ok())
        .collect()
}

/// What the row says, of what is shown in it.
fn words(app: &mut App, row: u64) -> Vec<String> {
    let button = named(app, &format!("offers:{row}"));
    let world = app.world();
    let inside: &[Entity] = world.get::<Children>(button).expect("its elements");
    inside
        .iter()
        .filter(|entity| world.get::<Node>(**entity).expect("a node").display != Display::None)
        .filter_map(|entity| world.get::<Text>(*entity))
        .map(|text| text.0.clone())
        .collect()
}

fn press(app: &mut App, row: u64) {
    let entity = named(app, &format!("offers:{row}"));
    app.world_mut().trigger(Activate { entity });
    app.update();
}

/// The sentence of a row has what its row says, and follows it.
#[test]
fn a_row_says_a_sentence() {
    let price = r#"Text(value: "price")"#;
    let look = LOOK.replace(price, r#"Text(text: "ns.sale", with: ["price", "seller"])"#);
    let mut app = market(&look);
    tell(&mut app, vec![sold_by("Ada", (0, 5, None))]);
    let said = |app: &mut App| {
        let mut sentences = app.world_mut().query::<&crate::ui::rich::Worded>();
        let sentence = sentences.single(app.world()).expect("one row");
        assert_eq!(sentence.key, "ns.sale");
        sentence.args.clone()
    };
    assert_eq!(said(&mut app), ["5", "Ada"]);
    tell(&mut app, vec![sold_by("Bo", (0, 6, None))]);
    assert_eq!(said(&mut app), ["6", "Bo"]);
}

/// The same number of nodes for a long list and a longer one, and the first rows in sight.
#[test]
fn as_many_nodes_for_a_thousand_rows_as_for_five_thousand() {
    let nodes = |count: u64| {
        let mut app = stocked(LOOK, count);
        assert!(buttons(&mut app).contains(&0));
        assert!(buttons(&mut app).len() <= 128);
        assert_eq!(words(&mut app, 0), ["5"]);
        app.world().entities().count_spawned()
    };
    assert_eq!(nodes(1_000), nodes(5_000));
}

/// None, one, those a menu would build whole, one more, and as many as there may be: all can be reached.
#[test]
fn a_list_of_any_length_is_gone_through_to_its_last_row() {
    for count in [0, 1, 32, 33, 1_000, 5_000] {
        let mut app = stocked(LOOK, count);
        assert_eq!(buttons(&mut app).is_empty(), count == 0);
        let Some(last) = count.checked_sub(1) else {
            continue;
        };
        let first = named(&mut app, "offers:0");
        focus_on(&mut app, first);
        app.world_mut().resource_mut::<InputFocusVisible>().0 = true;
        tap(&mut app, KeyCode::End);
        settle(&mut app);
        let row = named(&mut app, &format!("offers:{last}"));
        assert_eq!(focused(&app), Some(row), "{count}");
        let world = app.world_mut();
        let mut areas = world.query_filtered::<Entity, With<ScrollArea>>();
        let area = areas.single(world).expect("one column");
        let (sight, row) = (bounds(&app, area), bounds(&app, row));
        assert!(row.max.y <= sight.max.y + 1.5, "{count}: {row:?} {sight:?}");
        assert!(sight.height() < 720.0, "{count}: it scrolls");
    }
}

/// A price that changes is written where it is: no node comes or goes, nothing moves, the keyboard stays.
#[test]
fn a_row_that_changes_is_the_same_row() {
    let mut app = stocked(LOOK, 1_000);
    let button = named(&mut app, "offers:3");
    focus_on(&mut app, button);
    app.update();
    let (at, count) = (bounds(&app, button), app.world().entities().count_spawned());
    tell(&mut app, vec![row(3, 7, Some(0)), row(900, 7, None)]);
    assert_eq!(
        words(&mut app, 3),
        ["7", "ns.screen.market.offers.sold_out"]
    );
    assert_eq!(words(&mut app, 4), ["5"]);
    assert_eq!(named(&mut app, "offers:3"), button);
    assert_eq!(focused(&app), Some(button));
    assert_eq!(bounds(&app, button), at);
    assert_eq!(app.world().entities().count_spawned(), count);
}

#[test]
fn a_row_is_chosen_and_one_refused_is_not() {
    let mut app = stocked(LOOK, 40);
    press(&mut app, 2);
    let sent = state(&mut app).asked.take_unsent();
    assert_eq!(sent, [(0, InputValue::Row(Some(RowNumber(2))))]);
    let marked = |app: &mut App, row: u64| {
        let button = named(app, &format!("offers:{row}"));
        let inside = app.world().get::<Children>(button).expect("its elements");
        let mark = app.world().get::<Node>(inside[2]).expect("a node");
        mark.display == Display::Flex
    };
    assert!(marked(&mut app, 2) && !marked(&mut app, 3));
    tell(&mut app, vec![row(3, 5, Some(0))]);
    let refused = named(&mut app, "offers:3");
    assert!(app.world().get::<InteractionDisabled>(refused).is_some());
    press(&mut app, 3);
    assert_eq!(state(&mut app).asked.row_of(0), Some(RowNumber(2)));
}

/// A button held down as its row goes, or as another row takes its place, chooses nothing else.
#[test]
fn a_button_is_never_of_another_row() {
    let mut app = stocked(LOOK, 40);
    let held = named(&mut app, "offers:2");
    gone(&mut app, &[0, 1]);
    assert_eq!(named(&mut app, "offers:2"), held, "it moved with its row");
    gone(&mut app, &[2]);
    // Made again, it is another.
    tell(&mut app, vec![row(41, 5, None)]);
    assert!(app.world().get_entity(held).is_err(), "it went with it");
    // A row that went as its button was let go is not chosen.
    let late = RowAt {
        list: 0,
        number: RowNumber(2),
    };
    state(&mut app).choose_row(late);
    assert_eq!(state(&mut app).asked.row_of(0), None);
    assert!(!state(&mut app).asked.has_unsent());
}

/// What the list says beside its rows, and a new source in it.
#[test]
fn a_list_says_that_it_comes_and_that_it_is_empty() {
    let shown = |app: &mut App| {
        let state = state(app);
        (state.flag("offers.loading"), state.flag("offers.empty"))
    };
    let mut app = market(LOOK);
    assert_eq!(shown(&mut app), (true, false));
    tell(&mut app, Vec::new());
    assert_eq!(shown(&mut app), (false, true));
    tell(&mut app, vec![row(1, 5, None)]);
    assert_eq!(shown(&mut app), (false, false));
    state(&mut app)
        .apply(ScreenOp::ListShown { list: 0 })
        .expect("fits");
    settle(&mut app);
    assert_eq!(shown(&mut app), (true, false));
    assert!(buttons(&mut app).is_empty());
}

/// Side by side, all the rows are there, on as many lines as it takes.
#[test]
fn a_list_of_another_shape_has_all_its_rows() {
    let look = LOOK
        .replace(
            r#"(kind: List(of: "offers"),"#,
            r#"(kind: List(of: "offers"), layout: (direction: Row),"#,
        )
        .replace("Px(150)", "Px(50)");
    let mut app = stocked(&look, 100);
    assert_eq!(buttons(&mut app).len(), 100);
    let (first, second) = (named(&mut app, "offers:0"), named(&mut app, "offers:1"));
    let tenth = named(&mut app, "offers:9");
    let (first, second, tenth) = (
        bounds(&app, first),
        bounds(&app, second),
        bounds(&app, tenth),
    );
    assert!(second.min.x >= first.max.x - 1.0 && second.min.y == first.min.y);
    assert!(tenth.min.y > first.min.y);
}

/// Another size of the window builds the screen again: the player is where they were in its lists.
#[test]
fn a_screen_built_again_shows_the_same_rows() {
    let mut app = stocked(LOOK, 1_000);
    let world = app.world_mut();
    let mut areas = world.query_filtered::<Entity, With<ScrollArea>>();
    let area = areas.single(world).expect("one column");
    world.get_mut::<ScrollPosition>(area).expect("scrolls").0.y = 6_000.0;
    settle(&mut app);
    let seen = |app: &mut App| {
        let world = app.world_mut();
        let mut areas = world.query_filtered::<Entity, With<ScrollArea>>();
        let sight = areas.single(world).expect("one column");
        let sight = bounds(app, sight);
        let mut rows = buttons(app).into_iter();
        rows.find(|row| {
            let button = named(app, &format!("offers:{row}"));
            bounds(app, button).min.y >= sight.min.y
        })
        .expect("a row in sight")
    };
    let row = seen(&mut app);
    assert!(row > 20, "{row}");
    build_again(&mut app);
    assert!(
        seen(&mut app).abs_diff(row) <= 1,
        "{} {row}",
        seen(&mut app)
    );
}

/// The nodes go, for others of the same screen.
fn build_again(app: &mut App) {
    let world = app.world_mut();
    let mut roots = world.query_filtered::<Entity, With<ScreenRoot>>();
    let root = roots.single(world).expect("the screen");
    leave(world, root);
    let (open, state) = (
        world.get::<ScreenRoot>(root).expect("open").clone(),
        world.get::<ScreenState>(root).expect("open").clone(),
    );
    world.entity_mut(root).despawn_related::<Children>();
    let build =
        move |mut commands: Commands<'_, '_>, theme: Res<'_, UiTheme>, texts: Res<'_, Texts>| {
            let skin = Skin::new((root, &open, &state), &theme, &texts, None);
            let look = open.screen.look.as_ref().expect("a look");
            commands.entity(root).with_children(|parent| {
                skin.spawn(parent, &look.root);
            });
        };
    world.run_system_once(build).expect("built");
    come_back(world, root);
    settle(app);
}

fn field(app: &mut App) -> Entity {
    let world = app.world_mut();
    let mut fields = world.query_filtered::<Entity, With<SearchField>>();
    fields.single(world).expect("one search")
}

fn type_in(app: &mut App, text: &str) {
    let field = field(app);
    let mut typed = app.world_mut().get_mut::<EditableText>(field);
    replace(typed.as_mut().expect("a field"), text);
    settle(app);
}

fn typed(app: &mut App) -> String {
    let field = field(app);
    let typed = app.world().get::<EditableText>(field).expect("a field");
    typed.value().to_string()
}

/// The rows built, from the top.
fn in_order(app: &mut App) -> Vec<u64> {
    let rows = buttons(app).into_iter();
    let mut rows: Vec<(f32, u64)> = rows
        .map(|row| {
            let button = named(app, &format!("offers:{row}"));
            (bounds(app, button).min.y, row)
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, row)| row).collect()
}

/// Four offers, whose prices go down.
fn arranged() -> App {
    let mut app = market(&arranged_look());
    let sellers = ["Ada", "Bob", "Zoé", "Bob"];
    let rows = sellers.iter().zip([(0, 40), (1, 30), (2, 20), (3, 10)]);
    let rows = rows.map(|(seller, (number, price))| sold_by(seller, (number, price, None)));
    tell(&mut app, rows.collect());
    app
}

#[test]
fn a_search_shows_the_rows_that_have_it_and_leaves_the_one_chosen() {
    let mut app = arranged();
    press(&mut app, 0);
    let bob = named(&mut app, "offers:1");
    type_in(&mut app, "bob");
    assert_eq!(in_order(&mut app), [1, 3]);
    assert_eq!(named(&mut app, "offers:1"), bob, "not built again");
    assert_eq!(state(&mut app).asked.row_of(0), Some(RowNumber(0)));
    let world = app.world_mut();
    let mut texts = world.query::<&Text>();
    assert!(texts.iter(world).any(|text| text.0 == "2 of 4"));
    // One more that has it.
    tell(&mut app, vec![sold_by("Bobby", (9, 5, None))]);
    assert_eq!(in_order(&mut app), [1, 3, 9]);

    let clears = named(&mut app, "screen:offers.clear");
    assert!(app.world().get::<InteractionDisabled>(clears).is_none());
    app.world_mut().trigger(Activate { entity: clears });
    settle(&mut app);
    assert_eq!(typed(&mut app), "");
    assert_eq!(in_order(&mut app), [0, 1, 2, 3, 9]);
    assert!(app.world().get::<InteractionDisabled>(clears).is_some());
}

/// A row is under its own button wherever it goes: one held down as the order changes is let go on another.
#[test]
fn another_order_moves_the_rows_and_builds_none() {
    let mut app = arranged();
    let held = named(&mut app, "offers:0");
    let next = named(&mut app, "screen:offers.order:next");
    app.world_mut().trigger(Activate { entity: next });
    settle(&mut app);
    assert_eq!(in_order(&mut app), [3, 2, 1, 0], "by price");
    assert_eq!(named(&mut app, "offers:0"), held);
    // The dearest is the cheapest from now on.
    tell(&mut app, vec![row(0, 1, None)]);
    assert_eq!(in_order(&mut app), [0, 3, 2, 1]);
    app.world_mut().trigger(Activate { entity: next });
    settle(&mut app);
    assert_eq!(in_order(&mut app), [0, 1, 3, 2], "by seller");
    let turns = named(&mut app, "screen:offers.reverse");
    app.world_mut().trigger(Activate { entity: turns });
    settle(&mut app);
    assert_eq!(in_order(&mut app), [2, 1, 3, 0]);
    assert!(
        !state(&mut app).asked.has_unsent(),
        "the server is told nothing"
    );
}

/// From its search the keyboard goes to the first row found, and Down is a key of nothing else there.
#[test]
fn the_keyboard_goes_from_the_search_to_what_it_found() {
    let mut app = arranged();
    type_in(&mut app, "zoe");
    let field = field(&mut app);
    focus_on(&mut app, field);
    tap(&mut app, KeyCode::ArrowDown);
    settle(&mut app);
    let found = named(&mut app, "offers:2");
    assert_eq!(focused(&app), Some(found));
    assert_eq!(state(&mut app).asked.row_of(0), None, "it is not chosen");
}

#[test]
fn a_screen_built_again_is_seen_as_the_player_arranged_it() {
    let mut app = arranged();
    type_in(&mut app, "bob");
    state(&mut app).lists.put_in_order(0, 1);
    settle(&mut app);
    build_again(&mut app);
    assert_eq!(typed(&mut app), "bob");
    assert_eq!(in_order(&mut app), [3, 1]);
    let next = named(&mut app, "screen:offers.order:next");
    app.world_mut().trigger(Activate { entity: next });
    settle(&mut app);
    assert_eq!(state(&mut app).lists.order(0), 2, "from the one it was in");
}

/// Drawn by the look, as the choices of the screen are.
#[test]
fn an_order_is_chosen_in_either_widget() {
    for kind in ["Dropdown", "Radio"] {
        let look = arranged_look().replace("Cycler(", &format!("{kind}("));
        let mut app = market(&look);
        let world = app.world_mut();
        let mut widgets = world.query::<(Entity, &ScreenChoice)>();
        let (widget, drawn) = widgets.single(world).expect("the order");
        let word = |word: &str| format!("ns.screen.market.offers.order.{word}");
        assert_eq!(drawn.choice.choices, ["given", "price", "seller"].map(word));
        assert_eq!(
            (drawn.choice.selected, drawn.choice.radio),
            (0, kind == "Radio")
        );
        world.trigger(ValueChange {
            source: widget,
            value: 2_usize,
            is_final: true,
        });
        assert_eq!(state(&mut app).lists.order(0), 2);
    }
}
