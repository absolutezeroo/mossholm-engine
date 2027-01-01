//! Items consumed in a headless app: what is taken and given, when it ends for nothing, and what a
//! client may not do.

use bevy::ecs::system::RunSystemOnce as _;
use game_content::blocks::{LoadedPacks, PackSource, load_packs};
use game_content::pack::parse_manifest;
use game_content::pack_rules::{HarmSource, StatusSource, load_harms, load_statuses};
use game_content::test_support::{ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST};
use game_persistence::{ItemOp, PlayerSession};
use game_protocol::PlayerId;
use game_sim::{GaugeNames, Gauges};

use super::*;
use crate::inventory::{Changes, Inventory, InventoryLimits, ItemIds};
use crate::mechanisms::{FlowRules, TouchRules};
use crate::world::ChunkSaves;

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;
const ITEMS: [(&str, &str); 7] = [
    ("bowl.ron", "(stack: (max: 2))"),
    ("stick.ron", "()"),
    // A second, 30 ticks.
    (
        "broth.ron",
        r#"(stack: (max: 4), consumed: (takes_s: 1, leaves: "m:bowl",
            while_under: [(gauge: "m:life", value: 20)],
            gauges: [(gauge: "m:life", by: 5)],
            gives: [(status: "m:warm", lasts_s: 3)], ends: ["m:cold"]))"#,
    ),
    (
        "flask.ron",
        r#"(durability: (max: 2), consumed: (takes_s: 1, leaves: "m:bowl", ends_all: true))"#,
    ),
    (
        "bane.ron",
        r#"(consumed: (takes_s: 1, gauges: [(gauge: "m:life", by: -50, harm: "m:bane")]))"#,
    ),
    // Three ticks, then thirty.
    (
        "brew.ron",
        "(consumed: (takes_s: 0.1), cooldown: (lasts_s: 1))",
    ),
    // Neither ever, nor always.
    (
        "maybe.ron",
        r#"(consumed: (takes_s: 0.1, gives: [(status: "m:warm", chance: 50)]))"#,
    ),
];

fn packs() -> LoadedPacks {
    let engine = PackSource {
        dir: ENGINE_DIR,
        manifest: ENGINE_MANIFEST,
        block_files: &ENGINE_BLOCK_FILES,
        tag_files: &[],
        item_files: &[],
        item_change_files: &[],
        projectile_files: &[],
        body_files: &[],
        body_change_files: &[],
        screen_files: &[],
        sky_files: &[],
        gauge_files: &[],
        gauge_change_files: &[],
        mode_files: &[],
        mode_change_files: &[],
        hand_files: &[],
    };
    let pack = PackSource {
        dir: "content/m",
        manifest: MANIFEST,
        block_files: &[],
        item_files: &ITEMS,
        item_change_files: &[],
        gauge_files: &[("life.ron", "(max: 20, at_min: die)")],
        ..engine
    };
    load_packs(&[engine, pack]).unwrap()
}

/// A player with 10 of its gauge, in a world where items are paid for.
struct Game {
    app: App,
    player: Entity,
}

impl Game {
    fn new() -> Self {
        let loaded = packs();
        let manifest = parse_manifest(MANIFEST).unwrap();
        let harms = HarmSource {
            dir: "content/m",
            manifest: &manifest,
            files: &[("bane.ron", r#"(takes_from: "m:life")"#)],
        };
        let harms = load_harms(&[harms], &loaded).unwrap();
        let statuses = StatusSource {
            dir: "content/m",
            manifest: &manifest,
            files: &[("warm.ron", "(lasts_s: 9)"), ("cold.ron", "()")],
            changes: &[],
        };
        let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
        let touch = TouchRules::new(&loaded.rules.touch, &harms, &loaded.registry);
        let names = GaugeNames(loaded.gauges.table());
        let bodies = BodyRules::new(FlowRules::default().into(), touch.into(), &names)
            .with_statuses(&statuses, &names)
            .with_consumed(&loaded.rules.consumed, &names);
        let mut app = App::new();
        let mut gauges = PlayerGauges::entering(&Gauges::new(&loaded.gauges), &names, &[], 0);
        gauges.set(&Gauges::new(&loaded.gauges), 0, 10_000, 0);
        app.insert_resource(bodies)
            .insert_resource(names)
            .insert_resource(GaugeRules(Gauges::new(&loaded.gauges)))
            .insert_resource(Items(loaded.items))
            .insert_resource(ItemIds::default())
            .insert_resource(InventoryLimits {
                slots: 3,
                ..InventoryLimits::default()
            })
            .init_resource::<EditLimits>()
            .init_resource::<ChunkSaves>()
            .insert_resource(WorldClock::at(0))
            .insert_resource(Tick(0))
            .add_systems(FixedPostUpdate, consume);
        let session = SessionPlayer {
            player: PlayerId::new(1).unwrap(),
            session: PlayerSession::FIRST,
        };
        let player = app
            .world_mut()
            .spawn((
                session,
                Consuming::default(),
                Inventory::default(),
                PlayerAction::default(),
                gauges,
                Statuses::default(),
                Cooldowns::default(),
            ))
            .id();
        let mut game = Self { app, player };
        game.ticks(1);
        game
    }

    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            let now = self.app.world().resource::<Tick>().0 + 1;
            self.app
                .insert_resource(Tick(now))
                .insert_resource(WorldClock::at(u64::from(now)));
            self.app.world_mut().run_schedule(FixedPostUpdate);
        }
    }

    fn give(&mut self, name: &str, count: u32) {
        let (player, kind) = (self.player, self.kind(name));
        let given = self
            .app
            .world_mut()
            .run_system_once(move |mut items: ItemSystem<'_, '_>| {
                items.give_now(player, kind, count)
            })
            .unwrap();
        assert_eq!(given, Ok(count));
    }

    fn kind(&self, name: &str) -> ItemTypeId {
        self.app.world().resource::<Items>().id_of(name).unwrap()
    }

    /// The client asks at the tick that is over, which is answered at the next.
    fn ask(&mut self, name: Option<&str>) {
        let item = name.map(|name| self.kind(name));
        let now = *self.app.world().resource::<Tick>();
        self.get::<Consuming>().ask(now, item);
        self.ticks(1);
    }

    fn get<C: Component<Mutability = bevy::ecs::component::Mutable>>(&mut self) -> Mut<'_, C> {
        self.app.world_mut().get_mut::<C>(self.player).unwrap()
    }

    /// `(slot, name, quantity, wear)`.
    fn held(&self) -> Vec<(u16, String, u16, u16)> {
        let inventory = self.app.world().get::<Inventory>(self.player).unwrap();
        (inventory.iter())
            .map(|(slot, held)| (slot, held.name.clone(), held.quantity.get(), held.wear))
            .collect()
    }

    fn life(&self) -> i32 {
        let world = self.app.world();
        let rules = world.resource::<GaugeRules>();
        let gauges = world.get::<PlayerGauges>(self.player).unwrap();
        let clock = world.resource::<WorldClock>().ticks();
        gauges.value(rules, 0, clock).unwrap()
    }

    fn statuses(&self) -> Vec<String> {
        let statuses = self.app.world().get::<Statuses>(self.player).unwrap();
        (statuses.iter())
            .map(|status| status.name.as_str().to_owned())
            .collect()
    }

    fn action(&self) -> PlayerAction {
        *self.app.world().get::<PlayerAction>(self.player).unwrap()
    }

    fn ops(&self) -> Vec<ItemOp> {
        self.app.world().resource::<ChunkSaves>().pending_item_ops()
    }

    /// Whether the batch holds what the player has of its gauges.
    fn gauges_saved(&mut self) -> bool {
        let world = self.app.world_mut();
        world.resource_scope(|world, rules: Mut<'_, GaugeRules>| {
            world.resource_scope(|world, names: Mut<'_, GaugeNames>| {
                let clock = world.resource::<WorldClock>().ticks();
                let mut gauges = world.get_mut::<PlayerGauges>(self.player).unwrap();
                gauges.gauges_to_save(&rules, &names, clock).is_none()
            })
        })
    }
}

fn stack(slot: u16, name: &str, quantity: u16) -> (u16, String, u16, u16) {
    (slot, name.to_owned(), quantity, 0)
}

#[test]
fn once_its_time_is_over_one_goes_and_does_what_its_file_says() {
    let mut game = Game::new();
    game.give("m:broth", 2);
    game.ask(Some("m:broth"));
    let since = game.app.world().resource::<Tick>().0;
    assert_eq!(game.action().act, Act::Consuming { since, needed: 30 });
    game.ticks(29);
    assert_eq!((game.life(), game.action().consumed), (10_000, 0));
    assert_eq!(game.held(), [stack(0, "m:broth", 2)]);
    game.ticks(1);
    assert_eq!(game.life(), 15_000);
    assert_eq!(game.statuses(), ["m:warm"]);
    assert_eq!(game.held(), [stack(0, "m:broth", 1), stack(1, "m:bowl", 1)]);
    let action = game.action();
    assert_eq!((action.act, action.consumed), (Act::Nothing, 1));
    // The give, then the one that went and the one left: in one batch with the gauges.
    assert!(matches!(
        game.ops().as_slice(),
        [
            ItemOp::Create { .. },
            ItemOp::Destroy { .. },
            ItemOp::Create { .. }
        ]
    ));
    assert!(game.gauges_saved());
    // It does not go on by itself.
    game.ticks(100);
    assert_eq!(game.action().consumed, 1);
}

#[test]
fn what_is_left_takes_the_freed_slot_or_tops_a_stack_up() {
    let mut game = Game::new();
    game.give("m:bowl", 1);
    game.give("m:broth", 2);
    game.get::<SelectedSlot>().0 = 1;
    game.ask(Some("m:broth"));
    game.ticks(30);
    assert_eq!(game.held(), [stack(0, "m:bowl", 2), stack(1, "m:broth", 1)]);
    game.ask(Some("m:broth"));
    game.ticks(30);
    assert_eq!(game.held(), [stack(0, "m:bowl", 2), stack(1, "m:bowl", 1)]);
}

#[test]
fn without_room_for_what_is_left_nothing_is_consumed() {
    let mut game = Game::new();
    game.give("m:broth", 2);
    game.give("m:stick", 99);
    game.give("m:bowl", 2);
    let (held, ops) = (game.held(), game.ops().len());
    game.ask(Some("m:broth"));
    game.ticks(40);
    assert_eq!((game.held(), game.ops().len()), (held, ops));
    assert_eq!((game.life(), game.action().consumed), (10_000, 0));
    assert_eq!(game.statuses(), Vec::<String>::new());
    assert_eq!(game.action().act, Act::Nothing);
}

#[test]
fn an_item_that_wears_goes_at_its_last_use() {
    let mut game = Game::new();
    game.give("m:flask", 1);
    game.give("m:broth", 1);
    game.get::<SelectedSlot>().0 = 1;
    game.ask(Some("m:broth"));
    game.ticks(30);
    assert_eq!(game.statuses(), ["m:warm"]);
    game.get::<SelectedSlot>().0 = 0;
    game.ask(Some("m:flask"));
    game.ticks(30);
    assert_eq!(game.held()[0], (0, "m:flask".to_owned(), 1, 1));
    // It ends them all.
    assert_eq!(game.statuses(), Vec::<String>::new());
    game.ask(Some("m:flask"));
    game.ticks(30);
    assert_eq!(game.held()[0], stack(0, "m:bowl", 1));
}

#[test]
fn a_gauge_at_its_value_keeps_it_from_beginning() {
    let mut game = Game::new();
    game.give("m:broth", 4);
    for (expected, consumed) in [(15_000, 1), (20_000, 2), (20_000, 2)] {
        game.ask(Some("m:broth"));
        game.ticks(30);
        assert_eq!((game.life(), game.action().consumed), (expected, consumed));
    }
    assert_eq!(game.get::<Consuming>().refused, 1);
}

#[test]
fn it_ends_for_nothing_when_its_player_does_something_else() {
    type Ends = fn(&mut Game);
    let ends: [(&str, Ends); 6] = [
        ("stops", |game| game.ask(None)),
        ("mines", |game| {
            let now = *game.app.world().resource::<Tick>();
            game.get::<PlayerAction>().act = Act::mining(now, 20);
        }),
        ("breaks", |game| game.get::<PlayerAction>().broken = 1),
        ("places", |game| game.get::<PlayerAction>().used = 1),
        ("dies", |game| {
            let player = game.player;
            (game.app.world_mut().entity_mut(player)).insert(Dead::default());
        }),
        ("loses the stack", |game| {
            let (player, kind) = (game.player, game.kind("m:broth"));
            game.app
                .world_mut()
                .run_system_once(move |mut items: ItemSystem<'_, '_>| {
                    let mut changes = Changes::default();
                    items.take(&mut changes, player, kind, 1).unwrap();
                    items.commit(&mut changes).unwrap();
                })
                .unwrap();
        }),
    ];
    for (what, end) in ends {
        let mut game = Game::new();
        game.give("m:broth", 1);
        game.ask(Some("m:broth"));
        game.ticks(10);
        end(&mut game);
        game.ticks(40);
        assert_eq!((game.life(), game.action().consumed), (10_000, 0), "{what}");
        let act = game.action().act;
        assert!(!matches!(act, Act::Consuming { .. }), "{what}: {act:?}");
    }
}

/// The start may be answered a few ticks late: an honest client is over before the server is.
#[test]
fn what_stops_it_a_little_before_the_end_waited_for_it() {
    let mine: fn(&mut Game) = |game| {
        let now = *game.app.world().resource::<Tick>();
        game.get::<PlayerAction>().act = Act::mining(now, 20);
        game.ticks(1);
        assert!(matches!(game.action().act, Act::Mining { .. }));
    };
    let stop: fn(&mut Game) = |game| game.ask(None);
    // A block placed may be the very item.
    let place: fn(&mut Game) = |game| {
        game.get::<PlayerAction>().used = 1;
        game.ticks(1);
    };
    for (stop, early, consumed) in [
        (stop, 6, 1),
        (stop, 7, 0),
        (mine, 6, 1),
        (mine, 7, 0),
        (place, 2, 0),
    ] {
        let mut game = Game::new();
        game.give("m:broth", 1);
        game.ask(Some("m:broth"));
        game.ticks(30 - early - 1);
        stop(&mut game);
        assert_eq!(game.action().consumed, consumed, "{early} ticks before");
        game.ticks(40);
        assert_eq!(game.action().consumed, consumed, "{early} ticks before");
    }
}

#[test]
fn what_a_client_may_not_consume_is_refused() {
    let mut game = Game::new();
    game.give("m:stick", 1);
    // It holds none, or not in its hand; it is not consumed; there is no such item.
    game.ask(Some("m:broth"));
    game.give("m:broth", 1);
    game.ask(Some("m:broth"));
    game.ask(Some("m:stick"));
    let now = *game.app.world().resource::<Tick>();
    game.get::<Consuming>().ask(now, Some(ItemTypeId(u16::MAX)));
    game.ticks(1);
    assert_eq!(game.get::<Consuming>().refused, 4);
    assert_eq!(game.action(), PlayerAction::default());
    // Dead, or mining.
    game.get::<SelectedSlot>().0 = 1;
    let now = *game.app.world().resource::<Tick>();
    game.get::<PlayerAction>().act = Act::mining(now, 20);
    game.ask(Some("m:broth"));
    game.get::<PlayerAction>().act = Act::Nothing;
    let player = game.player;
    (game.app.world_mut().entity_mut(player)).insert(Dead::default());
    game.ask(Some("m:broth"));
    assert_eq!(game.get::<Consuming>().refused, 6);
    assert_eq!(game.action(), PlayerAction::default());
}

/// Each start is sent to all who see the player.
#[test]
fn starts_and_stops_in_a_row_wait() {
    let mut game = Game::new();
    game.give("m:broth", 1);
    let mut starts = std::collections::BTreeSet::new();
    for tick in 0..60 {
        game.ask((tick % 2 == 0).then_some("m:broth"));
        if let Act::Consuming { since, .. } = game.action().act {
            starts.insert(since);
        }
    }
    assert!((5..=10).contains(&starts.len()), "{starts:?}");
}

#[test]
fn a_request_waits_for_its_tick() {
    let mut game = Game::new();
    game.give("m:broth", 1);
    let (now, kind) = (*game.app.world().resource::<Tick>(), game.kind("m:broth"));
    game.get::<Consuming>().ask(Tick(now.0 + 3), Some(kind));
    game.ticks(3);
    assert_eq!(game.action().act, Act::Nothing);
    game.ticks(1);
    assert!(matches!(game.action().act, Act::Consuming { .. }));
}

#[test]
fn one_whose_items_are_free_consumes_what_it_holds_and_keeps_it() {
    let mut game = Game::new();
    let player = game.player;
    let free = game_content::modes::ModeRules {
        free_items: true,
        ..Default::default()
    };
    crate::test_support::live_by(&mut game.app, player, free);
    // It holds none: whatever its mode, only what is in hand is consumed.
    game.ask(Some("m:broth"));
    game.ticks(30);
    assert_eq!(game.action().consumed, 0);
    game.give("m:broth", 1);
    let (held, ops) = (game.held(), game.ops().len());
    game.ask(Some("m:broth"));
    game.ticks(30);
    assert_eq!((game.life(), game.action().consumed), (15_000, 1));
    assert_eq!((game.held(), game.ops().len()), (held, ops));
}

#[test]
fn a_harm_it_does_empties_the_gauge_and_names_itself() {
    let mut game = Game::new();
    game.give("m:bane", 1);
    game.ask(Some("m:bane"));
    game.ticks(30);
    assert_eq!(game.life(), 0);
    assert!(game.held().is_empty());
}

#[test]
fn a_chance_gives_some_of_the_time() {
    let mut game = Game::new();
    game.give("m:maybe", 99);
    let mut given = 0;
    for _ in 0..99 {
        game.ask(Some("m:maybe"));
        game.ticks(BETWEEN_STARTS);
        given += usize::from(!game.statuses().is_empty());
        *game.get::<Statuses>() = Statuses::default();
    }
    assert_eq!(game.action().consumed, 99);
    // Even odds: one in a hundred million to be out of these.
    assert!((20..=80).contains(&given), "{given}");
}

#[test]
fn nothing_is_consumed_while_the_world_saves_nothing() {
    let mut game = Game::new();
    game.give("m:broth", 1);
    game.ask(Some("m:broth"));
    game.app
        .world_mut()
        .resource_mut::<ChunkSaves>()
        .halt("a test");
    game.ticks(40);
    assert_eq!((game.life(), game.action().consumed), (10_000, 0));
    assert_eq!(game.held(), [stack(0, "m:broth", 1)]);
}

/// The cooldown starts once it is consumed, is saved with what went, and keeps the next one from beginning; a
/// start a little before its end is one that waited for it, and gains nothing.
#[test]
fn the_next_one_begins_once_the_cooldown_is_over() {
    let mut game = Game::new();
    game.app
        .world_mut()
        .resource_mut::<EditLimits>()
        .mining_tolerance_ticks = 0;
    game.give("m:brew", 3);
    game.ask(Some("m:brew"));
    game.ticks(2);
    assert_eq!(game.action().consumed, 0);
    game.ticks(1);
    assert_eq!(game.action().consumed, 1);
    let saves = game.app.world().resource::<ChunkSaves>();
    let saved = saves.pending_cooldowns();
    assert_eq!(saved.len(), 1);
    let held = &saved[0].cooldowns[0];
    assert_eq!((held.name.as_str(), held.left), ("m:brew", 30));

    // Long enough after the last start, yet too soon.
    game.ticks(28);
    game.ask(Some("m:brew"));
    assert_eq!(
        (game.action().act, game.get::<Consuming>().refused),
        (Act::Nothing, 1)
    );
    game.ask(Some("m:brew"));
    assert!(matches!(game.action().act, Act::Consuming { .. }));

    // What a client may be ahead by is let through.
    game.ticks(3);
    assert_eq!(game.action().consumed, 2);
    game.app
        .world_mut()
        .resource_mut::<EditLimits>()
        .mining_tolerance_ticks = 6;
    game.ticks(23);
    game.ask(Some("m:brew"));
    assert!(matches!(game.action().act, Act::Consuming { .. }));
    // Begun 6 ticks early, which the next wait has more.
    game.ticks(3);
    assert_eq!(game.action().consumed, 3);
    let now = *game.app.world().resource::<Tick>();
    assert_eq!(game.get::<Cooldowns>().left("m:brew", now), 36);
}
