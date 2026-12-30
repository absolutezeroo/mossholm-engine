use super::*;
use game_protocol::{BoundedList, ColorChoice, LayerChoice, LookName};
use game_sim::look_of as to_look;

/// The shipped player character (the game pack's), as the server loads it.
fn shipped() -> SkinsDef {
    let src = include_str!("../../../../content/mossholm_survival/player/characters/player.ron");
    game_content::skins::load_skins("player.ron", src).expect("the shipped player character loads")
}

fn name(text: &str) -> LookName {
    LookName::new(text).expect("a look name")
}

fn look(shape: &str, layers: &[(&str, &str)], colors: &[(&str, u8)]) -> Appearance {
    Appearance {
        shape: name(shape),
        layers: BoundedList::new(
            layers
                .iter()
                .map(|(category, layer)| LayerChoice {
                    category: name(category),
                    layer: name(layer),
                })
                .collect(),
        )
        .expect("within the cap"),
        colors: BoundedList::new(
            colors
                .iter()
                .map(|(channel, entry)| ColorChoice {
                    channel: name(channel),
                    entry: *entry,
                })
                .collect(),
        )
        .expect("within the cap"),
        parts: BoundedList::new(Vec::new()).expect("within the cap"),
    }
}

fn layer_of<'a>(appearance: &'a Appearance, category: &str) -> Option<&'a str> {
    appearance
        .layers
        .as_slice()
        .iter()
        .find(|c| c.category.as_str() == category)
        .map(|c| c.layer.as_str())
}

fn color_of(appearance: &Appearance, channel: &str) -> Option<u8> {
    appearance
        .colors
        .as_slice()
        .iter()
        .find(|c| c.channel.as_str() == channel)
        .map(|c| c.entry)
}

/// An app running [`apply_appearances`] alone, with one player and the shipped character.
fn app(looks: bool, cooldown_ticks: u32) -> (App, Entity) {
    let mut app = App::new();
    app.insert_resource(Tick(100))
        .insert_resource(AppearanceLimits { cooldown_ticks })
        .add_systems(Update, apply_appearances);
    if looks {
        app.insert_resource(PlayerLooks(shipped()));
    }
    let player = app.world_mut().spawn(AppearanceRequest::default()).id();
    (app, player)
}

fn request(app: &mut App, player: Entity, appearance: Appearance) {
    app.world_mut()
        .get_mut::<AppearanceRequest>(player)
        .expect("the player's request")
        .request(appearance);
}

fn shown(app: &App, player: Entity) -> Option<Appearance> {
    app.world()
        .get::<PlayerAppearance>(player)
        .map(|a| a.0.clone())
}

fn advance(app: &mut App, ticks: u32) {
    let mut tick = app.world_mut().resource_mut::<Tick>();
    tick.0 = tick.0.wrapping_add(ticks);
}

#[test]
fn a_declared_look_is_applied_resolved_at_once() {
    let (mut app, player) = app(true, 30);
    let declared = look(
        "slim",
        &[("hair", "hair/long"), ("torso", "torso/tunic")],
        &[("hair", 3)],
    );
    request(&mut app, player, declared);
    app.update();
    let shown = shown(&app, player).expect("the look applied in its frame");
    assert_eq!(shown.shape.as_str(), "slim");
    assert_eq!(layer_of(&shown, "hair"), Some("hair/long"));
    assert_eq!(layer_of(&shown, "torso"), Some("torso/tunic"));
    assert_eq!(color_of(&shown, "hair"), Some(3));
    // Resolving what was shown changes nothing: the server sends a look its own content holds.
    assert_eq!(resolve(&shipped(), &shown), Some(shown));
}

/// A hostile or foreign look is never refused: what this server does not know falls back to
/// its defaults, and a category named twice keeps its last choice.
#[test]
fn names_this_server_does_not_know_fall_back_to_its_defaults() {
    let def = shipped();
    let declared = look(
        "giant",
        &[
            ("hair", "hair/long"),
            ("hair", "hair/short"),
            ("torso", "hair/long"),
            ("cape", "cape/red"),
            ("legs", "legs/kilt"),
        ],
        &[("hair", 250), ("glow", 1), ("eyes", 2)],
    );
    let resolved = resolve(&def, &declared).expect("resolved");
    assert_eq!(resolved.shape.as_str(), def.defaults.shape);
    assert_eq!(layer_of(&resolved, "hair"), Some("hair/short"), "last wins");
    assert_eq!(
        layer_of(&resolved, "torso"),
        def.defaults.layers.get("torso").map(String::as_str),
        "a layer of another category falls back to the default"
    );
    assert_eq!(layer_of(&resolved, "cape"), None, "no unknown category");
    assert_eq!(
        layer_of(&resolved, "legs"),
        def.defaults.layers.get("legs").map(String::as_str)
    );
    assert_eq!(
        color_of(&resolved, "hair"),
        def.defaults.colors.get("hair").copied()
    );
    assert_eq!(color_of(&resolved, "glow"), None, "no unknown channel");
    assert_eq!(color_of(&resolved, "eyes"), Some(2));
    assert_eq!(
        game_content::skins::validate_look(&def, &to_look(&resolved)),
        Ok(())
    );
}

/// The owner's rule of 2026-12-21 (the base is the player's body, as a
/// Minecraft skin's model): a client declaring no layer, another base or a layer of another
/// category in it, or eight foreign categories, still wears the shape's body, on the server and
/// so on every client. Before, a declaration of no layer was replicated as is, and the player was
/// drawn as nothing for everyone else.
#[test]
fn a_hostile_declaration_still_wears_the_body() {
    let def = shipped();
    let body = &def.shapes[&def.defaults.shape].body;
    assert!(!body.is_empty(), "the shipped shape has a body");
    let foreign: Vec<(String, String)> = (0..game_protocol::MAX_LOOK_LAYERS)
        .map(|i| (format!("former_{i}"), format!("former/{i}")))
        .collect();
    let foreign: Vec<(&str, &str)> = foreign
        .iter()
        .map(|(c, l)| (c.as_str(), l.as_str()))
        .collect();
    for declared in [
        look("slim", &[], &[]),
        look("giant", &[], &[]),
        look("slim", &[("base", "hair/long")], &[]),
        look("slim", &[("base", "base/other")], &[]),
        look("slim", &foreign, &[]),
    ] {
        let (mut app, player) = app(true, 30);
        request(&mut app, player, declared.clone());
        app.update();
        let shown = shown(&app, player).expect("the look applied");
        for (category, layer) in body {
            assert_eq!(
                layer_of(&shown, category),
                Some(layer.as_str()),
                "{declared:?}"
            );
        }
        assert_eq!(
            game_content::skins::validate_look(&def, &to_look(&shown)),
            Ok(())
        );
    }
}

/// Looks change at most once per cooldown; requests in between replace the pending one and
/// only the latest is applied.
#[test]
fn looks_change_at_most_once_per_cooldown_and_the_latest_wins() {
    let (mut app, player) = app(true, 30);
    request(
        &mut app,
        player,
        look("slim", &[("hair", "hair/long")], &[]),
    );
    app.update();
    assert_eq!(
        shown(&app, player)
            .as_ref()
            .and_then(|a| layer_of(a, "hair").map(str::to_owned)),
        Some("hair/long".to_owned())
    );
    advance(&mut app, 1);
    request(
        &mut app,
        player,
        look("slim", &[("hair", "hair/short")], &[]),
    );
    request(
        &mut app,
        player,
        look("slim", &[("hair", "hair/long")], &[("hair", 1)]),
    );
    app.update();
    let held = shown(&app, player).expect("still shown");
    assert_eq!(
        color_of(&held, "hair"),
        Some(0),
        "nothing applied within the cooldown"
    );
    advance(&mut app, 28);
    app.update();
    assert_eq!(
        color_of(&shown(&app, player).expect("shown"), "hair"),
        Some(0)
    );
    advance(&mut app, 1);
    app.update();
    let latest = shown(&app, player).expect("shown");
    assert_eq!(
        color_of(&latest, "hair"),
        Some(1),
        "the latest request, once due"
    );
    assert_eq!(layer_of(&latest, "hair"), Some("hair/long"));
    let superseded = app
        .world()
        .get::<AppearanceRequest>(player)
        .expect("request")
        .superseded;
    assert_eq!(superseded, 1);
}

#[test]
fn the_cooldown_holds_across_the_tick_wrap() {
    let (mut app, player) = app(true, 30);
    app.insert_resource(Tick(u32::MAX - 5));
    request(&mut app, player, look("slim", &[], &[("hair", 1)]));
    app.update();
    advance(&mut app, 10);
    request(&mut app, player, look("slim", &[], &[("hair", 2)]));
    app.update();
    assert_eq!(
        color_of(&shown(&app, player).expect("shown"), "hair"),
        Some(1)
    );
    advance(&mut app, 20);
    app.update();
    assert_eq!(
        color_of(&shown(&app, player).expect("shown"), "hair"),
        Some(2)
    );
}

#[test]
fn an_unchanged_look_is_not_written_again() {
    let (mut app, player) = app(true, 1);
    let declared = look("slim", &[("hair", "hair/long")], &[]);
    request(&mut app, player, declared.clone());
    app.update();
    advance(&mut app, 1);
    app.update();
    request(&mut app, player, declared);
    let before = app.world().last_change_tick();
    app.update();
    let changed = app
        .world()
        .entity(player)
        .get_ref::<PlayerAppearance>()
        .expect("shown")
        .last_changed();
    assert!(
        changed.get() <= before.get(),
        "the same look again is no change to replicate"
    );
}

#[test]
fn without_a_player_character_requests_are_dropped() {
    let (mut app, player) = app(false, 30);
    request(
        &mut app,
        player,
        look("slim", &[("hair", "hair/long")], &[]),
    );
    app.update();
    assert_eq!(shown(&app, player), None);
    assert!(
        app.world()
            .get::<AppearanceRequest>(player)
            .expect("request")
            .pending
            .is_none(),
        "nothing kept waiting"
    );
}

#[test]
fn the_default_look_is_the_files_defaults_by_names() {
    let def = shipped();
    let default = default_appearance(&def).expect("the defaults fit the wire");
    assert_eq!(to_look(&default), def.defaults);
}
