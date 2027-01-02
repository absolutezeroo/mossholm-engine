//! What lasts on a player: given, given again, over, followed by another, resisted, and kept or not by
//! a death, a leave and a pack taken away.

use crate::realm::RealmBlocks;
use game_content::blocks::{BodyDeed, FluidContact, PackSource, load_packs};
use game_content::pack_rules::{HarmSource, StatusSource, load_harms, load_statuses};
use game_content::test_support::{
    ENGINE_BLOCK_FILES, ENGINE_DIR, ENGINE_MANIFEST, GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST,
    GAME_STATUS_FILES, shipped,
};

use super::super::status::rows;
use super::*;
use game_protocol::{ContentName, DeathLine, DeathPart};

use crate::mechanisms::{FlowRules, TouchRules};

mod swings;

const MANIFEST: &str = r#"(id: "m", version: "0.1.0", api_version: 1,
    depends: [(id: "mossholm", version: "*")])"#;
const HARMS: [(&str, &str); 3] = [
    ("burn.ron", r#"(takes_from: "m:life", words: "m.burn")"#),
    (
        "lava.ron",
        r#"(takes_from: "m:life", kind_of: "m:burn", gives: "m:fire")"#,
    ),
    ("cold.ron", r#"(takes_from: "m:life")"#),
];
const STATUSES: [(&str, &str); 14] = [
    ("weak.ron", "(body: (walk: -10))"),
    (
        "fire.ron",
        r#"(lasts_s: 4, gauges: [(gauge: "m:life", each_s: -1, harm: "m:burn")])"#,
    ),
    (
        "tough.ron",
        r#"(lasts_s: 9, resists: {"m:burn": 50}, survives_death: true)"#,
    ),
    ("proof.ron", r#"(lasts_s: 9, resists: {"m:burn": 100})"#),
    (
        "quick.ron",
        "(lasts_s: 2, again: stack(3), body: (walk: 20))",
    ),
    ("long.ron", "(lasts_s: 2, again: extend)"),
    ("once.ron", "(lasts_s: 2, again: ignore)"),
    ("wet.ron", "()"),
    (
        "hearty.ron",
        r#"(lasts_s: 9, again: stack(2), gauges: [(gauge: "m:life", max: 4, once: 4)])"#,
    ),
    ("upright.ron", "(cannot: [sneak])"),
    (
        "deft.ron",
        "(again: stack(2), hands: (mine: 25, reach: 0.5))",
    ),
    ("heavy.ron", "(body: (walk: -10))"),
    (
        "blow.ron",
        r#"(lasts_s: 1, gauges: [(gauge: "m:life", once: -5, harm: "m:burn")], then: "m:calm")"#,
    ),
    (
        "calm.ron",
        r#"(lasts_s: 1, gauges: [(gauge: "m:life", once: 2)])"#,
    ),
];

/// A player in the air of `m`'s world, whose clock and ticks go together.
struct Game {
    app: App,
    player: Entity,
    clock: u64,
}

impl Game {
    fn new() -> Self {
        let gauges = [
            ("life.ron", "(max: 20, at_min: die)"),
            (
                "power.ron",
                r#"(max: 20, gives: [
                    (status: "m:weak", when: gauge(name: "m:power", under: 6)),
                ])"#,
            ),
        ];
        let items = [("charm.ron", r#"(held: (gives: ["m:deft", "m:heavy"]))"#)];
        Self::of((&gauges, &items), &HARMS, &STATUSES).0
    }

    /// A player of a world with these files of the pack `m`, and what the content report says of its statuses that go on and
    /// off.
    fn of(
        (gauges, items): (&[(&str, &str)], &[(&str, &str)]),
        harms: &[(&str, &str)],
        statuses: &[(&str, &str)],
    ) -> (Self, Vec<String>) {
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
            item_files: items,
            item_change_files: &[],
            gauge_files: gauges,
            ..engine
        };
        let loaded = load_packs(&[engine, pack]).unwrap();
        let manifest = parse_manifest(MANIFEST).unwrap();
        let harms = HarmSource {
            dir: "content/m",
            manifest: &manifest,
            files: harms,
        };
        // Those that name a status are checked with the statuses.
        let harms = load_harms(&[harms], &loaded).unwrap();
        let statuses = StatusSource {
            dir: "content/m",
            manifest: &manifest,
            files: statuses,
            changes: &[],
        };
        let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
        let notes = statuses.swing_notes(&loaded.gauges, &harms);
        let touch = TouchRules::new(&loaded.rules.touch, &harms, &loaded.registry);
        let names = GaugeNames(loaded.gauges.table());
        let bodies = BodyRules::new(FlowRules::default().into(), touch.into(), &names)
            .with_statuses(&statuses, &names)
            .with_held(&loaded.rules.held);
        let mut app = app();
        app.insert_resource(bodies)
            .insert_resource(names)
            .insert_resource(GaugeRules(Gauges::new(&loaded.gauges)));
        let player = spawn(&mut app, &[]);
        let mut game = Self {
            app,
            player,
            clock: 0,
        };
        game.ticks(1);
        (game, notes)
    }

    fn ticks(&mut self, count: u64) {
        for _ in 0..count {
            self.clock += 1;
            run_at(&mut self.app, self.clock);
        }
    }

    fn now(&self) -> Moment {
        let world = self.app.world();
        Moment::after(*world.resource::<Tick>(), *world.resource::<WorldClock>())
    }

    /// Calls `act` with the player's statuses and all they act on.
    fn act<T>(&mut self, act: impl FnOnce(&mut Lasting<'_, '_>) -> T) -> T {
        let (player, at) = (self.player, self.now());
        self.app
            .world_mut()
            .resource_scope(|world, bodies: Mut<'_, BodyRules>| {
                world.resource_scope(|world, rules: Mut<'_, GaugeRules>| {
                    let mut players = world.query::<(&mut PlayerGauges, &mut Statuses)>();
                    let (mut gauges, mut statuses) = players.get_mut(world, player).unwrap();
                    act(&mut Lasting {
                        bodies: &bodies,
                        rules: &rules,
                        gauges: &mut gauges,
                        statuses: &mut statuses,
                        at,
                    })
                })
            })
    }

    fn give(&mut self, name: &str) -> bool {
        self.act(|lasting| {
            let kind = lasting.bodies.statuses.named(name).unwrap();
            lasting.give(kind, None)
        })
    }

    /// Takes `amount` thousandths by a harm, as the world does.
    fn harm(&mut self, name: &str, amount: i32) {
        self.act(|lasting| {
            let kind = lasting.bodies.touch.named(name).unwrap();
            let hit = Hit {
                source: Source::Block,
                kind,
                amount,
                every: 0,
            };
            let clock = lasting.at.clock();
            let PlayerGauges { held, harmed, .. } = &mut *lasting.gauges;
            harmed.take(lasting.bodies, lasting.rules, held, hit, clock, false);
        });
    }

    fn statuses(&self) -> &Statuses {
        self.app.world().get::<Statuses>(self.player).unwrap()
    }

    /// The names after the pack, the times and the ticks left of each.
    fn held(&self) -> Vec<(&str, u8, Option<u32>)> {
        let next = Tick(u32::try_from(self.clock).unwrap() + 1);
        (self.statuses().iter())
            .map(|held| {
                let (_, name) = held.name.as_str().split_once(':').unwrap();
                (name, held.times, held.left(next))
            })
            .collect()
    }

    fn life(&self) -> i32 {
        value(&self.app, self.player, 0, self.clock)
    }
}

const S: u32 = TICK_HZ;

/// The rule of a block gives a status, for its own time or the status's, and takes one off.
#[test]
fn the_rule_of_a_block_gives_and_ends() {
    let mut game = Game::new();
    let give = |status: &str, lasts_ms| BodyDeed::Give {
        status: status.into(),
        lasts_ms,
    };
    game.act(|on| on.struck(&give("m:proof", Some(1_000))));
    game.act(|on| on.struck(&give("m:wet", None)));
    game.act(|on| on.struck(&give("m:nothing", None)));
    assert_eq!(game.held(), [("proof", 1, Some(S)), ("wet", 1, None)]);
    let end = |status: &str| BodyDeed::End {
        status: status.into(),
    };
    game.act(|on| on.struck(&end("m:wet")));
    game.act(|on| on.struck(&end("m:nothing")));
    assert_eq!(game.held(), [("proof", 1, Some(S))]);
}

/// A protection that ended before the harm it was against is said of the death.
#[test]
fn a_death_says_which_protection_had_ended() {
    let mut game = Game::new();
    game.give("proof");
    game.harm("m:burn", 5_000);
    game.ticks(1);
    assert_eq!(game.life(), 20_000);
    game.ticks(u64::from(10 * S));
    game.harm("m:burn", 20_000);
    game.ticks(1);
    let dead = game.app.world().get::<Dead>(game.player).unwrap();
    let burn = ContentName::new("m:burn").unwrap();
    let status = ContentName::new("m:proof").unwrap();
    assert_eq!(
        dead.lines.as_slice(),
        [
            DeathLine {
                what: DeathPart::Harm {
                    harm: burn,
                    taken: 20_000
                },
                ago_s: 0
            },
            DeathLine {
                what: DeathPart::Ended { status },
                ago_s: 1
            },
        ]
    );
}

/// What a gauge gives is had as long as the gauge says, whatever else takes it off or gives it, and goes
/// with the player's death.
#[test]
fn a_gauge_gives_and_takes_off_its_status() {
    let mut game = Game::new();
    let weak = |game: &Game| game.held().iter().any(|(name, ..)| *name == "weak");
    let (life, power) = (0, 1);
    let set = |game: &mut Game, gauge: usize, value: i32| {
        game.act(|on| {
            let now = on.at.clock();
            on.rules.set(&mut on.gauges.held, gauge, value, now);
        });
        game.ticks(1);
    };
    assert!(!weak(&game));
    set(&mut game, power, 5_999);
    assert!(weak(&game));
    game.act(|on| {
        let kind = on.bodies.statuses.number("m:weak").unwrap();
        assert!(on.end(kind));
    });
    game.ticks(1);
    assert!(weak(&game), "taken off, it comes back");
    set(&mut game, power, 6_000);
    assert!(!weak(&game));
    assert!(game.give("weak"));
    game.ticks(1);
    assert!(!weak(&game), "given, it goes");
    set(&mut game, power, 1_000);
    assert!(weak(&game));
    let saved = game.act(|on| {
        (on.gauges).statuses_to_save((Some(on.rules), Some(on.bodies)), on.statuses, on.at)
    });
    assert_eq!(saved, Some(Vec::new()), "the gauge says it, not the save");
    set(&mut game, life, 0);
    assert!(!weak(&game), "dead");
}

#[test]
fn a_status_takes_its_due_then_is_over() {
    let mut game = Game::new();
    assert!(game.give("fire"));
    assert_eq!(game.held(), [("fire", 1, Some(4 * S))]);
    game.ticks(4 * SECOND);
    assert_eq!(game.held(), []);
    let after = game.life();
    // Four seconds of it, to a tick near.
    assert!((15_900..=16_100).contains(&after), "{after}");
    game.ticks(2 * SECOND);
    assert!((game.life() - after).abs() <= 40, "{}", game.life());
}

#[test]
fn given_again_each_does_as_its_file_says() {
    let mut game = Game::new();
    for name in ["fire", "quick", "long", "once"] {
        assert!(game.give(name));
    }
    game.ticks(SECOND);
    assert!(game.give("fire") && game.give("quick") && game.give("long"));
    assert!(!game.give("once"));
    let held = [
        ("fire", 1, Some(4 * S)),
        ("quick", 2, Some(2 * S)),
        ("long", 1, Some(3 * S)),
        ("once", 1, Some(S)),
    ];
    assert_eq!(game.held(), held);
    // Three times at most, and what it changes of the body goes with them.
    for _ in 0..5 {
        game.give("quick");
    }
    let quick = game.statuses().iter().nth(1).unwrap();
    assert_eq!((quick.times, quick.body.walk), (3, 60));
}

#[test]
fn one_without_an_end_lasts_until_it_is_taken_off() {
    let mut game = Game::new();
    assert!(game.give("wet"));
    game.ticks(60 * SECOND);
    assert_eq!(game.held(), [("wet", 1, None)]);
    let wet = |lasting: &mut Lasting<'_, '_>| {
        let kind = lasting.bodies.statuses.named("m:wet").unwrap();
        lasting.end(kind)
    };
    assert!(game.act(wet));
    assert!(!game.act(wet), "it has it no more");
    assert_eq!(game.held(), []);
}

/// What it does as it is given is done once, and the one that follows comes when its time is over.
#[test]
fn a_status_strikes_once_and_another_follows() {
    let mut game = Game::new();
    assert!(game.give("blow"));
    assert_eq!(game.life(), 15_000);
    game.ticks(SECOND - 1);
    assert_eq!((game.life(), game.held()[0].0), (15_000, "blow"));
    game.ticks(1);
    assert_eq!(game.held(), [("calm", 1, Some(S))]);
    assert_eq!(game.life(), 17_000);
    game.ticks(2 * SECOND);
    assert_eq!((game.life(), game.held().len()), (17_000, 0));
}

/// A resistance counts for the kinds of the harm it names, for what strikes and for what lasts; two of
/// them add up, and what takes nothing gives nothing.
#[test]
fn what_is_resisted_takes_less() {
    let mut game = Game::new();
    game.give("tough");
    game.harm("lava", 4_000);
    assert_eq!(game.life(), 18_000);
    game.harm("cold", 4_000);
    assert_eq!(game.life(), 14_000);
    // The harm it took gives its status, whose own is halved too.
    game.ticks(1);
    assert_eq!(game.held()[1].0, "fire");
    game.ticks(2 * SECOND);
    assert!((12_900..=13_100).contains(&game.life()), "{}", game.life());

    let mut game = Game::new();
    game.give("tough");
    game.give("proof");
    game.harm("lava", 4_000);
    game.ticks(SECOND);
    assert_eq!((game.life(), game.held().len()), (20_000, 2));
}

/// A fluid gives its status and keeps it going, without a change to send each tick; another ends it.
#[test]
fn a_fluid_gives_a_status_and_another_ends_it() {
    let mut game = Game::new();
    let contact = |gives: Option<&str>, ends: &[&str]| FluidContact {
        breathable: true,
        damage: 0,
        gives: gives.map(str::to_owned),
        ends: ends.iter().map(|&name| name.to_owned()).collect(),
        resets_fall: false,
        harm: None,
        every_ms: 500,
    };
    let burns = contact(Some("m:fire"), &[]);
    game.act(|lasting| lasting.step(Some(&burns)));
    assert_eq!(game.held(), [("fire", 1, Some(4 * S))]);
    let mut changes = 0;
    for _ in 0..(3 * SECOND) {
        game.ticks(1);
        let before = game.statuses().clone();
        game.act(|lasting| lasting.step(Some(&burns)));
        changes += u32::from(*game.statuses() != before);
    }
    assert_eq!(changes, 3, "once a second");
    // Longer than its file says, asked for by hand: not cut short.
    let long = |lasting: &mut Lasting<'_, '_>| {
        let kind = lasting.bodies.statuses.named("fire").unwrap();
        lasting.give(kind, Some(100 * S));
        lasting.step(Some(&burns));
    };
    game.act(long);
    assert_eq!(game.held(), [("fire", 1, Some(100 * S))]);
    let wets = contact(None, &["m:fire", "m:gone"]);
    game.act(|lasting| lasting.step(Some(&wets)));
    assert_eq!(game.held(), []);
}

/// A player dies of a status by its harm, and has none left but those that say so.
#[test]
fn a_death_ends_the_statuses_that_do_not_survive_it() {
    let mut game = Game::new();
    game.app.add_observer(super::super::death::leave_all);
    game.harm("cold", 19_000);
    game.give("tough");
    game.give("fire");
    game.give("quick");
    game.ticks(3 * SECOND);
    let dead = game.app.world().get::<Dead>(game.player).unwrap();
    assert_eq!(dead.words.as_ref().unwrap().as_str(), "m.burn");
    let names: Vec<_> = game.held().iter().map(|held| held.0).collect();
    assert_eq!(names, ["tough"]);
}

/// Saved by name with the time left, which does not pass while the player is away; one of a pack that
/// is gone is saved again as it was.
#[test]
fn a_player_comes_back_with_what_was_left() {
    let mut game = Game::new();
    game.give("quick");
    game.give("quick");
    game.give("wet");
    game.ticks(SECOND);
    let stranger = StoredStatus {
        status: "gone:curse".to_owned(),
        times: 7,
        left: Some(9),
    };
    let saved = rows(game.statuses(), std::slice::from_ref(&stranger), game.now());
    let row = |status: &str, times, left| StoredStatus {
        status: status.to_owned(),
        times,
        left,
    };
    let expected = [
        stranger.clone(),
        row("m:quick", 2, Some(S)),
        row("m:wet", 1, None),
    ];
    assert_eq!(saved, expected);

    let kinds = &game.app.world().resource::<BodyRules>().statuses;
    let later = Moment::after(Tick(5_000), WorldClock::at(90_000));
    let (held, strangers) = statuses_entering(kinds, &saved, false, later);
    assert_eq!(strangers, [stranger]);
    let left: Vec<_> = (held.iter())
        .map(|held| (held.name.as_str(), held.body.walk, held.left(Tick(5_001))))
        .collect();
    assert_eq!(left, [("m:quick", 40, Some(S)), ("m:wet", 0, None)]);
    assert_eq!(rows(&held, &strangers, later), saved);

    // More times than its file still allows, and one that left dead.
    let (held, _) = statuses_entering(kinds, &[row("m:quick", 200, Some(1))], false, later);
    assert_eq!(held.iter().next().unwrap().times, 3);
    let (held, _) = statuses_entering(kinds, &saved, true, later);
    assert_eq!(held.iter().len(), 0);
}

/// The database is given a player's statuses once each time they are something else, none left
/// included, and again when it refused them.
#[test]
fn statuses_are_saved_when_they_changed() {
    let mut game = Game::new();
    let save = |game: &mut Game| {
        game.act(|on| {
            (on.gauges).statuses_to_save((Some(on.rules), Some(on.bodies)), on.statuses, on.at)
        })
        .map(|rows| rows.len())
    };
    // One who entered without any.
    game.act(|lasting| {
        lasting.gauges.statuses_saved = Some(Vec::new());
    });
    assert_eq!(save(&mut game), None);
    game.give("wet");
    assert_eq!(save(&mut game), Some(1));
    game.ticks(SECOND);
    assert_eq!(save(&mut game), None, "it has no end: nothing passed");
    game.act(|lasting| lasting.gauges.statuses_not_saved());
    assert_eq!(save(&mut game), Some(1));
    game.act(|lasting| {
        let kind = lasting.bodies.statuses.named("wet").unwrap();
        lasting.end(kind)
    });
    assert_eq!(save(&mut game), Some(0), "over: its row goes");
    assert_eq!(save(&mut game), None);
}

/// The time a player spends being placed takes nothing from what lasts on it.
#[test]
fn a_status_waits_for_its_player_to_be_placed() {
    let mut game = Game::new();
    game.give("fire");
    game.act(|lasting| lasting.gauges.entered = Some(lasting.at));
    let mut player = game.app.world_mut().entity_mut(game.player);
    player.insert(Placing::at_spawn(Tick(1)));
    game.ticks(3 * SECOND);
    let mut player = game.app.world_mut().entity_mut(game.player);
    player.remove::<Placing>();
    game.ticks(1);
    assert_eq!(game.held(), [("fire", 1, Some(4 * S - 1))]);
    game.ticks(1);
    assert_eq!(game.held(), [("fire", 1, Some(4 * S - 2))]);
}

/// What is over is over, though the gauges cannot tell what their player does.
#[test]
fn a_status_ends_next_to_a_chunk_that_is_not_loaded() {
    let mut game = Game::new();
    game.give("fire");
    game.ticks(SECOND);
    let mut world = game
        .app
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    for chunk in [ChunkPos::new(0, 0, 0), ChunkPos::new(-1, 0, 0)] {
        world.remove_chunk(chunk);
    }
    game.ticks(4 * SECOND);
    let after = game.life();
    assert!((15_900..=16_100).contains(&after), "{after}");
    game.ticks(SECOND);
    assert_eq!((game.life(), game.held().len()), (after, 0));
}

/// A body kept from sneaking does not, whatever key its player holds.
#[test]
fn what_a_status_forbids_is_not_done() {
    let mut game = Game::new();
    let sneaks = |game: &mut Game| {
        let mut player = game.app.world_mut().entity_mut(game.player);
        player.get_mut::<MoveState>().unwrap().prev_buttons = game_protocol::MoveInput::SNEAK;
        game.ticks(1);
        let gauges = game.app.world().get::<PlayerGauges>(game.player);
        gauges.unwrap().held.doing().has(Doing::SNEAKING)
    };
    assert!(sneaks(&mut game));
    assert!(game.give("upright"));
    assert!(!sneaks(&mut game));
}

#[test]
fn no_more_statuses_than_a_player_may_have() {
    let mut game = Game::new();
    // As many as a player may have, of names no pack here has.
    let many: Vec<_> = (0..game_sim::MAX_STATUSES)
        .map(|number| game_sim::Status {
            name: game_protocol::ContentName::new(&format!("x:s{number}")).unwrap(),
            times: 1,
            until: None,
            body: game_sim::BodyChange::default(),
            hands: game_sim::HandsChange::default(),
        })
        .collect();
    let many = Statuses(BoundedList::new(many).unwrap());
    game.app.world_mut().entity_mut(game.player).insert(many);
    assert!(!game.give("wet"));
    assert_eq!(game.statuses().iter().len(), game_sim::MAX_STATUSES);
}

/// Those of the game pack, and what its fluids give and end.
#[test]
fn the_shipped_statuses_name_what_is_there() {
    let loaded = shipped();
    let manifest = parse_manifest(GAME_MANIFEST).unwrap();
    let harms = HarmSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_HARM_FILES,
    };
    let harms = load_harms(&[harms], &loaded).unwrap();
    let statuses = StatusSource {
        dir: GAME_DIR,
        manifest: &manifest,
        files: &GAME_STATUS_FILES,
        changes: &[],
    };
    let statuses = load_statuses(&[statuses], &loaded, &harms).unwrap();
    let touch = TouchRules::new(&loaded.rules.touch, &harms, &loaded.registry);
    let names = GaugeNames(loaded.gauges.table());
    let bodies = BodyRules::new(FlowRules::default().into(), touch.into(), &names)
        .with_statuses(&statuses, &names);
    let burning = bodies.statuses.named("burning");
    assert!(burning.is_some());
    assert_eq!(burning, bodies.statuses.number("mossholm_survival:burning"));
    for rule in loaded.rules.fluids.values() {
        for name in rule.contact.gives.iter().chain(&rule.contact.ends) {
            assert!(bodies.statuses.number(name).is_some(), "{name}");
        }
    }
}

/// A status that raises a gauge's highest value has it told, counts as many times as it is held, and leaves
/// no more than the gauge may have once it goes. Its player comes back with what it had over the file's bound.
#[test]
fn a_status_moves_the_highest_value_of_a_gauge_and_gives_it_back() {
    let mut game = Game::new();
    let gauges = |game: &mut Game| game.act(|on| (on.gauges.max(0), on.gauges.told));
    game.act(|on| on.gauges.told = true);
    assert!(game.give("hearty"));
    // The bound first: what it gives at once has room.
    assert_eq!(
        (game.life(), gauges(&mut game)),
        (24_000, (Some(24_000), false))
    );
    assert!(game.give("hearty"));
    assert_eq!((game.life(), gauges(&mut game).0), (28_000, Some(28_000)));

    let now = game.now();
    let (rows, statuses) = game.act(|on| {
        let names = [StoredGauge {
            gauge: "m:life".to_owned(),
            value: on.gauges.value(on.rules, 0, on.at.clock()).unwrap(),
        }];
        (names, rows(on.statuses, &[], on.at))
    });
    assert_eq!(rows[0].value, 28_000);
    let world = game.app.world();
    let (rules, bodies) = (
        world.resource::<GaugeRules>(),
        world.resource::<BodyRules>(),
    );
    let names = world.resource::<GaugeNames>();
    let back = PlayerGauges::entering(rules, names, &rows, now.clock());
    let (held, _) = statuses_entering(&bodies.statuses, &statuses, false, now);
    let mut other = World::new();
    let entity = other.spawn((back, held)).id();
    let mut players = other.query::<(&mut PlayerGauges, &mut Statuses)>();
    let (mut back, mut held) = players.get_mut(&mut other, entity).unwrap();
    Lasting {
        bodies,
        rules,
        gauges: &mut back,
        statuses: &mut held,
        at: now,
    }
    .settle();
    assert_eq!(back.value(rules, 0, now.clock()), Some(28_000));

    game.act(|on| on.gauges.told = true);
    game.act(|on| on.end_all());
    assert_eq!(
        (game.life(), gauges(&mut game)),
        (20_000, (Some(20_000), false))
    );
}

/// A gauge is told full as it goes up to its highest value, not as that value comes down to it.
#[test]
fn a_bound_that_comes_down_is_no_arrival() {
    let mut game = Game::new();
    let names = game.app.world().resource::<GaugeNames>().clone();
    let reached = |game: &mut Game| {
        let news = game.act(|on| (on.gauges).take_news(on.rules, &names, on.at.clock()));
        news.iter()
            .filter(|news| matches!(news, News::Reached { .. }))
            .count()
    };
    assert_eq!(reached(&mut game), 0);
    assert!(game.give("hearty"));
    game.harm("burn", 2_000);
    assert_eq!((game.life(), reached(&mut game)), (22_000, 0));
    game.act(|on| on.end_all());
    assert_eq!((game.life(), reached(&mut game)), (20_000, 0));
    game.harm("burn", 1_000);
    assert_eq!(reached(&mut game), 0);
    game.act(|on| on.rules.set(&mut on.gauges.held, 0, 20_000, on.at.clock()));
    assert_eq!(reached(&mut game), 1);
}

/// `/vitals`: what moves a gauge by its name, what is left of a harm, and what struck last.
#[test]
fn what_gauges_do_is_told_in_words() {
    let mut game = Game::new();
    assert!(game.give("tough") && game.give("fire"));
    game.ticks(u64::from(S));
    game.harm("burn", 4_000);
    let told = |game: &Game, dead| {
        let world = game.app.world();
        let explains = Explains {
            names: world.resource::<GaugeNames>(),
            rules: world.resource::<GaugeRules>(),
            bodies: world.resource::<BodyRules>(),
            gauges: world.get::<PlayerGauges>(game.player).unwrap(),
            statuses: world.get::<Statuses>(game.player),
            dead,
            at: game.now(),
        };
        (explains.all(), explains.one(0))
    };
    let (all, life) = told(&game, false);
    assert!(all[0].starts_with("life 17."), "{}", all[0]);
    assert!(all[0].ends_with(" of 20 -0.5/s"), "{}", all[0]);
    let expected = [
        "power 20 of 20",
        "doing: still",
        "it has tough for 8.0 s, fire for 3.0 s",
        "it resists 50% of burn, 50% of lava",
        "last struck by burn (block) 0.0 s ago: 4 asked, 50% resisted, 2 taken",
    ];
    assert_eq!(all[1..], expected);
    assert_eq!(
        life[1..],
        ["fire: -0.5/s as burn, the rest of -1/s resisted"]
    );
    assert!(game.give("hearty"));
    let (all, life) = told(&game, false);
    assert!(all[0].contains(" of 24 "), "{}", all[0]);
    assert_eq!(life[1], "hearty: its highest value +4");
    // One that took nothing is told too.
    game.give("proof");
    game.harm("lava", 3_000);
    let (all, _) = told(&game, true);
    assert_eq!(
        all.last().unwrap(),
        "last struck by lava (block) 0.0 s ago: 3 asked, 100% resisted, 0 taken"
    );
    assert!(all.contains(&"dead: all of them stand still".to_owned()));
}

/// What is in hand gives its statuses for as long as it is there: whatever else gives one or takes one off is
/// undone, and none of them is saved.
#[test]
fn what_is_held_decides_alone_of_its_statuses() {
    let mut game = Game::new();
    let gives = |game: &mut Game, names: &[&str]| {
        let bodies = game.app.world().resource::<BodyRules>();
        let kinds = names
            .iter()
            .map(|name| bodies.statuses.number(name).unwrap());
        let gives = ItemsGive::of(kinds.collect::<Vec<_>>());
        game.app.world_mut().entity_mut(game.player).insert(gives);
        game.ticks(1);
    };
    let bodies = game.app.world().resource::<BodyRules>();
    let of_charm = bodies.given.held("m:charm").to_vec();
    assert_eq!(of_charm.len(), 2);
    assert!(bodies.given.held("m:other").is_empty());

    // One in each of two hands counts twice, and no more than its file allows.
    gives(&mut game, &["m:deft", "m:heavy"]);
    assert_eq!(game.held(), [("deft", 1, None), ("heavy", 1, None)]);
    let hands = |game: &Game| game_sim::hands_of(Some(game.statuses()), Tick(1));
    assert_eq!((hands(&game).mine, hands(&game).reach), (25, 2048));
    gives(&mut game, &["m:deft", "m:deft", "m:deft"]);
    assert_eq!(game.held(), [("deft", 2, None)]);
    assert_eq!((hands(&game).mine, hands(&game).reach), (50, 4096));

    // Taken off, or given for a time, it is as the items say from the next tick.
    let deft = |on: &Lasting<'_, '_>| on.bodies.statuses.number("m:deft").unwrap();
    game.act(|on| assert!(on.end(deft(on))));
    game.ticks(1);
    assert_eq!(game.held(), [("deft", 2, None)]);
    game.act(|on| on.give(deft(on), Some(3)));
    game.ticks(5);
    assert_eq!(game.held(), [("deft", 2, None)]);
    assert!(game.give("heavy"));
    game.ticks(1);
    assert_eq!(game.held(), [("deft", 2, None)]);

    let saved = game
        .act(|on| {
            (on.gauges).statuses_to_save((Some(on.rules), Some(on.bodies)), on.statuses, on.at)
        })
        .unwrap();
    assert_eq!(saved, []);

    // What else gave a status of its own keeps it.
    game.give("wet");
    gives(&mut game, &[]);
    assert_eq!(game.held(), [("wet", 1, None)]);
}

/// With as many statuses as there may be, what is held waits for room, and gets it.
#[test]
fn what_is_held_waits_for_room() {
    let mut game = Game::new();
    let status = |number: usize| game_sim::Status {
        name: game_protocol::ContentName::new(&format!("x:s{number}")).unwrap(),
        times: 1,
        until: (number == 0).then_some(4),
        body: game_sim::BodyChange::default(),
        hands: game_sim::HandsChange::default(),
    };
    let many: Vec<_> = (0..game_sim::MAX_STATUSES).map(status).collect();
    let many = Statuses(BoundedList::new(many).unwrap());
    let heavy = game.app.world().resource::<BodyRules>();
    let heavy = ItemsGive::of(heavy.statuses.number("m:heavy"));
    game.app
        .world_mut()
        .entity_mut(game.player)
        .insert((many, heavy));
    let has = |game: &Game| game.held().iter().any(|(name, ..)| *name == "heavy");
    game.ticks(1);
    assert!(!has(&game));
    game.ticks(4);
    assert!(has(&game));
    assert_eq!(game.statuses().iter().len(), game_sim::MAX_STATUSES);
}

/// A script does not hear of the harm it deals; what its player wears against it is worn all the same.
#[test]
fn a_harm_a_script_deals_is_told_to_the_servers_rules_alone() {
    let mut game = Game::new();
    let names = game.app.world().resource::<GaugeNames>().clone();
    let (news, dealt, again) = game.act(|on| {
        let now = on.at.clock();
        on.gauges.take_news(on.rules, &names, now);
        let burn = on.bodies.touch.kind("m:burn").unwrap();
        let mark = on.gauges.news_mark();
        on.deal(burn, 1_000, Source::Script);
        on.gauges.hush(on.rules, &names, now, mark);
        let news = on.gauges.take_news(on.rules, &names, now);
        let dealt = on.gauges.take_dealt();
        (news, dealt == [burn], on.gauges.take_dealt())
    });
    assert_eq!((news, dealt, again), (vec![], true, vec![]));
}

/// The player whose blow it was, and what it held, are told with the harm; that player again with the death.
#[test]
fn who_strikes_is_told_with_the_harm_and_with_the_death() {
    let mut game = Game::new();
    game.app
        .init_resource::<Told>()
        .add_systems(FixedPostUpdate, news::tell.after(step))
        .add_observer(|became: On<'_, '_, Became>, mut told: ResMut<'_, Told>| {
            if matches!(became.what, News::Dealt { .. } | News::Died { .. }) {
                told.0.push(became.what);
            }
        });
    let by = PlayerId::new(9).unwrap();
    let source = Source::Player {
        by,
        with: Some(game_voxel::ItemTypeId(3)),
    };
    let harm = game.act(|on| {
        let harm = on.bodies.touch.named("cold").unwrap();
        assert!(on.deal(harm, 5_000, source));
        harm
    });
    let dealt = |amount| News::Dealt {
        harm,
        amount,
        source,
    };
    game.ticks(1);
    assert_eq!(game.app.world().resource::<Told>().0, [dealt(5_000)]);
    // More than it has: what it had is what was taken.
    game.act(|on| on.deal(harm, 90_000, source));
    game.ticks(1);
    let died = News::Died {
        harm: Some(harm),
        by: Some(by),
    };
    let told = &game.app.world().resource::<Told>().0;
    assert_eq!(*told, [dealt(5_000), dealt(15_000), died]);
}
