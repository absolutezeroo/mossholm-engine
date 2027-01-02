//! What takes from a player, and its death: falls, blocks, fluids, each in its time; it dies once, does
//! nothing until its client asks for it back, and comes back whole at the spawn point.

use crate::realm::RealmBlocks;
use std::collections::BTreeMap;

use game_content::blocks::{BodyDeed, ServerRules};
use game_content::pack_rules::{HarmSource, load_harms};
use game_content::test_support::{GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, shipped};
use game_net::{Act, PlayerAction};
use game_protocol::{DeathPart, MoveInput, PlayerId};
use game_sim::SimVel;
use game_voxel::{BlockId, BlockPos, SUB_BLOCK_UNITS};

use super::super::death::{Dead, come_back, leave_all};
use super::*;
use crate::mechanisms::{BodiesStruck, FlowRules, TouchRules};
use crate::protected::SafeSpawn;
use crate::session::{SessionPlayer, Teleported};
use crate::world::SpawnPoint;

const U: i32 = SUB_BLOCK_UNITS;
const LIFE: &str = "mossholm_survival:life";
const HUNGER: &str = "mossholm_survival:hunger";
/// Where the player of these tests stands: on a floor whose top is at 0, in the middle of a block.
const HOME: SubBlockPos = SubBlockPos::new(U / 2, 0, U / 2);
const SPAWN: SubBlockPos = SubBlockPos::new(5 * U + U / 2, 3 * U, U / 2);

/// The shipped content, a player on a floor of `floor`, and the clock at 0.
struct Game {
    app: App,
    player: Entity,
    clock: u64,
}

impl Game {
    fn on(floor: &str) -> Self {
        Self::with_rules(floor, |_| {})
    }

    /// The same, once `change` said again what the blocks do.
    fn with_rules(floor: &str, change: impl FnOnce(&mut ServerRules)) -> Self {
        let mut loaded = shipped();
        change(&mut loaded.rules);
        let manifest = parse_manifest(GAME_MANIFEST).unwrap();
        let source = HarmSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_HARM_FILES,
        };
        let harms = load_harms(&[source], &loaded).unwrap();
        let registry = &loaded.registry;
        let touch = TouchRules::new(&loaded.rules.touch, &harms, registry);
        let flow = FlowRules::new(&loaded.rules.fluids, &BTreeMap::new(), registry);
        let names = GaugeNames(loaded.gauges.table());
        let bodies = BodyRules::new(flow.into(), touch.into(), &names);
        let mut app = app();
        app.insert_resource(bodies)
            .insert_resource(names)
            .insert_resource(GaugeRules(Gauges::new(&loaded.gauges)))
            .insert_resource(SpawnPoint(SPAWN))
            .insert_resource(Tick(0))
            .add_observer(leave_all)
            .add_systems(Update, come_back);
        // Neither fed enough to heal nor starving: what these tests count is what harms alone.
        let player = spawn(&mut app, &[row(HUNGER, 10_000)]);
        let mut game = Self {
            app,
            player,
            clock: 0,
        };
        for x in -3..=3 {
            for z in -3..=3 {
                game.set(BlockPos::new(x, -1, z), floor);
            }
        }
        // It stands there already: no fall is under way.
        game.go(HOME, true);
        game.go(HOME, true);
        game
    }

    fn block(&self, name: &str) -> BlockId {
        let blocks = self.app.world().resource::<Blocks>();
        let block = blocks
            .type_of(&format!("mossholm_survival:{name}"))
            .unwrap();
        blocks.default_state(block).unwrap()
    }

    fn set(&mut self, at: BlockPos, name: &str) {
        let id = self.block(name);
        let fluid = self.app.world().resource::<Blocks>().fluid(id).is_some();
        let mut world = self
            .app
            .world_mut()
            .main_state_mut::<RealmBlocks>()
            .unwrap();
        if fluid {
            world.set_fluid(at, id);
        } else {
            world.set_block(at, id);
        }
    }

    /// One tick, that brings the player to `feet`.
    fn go(&mut self, feet: SubBlockPos, on_ground: bool) {
        let mut player = self.app.world_mut().entity_mut(self.player);
        let before = player.get::<SimPos>().unwrap().0;
        player.get_mut::<PrevSimPos>().unwrap().0 = before;
        player.get_mut::<SimPos>().unwrap().0 = feet;
        player.get_mut::<MoveState>().unwrap().on_ground = on_ground;
        self.clock += 1;
        run_at(&mut self.app, self.clock);
    }

    /// Falls from `blocks` above where it stands, jumping up there first.
    fn falls(&mut self, blocks: i32) {
        let up = SubBlockPos::new(HOME.x, HOME.y + blocks * U, HOME.z);
        self.app
            .world_mut()
            .get_mut::<SimPos>(self.player)
            .unwrap()
            .0 = up;
        for height in (0..blocks).rev() {
            let feet = SubBlockPos::new(HOME.x, HOME.y + height * U, HOME.z);
            self.go(feet, height == 0);
        }
    }

    fn stands(&mut self, ticks: u32) {
        for _ in 0..ticks {
            self.go(HOME, true);
        }
    }

    fn life(&self) -> i32 {
        let number = self.app.world().resource::<GaugeNames>().number(LIFE);
        value(&self.app, self.player, number.unwrap(), self.clock)
    }

    fn dead(&self) -> Option<&Dead> {
        self.app.world().get::<Dead>(self.player)
    }

    fn words(&self) -> Option<&str> {
        self.dead()?.words.as_ref().map(|words| words.as_str())
    }

    /// The harms its death tells, and how much each took.
    fn led_to_it(&self) -> Vec<(String, u32)> {
        let lines = self.dead().unwrap().lines.as_slice().iter();
        let harms = lines.filter_map(|line| match &line.what {
            DeathPart::Harm { harm, taken } => Some((harm.as_str().to_owned(), *taken)),
            DeathPart::Ended { .. } => None,
        });
        harms.collect()
    }

    fn inert(&self) -> bool {
        let abilities = self.app.world().get::<MoveAbilities>(self.player);
        abilities.unwrap().inert
    }

    fn kill(&mut self) {
        self.falls(60);
        assert!(self.dead().is_some());
    }
}

#[test]
fn a_fall_harms_past_its_free_blocks() {
    let mut game = Game::on("stone");
    game.falls(3);
    assert_eq!(game.life(), 20_000);
    game.falls(8);
    assert_eq!(game.life(), 15_000);
    // Landed: nothing more of it.
    game.stands(40);
    assert_eq!(game.life(), 15_000);
}

/// What ends a fall without harm: a cushion, a fluid, flight, and being put on the ground elsewhere.
#[test]
fn a_fall_that_ends_softly_harms_nothing() {
    let mut game = Game::on("slime_block");
    game.falls(40);
    assert_eq!(game.life(), 20_000);

    let mut game = Game::on("stone");
    game.set(BlockPos::new(0, 0, 0), "water");
    game.falls(40);
    assert_eq!(game.life(), 20_000);

    let mut game = Game::on("stone");
    let flies = |game: &mut Game, buttons| {
        let mut state = game.app.world_mut().get_mut::<MoveState>(game.player);
        state.as_mut().unwrap().prev_buttons = buttons;
    };
    flies(&mut game, MoveInput::FLY);
    game.falls(40);
    flies(&mut game, 0);
    assert_eq!(game.life(), 20_000);

    let high = SubBlockPos::new(HOME.x, 30 * U, HOME.z);
    game.go(high, false);
    let mut player = game.app.world_mut().entity_mut(game.player);
    // Put down there between two ticks: the last fall is not that of the next.
    player.get_mut::<SimPos>().unwrap().0 = HOME;
    game.go(HOME, true);
    assert_eq!(game.life(), 20_000);
}

/// A glide forgets what was fallen once it holds the body up, not as it opens.
#[test]
fn a_glide_saves_only_once_it_holds_up() {
    let glides = |game: &mut Game| {
        let mut state = game.app.world_mut().get_mut::<MoveState>(game.player);
        state.as_mut().unwrap().prev_modes = MoveState::GLIDING;
    };
    let mut game = Game::on("stone");
    glides(&mut game);
    game.falls(8);
    assert_eq!(game.life(), 15_000, "still falling, a block a tick");

    let slowly = game_sim::BodyMotion::DEFAULT.glide.fall;
    let life = |held_up: bool| {
        let mut game = Game::on("stone");
        let at = |y: i32| SubBlockPos::new(HOME.x, y, HOME.z);
        game.go(at(10 * U), false);
        game.go(at(2 * U), false);
        if held_up {
            glides(&mut game);
        }
        game.go(at(2 * U - slowly), false);
        game.go(HOME, true);
        game.life()
    };
    assert_eq!(life(true), 20_000);
    assert!(life(false) < 20_000);
}

#[test]
fn a_block_harms_in_its_time_and_spares_who_sneaks() {
    let mut game = Game::on("magma_block");
    // It touched it in both ticks of its start, and was harmed in the first.
    assert_eq!(game.life(), 19_000);
    game.stands(TICK_HZ / 2);
    assert_eq!(game.life(), 18_000);
    let mut state = game.app.world_mut().get_mut::<MoveState>(game.player);
    state.as_mut().unwrap().prev_buttons = MoveInput::SNEAK;
    game.stands(3 * TICK_HZ);
    assert_eq!(game.life(), 18_000);
}

#[test]
fn a_fluid_that_burns_takes_each_half_second_what_it_does_in_one() {
    let mut game = Game::on("stone");
    game.set(BlockPos::new(0, 0, 0), "lava");
    game.stands(1);
    assert_eq!(game.life(), 16_000, "8 a second");
    game.stands(TICK_HZ / 2);
    assert_eq!(game.life(), 12_000);
}

/// As much in a second whatever its pace: less often, each harm takes more. What it waits is whole ticks, four for 110
/// ms, and each harm takes what those are worth.
#[test]
fn a_fluid_harms_at_the_pace_its_file_says() {
    for (every_ms, ticks, each) in [
        (1000, TICK_HZ, 8000),
        (100, TICK_HZ / 10, 800),
        (110, 4, 1066),
    ] {
        let mut game = Game::with_rules("stone", |rules| {
            let rule = rules.fluids.get_mut("mossholm_survival:lava").unwrap();
            assert_eq!(
                rule.contact.every_ms, 500,
                "what the game's file leaves out"
            );
            rule.contact.every_ms = every_ms;
        });
        game.set(BlockPos::new(0, 0, 0), "lava");
        game.stands(1);
        assert_eq!(game.life(), 20_000 - each, "as it comes in, {every_ms}");
        game.stands(ticks - 1);
        assert_eq!(game.life(), 20_000 - each, "{every_ms}");
        game.stands(1);
        assert_eq!(game.life(), 20_000 - 2 * each, "{every_ms}");
    }
}

/// Of one kind, what takes the most as time passes harms, not what takes the most at once.
#[test]
fn a_slow_block_shields_nobody_from_a_fast_fluid() {
    let mut game = Game::with_rules("magma_block", |rules| {
        let lava = rules.fluids.get_mut("mossholm_survival:lava").unwrap();
        lava.contact.every_ms = 100;
        let states = rules
            .touch
            .get_mut("mossholm_survival:magma_block")
            .unwrap();
        for state in states {
            let hurts = state.hurts.as_mut().unwrap();
            assert_eq!(lava.contact.harm.as_ref(), Some(&hurts.harm), "one kind");
            (hurts.amount, hurts.every_ms) = (2000, 10_000);
        }
    });
    let before = game.life();
    game.set(BlockPos::new(0, 0, 0), "lava");
    game.stands(1 + 3 * TICK_HZ / 10);
    assert_eq!(game.life(), before - 4 * 800);
}

#[test]
fn who_nothing_harms_is_spared() {
    let mut game = Game::on("magma_block");
    let unharmed = game_content::modes::ModeRules {
        harmed: false,
        ..Default::default()
    };
    crate::test_support::live_by(&mut game.app, game.player, unharmed);
    let before = game.life();
    // The tick that sees its mode, then all of those after.
    game.stands(1);
    game.falls(60);
    game.stands(60);
    assert_eq!(game.life(), before);
    assert!(game.dead().is_none());

    // But of what is asked for: `/harm` is for whoever is named.
    let now = game.clock;
    game.app
        .world_mut()
        .resource_scope(|world, bodies: Mut<'_, BodyRules>| {
            world.resource_scope(|world, rules: Mut<'_, GaugeRules>| {
                let mut gauges = world.get_mut::<PlayerGauges>(game.player).unwrap();
                let burn = bodies.touch.named("burn").unwrap();
                assert!(gauges.harm((&bodies, &rules), burn, 20_000, now));
            });
        });
    game.stands(1);
    assert_eq!(game.words(), Some("mossholm_survival.death.burn"));
}

/// One who flew and may not any more falls without harm, once: the next fall is one like any other.
#[test]
fn a_flight_taken_away_ends_without_harm() {
    let mut game = Game::on("stone");
    game.stands(1);
    let before = game.life();
    let spare = |game: &mut Game| {
        let mut gauges = game.app.world_mut().get_mut::<PlayerGauges>(game.player);
        gauges.as_mut().unwrap().spare_fall();
    };
    spare(&mut game);
    game.falls(10);
    game.stands(1);
    assert_eq!(game.life(), before);
    game.falls(10);
    game.stands(1);
    let hurt = game.life();
    assert!(hurt < before);
    // On the ground already, nothing is kept for later.
    spare(&mut game);
    game.stands(1);
    game.falls(10);
    game.stands(1);
    assert!(game.life() < hurt);
}

/// Where nothing harms, only a command does; one step out, everything does again.
#[test]
fn nothing_harms_near_a_safe_spawn_but_a_command() {
    let mut game = Game::on("magma_block");
    let before = game.life();
    // The spawn point is five blocks away, and three up.
    game.app.insert_resource(SafeSpawn(5));
    game.stands(1);
    game.falls(4);
    game.stands(60);
    assert_eq!(game.life(), before);
    game.app.insert_resource(SafeSpawn(4));
    game.stands(60);
    assert!(game.life() < before);
}

/// What `/vitals` tells of the last harm: one spared by the place is told, one a cushion took all of is not.
#[test]
fn a_fall_that_a_cushion_takes_all_of_is_no_last_harm() {
    for (floor, told) in [("slime_block", false), ("stone", true)] {
        for safe in [0, 5] {
            let mut game = Game::on(floor);
            game.app.insert_resource(SafeSpawn(safe));
            game.falls(4);
            let gauges = game.app.world().get::<PlayerGauges>(game.player).unwrap();
            assert_eq!(gauges.harmed.last.is_some(), told, "{floor}, {safe}");
        }
    }
}

/// The harm a block's rule does reaches the player it names, once; nothing of it is done to one who is
/// dead, nor kept for later.
#[test]
fn the_rule_of_a_block_harms_the_player_it_names() {
    let mut game = Game::on("stone");
    let player = PlayerId::new(1).unwrap();
    game.app
        .init_resource::<BodiesStruck>()
        .add_systems(FixedPostUpdate, struck_by_blocks.after(step));
    game.app
        .world_mut()
        .entity_mut(game.player)
        .insert(SessionPlayer {
            player,
            session: game_persistence::PlayerSession::FIRST,
        });
    let strike = |game: &mut Game, player, does| {
        let mut struck = game.app.world_mut().resource_mut::<BodiesStruck>();
        struck.add(player, does);
        game.stands(1);
    };
    let burn = |amount| BodyDeed::Harm {
        harm: "mossholm_survival:burn".into(),
        amount,
    };
    strike(&mut game, player, burn(2_000));
    assert_eq!(game.life(), 18_000);
    game.stands(3);
    assert_eq!(game.life(), 18_000, "once");
    strike(&mut game, PlayerId::new(2).unwrap(), burn(2_000));
    assert_eq!(game.life(), 18_000, "another's");
    let unknown = BodyDeed::Harm {
        harm: "mossholm_survival:nothing".into(),
        amount: 2_000,
    };
    strike(&mut game, player, unknown);
    assert_eq!(game.life(), 18_000);

    strike(&mut game, player, burn(60_000));
    game.stands(1);
    assert_eq!(game.words(), Some("mossholm_survival.death.burn"));
    strike(&mut game, player, burn(1_000));
    let struck = game.app.world().resource::<BodiesStruck>();
    assert!(struck.is_empty(), "nothing is kept for later");
}

/// What a creature does to a player comes to it once, pushes it away, and is nothing to anybody else.
#[test]
fn the_blow_of_a_creature_harms_the_player_it_struck() {
    let mut game = Game::on("stone");
    let player = PlayerId::new(1).unwrap();
    game.app
        .init_resource::<StruckPlayers>()
        .add_systems(FixedPostUpdate, struck_by_creatures.after(step));
    game.app
        .world_mut()
        .entity_mut(game.player)
        .insert(SessionPlayer {
            player,
            session: game_persistence::PlayerSession::FIRST,
        });
    let harm = {
        let bodies = game.app.world().resource::<BodyRules>();
        bodies.touch.kind("mossholm_survival:bite").unwrap()
    };
    let bitten = |game: &mut Game, player, amount| {
        let blow = StruckPlayer {
            player,
            harm,
            amount,
            from: (SubBlockPos::new(HOME.x - U, HOME.y, HOME.z), 0),
            push: 4000,
        };
        let mut struck = game.app.world_mut().resource_mut::<StruckPlayers>();
        struck.0.push(blow);
        game.stands(1);
    };
    bitten(&mut game, player, 3_000);
    assert_eq!(game.life(), 17_000);
    let vel = game.app.world().get::<SimVel>(game.player).unwrap().0;
    assert!(vel.x > 0 && vel.y > 0, "away and up: {vel:?}");
    game.stands(3);
    assert_eq!(game.life(), 17_000, "once");
    bitten(&mut game, PlayerId::new(2).unwrap(), 3_000);
    assert_eq!(game.life(), 17_000, "another's");
    bitten(&mut game, player, 60_000);
    game.stands(1);
    assert_eq!(game.words(), Some("mossholm_survival.death.bite"));
    bitten(&mut game, player, 1_000);
    let struck = game.app.world().resource::<StruckPlayers>();
    assert!(struck.0.is_empty(), "nothing is kept for later");
}

#[test]
fn a_player_dies_once_of_what_emptied_it_and_does_nothing_until_it_is_back() {
    let mut game = Game::on("magma_block");
    let action = PlayerAction {
        act: Act::Mining {
            since: 0,
            needed: 9,
        },
        ..PlayerAction::default()
    };
    game.app.world_mut().entity_mut(game.player).insert(action);
    game.kill();
    assert_eq!(game.words(), Some("mossholm_survival.death.fall"));
    let led = game.led_to_it();
    assert_eq!(led[0].0, "mossholm_survival:fall");
    // With what it burned a little before, all it had.
    assert_eq!(led.iter().map(|(_, taken)| taken).sum::<u32>(), 20_000);
    assert!(game.inert());
    assert_eq!(game.life(), 0);
    let act = game
        .app
        .world()
        .get::<PlayerAction>(game.player)
        .unwrap()
        .act;
    assert_eq!(act, Act::Nothing);
    // Neither harmed again nor told again, for as long as it stays there.
    game.app
        .world_mut()
        .get_mut::<Dead>(game.player)
        .unwrap()
        .told = true;
    game.stands(5 * TICK_HZ);
    assert!(game.dead().unwrap().told);
    assert_eq!(game.life(), 0);
    game.app.update();
    assert!(game.dead().is_some(), "it did not ask");
}

#[test]
fn one_who_asks_is_back_whole_at_the_spawn_point() {
    let mut game = Game::on("stone");
    game.kill();
    for _ in 0..1000 {
        game.app
            .world_mut()
            .get_mut::<Dead>(game.player)
            .unwrap()
            .ask_back();
    }
    game.app.update();
    assert!(game.dead().is_none() && !game.inert());
    assert_eq!(game.life(), 20_000);
    let player = game.app.world().entity(game.player);
    assert_eq!(player.get::<SimPos>().unwrap().0, SPAWN);
    assert_eq!(player.get::<PrevSimPos>().unwrap().0, SPAWN);
    assert_eq!(player.get::<SimVel>().unwrap().0, SubBlockPos::new(0, 0, 0));
    assert!(player.contains::<Placing>() && player.contains::<Teleported>());
    // What it fell before is no fall of its new life.
    let mut player = game.app.world_mut().entity_mut(game.player);
    player.remove::<Placing>();
    player.get_mut::<SimPos>().unwrap().0 = HOME;
    game.stands(2);
    assert_eq!(game.life(), 20_000);
}

/// What it does is not known there, so nobody is found dead: it is once the cells are back, however well fed.
#[test]
fn one_emptied_next_to_a_chunk_that_is_not_loaded_dies_once_it_is_back() {
    let mut game = Game::on("stone");
    let names = game.app.world().resource::<GaugeNames>();
    let [life, hunger] = [LIFE, HUNGER].map(|name| names.number(name).unwrap());
    let set = |game: &mut Game, number, value| {
        game.app
            .world_mut()
            .resource_scope(|world, rules: Mut<'_, GaugeRules>| {
                let mut gauges = world.get_mut::<PlayerGauges>(game.player).unwrap();
                gauges.set(&rules, number, value, game.clock).unwrap();
            });
    };
    set(&mut game, hunger, 20_000);
    set(&mut game, life, 10_000);
    game.stands(2 * TICK_HZ);
    assert!(game.life() > 10_000, "it heals");

    let here = ChunkPos::new(0, 0, 0);
    let mut world = game
        .app
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.remove_chunk(here);
    set(&mut game, life, 0);
    game.stands(2 * TICK_HZ);
    assert_eq!((game.life(), game.dead().is_some()), (0, false));
    let mut world = game
        .app
        .world_mut()
        .main_state_mut::<RealmBlocks>()
        .unwrap();
    world.insert_chunk(here, ChunkStorage::default());
    game.stands(1);
    assert!(game.dead().is_some() && game.inert());
}

/// Only its empty gauge is saved: it dies again as it enters, without a word on what of.
#[test]
fn one_who_left_dead_enters_dead() {
    let mut game = Game::on("stone");
    let world = game.app.world_mut();
    world.despawn(game.player);
    game.player = spawn(&mut game.app, &[row(LIFE, 0)]);
    game.go(HOME, true);
    assert!(game.dead().is_some() && game.inert());
    assert_eq!(game.words(), None);
    assert!(game.led_to_it().is_empty());
}

#[test]
fn out_of_breath_it_drowns() {
    let mut game = Game::on("stone");
    for y in 0..3 {
        game.set(BlockPos::new(0, y, 0), "water");
    }
    // The shipped breath and life hold for far less than a few minutes.
    game.stands(120 * TICK_HZ);
    assert_eq!(game.words(), Some("mossholm_survival.death.drowning"));
    assert_eq!(
        game.led_to_it(),
        [("mossholm_survival:drowning".to_owned(), 20_000)]
    );
}

/// Who sees it is told of each harm that took something, once a tick, by its name: a hit at once, what
/// takes as time passes each second.
#[test]
fn a_harm_that_took_is_told_to_all() {
    let hurt = |game: &Game| {
        let hurt = game.app.world().get::<PlayerHurt>(game.player).unwrap();
        (
            hurt.by.as_ref().map(|by| by.as_str().to_owned()),
            hurt.times,
        )
    };
    let mut game = Game::on("stone");
    game.falls(3);
    assert_eq!(hurt(&game), (None, 0), "a fall for nothing");
    game.falls(8);
    let fall = Some("mossholm_survival:fall".to_owned());
    assert_eq!(hurt(&game), (fall.clone(), 1));
    game.stands(3 * TICK_HZ);
    assert_eq!(hurt(&game), (fall.clone(), 1), "once");
    // The one that kills too, and nothing strikes the dead.
    game.kill();
    assert_eq!(hurt(&game), (fall.clone(), 2));
    game.stands(3 * TICK_HZ);
    assert_eq!(hurt(&game), (fall, 2));
}

#[test]
fn what_drowns_is_told_each_second() {
    let mut game = Game::on("stone");
    for y in 0..3 {
        game.set(BlockPos::new(0, y, 0), "water");
    }
    let mut told = Vec::new();
    for _ in 0..120 * TICK_HZ {
        game.stands(1);
        let hurt = game.app.world().get::<PlayerHurt>(game.player).unwrap();
        if hurt.times != u8::try_from(told.len()).unwrap() {
            assert_eq!(
                hurt.by.as_ref().unwrap().as_str(),
                "mossholm_survival:drowning"
            );
            told.push(game.clock);
        }
        if game.dead().is_some() {
            break;
        }
    }
    assert!(told.len() > 2, "{told:?}");
    let apart = |pair: &[u64]| pair[1] - pair[0] == SECOND;
    assert!(told.windows(2).all(apart), "{told:?}");
}

/// Whoever goes to and fro between the two is harmed by each at its own pace.
#[test]
fn a_fast_fluid_does_not_end_the_wait_of_a_slow_block() {
    let mut game = Game::with_rules("magma_block", |rules| {
        let lava = rules.fluids.get_mut("mossholm_survival:lava").unwrap();
        lava.contact.every_ms = 100;
        let states = (rules.touch.get_mut("mossholm_survival:magma_block")).unwrap();
        for state in states {
            let hurts = state.hurts.as_mut().unwrap();
            (hurts.amount, hurts.every_ms) = (2000, 10_000);
        }
    });
    let (before, cell) = (game.life(), BlockPos::new(0, 0, 0));
    for _ in 0..10 {
        game.set(cell, "lava");
        game.stands(1);
        let mut world = game
            .app
            .world_mut()
            .main_state_mut::<RealmBlocks>()
            .unwrap();
        world.set_fluid(cell, BlockId::AIR);
        game.stands(1);
    }
    // It waits three ticks, and is there every other one: once in four.
    assert_eq!(game.life(), before - 5 * 800);
}

/// What waits is what strikes as much or less: of one kind, the stronger comes through the wait of the weaker, which
/// goes on.
#[test]
fn a_harm_waits_for_no_weaker_one() {
    let harm = |kind, amount, every| WorldHarm {
        kind,
        amount,
        every,
    };
    let (slow, fast, other) = (harm(0, 2000, 300), harm(0, 800, 3), harm(1, 1, 3));
    let mut waits = HarmWaits::default();
    waits.begin(slow, 10);
    assert_eq!(waits.until(slow), Some(310));
    assert_eq!(waits.until(other), None, "another kind");
    assert_eq!(waits.until(fast), None);
    waits.begin(fast, 11);
    assert_eq!(waits.until(fast), Some(14));
    assert_eq!(waits.until(slow), Some(310), "its own wait, the longer");
    waits.end(13);
    assert_eq!(waits.until(fast), Some(14));
    waits.end(14);
    assert_eq!(waits.until(fast), None);
    assert_eq!(waits.until(slow), Some(310));
    waits.end(310);
    assert_eq!(waits, HarmWaits::default());
}
