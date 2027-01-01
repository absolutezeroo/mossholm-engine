//! The displays: built from what the world has, filled as time passes, hidden while their condition does not hold; the
//! shipped ones read the shipped gauges, and those of the example packs what their scripts may say.

use game_content::gauges::{GaugeBounds, GaugeTable};
use game_content::pack::parse_manifest;
use game_content::screens::{HudCondition, ScreenDef, ScreenDefs, ValueDef, check_hud};
use game_protocol::{BoundedList, BoundedText, GaugeNow, GaugesNow};

use bevy::ecs::system::RunSystemOnce;

use super::*;
use crate::app_state::AppState;
use crate::looks::Item;
use crate::ui::places::own::{Anchor, Arrangement, OwnPlace};
use crate::ui::places::{Form, OverGame};
use crate::ui::test_support::{
    WINDOWS, add_layout, add_layout_of_menus, bounds, show_in, wear_shipped,
};

const DISPLAY: &str = r#"(root: (kind: Panel, children: [
    (kind: Text(value: "life")),
    (kind: Progress(value: "life"), layout: (width: Px(100), height: Px(4))),
    (kind: Text(value: "breath"), visible_if: "breath < max"),
    (kind: Text(value: "gone")),
    (kind: Panel, visible_if: "gone > min", children: [(kind: Text(value: "life"))]),
]))"#;

fn hud(src: &str) -> MenuLook {
    let manifest = parse_manifest(r#"(id: "a", version: "0.1.0", api_version: 1)"#).unwrap();
    let hud = check_hud("a/assets/ui/hud/x.ron", src, &manifest, &Default::default()).unwrap();
    MenuLook::display("a:x".to_owned(), "a".to_owned(), hud)
}

/// In game, in a world whose gauges are `a:breath` (0 to 15) and `a:life` (0 to 20).
fn app(displays: Vec<MenuLook>) -> App {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        crate::app_state::plugin,
        crate::ui::theme::plugin,
        plugin,
    ))
    .init_resource::<Menus>()
    .init_resource::<Texts>()
    .init_resource::<Tick>()
    .add_sub_state::<ClientPhase>();
    let to = |max| GaugeBounds { min: 0, max };
    let table = GaugeTable::new(vec![
        ("a:breath".to_owned(), to(15_000)),
        ("a:life".to_owned(), to(20_000)),
    ]);
    app.insert_resource(GaugeNames(table.unwrap()))
        .insert_resource(Huds(displays));
    app.update();
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Session);
    app.update();
    app.world_mut()
        .resource_mut::<NextState<ClientPhase>>()
        .set(ClientPhase::InGame);
    app.update();
    app
}

fn tell(app: &mut App, tick: u32, gauges: &[(u8, i32, i32)]) {
    let gauges = gauges
        .iter()
        .map(|&(gauge, value, rate)| GaugeNow {
            gauge,
            value,
            rate,
            max: if gauge == 0 { 15_000 } else { 20_000 },
        })
        .collect();
    tell_all(app, tick, gauges);
}

fn tell_all(app: &mut App, tick: u32, gauges: Vec<GaugeNow>) {
    let gauges = BoundedList::new(gauges).unwrap();
    app.insert_resource(ToldGauges(Some(GaugesNow { tick, gauges })));
}

/// The words of each text that is not hidden, in the order they were built.
fn words(app: &mut App) -> Vec<String> {
    let mut texts = app
        .world_mut()
        .query::<(Entity, &Text, Option<&Node>, &HudText)>();
    let mut found: Vec<_> = texts
        .iter(app.world())
        .filter(|(_, _, node, _)| node.is_none_or(|node| node.display != Display::None))
        .map(|(entity, text, ..)| (entity, text.0.clone()))
        .collect();
    found.sort_by_key(|(entity, _)| *entity);
    found.into_iter().map(|(_, words)| words).collect()
}

fn root_shown(app: &mut App) -> bool {
    let mut roots = app
        .world_mut()
        .query_filtered::<&Node, (With<HudShown>, Without<ChildOf>)>();
    let node = roots.single(app.world()).unwrap();
    node.display == Display::Flex
}

#[test]
fn a_display_follows_what_was_told_as_time_passes() {
    let mut app = app(vec![hud(DISPLAY)]);
    assert!(!root_shown(&mut app), "nothing was told yet");
    tell(&mut app, 100, &[(0, 15_000, 0), (1, 12_500, -1_000)]);
    app.insert_resource(Tick(100));
    app.update();
    assert!(root_shown(&mut app));
    // What the world has not is not built, with what is in it; a full breath is hidden.
    assert_eq!(words(&mut app), ["13"]);
    app.insert_resource(Tick(100 + 5 * game_sim::TICK_HZ));
    app.update();
    assert_eq!(words(&mut app), ["8"]);
    let mut fills = app.world_mut().query::<(&HudFill, &Node)>();
    let (_, node) = fills.single(app.world()).unwrap();
    assert_eq!(node.width, Val::Percent(37.5));
    tell(&mut app, 300, &[(0, 7_000, 0), (1, 1, 0)]);
    app.update();
    let mut said = words(&mut app);
    said.sort();
    assert_eq!(said, ["1", "7"], "the last bit of life is not none");
}

/// Whatever a server says: numbers out of the list, values out of the bounds, a tick to come.
#[test]
fn what_cannot_be_is_ignored_or_brought_within_the_bounds() {
    let mut app = app(vec![hud(DISPLAY)]);
    let odd = [(9, 5, 5), (1, i32::MAX, i32::MIN), (0, i32::MIN, i32::MAX)];
    tell(&mut app, u32::MAX, &odd);
    for tick in [0, 1, u32::MAX, u32::MAX - 5, u32::MAX / 2] {
        app.insert_resource(Tick(tick));
        app.update();
        for word in words(&mut app) {
            let value: i32 = word.parse().unwrap();
            assert!((0..=20).contains(&value), "{value} at {tick}");
        }
    }
}

/// A bar is as full as the player's own bound says, a mark in percent goes by it, a text may say it; and
/// one that cannot be shows nothing odd.
#[test]
fn a_display_goes_by_the_bound_the_player_has_now() {
    let shown = hud(r#"(root: (kind: Panel, children: [
        (kind: Text(value: "life"), visible_if: "life < 60%"),
        (kind: Text(value: "life max")),
        (kind: Progress(value: "life"), layout: (width: Px(100), height: Px(4))),
    ]))"#);
    let mut app = app(vec![shown]);
    let life = |value, max| GaugeNow {
        gauge: 1,
        value,
        rate: 0,
        max,
    };
    let width = |app: &mut App, told: GaugeNow| {
        tell_all(app, 0, vec![told]);
        app.update();
        let mut fills = app.world_mut().query::<(&HudFill, &Node)>();
        let width = fills.single(app.world()).unwrap().1.width;
        (words(app), width)
    };
    // The order the texts were made in says nothing here: only which are shown.
    let sorted = |(mut words, width): (Vec<String>, Val)| {
        words.sort();
        (words, width)
    };
    let said = |all: &[&str]| all.iter().map(|&word| word.to_owned()).collect::<Vec<_>>();
    assert_eq!(
        sorted(width(&mut app, life(15_000, 20_000))),
        (said(&["20"]), Val::Percent(75.0))
    );
    assert_eq!(
        sorted(width(&mut app, life(15_000, 30_000))),
        (said(&["15", "30"]), Val::Percent(50.0))
    );
    let (_, none) = width(&mut app, life(15_000, i32::MIN));
    assert_eq!(none, Val::Percent(0.0));
}

#[test]
fn it_goes_with_the_game() {
    let mut app = app(vec![hud(DISPLAY), hud(DISPLAY)]);
    let roots = |app: &mut App| {
        let mut roots = app
            .world_mut()
            .query_filtered::<(), (With<HudShown>, Without<ChildOf>)>();
        roots.iter(app.world()).count()
    };
    assert_eq!(roots(&mut app), 2, "each display is added to the others");
    tell(&mut app, 0, &[(1, 1_000, 0)]);
    app.world_mut()
        .resource_mut::<NextState<AppState>>()
        .set(AppState::Title);
    app.update();
    assert_eq!(roots(&mut app), 0);
    assert_eq!(*app.world().resource::<ToldGauges>(), ToldGauges(None));
}

#[test]
fn a_condition_compares_with_a_mark_of_the_gauge() {
    let bounds = GaugeBounds {
        min: 0,
        max: 20_000,
    };
    let marked = |text: &str, value| match HudCondition::parse("a", text) {
        Some(HudCondition::Compares(_, compare, mark)) => {
            compare.holds(value, mark.between((bounds.min, bounds.max), 1000))
        }
        other => panic!("{other:?}"),
    };
    assert!(marked("life < 30%", 5_999) && !marked("life < 30%", 6_000));
    assert!(marked("life >= max", 20_000) && !marked("life > 6", 6_000));
    assert_eq!(
        (share(5_000, (0, 20_000)), written(5_001, 1000)),
        (0.25, "6".to_owned())
    );
    assert_eq!(
        (written(0, 1000), written(-1_500, 1000)),
        ("0".to_owned(), "-1".to_owned())
    );
    assert_eq!(written(-7, 1), "-7");
    assert_eq!(share(5, (i32::MIN, i32::MIN)), 0.0);
}

/// The screens of a world with one of a quest, and one that asks something.
fn screens() -> ServerScreens {
    let value = |name: &str, kind| ValueDef {
        name: name.to_owned(),
        kind,
    };
    let quest = ScreenDef {
        values: vec![
            value("title", ValueKind::Text { max_length: 16 }),
            value("done", ValueKind::Number { min: 0, max: 4 }),
            value("urgent", ValueKind::Flag),
        ],
        ..ScreenDef::default()
    };
    let asks = ScreenDef {
        actions: vec!["take".to_owned()],
        ..quest.clone()
    };
    let screens = [("a:asks", asks), ("a:quest", quest)];
    ServerScreens(ScreenDefs::new(
        screens
            .map(|(name, screen)| (name.to_owned(), screen))
            .into(),
    ))
}

const ASKS: u16 = 0;
const QUEST: u16 = 1;

/// What a script says is written, compared and drawn beside the gauges, only while the script shows it.
#[test]
fn a_display_follows_what_scripts_say() {
    let shows = |screen: &str| {
        hud(&format!(
            r#"(shows: "{screen}", place: (at: TopRight), root: (kind: Panel, children: [
            (kind: Text(value: "title")),
            (kind: Text(value: "done")),
            (kind: Text(value: "done max"), visible_if: "done >= 50%"),
            (kind: Text(value: "life"), visible_if: "urgent"),
            (kind: Text(value: "urgent")),
            (kind: Text(text: "a.sentence", with: ["title", "done", "done max", "life"])),
            (kind: Text(text: "a.sentence", with: ["title", "urgent"])),
            (kind: Text(text: "a.sentence", with: ["gone"])),
            (kind: Progress(value: "done"), layout: (width: Px(100), height: Px(4))),
            (kind: Progress(value: "title"), layout: (width: Px(100), height: Px(4))),
        ]))"#
        ))
    };
    let mut app = app(vec![shows("quest"), shows("asks"), shows("gone")]);
    let screens = screens();
    // As the handshake leaves it, before the player enters the world: here, drawn again.
    app.insert_resource(ServerScreens(screens.0.clone()));
    app.world_mut().run_system_once(spawn).unwrap();
    app.update();
    let text = |text: &str| ScreenValue::Text(BoundedText::new(text).unwrap());
    let say = |app: &mut App, (screen, value): (u16, u8), now: ScreenValue| {
        let mut told = app.world_mut().resource_mut::<ToldDisplays>();
        told.set(&screens.0, (screen, value), now);
        app.update();
        let mut said = words(app);
        said.sort();
        said
    };
    assert!(!root_shown(&mut app), "one alone is of this world");

    // Before it is shown, nothing is kept of it, nor of what could be asked something.
    say(&mut app, (QUEST, 0), text("early"));
    let mut told = app.world_mut().resource_mut::<ToldDisplays>();
    told.show(&screens.0, QUEST, true);
    told.show(&screens.0, ASKS, true);
    told.show(&screens.0, 9, true);
    assert!(!told.is_shown(ASKS) && !told.is_shown(9));
    app.update();
    assert!(root_shown(&mut app));
    assert_eq!(words(&mut app), ["", ""], "nothing is given yet");

    assert_eq!(
        say(&mut app, (QUEST, 0), text("To the\nmill")),
        ["", "To the mill"]
    );
    assert_eq!(
        say(&mut app, (QUEST, 1), ScreenValue::Number(1)),
        ["1", "To the mill"]
    );
    assert_eq!(
        say(&mut app, (QUEST, 1), ScreenValue::Number(2)),
        ["2", "4", "To the mill"]
    );
    let mut fills = app.world_mut().query::<(&HudFill, &Node)>();
    let (_, node) = fills.single(app.world()).unwrap();
    assert_eq!(node.width, Val::Percent(50.0));

    // What its file does not say is left as it is.
    for (value, wrong) in [
        (1, ScreenValue::Number(5)),
        (1, ScreenValue::Flag(true)),
        (0, text("far too long a title")),
        (3, ScreenValue::Flag(true)),
    ] {
        let said = say(&mut app, (QUEST, value), wrong);
        assert_eq!(said, ["2", "4", "To the mill"]);
    }
    let gauges = [(1, 12_500, 0)];
    tell(&mut app, 0, &gauges);
    assert_eq!(
        say(&mut app, (QUEST, 2), ScreenValue::Flag(true)),
        ["13", "2", "4", "To the mill"]
    );
    let mut sentences = app.world_mut().query::<&Worded>();
    let sentence = sentences.single(app.world()).expect("what is of it");
    assert_eq!(sentence.args, ["To the mill", "2", "4", "13"]);

    // Shown again, it starts anew.
    let mut told = app.world_mut().resource_mut::<ToldDisplays>();
    told.show(&screens.0, QUEST, false);
    app.update();
    assert!(!root_shown(&mut app));
    let mut told = app.world_mut().resource_mut::<ToldDisplays>();
    told.show(&screens.0, QUEST, true);
    app.update();
    assert_eq!(words(&mut app), ["", ""]);
}

/// Its own flag, though a rule of the modes has that name too.
#[test]
fn a_flag_is_of_the_display_before_it_is_of_the_mode() {
    let display = hud(
        r#"(shows: "quest", place: (at: Top), root: (kind: Panel, children: [(kind: Panel, visible_if: "harmed")]))"#,
    );
    let quest = |flag: &str| {
        let values = vec![ValueDef {
            name: flag.to_owned(),
            kind: ValueKind::Flag,
        }];
        let quest = ScreenDef {
            values,
            ..ScreenDef::default()
        };
        ScreenDefs::new([("a:quest".to_owned(), quest)].into())
    };
    let gauges = GaugeNames(GaugeTable::new(Vec::new()).unwrap());
    let read = |screens: &ScreenDefs| {
        let reads = Reads::of(&display, &gauges, screens).expect("of this world");
        reads.condition("harmed").expect("a condition")
    };
    assert!(matches!(read(&quest("harmed")), HudShown::Flag(_)));
    assert!(matches!(read(&quest("other")), HudShown::Mode(_)));
}

/// The errand of `content/examples` writes all that its script says, under the names of its screen.
#[test]
fn the_errand_of_the_examples_is_written() {
    let content = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let (_, huds, _) = looks::load(content);
    let errand = (huds.0.into_iter()).find(|hud| hud.id == "examples:errand");
    let file = include_str!("../../../../content/examples/screens/errand.ron");
    let screen: ScreenDef = ron::from_str(file).unwrap();
    let screens = ServerScreens(ScreenDefs::new(
        [("examples:errand".to_owned(), screen)].into(),
    ));
    let mut app = app(vec![errand.unwrap()]);
    app.insert_resource(ServerScreens(screens.0.clone()));
    app.world_mut().run_system_once(spawn).unwrap();
    let mut told = app.world_mut().resource_mut::<ToldDisplays>();
    told.show(&screens.0, 0, true);
    let title = ScreenValue::Text(BoundedText::new("Put up posts").unwrap());
    let given = [title, ScreenValue::Number(4), ScreenValue::Flag(true)];
    for (value, now) in (0..).zip(given) {
        told.set(&screens.0, (0, value), now);
    }
    app.update();
    assert_eq!(words(&mut app), ["Put up posts"]);
    let mut sentences = app.world_mut().query::<&Worded>();
    let sentence = sentences.single(app.world()).unwrap();
    assert_eq!(sentence.key, "examples.hud.errand.posts");
    assert_eq!(sentence.args, ["4", "5"]);
    let mut shown = app.world_mut().query::<(&HudShown, &Node)>();
    let shown = shown.iter(app.world());
    // The whole of it, then "One more".
    assert_eq!(
        shown
            .filter(|(_, node)| node.display == Display::Flex)
            .count(),
        2
    );
    let mut fills = app.world_mut().query::<(&HudFill, &Node)>();
    // In its two forms.
    let widths: Vec<Val> = fills
        .iter(app.world())
        .map(|(_, node)| node.width)
        .collect();
    assert_eq!(widths, [Val::Percent(80.0); 2]);
}

/// The shipped displays are read without a fault, and show gauges the shipped pack has.
#[test]
fn the_shipped_displays_show_the_shipped_gauges() {
    let content = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let (_, huds, errors) = looks::load(content);
    assert_eq!(errors, Vec::<String>::new());
    let shipped = game_content::test_support::shipped();
    let table = GaugeNames(shipped.gauges.table());
    let survival: Vec<_> = (huds.0.iter())
        .filter(|hud| hud.pack == "mossholm_survival")
        .collect();
    // Breath, hunger, life; and what the elder has left, which a script says on a screen: of no gauge.
    let (scripted, survival): (Vec<_>, Vec<_>) =
        (survival.into_iter()).partition(|hud| hud.shows.is_some());
    assert_eq!((survival.len(), scripted.len()), (3, 1));
    let none = ServerScreens::default();
    // This world has none of its screens.
    for hud in scripted {
        assert!(shown(hud, &table, &none).is_none(), "{}", hud.id);
    }
    for hud in survival {
        assert!(shown(hud, &table, &none).is_some(), "{}", hud.id);
    }
}

/// Every display of the shipped packs, and all that the engine says over the game, at once, with more to say than a game
/// ever has.
fn everything() -> App {
    let content = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../content"));
    let (_, huds, _) = looks::load(content);
    let shipped = game_content::test_support::shipped();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        crate::app_state::plugin,
        crate::ui::theme::plugin,
        crate::ui::places::plugin,
    ))
    .init_resource::<Menus>()
    .init_resource::<Texts>()
    .init_resource::<Tick>()
    .init_resource::<ServerScreens>()
    .insert_resource(GaugeNames(shipped.gauges.table()))
    .insert_resource(huds);
    add_layout_of_menus(&mut app);
    wear_shipped(&mut app);
    add_layout(&mut app, UVec2::new(1280, 720));
    let world = app.world_mut();
    world.run_system_once(spawn).unwrap();
    for name in ["block_bar", "notices", "messages", "statuses", "subtitles"] {
        world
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
                        items: &said,
                        ..Facts::quiet(Color::NONE)
                    };
                    looks::spawn_over_game(&mut commands, name, (), parts, facts).unwrap();
                },
            )
            .unwrap();
    }
    // Without `follow`, whatever their conditions say.
    app
}

/// What the list `name` of one of the engine's looks says.
fn said(name: &str) -> Vec<Item> {
    let long = "The server can no longer save this world: blocks cannot be changed, and what you do from now on will be lost.";
    let item = |number: usize| Item {
        id: number.to_string(),
        values: vec![
            ("notice", long.to_owned()),
            ("message", long.to_owned()),
            ("name", "Poisoned by a mushroom".to_owned()),
            ("time", "12:30".to_owned()),
            ("words", "Something breaks behind the wall".to_owned()),
            ("way", ">".to_owned()),
        ],
        holds: vec!["error"],
        ..Item::default()
    };
    let count = match name {
        "notices" | "messages" => 1,
        "helpful" | "harmful" => 3,
        _ => 5,
    };
    (0..count).map(item).collect()
}

/// The displays that are seen, by name, where the layout has them.
fn seen(app: &mut App) -> Vec<(String, Rect)> {
    let world = app.world_mut();
    let shown: Vec<(Entity, Entity)> = world
        .query_filtered::<(Entity, &ChildOf, &Visibility), With<Form>>()
        .iter(world)
        .filter(|(.., visibility)| **visibility != Visibility::Hidden)
        .map(|(form, root, _)| (form, root.parent()))
        .collect();
    (shown.into_iter())
        .map(|(form, root)| {
            let id = app.world().get::<OverGame>(root).unwrap().id.clone();
            (id, bounds(app, form))
        })
        .collect()
}

/// In every window, whatever size the player chose: nothing covers anything, nor where they aim, and the bar and the
/// notices are whole.
#[test]
fn the_shipped_displays_never_cover_one_another() {
    let mut app = everything();
    for size in WINDOWS {
        for factor in [0.5, 1.0, 1.5] {
            show_in(&mut app, size, factor);
            let case = format!("{size} at {factor}");
            let shown = seen(&mut app);
            for name in ["block_bar", "notices", "messages"] {
                assert!(
                    shown.iter().any(|(id, _)| id == name),
                    "{case}: no {name} among {shown:?}"
                );
            }
            let window = Rect::from_corners(Vec2::ZERO, size.as_vec2()).inflate(1.0);
            let middle = Rect::from_center_size(size.as_vec2() / 2.0, Vec2::splat(20.0));
            for (index, (id, place)) in shown.iter().enumerate() {
                assert!(
                    window.contains(place.min) && window.contains(place.max),
                    "{case}: {id} {place:?} is out of the window"
                );
                assert!(
                    place.intersect(middle).is_empty(),
                    "{case}: {id} {place:?} is where the player aims"
                );
                for (other, at) in &shown[index + 1..] {
                    let shared = place.intersect(*at);
                    assert!(
                        shared.width() <= 1.0 || shared.height() <= 1.0,
                        "{case}: {id} {place:?} covers {other} {at:?}"
                    );
                }
            }
        }
    }
    // The usual window has room for all of it, whole.
    show_in(&mut app, UVec2::new(1920, 1080), 1.0);
    assert_eq!(seen(&mut app).len(), 8);
    assert_eq!(*app.world().resource::<LeftOut>(), LeftOut(0));
}

/// Life and hunger are over the bar, side by side, as wide as its slots: its frame goes past them.
#[test]
fn the_shipped_gauges_stand_over_the_bar() {
    let mut app = everything();
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    let shown = seen(&mut app);
    let at = |name: &str| {
        let found = shown.iter().find(|(id, _)| id == name);
        found.unwrap_or_else(|| panic!("no {name}")).1
    };
    let bar = at("block_bar");
    let (life, hunger) = (at("mossholm_survival:life"), at("mossholm_survival:hunger"));
    let breath = at("mossholm_survival:breath");
    assert!((life.min.y - hunger.min.y).abs() <= 1.0);
    assert!(life.max.x <= hunger.min.x && life.max.y <= bar.min.y);
    // The `padding` of its panel.
    let slots = bar.inflate(-5.0);
    assert!((life.min.x - slots.min.x).abs() <= 1.0, "{life:?} {bar:?}");
    assert!(
        (hunger.max.x - slots.max.x).abs() <= 1.0,
        "{hunger:?} {bar:?}"
    );
    assert!(breath.max.y <= life.min.y);
}

/// What the player hides goes, but for what has to be read; what they place is there, at the size they gave it.
#[test]
fn the_players_choices_come_first() {
    let mut app = everything();
    let mut arrangement = app.world_mut().resource_mut::<Arrangement>();
    let hidden = OwnPlace {
        hidden: true,
        ..OwnPlace::default()
    };
    arrangement.places = [("notices", hidden), ("subtitles", hidden)]
        .map(|(id, own)| (id.to_owned(), own))
        .into();
    arrangement.places.insert(
        "mossholm_survival:life".to_owned(),
        OwnPlace {
            from: Anchor::TopLeft,
            x: 30,
            y: 200,
            ..OwnPlace::default()
        },
    );
    show_in(&mut app, UVec2::new(1280, 720), 1.0);
    let shown = seen(&mut app);
    let at = |name: &str| (shown.iter().find(|(id, _)| id == name)).map(|(_, place)| *place);
    assert!(at("notices").is_some(), "a warning has to be read");
    assert_eq!(at("subtitles"), None);
    let life = at("mossholm_survival:life").unwrap();
    assert!(
        (life.min - Vec2::new(30.0, 200.0)).length() <= 1.0,
        "{life:?}"
    );
}
