//! Blows in a headless app: their pace, their chain, when they land, and what a client may not do.

use game_content::harms::{HarmSource, load_harms};
use game_content::modes::{ModeRules, ModeTable};
use game_content::pack::parse_manifest;
use game_content::test_support::{GAME_DIR, GAME_HARM_FILES, GAME_MANIFEST, shipped};
use game_persistence::{IdentityProvider, PlayerSession, StoredGrants, StoredStack};
use game_protocol::{MoveInput, PlayerId};
use game_sim::{GameModes, GaugeNames};
use game_voxel::BlockPos;
use lightyear::prelude::Lifetime;

use std::num::NonZeroU16;

use super::*;
use crate::creatures::tests::{Shipped, feet, field, gauge, shipped_and, went};
use crate::inventory::{Inventory, InventoryLimits, ItemIds};
use crate::mechanisms::FlowRules;
use crate::protected::{Area, AreaRules};
use crate::world::ChunkSaves;

const LIFE: &str = "mossholm_survival:life";
/// Three blows: two of 4 every 15 ticks that land after 5, one of 5 that takes 24 and lands after 8.
const SWORD: &str = "mossholm_survival:stone_sword";
const STICK: &str = "mossholm_survival:stick";
/// In front of the player, at two blocks.
const NEAR: (i32, i32) = (0, -2);

/// A player at the middle of the field with a sword, a stick and a sword in its slots, that looks north, and a
/// creature with 100 of life at each of the places.
struct Game {
    app: App,
    player: Entity,
    link: Entity,
    creatures: Vec<CreatureId>,
}

impl Game {
    fn new(places: &[(i32, i32)]) -> Self {
        let there = shipped_and(&[(
            "dummy.ron",
            r#"(body: "cow", gauges: {"life": (max: 100, at_min: die)})"#,
        )]);
        let world = field();
        let mut all = Creatures::default();
        let creatures = (places.iter())
            .map(|&(x, z)| there.put(&mut all, &world, "dummy", x, z))
            .collect();
        let Shipped {
            blocks,
            bodies,
            kinds,
            ..
        } = there;
        let loaded = shipped();
        let manifest = parse_manifest(GAME_MANIFEST).unwrap();
        let harms = HarmSource {
            dir: GAME_DIR,
            manifest: &manifest,
            files: &GAME_HARM_FILES,
        };
        let harms = load_harms(&[harms], &loaded).unwrap();
        let touch = TouchRules::new(&loaded.rules.touch, &harms, &blocks);
        let names = GaugeNames(loaded.gauges.table());
        let server = ServerRights::builtin();
        let rights = server.rights_with(IdentityProvider::DevClient, &StoredGrants::default(), 0);
        let mut app = App::new();
        app.insert_resource(Weapons::new(&loaded.rules.striking, &touch))
            .insert_resource(BodyRules::new(
                FlowRules::default().into(),
                touch.into(),
                &names,
            ))
            // The bare hand strikes nobody but in the tests that are about it ([`Self::bare`]).
            .insert_resource(Items(loaded.items.with_hand(None).unwrap()))
            .insert_resource(Blocks(blocks))
            .insert_resource(bodies)
            .insert_resource(kinds)
            .insert_resource(world)
            .insert_resource(all)
            .insert_resource(server)
            .insert_resource(Tick(1))
            .init_resource::<ItemIds>()
            .init_resource::<InventoryLimits>()
            .init_resource::<ChunkSaves>()
            .init_resource::<StrikeLimits>()
            .add_systems(FixedPostUpdate, strike);
        let link = app.world_mut().spawn(rights).id();
        let stack = |slot: u16, name: &str| StoredStack {
            item: ItemId::new(u64::from(slot) + 1).unwrap(),
            name: name.to_owned(),
            quantity: NonZeroU16::MIN,
            slot,
            wear: 0,
            data: None,
            inside: Vec::new(),
        };
        let session = SessionPlayer {
            player: PlayerId::new(1).unwrap(),
            session: PlayerSession::FIRST,
        };
        let player = app
            .world_mut()
            .spawn((
                session,
                Striking::default(),
                PlayerAction::default(),
                SimPos(feet(0, 0, 0)),
                PlayerInput(MoveInput::default()),
                ControlledBy {
                    owner: link,
                    lifetime: Lifetime::SessionBased,
                },
                SelectedSlot(0),
                Inventory::from_stored(vec![stack(0, SWORD), stack(1, STICK), stack(2, SWORD)]),
            ))
            .id();
        Self {
            app,
            player,
            link,
            creatures,
        }
    }

    /// The bare hand strikes as the game says. It strikes only what is aimed at: its player looks down at the middle of the
    /// one in front of it, lower than its eyes.
    fn bare(places: &[(i32, i32)]) -> Self {
        let mut game = Self::new(places);
        game.app.insert_resource(Items(shipped().items));
        let down = PlayerInput(MoveInput {
            pitch: -38,
            ..MoveInput::default()
        });
        game.app.world_mut().entity_mut(game.player).insert(down);
        game
    }

    /// Its player lives by these rules.
    fn lives_by(&mut self, rules: ModeRules) {
        let modes = ModeTable::new(vec![("a:mode".to_owned(), rules)], None).unwrap();
        self.app.insert_resource(GameModes(modes));
        let world = self.app.world_mut();
        world.entity_mut(self.player).insert(PlayerMode(0));
    }

    fn now(&self) -> Tick {
        *self.app.world().resource::<Tick>()
    }

    fn ticks(&mut self, count: u32) {
        for _ in 0..count {
            let now = Tick(self.now().0 + 1);
            self.app.insert_resource(now);
            self.app.world_mut().run_schedule(FixedPostUpdate);
        }
    }

    fn striking(&mut self) -> Mut<'_, Striking> {
        self.app.world_mut().get_mut(self.player).unwrap()
    }

    /// The client presses at the tick that is over, which is answered at the next.
    fn press(&mut self, behind: u8) {
        let now = self.now();
        self.striking().ask(now, behind);
        self.ticks(1);
    }

    /// The button is held down for `count` ticks.
    fn hold(&mut self, count: u32) {
        for _ in 0..count {
            self.press(0);
        }
    }

    fn holds(&mut self, slot: u16) {
        let world = self.app.world_mut();
        world.entity_mut(self.player).insert(SelectedSlot(slot));
    }

    /// The blows its player began, those refused, and the uses taken from its first sword.
    fn done(&self) -> (u8, u32, u16) {
        let world = self.app.world();
        let action = world.get::<PlayerAction>(self.player).unwrap();
        let striking = world.get::<Striking>(self.player).unwrap();
        let inventory = world.get::<Inventory>(self.player).unwrap();
        let wear = inventory.get(0).unwrap().wear;
        (action.struck, striking.refused, wear)
    }

    /// What was taken from each creature, in whole points.
    fn took(&self) -> Vec<i32> {
        let world = self.app.world();
        let (all, kinds) = (world.resource::<Creatures>(), world.resource::<Kinds>());
        let left = |id: &CreatureId| gauge((all, kinds), *id, LIFE).unwrap();
        (self.creatures.iter())
            .map(|id| 100 - left(id) / 1000)
            .collect()
    }

    /// The first creature was at its place until `ago` ticks ago, and is far aside since.
    fn went(&mut self, ago: u64) {
        let id = self.creatures[0];
        let mut all = self.app.world_mut().resource_mut::<Creatures>();
        went(&mut all, id, ago, feet(20, 0, NEAR.1));
    }
}

#[test]
fn a_blow_lands_after_its_time_and_wears_what_it_was_struck_with() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0]));
    game.ticks(4);
    assert_eq!(game.took(), [0], "the arm is on its way");
    game.ticks(1);
    assert_eq!((game.done(), game.took()), ((1, 0, 1), vec![4]));
    game.ticks(60);
    assert_eq!(game.took(), [4], "one press, one blow");
}

/// The player looks north: what it strikes goes north. Who is not struck stays.
#[test]
fn who_is_struck_is_pushed_away() {
    let mut game = Game::new(&[NEAR, (0, 3)]);
    let speeds = |game: &Game| {
        let all = game.app.world().resource::<Creatures>();
        [0, 1].map(|at| all.get(game.creatures[at]).unwrap().state.vel)
    };
    game.press(0);
    assert_eq!(speeds(&game), [Default::default(); 2], "not landed yet");
    game.ticks(5);
    let [struck, behind] = speeds(&game);
    assert!(struck.x == 0 && struck.z < 0, "{struck:?}");
    assert_eq!(behind, Default::default());
}

/// Two quick blows and a slow one, then the first again, however fast the presses come.
#[test]
fn the_button_held_down_goes_on_at_the_pace_of_the_chain() {
    let mut game = Game::new(&[NEAR]);
    let mut begins = Vec::new();
    for tick in 0..60 {
        let before = game.done().0;
        game.hold(1);
        if game.done().0 != before {
            begins.push(tick);
        }
    }
    assert_eq!(begins, [0, 15, 30, 54]);
    assert_eq!(game.took(), [4 + 4 + 5 + 4]);
    assert_eq!(game.done(), (4, 0, 4));
}

#[test]
fn a_press_too_early_waits_and_one_alone_does() {
    let mut game = Game::new(&[NEAR]);
    game.hold(5);
    game.ticks(10);
    assert_eq!(game.done().0, 1);
    game.ticks(1);
    assert_eq!(game.done().0, 2, "at its time");
    game.ticks(100);
    assert_eq!(game.done().0, 2, "of the four, one waited");
}

#[test]
fn a_chain_left_too_long_begins_again() {
    let after = |wait: u32| {
        let mut game = Game::new(&[NEAR]);
        for _ in 0..2 {
            game.press(0);
            game.ticks(14);
        }
        game.ticks(wait);
        game.press(0);
        game.ticks(20);
        game.took()
    };
    // 0.6 s, 18 ticks, after when it might follow.
    assert_eq!(after(18), [4 + 4 + 5]);
    assert_eq!(after(19), [4 + 4 + 4]);
}

#[test]
fn a_blow_is_lost_with_what_was_in_the_hand() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    // The same kind, another stack.
    game.holds(2);
    game.ticks(10);
    assert_eq!(game.took(), [0]);
    // It wins no time, and begins the chain again.
    game.press(0);
    assert_eq!(game.done().0, 1);
    game.ticks(20);
    assert_eq!((game.done().0, game.took()), (2, vec![4]));
}

#[test]
fn a_blow_that_meets_nobody_is_seen_and_wears_nothing() {
    let mut game = Game::new(&[(0, 2), (0, -8)]);
    game.press(0);
    game.ticks(10);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0, 0]));
}

/// The third blow is wide and strikes three at once: one use, all the same.
#[test]
fn a_wide_blow_strikes_several_for_one_use() {
    let mut game = Game::new(&[(0, -2), (2, -1), (-2, -1)]);
    game.hold(45);
    let took = game.took();
    assert_eq!(took.iter().sum::<i32>(), 4 + 4 + 3 * 5, "{took:?}");
    assert_eq!(game.done().2, 3);
}

#[test]
fn what_may_not_strike_is_refused() {
    let refused = |change: &dyn Fn(&mut Game)| {
        let mut game = Game::new(&[NEAR]);
        change(&mut game);
        game.press(0);
        game.ticks(20);
        assert_eq!(game.took(), [0]);
        let (struck, refused, _) = game.done();
        (struck, refused)
    };
    let stick = refused(&|game| game.holds(1));
    assert_eq!(stick, (0, 1), "a stick strikes nobody");
    let empty = refused(&|game| game.holds(7));
    assert_eq!(empty, (0, 1), "nor does an empty hand");
    let rights = refused(&|game| {
        let link = game.link;
        game.app.world_mut().entity_mut(link).remove::<Rights>();
    });
    assert_eq!(rights, (0, 1), "who may not interact");
    let unsaved = refused(&|game| {
        let mut saves = game.app.world_mut().resource_mut::<ChunkSaves>();
        saves.halt("a test");
    });
    assert_eq!(unsaved, (0, 1), "nothing would be saved");
    let dead = refused(&|game| {
        let player = game.player;
        game.app
            .world_mut()
            .entity_mut(player)
            .insert(Dead::default());
    });
    assert_eq!(dead, (0, 0), "a dead one asks for nothing");
}

/// The blow under way goes with its player.
#[test]
fn one_that_dies_first_strikes_nobody() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    let player = game.player;
    game.app
        .world_mut()
        .entity_mut(player)
        .insert(Dead::default());
    game.ticks(10);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0]));
}

#[test]
fn a_creature_in_an_area_that_keeps_its_attacker_out_is_spared() {
    let struck = |allowed: &[u32], usable, harmless| {
        let mut game = Game::new(&[NEAR]);
        let (low, high) = (BlockPos::new(-3, 0, -5), BlockPos::new(3, 3, -1));
        let rules = AreaRules { usable, harmless };
        let mut areas = Areas::default();
        assert!(areas.protect(10, "mossholm", "pen", Area::new(low, high, allowed, rules)));
        game.app.insert_resource(areas);
        game.press(0);
        game.ticks(10);
        // Nothing done, nothing worn.
        assert_eq!(game.done().2, u16::from(game.took() != [0]));
        game.took()[0]
    };
    assert_eq!(struck(&[], false, false), 0);
    assert_eq!(struck(&[1], false, false), 4, "its player is let in");
    assert_eq!(struck(&[1], true, true), 0, "nothing harms there");
}

/// The bodies are put back by what the client says, and by no more than the server lets.
#[test]
fn a_blow_strikes_what_its_player_saw_within_the_bound() {
    let took = |ago: u64, behind: u8| {
        let mut game = Game::new(&[NEAR]);
        game.press(behind);
        game.ticks(4);
        game.went(ago);
        game.ticks(1);
        game.took()[0]
    };
    assert_eq!(took(5, 5), 4, "it was there as its player saw it");
    assert_eq!(took(6, 5), 0, "it had left already");
    assert_eq!(
        took(5, 0),
        0,
        "one that sees it in time strikes where it is"
    );
    // 250 ms: 8 ticks.
    assert_eq!(took(8, u8::MAX), 4);
    assert_eq!(took(9, u8::MAX), 0, "past the bound, whatever is said");
}

/// A press for a tick its server has not come to waits for it; one no client leads by does not.
#[test]
fn a_press_waits_for_its_tick() {
    let begins = |lead: u32| {
        let mut game = Game::new(&[]);
        let now = game.now();
        game.striking().ask(Tick(now.0 + lead), 0);
        (0..40).find(|_| {
            game.ticks(1);
            game.done().0 == 1
        })
    };
    assert_eq!(begins(0), Some(0));
    assert_eq!(begins(4), Some(4));
    assert_eq!(begins(1_000_000), Some(0));
}

/// Its clock went back: the press from before does not hold back the new one.
#[test]
fn a_press_of_an_earlier_tick_takes_the_place_of_the_one_that_waits() {
    let mut striking = Striking::default();
    striking.ask(Tick(120), 1);
    striking.ask(Tick(121), 2);
    assert_eq!(striking.asked.unwrap().tick, Tick(120));
    striking.ask(Tick(107), 3);
    assert_eq!(striking.asked.unwrap().tick, Tick(107));
    // Across the wrap.
    striking.ask(Tick(u32::MAX), 4);
    assert_eq!(striking.asked.unwrap().tick, Tick(u32::MAX));
    striking.ask(Tick(3), 5);
    assert_eq!(striking.asked.unwrap().creatures_behind, 4);
}

/// The saves stop while the arm is on its way: nothing is done, since nothing would be worn.
#[test]
fn a_blow_that_could_not_be_saved_does_nothing_as_it_lands() {
    let mut game = Game::new(&[NEAR]);
    game.press(0);
    let mut saves = game.app.world_mut().resource_mut::<ChunkSaves>();
    saves.halt("a test");
    game.ticks(10);
    assert_eq!((game.done(), game.took()), ((1, 0, 0), vec![0]));
}

/// Its first slot holds `count` swords worn by `wear`.
fn swords(game: &mut Game, count: u16, wear: u16) {
    let sword = StoredStack {
        item: ItemId::new(1).unwrap(),
        name: SWORD.to_owned(),
        quantity: NonZeroU16::new(count).unwrap(),
        slot: 0,
        wear,
        data: None,
        inside: Vec::new(),
    };
    let inventory = Inventory::from_stored(vec![sword]);
    let world = game.app.world_mut();
    world.entity_mut(game.player).insert(inventory);
}

/// Held in a pile from before its type wore, it would strike for ever for nothing.
#[test]
fn a_pile_of_what_wears_strikes_nobody() {
    let mut game = Game::new(&[NEAR]);
    swords(&mut game, 2, 0);
    game.press(0);
    game.ticks(10);
    assert_eq!((game.done(), game.took()), ((0, 1, 0), vec![0]));
}

/// A sword struck to its last use is gone, and strikes no more.
#[test]
fn the_last_use_ends_what_strikes() {
    let mut game = Game::new(&[NEAR]);
    swords(&mut game, 1, 129);
    game.hold(30);
    assert_eq!(game.took(), [4]);
    let action = *game.app.world().get::<PlayerAction>(game.player).unwrap();
    assert_eq!(action.struck, 1);
}

/// An empty hand, what does not strike by itself, a pile of what wears and a sword worn out: all strike as the bare
/// hand does, and nothing wears for it.
#[test]
fn what_does_not_strike_by_itself_strikes_as_a_hand() {
    let hand = shipped().items.hand().unwrap().clone();
    let blow = hand.blows[0];
    assert_eq!(blow.arc, 0, "it mines beside a body");
    let struck = |change: &dyn Fn(&mut Game)| {
        let mut game = Game::bare(&[NEAR]);
        change(&mut game);
        game.press(0);
        game.ticks(blow_ticks(blow.lands_ms));
        assert_eq!(game.done().1, 0);
        (game.took()[0], game.done().2)
    };
    assert_eq!(struck(&|game| game.holds(7)), (1, 0), "an empty hand");
    assert_eq!(struck(&|game| game.holds(1)), (1, 0), "a stick");
    assert_eq!(struck(&|game| swords(game, 2, 0)), (1, 0), "a pile");
    assert_eq!(struck(&|game| swords(game, 1, 130)), (1, 130), "worn out");
    assert_eq!(struck(&|_| {}), (4, 1), "a sword is one");
}

/// What a hand held as the blow began is what it lands with.
#[test]
fn a_bare_hand_that_takes_something_loses_its_blow() {
    let mut game = Game::bare(&[NEAR]);
    game.holds(7);
    game.press(0);
    game.holds(0);
    game.ticks(10);
    assert_eq!(game.took(), [0]);
}

/// Nothing in the hand before and after: the stack alone would not tell.
#[test]
fn a_blow_is_lost_with_its_mode_or_its_life() {
    let struck = |meanwhile: &dyn Fn(&mut Game)| {
        let mut game = Game::bare(&[NEAR]);
        game.holds(7);
        game.press(0);
        meanwhile(&mut game);
        game.ticks(20);
        (game.done().0, game.took()[0])
    };
    assert_eq!(struck(&|_| {}), (1, 1));
    let quiet = |game: &mut Game| {
        game.lives_by(ModeRules {
            strikes: false,
            ..ModeRules::PLAIN
        });
    };
    assert_eq!(struck(&quiet), (1, 0));
    let dies = |game: &mut Game| {
        let player = game.player;
        let world = game.app.world_mut();
        world.entity_mut(player).insert(Dead::default());
        game.ticks(1);
        game.app.world_mut().entity_mut(player).remove::<Dead>();
    };
    assert_eq!(struck(&dies), (1, 0));
}

/// Each rule of a mode is of one effect: one that opens nothing may strike, and the reverse.
#[test]
fn a_mode_says_whether_its_players_strike() {
    let struck = |rules: ModeRules| {
        let mut game = Game::new(&[NEAR]);
        game.lives_by(rules);
        game.press(0);
        game.ticks(10);
        (game.done(), game.took()[0])
    };
    let plain = ModeRules::PLAIN;
    let quiet = ModeRules {
        strikes: false,
        ..plain.clone()
    };
    assert_eq!(struck(quiet), ((0, 1, 0), 0));
    let closed = ModeRules {
        interacts: false,
        ..plain
    };
    assert_eq!(struck(closed), ((1, 0, 1), 4));
}
