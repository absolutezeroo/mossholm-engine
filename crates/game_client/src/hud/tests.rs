//! The displays of gauges: built from what the world has, filled as time passes, hidden while their
//! condition does not hold; the shipped ones read the shipped gauges.

use std::sync::Arc;

use game_content::gauges::GaugeTable;
use game_content::pack::parse_manifest;
use game_content::screens::{HudCondition, check_hud};
use game_protocol::{BoundedList, GaugeNow, GaugesNow};

use super::*;
use crate::app_state::AppState;
use crate::looks::MenuLook;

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
    MenuLook {
        pack: "a".to_owned(),
        look: Arc::new(hud.look),
    }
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
        Some(HudCondition::Gauge(_, compare, mark)) => compare.holds(value, mark.on(bounds)),
        other => panic!("{other:?}"),
    };
    assert!(marked("life < 30%", 5_999) && !marked("life < 30%", 6_000));
    assert!(marked("life >= max", 20_000) && !marked("life > 6", 6_000));
    assert_eq!(
        (share(5_000, bounds), written(5_001)),
        (0.25, "6".to_owned())
    );
    assert_eq!(
        (written(0), written(-1_500)),
        ("0".to_owned(), "-1".to_owned())
    );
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
    // Breath, hunger, life.
    assert_eq!(survival.len(), 3);
    for hud in survival {
        let condition = hud.look.root.visible_if.as_deref();
        assert!(condition.is_none_or(|text| HudShown::of(&table, &hud.pack, text).is_some()));
    }
}
